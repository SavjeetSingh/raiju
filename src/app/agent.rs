//! The agent panel, and everything that Claude may do. It works like a careful guest: its
//! edits stay unsaved in open tabs, and each command waits for the user.

use std::time::{Duration, Instant};

use eframe::egui::{
    Align, CentralPanel, CornerRadius, Frame, Key, KeyboardShortcut, Label, Layout, Margin,
    Modifiers, OpenUrl, Panel, RichText, ScrollArea, Sense, TextEdit, vec2,
};
use serde::de::DeserializeOwned;

use super::*;
use crate::{
    agent::{Call, Chat, Event as News, Kind, Outcome},
    commands, glass,
    icons::{self, Icon},
    keys, menus,
    panels::note,
    shell::{Finished, Shell},
    widgets::{BOLD, Look, NORMAL, WithHint, hint, icon_button, main_button, wide_button, words},
    workspace::{Workspace, path_key},
};

const MOST_LINES: usize = 1_500;
const MOST_LETTERS: usize = 80_000;
const MOST_MATCHES: usize = 200;
const MOST_LISTED: usize = 1_500;
/// A new command can't be agreed to right away, so that a double click on the last one
/// doesn't run something unread.
const TIME_TO_READ: Duration = Duration::from_millis(700);
const KEYS_PAGE: &str = "https://platform.claude.com/keys/api-keys";

#[derive(Default)]
pub struct Agent {
    pub open: bool,
    /// Folders where the user turned it on.
    pub allowed: Vec<PathBuf>,
    pub words: String,
    take_focus: bool,
    chat: Option<Chat>,
    pub said: Vec<Said>,
    pub busy: bool,
    stopping: bool,
    /// What Claude asked for, until all of it is done.
    work: Vec<Work>,
    /// Files it made that may not be on disk yet.
    made: HashSet<String>,
    /// What it changed since the user's last message.
    pub changed: Vec<Changed>,
    spent: f64,
    /// Why a key is needed. It can be empty.
    pub needs_key: Option<String>,
    key: String,
    /// Where Claude is, in tests.
    pub server: Option<String>,
}

pub enum Said {
    User(String),
    Claude(Kind, String),
    /// Something it did, with the file it did it to.
    Did(String, Option<PathBuf>),
    Command {
        command: String,
        result: String,
        output: String,
    },
    Trouble(String),
}

struct Work {
    call: Call,
    state: State,
}

enum State {
    Waiting,
    /// The user has to agree to this command.
    Asking(RunCommand, Instant),
    Running(RunCommand, Shell),
    Searching(Regex, Search),
    Done(Outcome),
}

/// A file before Claude changed it.
pub struct Changed {
    tab: u64,
    before: String,
    /// The version after its last change.
    revision: u64,
}

#[derive(Deserialize)]
struct ListFiles {
    containing: Option<String>,
}

#[derive(Deserialize)]
struct SearchFor {
    pattern: String,
    #[serde(default)]
    match_case: bool,
}

#[derive(Deserialize)]
struct ReadFile {
    path: String,
    first_line: Option<usize>,
}

#[derive(Deserialize)]
struct EditFile {
    path: String,
    old_text: String,
    new_text: String,
}

#[derive(Deserialize)]
struct CreateFile {
    path: String,
    text: String,
}

#[derive(Clone, Deserialize)]
struct RunCommand {
    command: String,
    reason: String,
}

impl Agent {
    pub fn new(allowed: Vec<PathBuf>) -> Self {
        Self {
            allowed,
            ..Self::default()
        }
    }

    /// Forgets the conversation, and stops what it was doing.
    pub fn start_over(&mut self) {
        *self = Self {
            open: self.open,
            allowed: std::mem::take(&mut self.allowed),
            words: std::mem::take(&mut self.words),
            server: self.server.take(),
            take_focus: self.open,
            ..Self::default()
        };
    }

    /// The command that waits for the user's answer.
    fn question(&self) -> Option<(&RunCommand, Instant)> {
        self.work.iter().find_map(|work| match &work.state {
            State::Asking(wanted, since) => Some((wanted, *since)),
            _ => None,
        })
    }
}

impl App {
    pub(super) fn toggle_agent(&mut self) {
        self.agent.open = !self.agent.open;
        self.agent.take_focus = self.agent.open;
        self.focus_editor = !self.agent.open;
    }

    pub(super) fn new_chat(&mut self) {
        self.agent.start_over();
        self.agent.open = true;
        self.agent.take_focus = true;
        self.focus_editor = false;
    }

    fn agent_is_allowed(&self) -> bool {
        self.workspace.as_ref().is_some_and(|workspace| {
            let here = path_key(&workspace.root);
            self.agent.allowed.iter().any(|it| path_key(it) == here)
        })
    }

    pub fn allow_agent(&mut self) {
        if let Some(workspace) = &self.workspace
            && !self.agent_is_allowed()
        {
            self.agent.allowed.push(workspace.root.clone());
        }
        self.agent.take_focus = true;
    }

