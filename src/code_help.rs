//! Finds mistakes in Rust code by asking rust-analyzer, and keeps it up to date with
//! what is typed. `server.rs` does the talking.
//!
//! It is off until the user turns it on for a project, because checking a Rust project
//! runs that project's build scripts.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    document::{Document, Place, Problem},
    server::{Incoming, Server, from_uri, to_uri},
    view::Tab,
    workspace::{Wake, path_key as key},
};

/// Wait for a pause in typing before sending the text.
const PAUSE: Duration = Duration::from_millis(150);
/// Bigger files are usually generated, and sending them on every pause is slow.
const LARGEST_FILE: usize = 2_000_000;

pub struct CodeHelp {
    /// Projects the user turned it on for.
    pub allowed: Vec<PathBuf>,
    projects: HashMap<PathBuf, Option<PathBuf>>,
    running: Vec<Running>,
    wake: Wake,
}

struct Running {
    root: PathBuf,
    server: Server,
    state: State,
    open: HashMap<String, OpenFile>,
    /// What the server last said about each file, including files that aren't open.
    reports: HashMap<String, Report>,
    next_report: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Loading,
    Ready,
    Failed(String),
}

struct OpenFile {
    uri: String,
    version: i32,
    /// The document revision the server has.
    sent: u64,
    /// The newest revision, and when it was first seen.
    seen: (u64, Instant),
    shown: u64,
}

struct Report {
    number: u64,
    path: PathBuf,
    problems: Vec<Problem>,
}

#[derive(Debug, PartialEq)]
pub enum Status {
    /// Available for this project, but not turned on.
    Off,
    Loading,
    Ready {
        errors: usize,
        warnings: usize,
    },
    Failed(String),
}

impl CodeHelp {
    pub fn new(allowed: Vec<PathBuf>, wake: Wake) -> Self {
        Self {
            allowed,
            projects: HashMap::new(),
            running: Vec::new(),
            wake,
        }
    }

    /// The Cargo project a Rust file belongs to. Inside a workspace, that's the outermost one.
    pub fn project(&mut self, file: Option<&Path>, folder: Option<&Path>) -> Option<PathBuf> {
        let file = file.filter(|file| file.extension().is_some_and(|kind| kind == "rs"))?;
        if let Some(known) = self.projects.get(file) {
            return known.clone();
        }
        let inside = folder.filter(|folder| file.starts_with(folder));
        let mut projects = file
            .ancestors()
            .skip(1)
            .take_while(|parent| inside.is_none_or(|folder| parent.starts_with(folder)))
            .filter(|parent| parent.join("Cargo.toml").is_file());
        let found = match inside {
            Some(_) => projects.last(),
            None => projects.next(),
        }
        .map(Path::to_path_buf);
        self.projects.insert(file.to_path_buf(), found.clone());
        found
    }

    /// Looks for Cargo projects again, after files may have changed.
    pub fn forget_projects(&mut self) {
        self.projects.clear();
    }

    pub fn status(&self, root: &Path) -> Status {
        if !self.allowed.iter().any(|allowed| allowed == root) {
            return Status::Off;
        }
        let Some(running) = self.running.iter().find(|running| running.root == root) else {
            return Status::Loading;
        };
        match &running.state {
            State::Loading => Status::Loading,
            State::Failed(reason) => Status::Failed(reason.clone()),
            State::Ready => {
                let all = running.reports.values().flat_map(|report| &report.problems);
                let total = all.clone().count();
                let errors = all.filter(|problem| problem.error).count();
                Status::Ready {
                    errors,
                    warnings: total - errors,
                }
            }
        }
    }

    pub fn turn_on(&mut self, root: PathBuf) {
        if !self.allowed.contains(&root) {
            self.allowed.push(root);
        }
    }

    pub fn turn_off(&mut self, root: &Path) {
        self.allowed.retain(|allowed| allowed != root);
    }

    /// Starts over, for example after installing rust-analyzer.
    pub fn restart(&mut self, root: &Path) {
        self.running.retain(|running| running.root != root);
    }

