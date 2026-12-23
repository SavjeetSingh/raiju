//! Understands code by asking language servers such as rust-analyzer, and keeps them up
//! to date with what is typed. `server.rs` does the talking and `tools.rs` lists them.
//!
//! It is off until the user turns it on for a project, because reading a project can run
//! code from it. Rust build scripts are one example.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    document::{Document, Place, Problem, Units, tab_width},
    server::{Incoming, Server, from_uri, to_uri},
    tools::{TOOLS, Tool},
    view::Tab,
    workspace::{Wake, path_key as key},
};

/// Wait for a pause in typing before sending the text.
const PAUSE: Duration = Duration::from_millis(150);
/// Bigger files are usually generated, and sending them on every pause is slow.
const LARGEST_FILE: usize = 2_000_000;

/// Folders holding other people's code, which belong to no project of the user's.
const LIBRARIES: [&str; 4] = ["rustlib", "registry", "node_modules", "site-packages"];

/// A folder of code in one language, with a server of its own.
#[derive(Clone, PartialEq)]
pub struct Project {
    pub tool: &'static Tool,
    pub folder: PathBuf,
}

/// How a project is written in the session file.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SavedProject {
    /// Before other languages were supported, only the folder was saved.
    Rust(PathBuf),
    Any(String, PathBuf),
}

/// A question to a server. The number comes back with its answer.
pub type Ticket = u64;

#[derive(PartialEq)]
pub enum Question {
    Definition,
    Uses,
    Hover,
    Complete,
    /// Holds the new name.
    Rename(String),
    Format,
    Fixes,
}

pub struct Answer {
    pub ticket: Ticket,
    /// The server's own words. `None` if it couldn't answer.
    pub value: Option<Value>,
    pub error: Option<String>,
    pub units: Units,
    pub project: Project,
}

pub struct CodeHelp {
    /// Projects the user turned it on for.
    allowed: Vec<Project>,
    projects: HashMap<PathBuf, Option<Project>>,
    /// Library files that were opened by jumping from a project. They use its server.
    visited: HashMap<String, Project>,
    running: Vec<Running>,
    answers: Vec<Answer>,
    next_ticket: Ticket,
    wake: Wake,
}

struct Running {
    project: Project,
    server: Server,
    state: State,
    open: HashMap<String, OpenFile>,
    /// What the server last said about each file, including files that aren't open.
    reports: HashMap<String, Report>,
    next_report: u64,
    units: Units,
    /// Characters that bring up suggestions.
    triggers: Vec<String>,
    /// Whether the server can be asked things yet.
    introduced: bool,
    asked: HashMap<u64, Ticket>,
    /// Whether problems have to be asked for.
    wants_asking: bool,
    formats: bool,
    /// Grows with every change sent. One file can cause problems in another.
    edits: u64,
    /// Files whose problems were asked for, and the version of their text.
    checks: HashMap<u64, (String, i32)>,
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
    /// What `Running::edits` was when its problems were last asked for.
    checked: Option<u64>,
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
    pub fn new(saved: Vec<SavedProject>, wake: Wake) -> Self {
        let known = |saved| {
            let (language, folder) = match saved {
                SavedProject::Rust(folder) => ("Rust".to_string(), folder),
                SavedProject::Any(language, folder) => (language, folder),
            };
            let tool = TOOLS.iter().find(|tool| tool.language == language)?;
            Some(Project { tool, folder })
        };
        Self {
            allowed: saved.into_iter().filter_map(known).collect(),
            projects: HashMap::new(),
            visited: HashMap::new(),
            running: Vec::new(),
            answers: Vec::new(),
            next_ticket: 1,
            wake,
        }
    }

    pub fn to_save(&self) -> Vec<SavedProject> {
        let save = |project: &Project| {
            SavedProject::Any(project.tool.language.into(), project.folder.clone())
        };
        self.allowed.iter().map(save).collect()
    }

    /// The project a file belongs to, if its language has a server.
    pub fn project(&mut self, file: Option<&Path>, folder: Option<&Path>) -> Option<Project> {
        let file = file?;
        if let Some(known) = self.projects.get(file) {
            return known.clone();
        }
        let found = match self.visited.get(&key(file)) {
            Some(from) => Some(from.clone()),
            None if is_library(file) => None,
            None => Tool::for_file(file).and_then(|tool| {
                let folder = tool.project_folder(file, folder)?;
                Some(Project { tool, folder })
            }),
        };
        self.projects.insert(file.to_path_buf(), found.clone());
        found
    }