    /// Sends what the user wrote.
    pub fn ask_agent(&mut self) {
        let words = self.agent.words.trim().to_string();
        if words.is_empty() || self.agent.busy || !self.agent_is_allowed() {
            return;
        }
        let Some(workspace) = &self.workspace else {
            return;
        };
        let mut parts = Vec::new();
        parts.extend(self.what_is_on_screen(workspace));
        parts.push(words.clone());
        if self.agent.chat.is_none() {
            let server = self.agent.server.clone();
            let key = match server {
                Some(_) => Some("test".into()),
                None => keys::load(),
            };
            self.agent.chat = Some(Chat::start(key, server, self.wake.clone()));
        }
        if let Some(chat) = &self.agent.chat {
            chat.say(parts);
        }
        self.agent.words.clear();
        self.agent.said.push(Said::User(words));
        self.agent.changed.clear();
        self.agent.busy = true;
        self.agent.needs_key = None;
    }

    /// Says where the user is, so that "this function" means something.
    fn what_is_on_screen(&self, workspace: &Workspace) -> Option<String> {
        let document = &self.tab()?.document;
        let name = workspace.relative(document.path.as_deref()?);
        self.agent_file(&name).ok()?;
        let selection = document.primary();
        let first = document.line_of(selection.start()) + 1;
        let last = document.line_of(selection.end()) + 1;
        let place = match selection.is_empty() {
            true => format!("the cursor is on line {first}"),
            false => format!("lines {first} to {last} are selected"),
        };
        Some(format!("[From the editor: {name} is open, and {place}.]"))
    }

    pub fn stop_agent(&mut self) {
        if !self.agent.busy || self.agent.stopping {
            return;
        }
        if let Some(chat) = &self.agent.chat {
            chat.stop();
        }
        // This also stops a command that is running.
        self.agent.work.clear();
        self.agent.stopping = true;
    }

    /// Runs every frame.
    pub(super) fn update_agent(&mut self) {
        while let Some(news) = self.agent.chat.as_ref().and_then(Chat::next_event) {
            self.agent_news(news);
        }
        self.do_agent_work();
    }

    fn agent_news(&mut self, news: News) {
        let agent = &mut self.agent;
        // A piece that stayed empty has nothing to show.
        let more_text = matches!(news, News::Text(_));
        let empty = matches!(agent.said.last(), Some(Said::Claude(_, it)) if it.trim().is_empty());
        if empty && !more_text {
            agent.said.pop();
        }
        match news {
            News::Starts(kind) => agent.said.push(Said::Claude(kind, String::new())),
            News::Text(more) => {
                if let Some(Said::Claude(_, text)) = agent.said.last_mut() {
                    text.push_str(&more);
                }
            }
            News::Spent(dollars) => agent.spent += dollars,
            // These were on their way when the user stopped it.
            News::Calls(_) if agent.stopping => {}
            News::Calls(calls) => {
                let waiting = |call| Work {
                    call,
                    state: State::Waiting,
                };
                agent.work = calls.into_iter().map(waiting).collect();
            }
            News::Done => self.agent_ended(),
            News::NeedsKey(reason) => {
                agent.needs_key = Some(reason);
                self.agent_ended();
            }
            News::Failed(reason) => {
                agent.said.push(Said::Trouble(reason));
                self.agent_ended();
            }
        }
    }

    fn agent_ended(&mut self) {
        self.agent.busy = false;
        if std::mem::take(&mut self.agent.stopping) {
            self.agent_did("Stopped".into(), None);
        }
    }

    /// Does what was asked for, in order, until something has to wait.
    fn do_agent_work(&mut self) {
        if self.agent.work.is_empty() {
            return;
        }
        let mut work = std::mem::take(&mut self.agent.work);
        for one in &mut work {
            let state = std::mem::replace(&mut one.state, State::Waiting);
            one.state = match state {
                State::Waiting => self.start_work(&one.call),
                State::Running(command, shell) => match shell.finished() {
                    Some(result) => State::Done(self.command_ended(command, result)),
                    None => State::Running(command, shell),
                },
                State::Searching(pattern, mut search) => {
                    search.update();
                    match search.running {
                        true => State::Searching(pattern, search),
                        false => State::Done(Ok(self.matches_text(&pattern, &search))),
                    }
                }
                state => state,
            };
            if !matches!(one.state, State::Done(_)) {
                break;
            }
        }
        if !work.iter().all(|it| matches!(it.state, State::Done(_))) {
            self.agent.work = work;
            return;
        }
        let results = work.into_iter().filter_map(|it| match it.state {
            State::Done(outcome) => Some((it.call.id, outcome)),
            _ => None,
        });
        if let Some(chat) = &self.agent.chat {
            chat.results(results.collect());
        }
    }