    /// Where the next problem is: below the cursor, then in other files, then back at the
    /// top. Warnings only count once there are no errors left.
    pub fn next_problem(&self, root: &Path, document: &Document) -> Option<(PathBuf, Place)> {
        let running = self.running.iter().find(|running| running.root == root)?;
        let here = document.path.as_deref().map(key)?;
        let all = || running.reports.values().flat_map(|report| &report.problems);
        let wanted = match all().any(|problem| problem.error) {
            true => |problem: &&Problem| problem.error,
            false => |_: &&Problem| true,
        };
        // The document knows where its problems have moved to since the last report.
        let mut mine: Vec<usize> = document
            .problems
            .iter()
            .filter(wanted)
            .map(|problem| problem.range.start)
            .collect();
        mine.sort_unstable();
        let place = |at: usize| {
            let (line, column) = document.position(at);
            let place = Place {
                line,
                column,
                end_line: line,
                end_column: column,
            };
            Some((document.path.clone()?, place))
        };
        let cursor = document.primary().head;
        if let Some(at) = mine.iter().find(|at| **at > cursor) {
            return place(*at);
        }
        let mut others: Vec<(&String, &Report)> = running
            .reports
            .iter()
            .filter(|(name, report)| **name != here && report.problems.iter().any(|p| wanted(&p)))
            .collect();
        others.sort_by_key(|(name, _)| *name);
        let after = others.iter().position(|(name, _)| **name > here);
        if let Some((_, report)) = others.get(after.unwrap_or(0)) {
            let first = report.problems.iter().filter(wanted).map(|p| p.place).min();
            return Some((report.path.clone(), first?));
        }
        place(*mine.first()?)
    }

    pub fn saved(&mut self, path: &Path) {
        let key = key(path);
        for running in &self.running {
            if let Some(file) = running.open.get(&key) {
                let about = json!({ "textDocument": { "uri": file.uri } });
                running.server.notify("textDocument/didSave", about);
            }
        }
    }

    /// Runs every frame. Returns how soon to run again, if something is waiting.
    pub fn update(&mut self, tabs: &mut [Tab], folder: Option<&Path>) -> Option<Duration> {
        let roots: Vec<Option<PathBuf>> = tabs
            .iter()
            .map(|tab| {
                self.project(tab.document.path.as_deref(), folder)
                    .filter(|root| self.allowed.contains(root))
            })
            .collect();
        // A server runs only while one of its files is open, to give the memory back.
        self.running
            .retain(|running| roots.iter().flatten().any(|root| *root == running.root));
        for root in roots.iter().flatten() {
            if !self.running.iter().any(|running| running.root == *root) {
                let server = Server::start(root.clone(), self.wake.clone());
                self.running.push(Running::new(root.clone(), server));
            }
        }

        let mut again: Option<Duration> = None;
        for running in &mut self.running {
            running.listen();
            let mut still_open = HashSet::new();
            for (tab, root) in tabs.iter_mut().zip(&roots) {
                if root.as_ref() != Some(&running.root) {
                    continue;
                }
                let wait = running.keep_up(&mut tab.document, &mut still_open);
                again = match (again, wait) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
            running.close_all_but(&still_open);
        }
        for (tab, root) in tabs.iter_mut().zip(&roots) {
            if root.is_none() {
                tab.document.problems.clear();
            }
        }
        again
    }
}

impl Running {
    fn new(root: PathBuf, server: Server) -> Self {
        Self {
            root,
            server,
            state: State::Loading,
            open: HashMap::new(),
            reports: HashMap::new(),
            next_report: 1,
        }
    }

    fn listen(&mut self) {
        while let Some(incoming) = self.server.receive() {
            match incoming {
                Incoming::Stopped(reason) => {
                    // The first reason is the real one. Later ones only follow from it.
                    if !matches!(self.state, State::Failed(_)) {
                        self.state = State::Failed(reason);
                    }
                    for report in self.reports.values_mut() {
                        report.number = self.next_report;
                        report.problems.clear();
                    }
                    self.next_report += 1;
                }
                Incoming::Notice { method, params } => match method.as_str() {
                    "experimental/serverStatus" => self.status_changed(&params),
                    "textDocument/publishDiagnostics" => self.report(&params),
                    _ => {}
                },
            }
        }
    }