    /// Remembers that a library file was reached from a project.
    pub fn visit(&mut self, file: &Path, from: &Project) {
        if (is_library(file) || !file.starts_with(&from.folder))
            && from.tool.file_kind(file).is_some()
        {
            self.visited.insert(key(file), from.clone());
            self.projects.remove(file);
        }
    }

    /// Looks for projects and problems again, after files on disk may have changed.
    pub fn files_changed(&mut self) {
        self.projects.clear();
        for running in &mut self.running {
            running.edits += 1;
        }
    }

    fn running(&self, project: &Project) -> Option<&Running> {
        self.running
            .iter()
            .find(|running| running.project == *project)
    }

    pub fn status(&self, project: &Project) -> Status {
        if !self.allowed.contains(project) {
            return Status::Off;
        }
        let Some(running) = self.running(project) else {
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

    pub fn turn_on(&mut self, project: Project) {
        if !self.allowed.contains(&project) {
            self.allowed.push(project);
        }
    }

    pub fn turn_off(&mut self, project: &Project) {
        self.allowed.retain(|allowed| allowed != project);
    }

    /// Starts over, for example after installing the server.
    pub fn restart(&mut self, project: &Project) {
        self.running.retain(|running| running.project != *project);
    }

    // ---- Questions ----

    /// Asks about a position. `None` if there is nobody to ask right now.
    pub fn ask(
        &mut self,
        project: &Project,
        document: &Document,
        at: usize,
        question: Question,
    ) -> Option<Ticket> {
        let running = self
            .running
            .iter_mut()
            .find(|running| running.project == *project)
            .filter(|running| running.introduced && running.state == State::Ready)
            .filter(|running| running.formats || question != Question::Format)?;
        // The answer is only right if the server has the newest text.
        running.send_text(document, true);
        let file = running.open.get(&key(document.path.as_deref()?))?;
        let (line, column) = document.position_in(at, running.units);
        let mut params = json!({
            "textDocument": { "uri": file.uri },
            "position": { "line": line, "character": column },
        });
        let method = match question {
            Question::Definition => "textDocument/definition",
            Question::Uses => {
                params["context"] = json!({ "includeDeclaration": true });
                "textDocument/references"
            }
            Question::Hover => "textDocument/hover",
            Question::Complete => "textDocument/completion",
            Question::Rename(name) => {
                params["newName"] = name.into();
                "textDocument/rename"
            }
            Question::Format => {
                let width = document.indent_width();
                params["options"] = json!({
                    "tabSize": width.unwrap_or(tab_width()), "insertSpaces": width.is_some(),
                });
                "textDocument/formatting"
            }
            Question::Fixes => {
                let (range, problems) = problems_near(document, at, running.units);
                params["range"] = range;
                params["context"] = json!({
                    "diagnostics": problems, "only": ["quickfix"], "triggerKind": 1,
                });
                "textDocument/codeAction"
            }
        };
        let id = running.server.ask(method, params);
        Some(Self::ticket(&mut self.next_ticket, running, id))
    }

    /// Asks for the rest of something from a list, such as the import a suggestion needs.
    pub fn resolve(&mut self, project: &Project, method: &str, item: &Value) -> Option<Ticket> {
        let running = self
            .running
            .iter_mut()
            .find(|running| running.project == *project)?;
        let id = running.server.ask(method, item.clone());
        Some(Self::ticket(&mut self.next_ticket, running, id))
    }

    fn ticket(next: &mut Ticket, running: &mut Running, id: u64) -> Ticket {
        let ticket = *next;
        *next += 1;
        running.asked.insert(id, ticket);
        ticket
    }

    /// Uses a pretend server for a project.
    #[cfg(test)]
    pub fn pretend(&mut self, project: Project, server: Server) {
        self.turn_on(project.clone());
        self.running.push(Running::new(project, server));
    }

    /// How a project's server counts columns.
    pub fn units(&self, project: &Project) -> Units {
        self.running(project)
            .map_or(Units::default(), |running| running.units)
    }

    pub fn take_answers(&mut self) -> Vec<Answer> {
        std::mem::take(&mut self.answers)
    }

    /// Whether typing `c` should bring up suggestions.
    pub fn is_trigger(&self, project: &Project, c: char) -> bool {
        // Servers also list characters, such as quotes and spaces, that come up too often.
        ".:@/>".contains(c)
            && self
                .running(project)
                .is_some_and(|running| running.triggers.iter().any(|name| *name == c.to_string()))
    }

    // ---- Problems ----

    /// Where the next problem is: below the cursor, then in other files, then back at the
    /// top. Warnings only count once there are no errors left.
    pub fn next_problem(&self, project: &Project, document: &Document) -> Option<(PathBuf, Place)> {
        let running = self.running(project)?;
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
                units: Units::Characters,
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

    /// Every file with problems, in every project that is open.
    pub fn problems(&self) -> Vec<(&Path, &[Problem])> {
        let reports = self.running.iter().flat_map(|one| one.reports.values());
        let mut found: Vec<(&Path, &[Problem])> = reports
            .filter(|report| !report.problems.is_empty())
            .map(|report| (report.path.as_path(), report.problems.as_slice()))
            .collect();
        found.sort_by_key(|(path, _)| *path);
        found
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
        let projects: Vec<Option<Project>> = tabs
            .iter()
            .map(|tab| {
                self.project(tab.document.path.as_deref(), folder)
                    .filter(|project| self.allowed.contains(project))
            })
            .collect();
        // A server runs only while one of its files is open, to give the memory back.
        self.running.retain(|running| {
            let wanted = |project: &Project| *project == running.project;
            projects.iter().flatten().any(wanted)
        });
        for project in projects.iter().flatten() {
            if self.running(project).is_none() {
                let wake = self.wake.clone();
                let server = Server::start(project.tool, project.folder.clone(), wake);
                self.running.push(Running::new(project.clone(), server));
            }
        }

        let mut again: Option<Duration> = None;
        for running in &mut self.running {
            running.listen(&mut self.answers);
            let mut still_open = HashSet::new();
            for (tab, project) in tabs.iter_mut().zip(&projects) {
                if project.as_ref() != Some(&running.project) {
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
        for (tab, project) in tabs.iter_mut().zip(&projects) {
            if project.is_none() {
                tab.document.problems.clear();
            }
        }
        again
    }
}

impl Running {
    fn new(project: Project, server: Server) -> Self {
        Self {
            project,
            server,
            state: State::Loading,
            open: HashMap::new(),
            reports: HashMap::new(),
            next_report: 1,
            units: Units::default(),
            triggers: Vec::new(),
            introduced: false,
            asked: HashMap::new(),
            wants_asking: false,
            formats: false,
            edits: 0,
            checks: HashMap::new(),
        }
    }

    fn listen(&mut self, answers: &mut Vec<Answer>) {
        while let Some(incoming) = self.server.receive() {
            match incoming {
                Incoming::Ready {
                    units,
                    triggers,
                    wants_asking,
                    formats,
                } => {
                    self.units = units;
                    self.wants_asking = wants_asking;
                    self.formats = formats;
                    self.triggers = triggers;
                    self.introduced = true;
                    if !self.project.tool.reports_progress {
                        self.state = State::Ready;
                    }
                }
                Incoming::Answer { id, value, error } => {
                    if let Some(ticket) = self.asked.remove(&id) {
                        answers.push(Answer {
                            ticket,
                            value,
                            error,
                            units: self.units,
                            project: self.project.clone(),
                        });
                    } else if let Some((key, version)) = self.checks.remove(&id)
                        && let Some(value) = value
                        && let Some(file) = self.open.get(&key)
                        && file.version == version
                        && let Some(path) = from_uri(&file.uri)
                    {
                        self.report(path, &value["items"]);
                    }
                }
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
                    "textDocument/publishDiagnostics" => {
                        if let Some(path) = params["uri"].as_str().and_then(from_uri) {
                            self.report(path, &params["diagnostics"]);
                        }
                    }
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

    fn report(&mut self, path: PathBuf, list: &Value) {
        let all: Vec<Problem> = list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|report| problem(report, self.units))
            .collect();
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

    /// Keeps one open file in step, and shows the newest report on it.
    fn keep_up(&mut self, document: &mut Document, open: &mut HashSet<String>) -> Option<Duration> {
        let key = key(document.path.as_deref()?);
        if !open.insert(key.clone()) {
            return None;
        }
        let wait = self.send_text(document, false);
        if wait.is_some() {
            return wait;
        }
        self.check(&key);
        // Places in a report only make sense for the text the server has seen, which is
        // why this comes after sending.
        let file = self.open.get_mut(&key)?;
        if let Some(report) = self.reports.get(&key)
            && (report.number != file.shown || document.problems_outdated)
        {
            file.shown = report.number;
            document.show_problems(&report.problems);
        }
        None
    }

    /// Asks for the problems in a file, if anything changed since the last time.
    fn check(&mut self, key: &str) {
        let busy = self.checks.values().any(|(file, _)| file == key);
        if !self.wants_asking || busy {
            return;
        }
        if let Some(file) = self.open.get_mut(key)
            && file.checked != Some(self.edits)
        {
            file.checked = Some(self.edits);
            let about = json!({ "textDocument": { "uri": file.uri } });
            let id = self.server.ask("textDocument/diagnostic", about);
            self.checks.insert(id, (key.to_string(), file.version));
        }
    }

    /// Sends new text once typing pauses, or `now`. Returns how long to wait for a pause.
    fn send_text(&mut self, document: &Document, now: bool) -> Option<Duration> {
        let path = document.path.as_deref()?;
        if document.len() > LARGEST_FILE {
            return None;
        }
        let time = Instant::now();
        let file = self.open.entry(key(path)).or_insert_with(|| {
            let uri = to_uri(path);
            let kind = self.project.tool.file_kind(path).unwrap_or("plaintext");
            let text = json!({ "textDocument": {
                "uri": uri, "languageId": kind, "version": 1, "text": document.text(),
            }});
            self.server.notify("textDocument/didOpen", text);
            self.edits += 1;
            OpenFile {
                uri,
                version: 1,
                sent: document.revision,
                seen: (document.revision, time),
                shown: 0,
                checked: None,
            }
        });
        if file.sent == document.revision {
            return None;
        }
        if file.seen.0 != document.revision {
            file.seen = (document.revision, time);
        }
        let waited = time.duration_since(file.seen.1);
        if waited < PAUSE && !now {
            return Some(PAUSE - waited);
        }
        file.version += 1;
        file.sent = document.revision;
        let text = json!({
            "textDocument": { "uri": file.uri, "version": file.version },
            "contentChanges": [{ "text": document.text() }],
        });
        self.server.notify("textDocument/didChange", text);
        self.edits += 1;
        None
    }

    fn close_all_but(&mut self, still_open: &HashSet<String>) {
        let server = &self.server;
        self.open.retain(|key, file| {
            let keep = still_open.contains(key);
            if !keep {
                let about = json!({ "textDocument": { "uri": file.uri } });
                server.notify("textDocument/didClose", about);
                if self.wants_asking {
                    // Nobody will say when these are fixed.
                    self.reports.remove(key);
                }
            }
            keep
        });
    }
}

pub fn is_library(file: &Path) -> bool {
    file.iter()
        .any(|part| LIBRARIES.iter().any(|name| part == *name))
}

/// The stretch of text to find fixes for, and the problems in it. That is the problem at a
/// position, or else the closest one on its line. Their places are brought up to date.
fn problems_near(document: &Document, at: usize, units: Units) -> (Value, Vec<Value>) {
    let problem = document.problem_near(at);
    let range = problem.map_or(document.primary().range(), |problem| problem.range.clone());
    let write = |range: &Range<usize>| {
        let end = |at| {
            let (line, column) = document.position_in(at, units);
            json!({ "line": line, "character": column })
        };
        json!({ "start": end(range.start), "end": end(range.end) })
    };
    let touches =
        |problem: &&Problem| problem.range.start <= range.end && range.start <= problem.range.end;
    let problems = document
        .problems
        .iter()
        .filter(touches)
        .map(|problem| {
            let mut raw = problem.raw.clone();
            raw["range"] = write(&problem.range);
            raw
        })
        .collect();
    (write(&range), problems)
}

/// Reads a stretch of text from a server's message.
pub fn place(range: &Value, units: Units) -> Option<Place> {
    let number = |end: &str, part: &str| {
        let number = range[end][part].as_u64()?;
        usize::try_from(number).ok()
    };
    Some(Place {
        line: number("start", "line")?,
        column: number("start", "character")?,
        end_line: number("end", "line")?,
        end_column: number("end", "character")?,
        units,
    })
}

/// Reads the places in an answer to `Definition` or `Uses`: one, a list, or nothing.
pub fn places(answer: &Answer) -> Vec<(PathBuf, Place)> {
    let one = answer.value.iter().filter(|value| value.is_object());
    let many = answer.value.iter().filter_map(Value::as_array).flatten();
    let mut found: Vec<(PathBuf, Place)> = one
        .chain(many)
        .filter_map(|value| {
            let path = from_uri(value["uri"].as_str()?)?;
            Some((path, place(&value["range"], answer.units)?))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

fn problem(report: &Value, units: Units) -> Option<Problem> {
    // 1 is an error and 2 a warning. The rest are only hints.
    let severity = report["severity"].as_u64().unwrap_or(1);
    if severity > 2 {
        return None;
    }
    Some(Problem {
        range: 0..0,
        place: place(&report["range"], units)?,
        error: severity == 1,
        message: report["message"].as_str()?.trim().to_string(),
        from_save: matches!(report["source"].as_str(), Some("rustc" | "clippy")),
        raw: report.clone(),
    })
}

#[cfg(test)]
mod tests;