    fn start_work(&mut self, call: &Call) -> State {
        let input = &call.input;
        let outcome = match call.name.as_str() {
            "list_files" => read::<ListFiles>(input).and_then(|it| self.list_for_agent(&it)),
            "read_file" => read::<ReadFile>(input).and_then(|it| self.read_for_agent(&it)),
            "edit_file" => read::<EditFile>(input).and_then(|it| self.edit_for_agent(&it)),
            "create_file" => read::<CreateFile>(input).and_then(|it| self.create_for_agent(&it)),
            "search" => match read::<SearchFor>(input).and_then(|it| self.search_for_agent(&it)) {
                Ok(state) => return state,
                Err(error) => Err(error),
            },
            "run_command" => match read::<RunCommand>(input) {
                Ok(it) if !it.command.trim().is_empty() => {
                    // Nobody can agree to what they can't see.
                    self.agent.open = true;
                    return State::Asking(it, Instant::now());
                }
                Ok(_) => Err("The command is empty".into()),
                Err(error) => Err(error),
            },
            name => Err(format!("There is no tool called {name}")),
        };
        State::Done(outcome)
    }

    // ---- Files ----

    /// Finds a file that Claude may see: one that is listed, or that it made itself.
    fn agent_file(&self, name: &str) -> Result<PathBuf, String> {
        let workspace = self.workspace.as_ref().ok_or("No folder is open")?;
        let name = name.replace('\\', "/");
        let name = name.strip_prefix("./").unwrap_or(&name);
        let wanted = path_key(Path::new(name));
        let mut listed = workspace.files.iter();
        if let Some(found) = listed.find(|it| path_key(Path::new(it)) == wanted) {
            return Ok(workspace.root.join(found));
        }
        let path = workspace.root.join(name);
        if self.agent.made.contains(&path_key(&path)) {
            return Ok(path);
        }
        Err(format!(
            "{name} isn't in the list of files. Check the path with list_files. Hidden files \
             and files that Git ignores can't be read"
        ))
    }

    /// The tab of a file. If another program changed the file, it is loaded again first.
    fn fresh_tab_of(&mut self, path: &Path) -> Result<Option<usize>, String> {
        let Some(index) = self.tab_of(path) else {
            return Ok(None);
        };
        let document = &mut self.tabs[index].document;
        if document.changed_on_disk() {
            if document.is_dirty() {
                return Err(
                    "This file has unsaved changes, and another program changed it \
                            too. Ask the user to save it and choose which version to keep"
                        .into(),
                );
            }
            document.reload().map_err(|error| error.to_string())?;
        }
        Ok(Some(index))
    }

    fn list_for_agent(&mut self, wanted: &ListFiles) -> Outcome {
        let workspace = self.workspace.as_ref().ok_or("No folder is open")?;
        let part = wanted.containing.as_deref().unwrap_or_default();
        let part = part.to_lowercase().replace('\\', "/");
        let made = self.tabs.iter().filter_map(|tab| {
            let path = tab.document.path.as_deref()?;
            let new = self.agent.made.contains(&path_key(path)) && !path.exists();
            new.then(|| format!("{} (not saved yet)", workspace.relative(path)))
        });
        let files: Vec<String> = workspace
            .files
            .iter()
            .cloned()
            .chain(made)
            .filter(|name| name.to_lowercase().contains(&part))
            .collect();
        let mut text = files[..files.len().min(MOST_LISTED)].join("\n");
        if files.len() > MOST_LISTED {
            let left = files.len() - MOST_LISTED;
            text += &format!("\n[{left} more. Use “containing” to see them]");
        }
        if files.is_empty() {
            text = "No files".into();
        }
        self.agent_did("Looked at the list of files".into(), None);
        Ok(text)
    }

    fn read_for_agent(&mut self, wanted: &ReadFile) -> Outcome {
        let path = self.agent_file(&wanted.path)?;
        let opened;
        let document = match self.fresh_tab_of(&path)? {
            Some(index) => &self.tabs[index].document,
            None => {
                opened = Document::open(&path).map_err(|error| error.to_string())?;
                &opened
            }
        };
        let count = document.line_count();
        let first = wanted.first_line.unwrap_or(1).max(1) - 1;
        if first >= count {
            return Err(format!("The file has {count} lines"));
        }
        let mut text = String::new();
        let mut next = first;
        while next < count && next - first < MOST_LINES {
            let line = document.line(next).to_string();
            // One endless line still gets through in part.
            let line: String = line.trim_end_matches('\n').chars().take(5_000).collect();
            if !text.is_empty() && text.len() + line.len() > MOST_LETTERS {
                break;
            }
            let long = document.line_len(next) > 5_000;
            let cut = if long { " [line cut off]" } else { "" };
            text += &format!("{}\t{line}{cut}\n", next + 1);
            next += 1;
        }
        if next < count {
            let more = next + 1;
            text += &format!("[The file has {count} lines. Go on with first_line {more}]");
        }
        let name = self.agent_name(&path);
        self.agent_did(format!("Read {name}"), Some(path));
        Ok(text)
    }