    fn status_changed(&mut self, params: &Value) {
        let quiet = params["quiescent"].as_bool().unwrap_or(false);
        let broken = params["health"] == "error";
        self.state = match params["message"].as_str() {
            Some(reason) if broken && quiet => State::Failed(reason.to_string()),
            // Once it has loaded, later background work shouldn't hide the results.
            _ if quiet || self.state == State::Ready => State::Ready,
            _ => State::Loading,
        };
    }

    fn report(&mut self, params: &Value) {
        let Some(path) = params["uri"].as_str().and_then(from_uri) else {
            return;
        };
        let list = params["diagnostics"].as_array();
        let all: Vec<Problem> = list.into_iter().flatten().filter_map(problem).collect();
        // The check while typing and the check after saving often find the same mistake.
        // Keep the first kind, which goes away as soon as it is fixed.
        let live: HashSet<(Place, bool)> = all
            .iter()
            .filter(|problem| !problem.from_save)
            .map(|problem| (problem.place, problem.error))
            .collect();
        let problems = all
            .into_iter()
            .filter(|p| !p.from_save || !live.contains(&(p.place, p.error)))
            .collect();
        let number = self.next_report;
        self.next_report += 1;
        let report = Report {
            number,
            path,
            problems,
        };
        self.reports.insert(key(&report.path), report);
    }

    /// Sends what changed in one open file, and shows the newest report on it.
    fn keep_up(&mut self, document: &mut Document, open: &mut HashSet<String>) -> Option<Duration> {
        let path = document.path.clone()?;
        let key = key(&path);
        if document.len() > LARGEST_FILE || !open.insert(key.clone()) {
            return None;
        }
        let now = Instant::now();
        let file = self.open.entry(key.clone()).or_insert_with(|| {
            let uri = to_uri(&path);
            let text = json!({ "textDocument": {
                "uri": uri, "languageId": "rust", "version": 1, "text": document.text(),
            }});
            self.server.notify("textDocument/didOpen", text);
            OpenFile {
                uri,
                version: 1,
                sent: document.revision,
                seen: (document.revision, now),
                shown: 0,
            }
        });
        if file.seen.0 != document.revision {
            file.seen = (document.revision, now);
        }
        if file.sent != document.revision {
            let waited = now.duration_since(file.seen.1);
            if waited < PAUSE {
                return Some(PAUSE - waited);
            }
            file.version += 1;
            file.sent = document.revision;
            let text = json!({
                "textDocument": { "uri": file.uri, "version": file.version },
                "contentChanges": [{ "text": document.text() }],
            });
            self.server.notify("textDocument/didChange", text);
        }
        // Places in a report only make sense for the text the server has seen, which is
        // why this comes after sending.
        if let Some(report) = self.reports.get(&key)
            && (report.number != file.shown || document.problems_outdated)
        {
            file.shown = report.number;
            document.show_problems(&report.problems);
        }
        None
    }

    fn close_all_but(&mut self, still_open: &HashSet<String>) {
        let server = &self.server;
        self.open.retain(|key, file| {
            let keep = still_open.contains(key);
            if !keep {
                let about = json!({ "textDocument": { "uri": file.uri } });
                server.notify("textDocument/didClose", about);
            }
            keep
        });
    }
}

fn problem(report: &Value) -> Option<Problem> {
    // 1 is an error and 2 a warning. The rest are only hints.
    let severity = report["severity"].as_u64().unwrap_or(1);
    if severity > 2 {
        return None;
    }
    let number = |end: &str, part: &str| {
        let number = report["range"][end][part].as_u64()?;
        usize::try_from(number).ok()
    };
    Some(Problem {
        range: 0..0,
        place: Place {
            line: number("start", "line")?,
            column: number("start", "character")?,
            end_line: number("end", "line")?,
            end_column: number("end", "character")?,
        },
        error: severity == 1,
        message: report["message"].as_str()?.trim().to_string(),
        from_save: matches!(report["source"].as_str(), Some("rustc" | "clippy")),
    })
}

#[cfg(test)]
mod tests;