    fn edit_for_agent(&mut self, wanted: &EditFile) -> Outcome {
        let path = self.agent_file(&wanted.path)?;
        let old = wanted.old_text.replace("\r\n", "\n");
        let new = wanted.new_text.replace("\r\n", "\n");
        if old.is_empty() {
            return Err("old_text is empty. Give some text that is in the file".into());
        }
        if old == new {
            return Err("old_text and new_text are the same".into());
        }
        let index = self.fresh_tab_of(&path)?;
        let opened = match index {
            Some(_) => None,
            None => Some(Document::open(&path).map_err(|error| error.to_string())?),
        };
        let document = match (&opened, index) {
            (Some(document), _) => document,
            (None, Some(index)) => &self.tabs[index].document,
            (None, None) => return Err("The file can't be opened".into()),
        };
        let text = document.text();
        let Some(at) = text.find(&old) else {
            return Err(
                "old_text isn't in the file. Read the file again, as it may have changed".into(),
            );
        };
        // The same text can also overlap itself.
        let next = text[at..].chars().next().map_or(at, |c| at + c.len_utf8());
        if text[next..].contains(&old) {
            return Err("old_text is in the file more than once. Include more around it".into());
        }
        let range = char_range(document, at..at + old.len());
        let index = match opened {
            Some(document) => self.add_quietly(document),
            None => index.unwrap_or_default(),
        };
        self.change_for_agent(index, range, new);
        let name = self.agent_name(&path);
        self.agent_did(format!("Changed {name}"), Some(path));
        Ok("Changed. It isn't saved yet".into())
    }

    fn create_for_agent(&mut self, wanted: &CreateFile) -> Outcome {
        let workspace = self.workspace.as_ref().ok_or("No folder is open")?;
        let path = new_path(&workspace.root, &wanted.path)?;
        if path.exists() || self.tab_of(&path).is_some() {
            return Err("There already is a file with that name. Use edit_file".into());
        }
        let mut document = Document::from_text("");
        document.path = Some(path.clone());
        let index = self.add_quietly(document);
        self.agent.made.insert(path_key(&path));
        self.change_for_agent(index, 0..0, wanted.text.replace("\r\n", "\n"));
        let name = self.agent_name(&path);
        self.agent_did(format!("Made {name}"), Some(path));
        Ok("Made. It isn't saved yet".into())
    }

    /// Adds a tab without going to it.
    fn add_quietly(&mut self, document: Document) -> usize {
        self.tabs.push(Tab::new(document));
        self.tabs.len() - 1
    }

    fn change_for_agent(&mut self, index: usize, range: Range<usize>, new: String) {
        let tab = &mut self.tabs[index];
        let id = tab.id;
        let document = &mut tab.document;
        let known = self.agent.changed.iter().position(|it| it.tab == id);
        let known = known.unwrap_or_else(|| {
            self.agent.changed.push(Changed {
                tab: id,
                before: document.text(),
                revision: document.revision,
            });
            self.agent.changed.len() - 1
        });
        // If the user also typed in it, putting back the old text would lose that.
        let mixed = self.agent.changed[known].revision != document.revision;
        // The user's cursor stays where it was in the text.
        let selection = document.primary();
        let length = new.chars().count();
        let moved = |at: usize| match at {
            at if at <= range.start => at,
            at if at >= range.end => at - range.len() + length,
            at => at.min(range.start + length),
        };
        let (anchor, head) = (moved(selection.anchor), moved(selection.head));
        document.replace_ranges(vec![(range, new)]);
        document.select(anchor, head);
        let revision = if mixed { u64::MAX } else { document.revision };
        self.agent.changed[known].revision = revision;
    }

    /// Puts back every file as it was before the last message. Files that were edited
    /// since then are left alone.
    pub fn undo_agent(&mut self) {
        let mut left = Vec::new();
        let mut count = 0;
        for change in std::mem::take(&mut self.agent.changed) {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == change.tab) else {
                continue;
            };
            let title = self.tabs[index].title();
            let document = &mut self.tabs[index].document;
            if document.revision != change.revision {
                left.push(title);
                continue;
            }
            count += 1;
            let path = document.path.clone();
            let never_saved = path
                .is_some_and(|path| !path.exists() && self.agent.made.contains(&path_key(&path)));
            if never_saved && change.before.is_empty() {
                self.drop_tab(index);
                continue;
            }
            let (line, column) = document.position(document.primary().head);
            let all = 0..document.len();
            document.replace_ranges(vec![(all, change.before)]);
            document.go_to(line, column);
        }
        let mut text = format!("Undid the changes in {}", count_of(count, "file"));
        if !left.is_empty() {
            text += &format!(". You edited these too, so they stay: {}", left.join(", "));
        }
        self.agent_did(text, None);
    }

    fn agent_name(&self, path: &Path) -> String {
        match &self.workspace {
            Some(workspace) => workspace.relative(path),
            None => files::name_of(path),
        }
    }

    fn agent_did(&mut self, what: String, path: Option<PathBuf>) {
        self.agent.said.push(Said::Did(what, path));
    }

    // ---- Searching ----

    fn search_for_agent(&mut self, wanted: &SearchFor) -> Result<State, String> {
        let options = SearchOptions {
            case: wanted.match_case,
            word: false,
            regex: true,
        };
        let pattern = workspace::build_pattern(&wanted.pattern, options)
            .map_err(|_| "That isn't a valid regular expression")?;
        let workspace = self.workspace.as_ref().ok_or("No folder is open")?;
        let search = Search::start(&workspace.root, pattern.clone(), self.wake.clone());
        self.agent_did(format!("Searched for {}", wanted.pattern), None);
        Ok(State::Searching(pattern, search))
    }

    /// Matches on disk, and for files with unsaved changes, in the text on screen.
    fn matches_text(&self, pattern: &Regex, search: &Search) -> String {
        let mut lines = Vec::new();
        let mut unsaved = HashSet::new();
        for tab in self.tabs.iter().filter(|tab| tab.document.is_dirty()) {
            let Some(path) = &tab.document.path else {
                continue;
            };
            unsaved.insert(path_key(path));
            let name = self.agent_name(path);
            if self.agent_file(&name).is_err() {
                continue;
            }
            let text = tab.document.text();
            for (number, line) in text.lines().enumerate() {
                if pattern.is_match(line) {
                    let line: String = line.trim().chars().take(300).collect();
                    lines.push(format!("{name}:{}: {line}", number + 1));
                }
            }
        }
        let saved = search.found.iter();
        let saved = saved.filter(|it| !unsaved.contains(&path_key(&it.path)));
        lines.extend(saved.map(|it| {
            let name = self.agent_name(&it.path);
            format!("{name}:{}: {}", it.line + 1, it.preview.trim())
        }));
        if lines.is_empty() {
            return "No matches".into();
        }
        let count = lines.len();
        lines.truncate(MOST_MATCHES);
        if count > MOST_MATCHES {
            lines.push(format!(
                "[The first {MOST_MATCHES}. Search for something narrower]"
            ));
        }
        lines.join("\n")
    }

    // ---- Commands ----

    /// The user's answer to a command. Saving first lets the command see every change.
    pub fn answer_agent(&mut self, agreed: bool) {
        let asking = |work: &Work| matches!(work.state, State::Asking(..));
        let Some(at) = self.agent.work.iter().position(asking) else {
            return;
        };
        if agreed {
            let unsaved = self.unsaved();
            if !unsaved.into_iter().all(|index| self.save(index, false)) {
                return;
            }
        }
        let Some(root) = self.workspace.as_ref().map(|it| it.root.clone()) else {
            return;
        };
        let work = &mut self.agent.work[at];
        let State::Asking(wanted, _) = std::mem::replace(&mut work.state, State::Waiting) else {
            return;
        };
        if agreed {
            let shell = Shell::start(&wanted.command, &root, self.wake.clone());
            work.state = State::Running(wanted, shell);
            return;
        }
        work.state = State::Done(Err("The user didn't agree to this command".into()));
        self.agent.said.push(Said::Command {
            command: wanted.command,
            result: "not run".into(),
            output: String::new(),
        });
    }

    fn command_ended(&mut self, it: RunCommand, result: Result<Finished, String>) -> Outcome {
        // It may have changed files that are open.
        self.check_disk();
        let (result, output, outcome) = match result {
            Ok(Finished { code, output }) => {
                let result = match code {
                    Some(0) => "worked".to_string(),
                    Some(code) => format!("ended with code {code}"),
                    None => "took too long, so it was stopped".into(),
                };
                let text = format!("The command {result}.\n{output}");
                (result, output, Ok(text))
            }
            Err(error) => ("didn't start".into(), error.clone(), Err(error)),
        };
        self.agent.said.push(Said::Command {
            command: it.command,
            result,
            output,
        });
        outcome
    }

    // ---- The panel ----

    pub fn agent_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        if !self.agent.open {
            return;
        }
        Panel::right("agent")
            .default_size(360.0)
            .size_range(260.0..=800.0)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: 8,
                right: 8,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                glass::panel(theme).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.agent_header(ui, theme);
                    if self.workspace.is_none() {
                        note(ui, "Open a folder, and the agent can work in it.", theme);
                    } else if !self.agent_is_allowed() {
                        self.agent_welcome(ui, theme);
                    } else {
                        self.agent_input(ui, theme);
                        CentralPanel::default()
                            .frame(Frame::new())
                            .show(ui, |ui| self.agent_chat(ui, theme));
                    }
                })
            });
    }

    fn agent_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let (mut close, mut restart) = (false, false);
        let size = vec2(ui.available_width(), 38.0);
        let (place, _) = ui.allocate_exact_size(size, Sense::hover());
        let builder = egui::UiBuilder::new()
            .max_rect(place.shrink2(vec2(7.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let hide = hint("Close", Command::ToggleAgent);
            close = icon_button(ui, icons::CROSS, &hide, false, theme).clicked();
            if !self.agent.said.is_empty() {
                let new = hint("New chat", Command::NewChat);
                restart = icon_button(ui, icons::PLUS, &new, false, theme).clicked();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (place, _) = ui.allocate_exact_size(vec2(21.0, 18.0), Sense::hover());
                let centre = place.center() + vec2(3.0, 0.0);
                icons::SPARK.paint(ui.painter(), centre, 17.0, theme.accent);
                ui.label(words("Agent", Look(13.5, BOLD, theme.text)));
                if self.agent.spent > 0.0 {
                    let text = format!("about ${:.2}", self.agent.spent);
                    let hint = "What this chat cost so far, on your Claude account";
                    ui.label(words(text, Look(12.0, NORMAL, theme.dim)))
                        .with_hint(hint);
                }
            });
        });
        if restart {
            self.new_chat();
        } else if close {
            self.toggle_agent();
        }
    }

    fn agent_welcome(&mut self, ui: &mut Ui, theme: &Theme) {
        for (icon, text) in [
            (
                icons::SPARK,
                "Claude can read this folder, change files and run commands for you.",
            ),
            (
                icons::UP,
                "What you write, and the files it reads, are sent to Anthropic. It costs \
                 money on your own Claude account.",
            ),
            (
                icons::LOCK,
                "It can't open hidden files, or files that Git ignores. Its changes stay \
                 unsaved until you save them.",
            ),
            (
                icons::PROMPT,
                "Every command asks you first. A command you agree to can do anything that \
                 you can, so read it before you click.",
            ),
        ] {
            let around = Margin {
                left: 42,
                ..Margin::symmetric(16, 7)
            };
            let shown = Frame::new()
                .inner_margin(around)
                .show(ui, |ui| ui.label(RichText::new(text).color(theme.dim)));
            let at = shown.response.rect.left_top() + vec2(24.0, 16.0);
            icon.paint(ui.painter(), at, 16.0, theme.text);
        }
        let mut allow = false;
        let mut plan = false;
        Frame::new()
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                let button = main_button("Turn on for this folder", theme.accent, theme);
                allow = wide_button(ui, button).clicked();
                ui.add_space(16.0);
                let about = "To use your Claude plan instead, open Claude Code. It runs in the \
                             terminal, and saves its changes right away.";
                ui.label(RichText::new(about).color(theme.dim));
                ui.add_space(6.0);
                plan = wide_button(ui, egui::Button::new("Open Claude Code")).clicked();
            });
        if allow {
            self.allow_agent();
        }
        if plan {
            self.open_claude_code();
        }
    }

    fn agent_input(&mut self, ui: &mut Ui, theme: &Theme) {
        let (mut send, mut stop, mut undo, mut save) = (false, false, false, false);
        let mut answer = None;
        Panel::bottom("agent_input")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(8))
            .show(ui, |ui| {
                if self.agent.needs_key.is_some() {
                    return self.key_box(ui, theme);
                }
                if let Some((wanted, since)) = self.agent.question() {
                    let title = "Claude wants to run this command";
                    ui.label(words(title, Look(13.0, BOLD, theme.text)));
                    ui.label(RichText::new(&wanted.reason).color(theme.dim));
                    ui.add_space(4.0);
                    // A long one scrolls, so the buttons stay on screen.
                    ScrollArea::vertical()
                        .id_salt("agent_command")
                        .max_height(160.0)
                        .show(ui, |ui| code(ui, &wanted.command, theme));
                    let unsaved = !self.unsaved().is_empty();
                    let left = TIME_TO_READ.saturating_sub(since.elapsed());
                    if !left.is_zero() {
                        ui.ctx().request_repaint_after(left);
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if !left.is_zero() {
                            ui.disable();
                        }
                        let name = if unsaved { "Save all and run" } else { "Run" };
                        if ui.add(main_button(name, theme.accent, theme)).clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Don't run").clicked() {
                            answer = Some(false);
                        }
                    });
                    ui.add_space(8.0);
                } else if !self.agent.busy && !self.agent.changed.is_empty() {
                    let count = count_of(self.agent.changed.len(), "file");
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("Changed {count}")).color(theme.dim));
                        save = !self.unsaved().is_empty() && ui.button("Save all").clicked();
                        undo = ui.button("Undo its changes").clicked();
                    });
                    ui.add_space(6.0);
                }
                let name = "agent_words";
                let typing = ui.memory(|memory| memory.has_focus(egui::Id::unique(name)));
                let line = if typing { theme.focus() } else { theme.line };
                let card = Frame::new()
                    .fill(theme.well)
                    .stroke(egui::Stroke::new(1.0, line))
                    .corner_radius(12)
                    .inner_margin(4);
                card.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let new_line = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);
                    let input = TextEdit::multiline(&mut self.agent.words)
                        .hint_text("What should it do?")
                        .return_key(new_line)
                        .frame(Frame::new().inner_margin(Margin::symmetric(8, 6)))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY);
                    let input = menus::bare_box(ui, name, input, theme);
                    if std::mem::take(&mut self.agent.take_focus) {
                        input.request_focus();
                    }
                    let enter = |input: &egui::InputState| {
                        input.key_pressed(Key::Enter) && input.modifiers.is_none()
                    };
                    send = input.has_focus() && ui.input(enter);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        let running = |it: &Work| matches!(it.state, State::Running(..));
                        let text = if !self.agent.busy {
                            "Enter sends it"
                        } else if self.agent.stopping {
                            "Stopping…"
                        } else if self.agent.question().is_some() {
                            "Waiting for you"
                        } else if self.agent.work.iter().any(running) {
                            "Running the command…"
                        } else {
                            "Working…"
                        };
                        let color = if self.agent.busy {
                            theme.dim
                        } else {
                            theme.faint
                        };
                        ui.label(words(text, Look(12.0, NORMAL, color)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.agent.busy {
                                stop = round_button(ui, None, "Stop", theme);
                            } else {
                                let ready = !self.agent.words.trim().is_empty();
                                let button =
                                    |ui: &mut Ui| round_button(ui, Some(icons::UP), "Send", theme);
                                send |= ui.add_enabled_ui(ready, button).inner;
                            }
                        });
                    });
                });
            });
        if let Some(agreed) = answer {
            self.answer_agent(agreed);
        }
        if send {
            self.ask_agent();
        }
        if stop {
            self.stop_agent();
        }
        if undo {
            self.undo_agent();
        }
        if save {
            let ctx = ui.ctx().clone();
            self.run(Command::SaveAll, &ctx);
        }
    }

    fn key_box(&mut self, ui: &mut Ui, theme: &Theme) {
        let reason = self.agent.needs_key.clone().unwrap_or_default();
        if !reason.is_empty() {
            ui.label(RichText::new(reason).color(theme.error));
        }
        let title = "The agent needs a key for your Claude account";
        ui.label(words(title, Look(13.0, BOLD, theme.text)));
        let about = "Make one on Claude's website and paste it here. Windows keeps it safe, \
                     and Raiju only sends it to Claude. If you signed in with “ant auth \
                     login” or set ANTHROPIC_API_KEY just now, restart Raiju instead.";
        ui.label(RichText::new(about).color(theme.dim));
        let input = TextEdit::singleline(&mut self.agent.key)
            .hint_text("sk-ant-…")
            .desired_width(f32::INFINITY);
        menus::secret_box(ui, "agent_key", input, theme);
        let mut use_it = false;
        ui.horizontal(|ui| {
            let ready = !self.agent.key.trim().is_empty();
            let button = egui::Button::new("Use this key");
            use_it = ui.add_enabled(ready, button).clicked();
            if ui.button("Get a key").clicked() {
                ui.ctx().open_url(OpenUrl::new_tab(KEYS_PAGE));
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Or use your Claude plan, in the terminal:").color(theme.dim));
        if ui.button("Open Claude Code").clicked() {
            self.open_claude_code();
        }
        if use_it {
            let key = std::mem::take(&mut self.agent.key).trim().to_string();
            self.use_agent_key(key);
        }
    }

    pub fn use_agent_key(&mut self, key: String) {
        if self.agent.server.is_none()
            && let Err(error) = keys::save(&key)
        {
            self.fail(format!("Can't keep the key for next time: {error}"));
        }
        if let Some(chat) = &self.agent.chat {
            chat.use_key(key);
            self.agent.busy = true;
        }
        self.agent.needs_key = None;
        self.agent.take_focus = true;
    }

    fn agent_chat(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.agent.said.is_empty() {
            let keys = commands::keys_text(commands::entry(Command::ToggleAgent));
            let text = format!(
                "Ask a question about this project, or say what to change. It knows which \
                 file and lines you are looking at.\n\n{keys} opens and closes this panel."
            );
            return note(ui, &text, theme);
        }
        let mut open = None;
        ScrollArea::vertical()
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        menus::look_for_words(ui);
                        for (index, said) in self.agent.said.iter().enumerate() {
                            if let Some(path) = show_said(ui, index, said, theme) {
                                open = Some(path);
                            }
                        }
                    });
            });
        if let Some(path) = open {
            self.remember_place();
            self.open_file(&path);
        }
    }
}

/// Returns a file to go to, if its line was clicked.
fn show_said(ui: &mut Ui, index: usize, said: &Said, theme: &Theme) -> Option<PathBuf> {
    match said {
        Said::User(text) => {
            Frame::new()
                .fill(theme.raised)
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let whole = ("Copy this message", text.as_str());
                    menus::words(ui, RichText::new(text).color(theme.text), whole, theme);
                });
        }
        Said::Claude(Kind::Progress, text) => {
            let text = text.trim();
            let whole = ("Copy this message", text);
            menus::words(ui, RichText::new(text).color(theme.dim), whole, theme);
        }
        Said::Claude(Kind::Answer, text) => {
            for (is_code, part) in pieces(text) {
                if is_code {
                    code(ui, &part, theme);
                } else {
                    let whole = ("Copy the whole answer", text.as_str());
                    menus::words(ui, RichText::new(part).color(theme.text), whole, theme);
                }
            }
        }
        Said::Did(what, path) => {
            let text = RichText::new(what).size(12.0).color(theme.dim);
            let Some(path) = path else {
                ui.add(Label::new(text).wrap());
                return None;
            };
            let label = ui.add(Label::new(text).truncate().sense(Sense::click()));
            if label.with_hint("Go to this file").clicked() {
                return Some(path.clone());
            }
        }
        Said::Command {
            command,
            result,
            output,
        } => {
            code(ui, command, theme);
            let worked = result == "worked";
            let color = if worked { theme.added } else { theme.warning };
            let title = RichText::new(format!("Command {result}"));
            egui::CollapsingHeader::new(title.size(12.0).color(color))
                .id_salt(("agent_output", index))
                .show(ui, |ui| {
                    let start = output.len().saturating_sub(4_000);
                    let start = (start..=output.len()).find(|at| output.is_char_boundary(*at));
                    match &output[start.unwrap_or(0)..] {
                        "" => code(ui, "No output", theme),
                        end => code(ui, end, theme),
                    }
                });
        }
        Said::Trouble(text) => {
            let whole = ("Copy this message", text.as_str());
            menus::words(ui, RichText::new(text).color(theme.error), whole, theme);
        }
    }
    None
}

/// The button below the words: an arrow sends them, and a square stops the work.
fn round_button(ui: &mut Ui, icon: Option<Icon>, hint: &str, theme: &Theme) -> bool {
    let (place, button) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let (fill, color) = match (icon.is_some() && ui.is_enabled(), button.hovered()) {
        (true, false) => (theme.accent, theme.page.to_opaque()),
        (true, true) => (theme.accent.gamma_multiply(0.85), theme.page.to_opaque()),
        (false, true) => (theme.border, theme.text),
        (false, false) => (theme.raised, theme.text),
    };
    let painter = ui.painter();
    painter.circle_filled(place.center(), 13.0, fill);
    match icon {
        Some(icon) => icon.paint(painter, place.center(), 16.0, color),
        None => {
            let square = egui::Rect::from_center_size(place.center(), vec2(9.0, 9.0));
            painter.rect_filled(square, 2.0, color);
        }
    }
    if button.has_focus() {
        painter.circle_stroke(place.center(), 13.0, egui::Stroke::new(1.5, theme.text));
    }
    button.with_hint(hint).clicked()
}

fn code(ui: &mut Ui, text: &str, theme: &Theme) {
    let shown = Frame::new()
        .fill(theme.well)
        .stroke(egui::Stroke::new(1.0, theme.line))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let words = RichText::new(text).monospace().color(theme.text);
            menus::words(ui, words, ("Copy all of this", text), theme);
        });
    menus::copy_button(ui, &shown.response, text, theme);
}

/// Splits an answer into text and code, which is between lines of ```.
fn pieces(text: &str) -> Vec<(bool, String)> {
    let mut pieces = vec![(false, Vec::new())];
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            let in_code = pieces.last().is_some_and(|(is_code, _)| *is_code);
            pieces.push((!in_code, Vec::new()));
        } else if let Some((_, lines)) = pieces.last_mut() {
            lines.push(line);
        }
    }
    let join = |(is_code, lines): (bool, Vec<&str>)| {
        let text = lines.join("\n");
        (is_code, text.trim_matches('\n').to_string())
    };
    let pieces = pieces.into_iter().map(join);
    pieces.filter(|(_, text)| !text.trim().is_empty()).collect()
}

fn read<T: DeserializeOwned>(input: &serde_json::Value) -> Result<T, String> {
    T::deserialize(input).map_err(|error| format!("That request can't be read: {error}"))
}

/// Where a new file goes. It has to stay inside the folder, and out of Git's own files.
fn new_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let outside = || format!("{name} isn't a path inside the open folder");
    let slashes = name.replace('\\', "/");
    let mut path = root.to_path_buf();
    let mut parts = 0;
    for part in Path::new(&slashes).components() {
        match part {
            Component::Normal(part) => {
                let text = part.to_str().ok_or_else(outside)?;
                // Windows drops dots and spaces at the end, and a colon is a hidden stream.
                let plain = text.trim_end_matches(['.', ' ']);
                if plain != text || text.contains(':') || text.eq_ignore_ascii_case(".git") {
                    return Err(outside());
                }
                path.push(part);
                parts += 1;
            }
            Component::CurDir => {}
            _ => return Err(outside()),
        }
    }
    if parts == 0 || slashes.ends_with('/') {
        return Err(outside());
    }
    // A link to another folder would lead out again.
    let real = |path: &Path| path.canonicalize().ok();
    let root = real(root).ok_or_else(outside)?;
    let mut above = path.ancestors().skip(1);
    match above.find_map(real) {
        Some(folder) if folder.starts_with(root) => Ok(path),
        _ => Err(outside()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_files_stay_in_the_folder() {
        let root = std::env::temp_dir().join(format!("raiju-agent-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        for good in ["a.txt", "./src/a.rs", "src\\deep\\a.rs", ".gitignore"] {
            assert!(new_path(&root, good).is_ok(), "{good}");
        }
        let bad = [
            "",
            ".",
            "../a",
            "src/../../a",
            "/a",
            ".git/hooks/x",
            ".GIT/x",
            ".git./x",
            "src/",
            "a.txt:hidden",
            "C:/a",
            "C:a",
            "\\\\server\\share\\a",
        ];
        for bad in bad {
            assert!(new_path(&root, bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_code_in_an_answer() {
        let found = pieces("Do this:\n```rust\nlet a = 1;\n```\nDone");
        let expected = [(false, "Do this:"), (true, "let a = 1;"), (false, "Done")];
        let expected = expected.map(|(is_code, text)| (is_code, text.to_string()));
        assert_eq!(found, expected);
        assert_eq!(pieces("```\nhalf"), [(true, "half".to_string())]);
    }
}
