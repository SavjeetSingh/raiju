//! The application: open tabs, what each command does, and saving between sessions.
//! Drawing lives in `panels.rs` and `view.rs`.

use std::{
    collections::{HashMap, HashSet},
    fs,
    ops::Range,
    path::{Path, PathBuf, absolute},
    sync::Arc,
};

use eframe::egui::{self, Context, Event, Key, Ui, ViewportCommand};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    branches::Branch,
    clipboard::{self, Clipboard},
    code_help::{CodeHelp, SavedProject, Status},
    commands::{self, Command, works_in_terminal},
    complete::Suggestions,
    document::Document,
    hover::Hover,
    recovery::{Leftover, Recovery},
    screen::terminal_id,
    settings::Settings,
    theme::{self, DAYLIGHT, STORM, Theme},
    view::{Matches, Reveal, Tab, editor_id},
    workspace::{self, Found, Search, SearchOptions, Wake, Workspace},
};

pub mod agent;
mod assist;
mod commits;
pub mod compare;
pub mod files;
mod options;
pub mod repairs;
mod running;
mod sides;
mod terminals;

use assist::{Looking, Waiting};
use commits::Commits;
pub use commits::count_of;
use compare::Comparison;
use files::{Naming, What};
use options::Options;
use repairs::{Fixes, Ready, Tidying, save_hint};
use running::Runner;
use sides::Beside;
use terminals::Terminals;

const NORMAL_SIZE: f32 = 14.0;
const MOST_MATCHES: usize = 20_000;
/// Each one becomes a tab.
const MOST_CHANGED_FILES: usize = 100;
/// Words that introduce a name, across the supported languages.
const DEFINES: &str = r"fn|struct|enum|trait|union|type|mod|macro_rules!|class|interface|def|function|func|namespace|module|object|record|const|static|let|var|val";

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Sidebar {
    Files,
    Search,
    Git,
    Problems,
}

/// The pop-up list. What the query starts with decides what it lists.
#[derive(Default)]
pub struct Picker {
    pub query: String,
    pub chosen: usize,
    pub items: Vec<PickerItem>,
    /// The query and file count that `items` was made for.
    pub made_for: Option<(String, usize)>,
}

#[derive(Clone)]
pub struct PickerItem {
    pub label: String,
    pub detail: String,
    pub action: PickerAction,
}

#[derive(Clone)]
pub enum PickerAction {
    Open(PathBuf),
    Run(Command),
    Line(usize),
    Branch(Branch),
    NewBranch(String),
    Nothing,
}

#[derive(Default)]
pub struct Find {
    pub query: String,
    pub replacement: String,
    pub options: SearchOptions,
    pub replacing: bool,
    pub take_focus: bool,
    pub error: Option<String>,
    pattern: Option<Regex>,
    /// What `matches` was computed for.
    computed: Option<(String, SearchOptions, u64)>,
    /// Where the cursor was when the search began.
    origin: usize,
}

#[derive(Default)]
pub struct SearchPanel {
    pub query: String,
    pub replacement: String,
    pub replacing: bool,
    pub options: SearchOptions,
    pub take_focus: bool,
    pub error: Option<String>,
    pub search: Option<Search>,
    /// What was searched for. `None` when the list came from somewhere else, such as the
    /// uses of a name. Then there is nothing to replace.
    pub pattern: Option<Regex>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    CloseTab(usize),
    Quit,
    /// The file was changed by another program since it was opened.
    Conflict(usize),
    /// Whether to move a file or folder to the recycle bin.
    Delete(PathBuf),
    /// Whether to save before running the project, or testing it.
    Run(bool),
    /// Raiju stopped with unsaved text in these files.
    BringBack(Vec<String>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Answer {
    Save,
    Discard,
    Cancel,
}

#[derive(Default)]
pub struct Tree {
    pub expanded: HashSet<PathBuf>,
    pub folders: HashMap<PathBuf, Vec<(PathBuf, bool)>>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    folder: Option<PathBuf>,
    files: Vec<(PathBuf, usize)>,
    active: usize,
    /// The file on the other side, and whether the active one is on the right.
    beside: Option<(PathBuf, bool)>,
    size: f32,
    light: bool,
    sidebar: Option<Sidebar>,
    /// Projects where the user turned code help on.
    code_help: Vec<SavedProject>,
    /// Folders where the user turned the agent on.
    agent: Vec<PathBuf>,
    format_on_save: bool,
    pub window: Option<(f32, f32)>,
    pub maximized: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            folder: None,
            files: Vec::new(),
            active: 0,
            beside: None,
            size: NORMAL_SIZE,
            light: false,
            sidebar: Some(Sidebar::Files),
            code_help: Vec::new(),
            agent: Vec::new(),
            format_on_save: true,
            window: None,
            maximized: false,
        }
    }
}

impl Session {
    pub fn load() -> Self {
        session_file()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let Some(path) = session_file() else { return };
        if let Some(folder) = path.parent() {
            let _ = fs::create_dir_all(folder);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}

/// `RAIJU_HOME` points somewhere else, which keeps tests away from real settings.
fn home_folder() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    std::env::var_os("RAIJU_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Raiju")))
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/raiju")))
}

fn session_file() -> Option<PathBuf> {
    Some(home_folder()?.join("session.json"))
}

pub struct App {
    /// Where the session, the settings and copies of unsaved text are kept.
    home: Option<PathBuf>,
    pub settings: Settings,
    options: Option<Options>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    beside: Option<Beside>,
    /// Shown instead of the active file.
    pub comparing: Option<Comparison>,
    pub commits: Commits,
    pub agent: agent::Agent,
    /// How to run the active file's project, and which file that was found for.
    runner: Option<(Option<PathBuf>, Option<Runner>)>,
    pub workspace: Option<Workspace>,
    pub sidebar: Option<Sidebar>,
    pub tree: Tree,
    pub picker: Option<Picker>,
    pub find: Option<Find>,
    pub matches: Matches,
    pub search: SearchPanel,
    pub code_help: CodeHelp,
    pub terminals: Terminals,
    looking: Option<Looking>,
    pub hover: Option<Hover>,
    waiting: Option<Waiting>,
    pub suggestions: Option<Suggestions>,
    pub fixes: Option<Fixes>,
    tidying: Vec<Tidying>,
    format_on_save: bool,
    /// The last change that was made to several files at once: each file and its change.
    together: Vec<(String, u64)>,
    pub question: Option<Question>,
    recovery: Recovery,
    /// Unsaved text from before a crash, until the user says what to do with it.
    leftovers: Vec<Leftover>,
    pub naming: Option<Naming>,
    /// Moves something to the recycle bin. Tests swap it for something gentler.
    recycle: fn(&Path) -> Result<(), String>,
    /// A message for the status bar, and whether it is an error.
    pub message: Option<(String, bool)>,
    pub size: f32,
    light: bool,
    closed: Vec<PathBuf>,
    /// Places to return to with "Go back".
    visited: Vec<(PathBuf, usize, usize)>,
    definition: Option<(String, Search)>,
    last_find: String,
    quitting: bool,
    /// The window whose title bar gets the colours of the theme.
    title_bar: Option<isize>,
    /// Whether Raiju draws the title bar, with the tabs in it.
    pub merged: bool,
    /// Whether Windows shows the blurred desktop behind the window right now.
    pub see_through: bool,
    /// Only opened to look at a file, so the project from last time is still the one to
    /// come back to.
    visiting: bool,
    focus_editor: bool,
    had_focus: bool,
    title: String,
    wake: Wake,
    window: Option<(f32, f32)>,
    maximized: bool,
}

impl App {
    pub fn new(ctx: &Context, session: Session, paths: Vec<PathBuf>) -> Self {
        let waker = ctx.clone();
        let wake: Wake = Arc::new(move || waker.request_repaint());
        let home = home_folder();
        let (settings, broken) = Settings::load(home.as_deref());
        let mut app = Self {
            settings,
            options: None,
            tabs: Vec::new(),
            active: 0,
            beside: None,
            comparing: None,
            commits: Commits::default(),
            agent: agent::Agent::new(session.agent.clone()),
            runner: None,
            workspace: None,
            sidebar: session.sidebar,
            tree: Tree::default(),
            picker: None,
            find: None,
            matches: Matches::default(),
            search: SearchPanel::default(),
            question: None,
            recovery: Recovery::new(home.clone()),
            leftovers: Vec::new(),
            home,
            naming: None,
            recycle: files::recycle,
            message: None,
            size: session.size.clamp(8.0, 40.0),
            light: session.light,
            closed: Vec::new(),
            visited: Vec::new(),
            definition: None,
            last_find: String::new(),
            quitting: false,
            title_bar: None,
            merged: false,
            see_through: false,
            visiting: false,
            focus_editor: true,
            had_focus: true,
            title: String::new(),
            code_help: CodeHelp::new(session.code_help.clone(), wake.clone()),
            terminals: Terminals::default(),
            looking: None,
            hover: None,
            waiting: None,
            suggestions: None,
            fixes: None,
            tidying: Vec::new(),
            format_on_save: session.format_on_save,
            together: Vec::new(),
            wake,
            window: session.window,
            maximized: session.maximized,
        };
        ctx.add_plugin(Clipboard::default());
        app.apply_settings(ctx);
        app.theme().apply(ctx);
        if paths.is_empty() {
            app.restore(session);
        } else {
            let visiting = !paths.iter().any(|path| path.is_dir());
            for path in paths {
                app.open_argument(&path);
            }
            app.visiting = visiting;
        }
        app.look_for_leftovers();
        if let Some(broken) = broken {
            app.fail(broken);
        }
        app
    }

    /// Offers unsaved text that a crash left behind.
    fn look_for_leftovers(&mut self) {
        self.leftovers = self.recovery.find();
        let copies = self.leftovers.iter().flat_map(|one| &one.copies);
        let names: Vec<String> = copies
            .map(|copy| match &copy.path {
                Some(path) => files::name_of(path),
                None => "Untitled".into(),
            })
            .collect();
        if !names.is_empty() {
            self.question = Some(Question::BringBack(names));
        }
    }

    fn bring_back(&mut self) {
        let mut leftovers = std::mem::take(&mut self.leftovers);
        for copy in leftovers.iter_mut().flat_map(|one| one.copies.drain(..)) {
            let document = copy.into_document();
            let open = document.path.as_deref().and_then(|path| self.tab_of(path));
            match open {
                // Two copies of one file: the second becomes a tab without a name.
                Some(index) if self.tabs[index].document.is_dirty() => {
                    let mut second = Document::from_text("");
                    second.bring_back(&document.text(), document.format());
                    self.add_tab(Tab::new(second));
                }
                Some(index) => {
                    self.tabs[index] = Tab::new(document);
                    self.activate(index);
                }
                None => self.add_tab(Tab::new(document)),
            }
        }
        self.recovery.adopt(leftovers, &self.tabs, &self.wake);
        self.inform("Your unsaved text is back. It still has to be saved");
    }

    fn restore(&mut self, session: Session) {
        if let Some(folder) = session.folder.filter(|folder| folder.is_dir()) {
            self.open_folder(folder);
        }
        for (path, line) in session.files {
            if path.is_file() && self.open_file(&path) {
                self.go_to(line, 0, 0);
            }
        }
        self.activate(session.active.min(self.tabs.len().saturating_sub(1)));
        self.restore_side(session.beside);
        self.message = None;
    }

    fn open_argument(&mut self, path: &Path) {
        let path = absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if path.is_dir() {
            self.open_folder(path);
            return;
        }
        if self.workspace.is_none() {
            // Use the project the file belongs to.
            let project = path
                .ancestors()
                .skip(1)
                .find(|folder| folder.join(".git").exists());
            if let Some(folder) = project {
                self.open_folder(folder.to_path_buf());
            }
        }
        if path.exists() {
            self.open_file(&path);
        } else {
            let mut document = Document::from_text("");
            document.path = Some(path);
            self.add_tab(Tab::new(document));
        }
    }

    fn save_session(&self) {
        self.session_to_save(Session::load()).save();
    }

    fn session_to_save(&self, last: Session) -> Session {
        let now = Session {
            folder: self.workspace.as_ref().map(|space| space.root.clone()),
            files: self
                .tabs
                .iter()
                .filter_map(|tab| {
                    let line = tab.document.line_of(tab.document.primary().head);
                    Some((tab.document.path.clone()?, line))
                })
                .collect(),
            active: self.active,
            beside: self.side_to_save(),
            size: self.size,
            light: self.light,
            sidebar: self.sidebar,
            code_help: self.code_help.to_save(),
            agent: self.agent.allowed.clone(),
            format_on_save: self.format_on_save,
            window: self.window,
            maximized: self.maximized,
        };
        if !self.visiting {
            return now;
        }
        Session {
            folder: last.folder,
            files: last.files,
            active: last.active,
            beside: last.beside,
            ..now
        }
    }

    pub fn own_title_bar(&mut self, window: Option<isize>) {
        self.title_bar = window;
        self.merged = window.is_some_and(crate::title_bar::merge);
        self.dress_window();
    }

    fn dress_window(&mut self) {
        if let Some(window) = self.title_bar {
            let see_through = self.settings.see_through;
            self.see_through = theme::dress_window(window, self.theme(), see_through, self.merged);
        }
    }

    pub fn theme(&self) -> &'static Theme {
        if self.light { &DAYLIGHT } else { &STORM }
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.message = Some((message.into(), true));
    }

    fn inform(&mut self, message: impl Into<String>) {
        self.message = Some((message.into(), false));
    }

    // ---- Files and tabs ----

    fn open_folder(&mut self, folder: PathBuf) {
        self.visiting = false;
        self.comparing = None;
        self.tree = Tree::default();
        self.search.search = None;
        self.commits = Commits::default();
        self.agent.start_over();
        self.runner = None;
        self.workspace = Some(Workspace::open(folder, self.wake.clone()));
        self.code_help.files_changed();
        self.sidebar.get_or_insert(Sidebar::Files);
    }

    pub fn open_file(&mut self, path: &Path) -> bool {
        let path = absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let key = workspace::path_key(&path);
        let same = |open: &PathBuf| workspace::path_key(open) == key;
        let already = self
            .tabs
            .iter()
            .position(|tab| tab.document.path.as_ref().is_some_and(same));
        if let Some(index) = already {
            self.activate(index);
            return true;
        }
        match Document::open(&path) {
            Ok(document) => {
                self.add_tab(Tab::new(document));
                true
            }
            Err(error) => {
                self.fail(format!("Can't open {}: {error}", path.display()));
                false
            }
        }
    }

    fn add_tab(&mut self, tab: Tab) {
        // An untouched empty file makes way for a real one.
        let blank = |tab: &Tab| {
            tab.document.path.is_none() && tab.document.len() == 0 && !tab.document.is_dirty()
        };
        if self.tab().is_some_and(blank) && tab.document.path.is_some() {
            self.tabs[self.active] = tab;
            self.activate(self.active);
        } else {
            let index = (self.active + 1).min(self.tabs.len());
            self.tabs.insert(index, tab);
            self.activate(index);
        }
    }

    pub fn activate(&mut self, index: usize) {
        self.change_sides(index);
        self.comparing = None;
        self.active = index;
        self.focus_editor = true;
        self.matches = Matches::default();
        if let Some(find) = &mut self.find {
            find.computed = None;
        }
    }

    /// Opens a file at a place, remembering where the cursor was.
    pub fn open_at(&mut self, path: &Path, line: usize, column: usize, length: usize) {
        self.remember_place();
        if self.open_file(path) {
            self.go_to(line, column, length);
        }
    }

    fn go_to(&mut self, line: usize, column: usize, length: usize) {
        self.comparing = None;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let start = tab.document.offset(line, column);
            tab.document.select(start, start + length);
            tab.reveal(Reveal::Centre);
        }
        self.focus_editor = true;
    }

    fn remember_place(&mut self) {
        let Some(tab) = self.tab() else { return };
        let Some(path) = tab.document.path.clone() else {
            return;
        };
        let (line, column) = tab.document.position(tab.document.primary().head);
        self.visited.push((path, line, column));
    }

    pub fn close_tab(&mut self, index: usize) {
        match self.tabs.get(index) {
            Some(tab) if tab.document.is_dirty() => {
                self.activate(index);
                self.question = Some(Question::CloseTab(index));
            }
            Some(_) => self.drop_tab(index),
            None => {}
        }
    }

    fn drop_tab(&mut self, index: usize) {
        let other = self.other_side().map(|other| self.tabs[other].id);
        let tab = self.tabs.remove(index);
        self.closed.extend(tab.document.path);
        let active = if index < self.active {
            self.active - 1
        } else {
            self.active
        };
        let mut active = active.min(self.tabs.len().saturating_sub(1));
        let is_other = |tab: &Tab| Some(tab.id) == other;
        if self.tabs.get(active).is_some_and(is_other) {
            // It shows on the other side already, so find another for this one.
            let free = self.tabs.iter().rposition(|tab| !is_other(tab));
            match free {
                Some(free) => active = free,
                None => self.beside = None,
            }
        }
        self.active = active;
        self.activate(active);
    }

    /// Returns whether the file was saved. If not, the reason is on screen.
    fn save(&mut self, index: usize, overwrite: bool) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let Some(path) = tab.document.path.clone() else {
            return self.save_as(index);
        };
        if tab.document.changed_on_disk() && !overwrite {
            self.activate(index);
            self.question = Some(Question::Conflict(index));
            return false;
        }
        self.write(index, &path)
    }

    fn save_as(&mut self, index: usize) -> bool {
        let Some(tab) = self.tabs.get(index) else {
            return false;
        };
        let mut dialog = rfd::FileDialog::new();
        if let Some(path) = &tab.document.path {
            dialog = dialog.set_file_name(tab.title());
            if let Some(folder) = path.parent() {
                dialog = dialog.set_directory(folder);
            }
        } else if let Some(workspace) = &self.workspace {
            dialog = dialog.set_directory(&workspace.root);
        }
        let Some(path) = dialog.save_file() else {
            return false;
        };
        let saved = self.write(index, &path);
        if saved {
            self.tabs[index].renamed();
            self.refresh_files();
        }
        saved
    }

    fn write(&mut self, index: usize, path: &Path) -> bool {
        let is_new = !path.exists();
        // The agent can make a file in a folder that doesn't exist yet.
        if is_new && let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        match self.tabs[index].document.save_as(path) {
            Ok(()) => {
                self.code_help.saved(path);
                self.repository_changed();
                self.inform(format!("Saved {}", self.tabs[index].title()));
                if is_new {
                    self.refresh_files();
                }
                true
            }
            Err(error) => {
                self.fail(format!("Can't save {}: {error}", path.display()));
                false
            }
        }
    }

    fn refresh_files(&mut self) {
        self.tree.folders.clear();
        self.runner = None;
        self.repository_changed();
        self.code_help.files_changed();
        if let Some(workspace) = &mut self.workspace {
            workspace.refresh(self.wake.clone());
        }
    }

    /// After switching back from another program, pick up what changed on disk.
    fn check_disk(&mut self) {
        self.refresh_files();
        for tab in &mut self.tabs {
            tab.changes.refresh();
        }
        self.comparison_outdated();
        let mut reloaded = Vec::new();
        let mut failed = None;
        for tab in &mut self.tabs {
            if !tab.document.is_dirty() && tab.document.changed_on_disk() {
                match tab.document.reload() {
                    Ok(()) => reloaded.push(tab.title()),
                    Err(error) => failed = Some(format!("Can't reload {}: {error}", tab.title())),
                }
            }
        }
        if !reloaded.is_empty() {
            self.inform(format!("Reloaded {}", reloaded.join(", ")));
        }
        if let Some(message) = failed {
            self.fail(message);
        }
    }

    pub fn answer(&mut self, answer: Answer) {
        let Some(question) = self.question.take() else {
            return;
        };
        self.focus_editor = true;
        match (question, answer) {
            (Question::Run(test), Answer::Save) => {
                let unsaved = self.unsaved();
                if unsaved.into_iter().all(|index| self.save(index, false)) {
                    self.run_project(test);
                }
            }
            (Question::Run(test), Answer::Discard) => self.run_project(test),
            (Question::BringBack(_), Answer::Save) => self.bring_back(),
            (Question::BringBack(_), Answer::Discard) => {
                self.leftovers.drain(..).for_each(Leftover::remove);
            }
            // The copies stay on disk, and are offered again next time.
            (Question::BringBack(_), Answer::Cancel) => self.leftovers.clear(),
            (_, Answer::Cancel) => {}
            (Question::CloseTab(index), Answer::Discard) => self.drop_tab(index),
            (Question::CloseTab(index), Answer::Save) => {
                if self.save(index, false) {
                    self.drop_tab(index);
                }
            }
            (Question::Quit, Answer::Discard) => self.quitting = true,
            (Question::Quit, Answer::Save) => {
                let dirty = (0..self.tabs.len()).filter(|i| self.tabs[*i].document.is_dirty());
                let dirty: Vec<usize> = dirty.collect();
                self.quitting = dirty.into_iter().all(|index| self.save(index, false));
            }
            (Question::Conflict(index), Answer::Save) => {
                self.save(index, true);
            }
            (Question::Conflict(index), Answer::Discard) => {
                if let Err(error) = self.tabs[index].document.reload() {
                    self.fail(format!("Can't reload: {error}"));
                }
            }
            (Question::Delete(path), Answer::Save) => self.delete(&path),
            (Question::Delete(_), Answer::Discard) => {}
        }
    }

    // ---- Commands ----

    pub fn run(&mut self, command: Command, ctx: &Context) {
        egui::Popup::close_all(ctx);
        self.message = None;
        self.picker = None;
        self.focus_editor = true;
        if self.command_while_comparing(command) {
            return;
        }
        match command {
            Command::NewFile => self.add_tab(Tab::new(Document::from_text(""))),
            Command::OpenFile => {
                for path in rfd::FileDialog::new().pick_files().unwrap_or_default() {
                    self.open_file(&path);
                }
            }
            Command::OpenFolder => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    self.open_folder(folder);
                }
            }
            Command::Save => self.save_tidy(self.active),
            Command::SaveAll => self.save_all(),
            Command::SaveAs => {
                self.save_as(self.active);
            }
            Command::RenameFile => {
                if let Some(path) = self.saved_file() {
                    self.ask_name(What::Rename(path));
                }
            }
            Command::DeleteFile => {
                if let Some(path) = self.saved_file() {
                    self.ask_delete(path);
                }
            }
            Command::CloseTab => self.close_tab(self.active),
            Command::ReopenTab => {
                if let Some(path) = self.closed.pop() {
                    self.open_file(&path);
                }
            }
            Command::NextTab | Command::PreviousTab => {
                let count = self.tabs.len().max(1);
                let step = if command == Command::NextTab {
                    1
                } else {
                    count - 1
                };
                self.activate((self.active + step) % count);
            }
            Command::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Command::FindFile => self.show_picker(""),
            Command::ShowCommands => self.show_picker(">"),
            Command::GoToLine => self.show_picker(":"),
            Command::GoToSymbol => self.show_picker("@"),
            Command::GoToDefinition => self.find_definition(),
            Command::FindUses => self.find_uses(),
            Command::Suggest => self.suggest(),
            Command::RenameEverywhere => self.ask_new_name(),
            Command::QuickFix => self.ask_fixes(),
            Command::Undo => self.step_through(false),
            Command::Redo => self.step_through(true),
            Command::Copy => {
                if let Some(tab) = self.tab() {
                    clipboard::copy(ctx, &tab.document);
                }
            }
            Command::Cut => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    clipboard::cut(ctx, &mut tab.document);
                    tab.reveal(Reveal::Nearest);
                }
            }
            // The text arrives in the next frame, for whatever has the keyboard by then.
            Command::Paste => ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Command::GoBack => {
                if let Some((path, line, column)) = self.visited.pop()
                    && self.open_file(&path)
                {
                    self.go_to(line, column, 0);
                }
            }
            Command::NextProblem => self.next_problem(),
            Command::ToggleCodeHelp => self.toggle_code_help(),
            Command::InstallCodeHelp => self.install_code_help(),
            Command::ToggleFormat => {
                self.format_on_save = !self.format_on_save;
                self.inform(match self.format_on_save {
                    true => "Files are tidied when you save, if code help is on",
                    false => "Files are saved just as they are",
                });
            }
            Command::Find => self.show_find(false),
            Command::Replace => self.show_find(true),
            Command::FindNext => self.find_next(true),
            Command::FindPrevious => self.find_next(false),
            Command::SearchFiles => {
                if let Some(text) = self.selected_text() {
                    self.search.query = text;
                    self.start_search();
                }
                self.search.take_focus = true;
                self.sidebar = Some(Sidebar::Search);
                self.focus_editor = false;
            }
            Command::ReplaceInFiles => {
                self.run(Command::SearchFiles, ctx);
                self.search.replacing = true;
            }
            Command::Run => self.ask_run(false),
            Command::Test => self.ask_run(true),
            Command::Settings => self.open_options(),
            Command::ShowGit => {
                self.repository_changed();
                self.sidebar = Some(Sidebar::Git);
            }
            Command::ShowProblems => self.sidebar = Some(Sidebar::Problems),
            Command::ToggleAgent => self.toggle_agent(),
            Command::NewChat => self.new_chat(),
            Command::Pull => self.pull(),
            Command::Push => self.push(),
            Command::SwitchBranch => self.pick_branch(),
            Command::NextChange => self.next_change(),
            Command::CompareFile => self.toggle_comparison(),
            Command::ShowChange => self.show_change(),
            Command::UndoChange => self.undo_change(),
            Command::SideBySide => self.toggle_sides(),
            Command::OtherSide => self.go_to_other_side(),
            Command::ToggleWrap => self.toggle_wrap(ctx),
            Command::ShowFiles => self.sidebar = Some(Sidebar::Files),
            Command::ToggleSidebar => {
                self.sidebar = match self.sidebar {
                    Some(_) => None,
                    None => Some(Sidebar::Files),
                }
            }
            Command::ToggleTerminal => self.toggle_terminal(ctx),
            Command::NewTerminal => self.new_terminal(),
            Command::OpenClaudeCode => self.open_claude_code(),
            Command::CloseTerminal => self.close_terminal(self.terminals.active),
            Command::ToggleTheme => {
                self.light = !self.light;
                self.theme().apply(ctx);
                self.dress_window();
            }
            Command::ZoomIn => self.size = (self.size + 1.0).min(40.0),
            Command::ZoomOut => self.size = (self.size - 1.0).max(8.0),
            Command::ZoomReset => self.size = NORMAL_SIZE,
            _ => self.run_in_text(command),
        }
    }

    fn run_in_text(&mut self, command: Command) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let comment = tab.highlighter.language.line_comment;
        let document = &mut tab.document;
        match command {
            Command::SelectAll => {
                // Keep looking at the same place instead of jumping to the end.
                document.select_all();
                return;
            }
            Command::FoldAll => document.fold_all(),
            Command::UnfoldAll => document.unfold_all(),
            Command::ToggleFold => {
                document.toggle_fold(document.line_of(document.primary().head));
            }
            Command::SelectLine => document.select_lines(),
            Command::NextOccurrence => document.select_next_occurrence(),
            Command::AllOccurrences => document.select_all_occurrences(),
            Command::CursorAbove => document.add_cursor_vertically(false),
            Command::CursorBelow => document.add_cursor_vertically(true),
            Command::MoveLinesUp => document.move_lines(false),
            Command::MoveLinesDown => document.move_lines(true),
            Command::DuplicateLines => document.duplicate_lines(),
            Command::DeleteLines => document.delete_lines(),
            Command::ToggleComment => match comment {
                Some(marker) => document.toggle_comment(marker),
                None => self.message = Some(("This language has no line comments".into(), false)),
            },
            Command::Indent => document.indent(),
            Command::Outdent => document.outdent(),
            _ => {}
        }
        tab.reveal(Reveal::Nearest);
    }

    /// Takes key presses that belong to commands before any text box sees them.
    fn shortcuts(&mut self, ctx: &Context) {
        if self.question.is_some() || self.naming.is_some() || self.options.is_some() {
            return;
        }
        let editor = self.editor();
        let focused = ctx.memory(|memory| memory.has_focus(editor));
        // The comparison can't be edited, so the keys for editing do nothing there.
        let in_editor = focused && self.comparing.is_none();
        let in_terminal = ctx.memory(|memory| memory.has_focus(terminal_id()));
        let menu_open = egui::Popup::is_any_open(ctx);
        let mut commands = Vec::new();
        let mut escape = false;
        let mut typing = false;
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    typing |= matches!(event, Event::Text(_));
                    return true;
                };
                // It closes the menu, and nothing else.
                if menu_open && *key == Key::Escape {
                    return true;
                }
                // The list is out of date if letters arrived just before this key.
                if in_editor && !typing && modifiers.is_none() {
                    let used = self.fix_key(*key) || self.suggestion_key(*key);
                    if used {
                        return false;
                    }
                }
                if *key == Key::Escape && focused && self.comparing.take().is_some() {
                    self.focus_editor = true;
                    return false;
                }
                if *key == Key::Escape && in_editor && self.close_change() {
                    return false;
                }
                if *key == Key::Escape && in_editor && self.find.is_some() {
                    escape = true;
                    return false;
                }
                match commands::for_key(*key, *modifiers) {
                    Some(entry) if in_terminal && !works_in_terminal(entry, *modifiers) => true,
                    Some(entry) if !entry.in_text || in_editor => {
                        commands.push(entry.command);
                        false
                    }
                    _ => true,
                }
            });
        });
        if escape {
            self.close_find();
        }
        for command in commands {
            if in_terminal {
                self.terminals.left_from = Some(self.place());
            }
            self.run(command, ctx);
        }
    }

    fn selected_text(&self) -> Option<String> {
        let document = &self.tab()?.document;
        let range = document.primary().range();
        (!range.is_empty() && range.len() < 1_000)
            .then(|| document.slice(range))
            .filter(|text| !text.contains('\n'))
    }

    // ---- The pop-up list ----

    fn show_picker(&mut self, query: &str) {
        self.forget_branches();
        self.picker = Some(Picker {
            query: query.into(),
            ..Default::default()
        });
        self.focus_editor = false;
    }

    /// Refills the list when the query or the file list has changed.
    pub fn fill_picker(&mut self) {
        let Some(mut picker) = self.picker.take() else {
            return;
        };
        if picker.query.starts_with('#') {
            self.look_for_branches();
        }
        let files = self.workspace.as_ref().map_or(0, |space| space.files.len());
        let key = (picker.query.clone(), files);
        if picker.made_for.as_ref() != Some(&key) {
            picker.items = self.picker_items(&picker.query);
            picker.chosen = 0;
            picker.made_for = Some(key);
        }
        self.picker = Some(picker);
    }

    fn picker_items(&self, query: &str) -> Vec<PickerItem> {
        let hint = |label: &str| {
            vec![PickerItem {
                label: label.into(),
                detail: String::new(),
                action: PickerAction::Nothing,
            }]
        };
        if let Some(query) = query.strip_prefix('>') {
            let names: Vec<&str> = commands::COMMANDS.iter().map(|entry| entry.name).collect();
            return workspace::fuzzy_find(query, &names, 100)
                .into_iter()
                .map(|index| &commands::COMMANDS[index])
                .map(|entry| PickerItem {
                    label: entry.name.into(),
                    detail: commands::keys_text(entry),
                    action: PickerAction::Run(entry.command),
                })
                .collect();
        }
        if let Some(query) = query.strip_prefix(':') {
            let Some(tab) = self.tab() else {
                return hint("Open a file first");
            };
            let count = tab.document.line_count();
            return match query.trim().parse::<usize>() {
                Ok(line) => vec![PickerItem {
                    label: format!("Go to line {}", line.clamp(1, count)),
                    detail: String::new(),
                    action: PickerAction::Line(line.clamp(1, count) - 1),
                }],
                Err(_) => hint(&format!("Type a line number from 1 to {count}")),
            };
        }
        if let Some(query) = query.strip_prefix('@') {
            let Some(tab) = self.tab() else {
                return hint("Open a file first");
            };
            let symbols = symbols(&tab.document);
            let names: Vec<&str> = symbols.iter().map(|(_, name)| name.as_str()).collect();
            return workspace::fuzzy_find(query, &names, 500)
                .into_iter()
                .map(|index| PickerItem {
                    label: symbols[index].1.clone(),
                    detail: format!("line {}", symbols[index].0 + 1),
                    action: PickerAction::Line(symbols[index].0),
                })
                .collect();
        }
        if let Some(query) = query.strip_prefix('#') {
            return self.branch_items(query);
        }
        let Some(workspace) = &self.workspace else {
            return hint("Open a folder to find files, or type > for commands");
        };
        workspace::fuzzy_find(query, &workspace.files, 100)
            .into_iter()
            .map(|index| {
                let file = &workspace.files[index];
                let (folder, name) = file.rsplit_once('/').unwrap_or(("", file));
                PickerItem {
                    label: name.into(),
                    detail: folder.into(),
                    action: PickerAction::Open(workspace.root.join(file)),
                }
            })
            .collect()
    }

    pub fn pick(&mut self, action: PickerAction, ctx: &Context) {
        self.picker = None;
        self.focus_editor = true;
        match action {
            PickerAction::Open(path) => {
                self.remember_place();
                self.open_file(&path);
            }
            PickerAction::Run(command) => self.run(command, ctx),
            PickerAction::Line(line) => {
                self.remember_place();
                self.go_to(line, 0, 0);
            }
            PickerAction::Branch(branch) => self.switch_branch(branch),
            PickerAction::NewBranch(name) => self.create_branch(name),
            PickerAction::Nothing => {}
        }
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
        self.focus_editor = true;
    }

    // ---- Finding text ----

    fn show_find(&mut self, replacing: bool) {
        let Some(tab) = self.tab() else { return };
        let origin = tab.document.primary().start();
        let query = self.selected_text();
        let last = self.last_find.clone();
        let find = self.find.get_or_insert_with(|| Find {
            query: last,
            ..Default::default()
        });
        if let Some(query) = query {
            find.query = query;
        }
        find.origin = origin;
        find.replacing = replacing;
        find.take_focus = true;
        self.focus_editor = false;
    }

    pub fn close_find(&mut self) {
        if let Some(find) = self.find.take() {
            self.last_find = find.query;
        }
        self.matches = Matches::default();
        self.focus_editor = true;
    }

    /// Keeps the matches in step with the text and the query.
    fn update_matches(&mut self) {
        let (Some(find), Some(tab)) = (&mut self.find, self.tabs.get_mut(self.active)) else {
            return;
        };
        let document = &mut tab.document;
        let key = (find.query.clone(), find.options, document.revision);
        if find.computed.as_ref() != Some(&key) {
            let query_changed = find
                .computed
                .as_ref()
                .is_some_and(|(query, options, _)| (query, *options) != (&key.0, key.1));
            find.error = None;
            find.pattern = None;
            self.matches.ranges.clear();
            if !find.query.is_empty() {
                match workspace::build_pattern(&find.query, find.options) {
                    Ok(pattern) => {
                        let text = document.text();
                        self.matches.ranges = pattern
                            .find_iter(&text)
                            .filter(|found| !found.is_empty())
                            .take(MOST_MATCHES)
                            .map(|found| char_range(document, found.range()))
                            .collect();
                        find.pattern = Some(pattern);
                    }
                    Err(error) => find.error = Some(error),
                }
            }
            find.computed = Some(key);
            if query_changed {
                // Show the first match while the query is still being typed.
                let next = self.matches.ranges.iter().find(|r| r.start >= find.origin);
                if let Some(range) = next.or(self.matches.ranges.first()) {
                    document.select(range.start, range.end);
                    tab.reveal(Reveal::Centre);
                }
            }
        }
        let selected = tab.document.primary().range();
        let index = self
            .matches
            .ranges
            .binary_search_by_key(&selected.start, |range| range.start);
        self.matches.current = index.ok().filter(|i| self.matches.ranges[*i] == selected);
    }

    pub fn find_next(&mut self, forward: bool) {
        if self.find.is_none() {
            if self.last_find.is_empty() {
                return;
            }
            self.find = Some(Find {
                query: self.last_find.clone(),
                ..Default::default()
            });
        }
        self.update_matches();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let here = tab.document.primary();
        let ranges = &self.matches.ranges;
        let next = if forward {
            let after = ranges.iter().find(|range| range.start >= here.end());
            after.or(ranges.first())
        } else {
            let before = ranges.iter().rev().find(|range| range.end <= here.start());
            before.or(ranges.last())
        };
        if let Some(range) = next.cloned() {
            tab.document.select(range.start, range.end);
            tab.reveal(Reveal::Centre);
            if let Some(find) = &mut self.find {
                find.origin = range.start;
            }
        }
    }

    /// Replaces the selected match and moves to the next, or replaces all of them.
    pub fn replace(&mut self, all: bool) {
        self.update_matches();
        let only = self
            .matches
            .current
            .map(|index| self.matches.ranges[index].clone());
        if !all && only.is_none() {
            self.find_next(true);
            return;
        }
        let (Some(find), Some(tab)) = (&self.find, self.tabs.get_mut(self.active)) else {
            return;
        };
        let Some(pattern) = &find.pattern else { return };
        let document = &mut tab.document;
        let replacements: Vec<(Range<usize>, String)> =
            replacements(document, pattern, &find.replacement, find.options.regex)
                .into_iter()
                .filter(|(range, _)| all || Some(range) == only.as_ref())
                .collect();
        let count = replacements.len();
        document.replace_ranges(replacements);
        if all {
            self.inform(format!("Replaced {count} matches"));
        } else {
            self.find_next(true);
        }
    }

    pub fn start_search(&mut self) {
        self.search.error = None;
        self.search.search = None;
        self.search.pattern = None;
        let Some(workspace) = &self.workspace else {
            self.search.error = Some("Open a folder to search its files".into());
            return;
        };
        if self.search.query.is_empty() {
            return;
        }
        match workspace::build_pattern(&self.search.query, self.search.options) {
            Ok(pattern) => {
                self.search.pattern = Some(pattern.clone());
                let search = Search::start(&workspace.root, pattern, self.wake.clone());
                self.search.search = Some(search);
            }
            Err(error) => self.search.error = Some(error),
        }
    }

    /// Replaces every match in every file that was found, or nothing at all. The files
    /// open as tabs, and nothing is written until the user saves.
    pub fn replace_in_files(&mut self) {
        match self.prepare_replacements() {
            Ok(ready) if ready.is_empty() => self.inform("There is nothing to replace"),
            Ok(ready) => {
                let (places, files) = self.change_together(ready);
                self.inform(format!(
                    "Replaced {} in {}. {}",
                    count_of(places, "place"),
                    count_of(files, "file"),
                    save_hint()
                ));
                // These results are about the old text.
                self.search.search = None;
                self.search.pattern = None;
                self.focus_editor = true;
            }
            Err(error) => self.fail(error),
        }
    }

    fn prepare_replacements(&self) -> Result<Vec<Ready>, String> {
        let (Some(pattern), Some(search)) = (&self.search.pattern, &self.search.search) else {
            return Err("Search for something first".into());
        };
        if search.running {
            return Err("Still searching. Try again in a moment".into());
        }
        if search.found.len() >= workspace::MOST_RESULTS {
            return Err("There are too many matches to replace at once. Search for less".into());
        }
        let mut paths: Vec<PathBuf> = search.found.iter().map(|it| it.path.clone()).collect();
        paths.dedup();
        // The search reads what is on disk. Unsaved text can have matches of its own.
        for index in self.unsaved() {
            if let Some(path) = &self.tabs[index].document.path
                && let Some(space) = &self.workspace
                && files::inside(path, &space.root).is_some()
                && !paths.iter().any(|it| self.tab_of(it) == Some(index))
            {
                paths.push(path.clone());
            }
        }
        if paths.len() > MOST_CHANGED_FILES {
            return Err(format!(
                "This would change more than {MOST_CHANGED_FILES} files at once. Search for less"
            ));
        }
        let mut ready = Vec::new();
        for path in paths {
            let index = self.tab_of(&path);
            let opened =
                match index {
                    Some(_) => None,
                    None => Some(Document::open(&path).map_err(|error| {
                        format!("Can't open {}: {error}", files::name_of(&path))
                    })?),
                };
            let document = match (&opened, index) {
                (Some(document), _) => document,
                (None, Some(index)) => &self.tabs[index].document,
                (None, None) => continue,
            };
            let (new, regex) = (&self.search.replacement, self.search.options.regex);
            let mut places = replacements(document, pattern, new, regex);
            places.retain(|(range, new)| document.slice(range.clone()) != *new);
            if !places.is_empty() {
                ready.push((index, opened, places));
            }
        }
        Ok(ready)
    }

    /// Finds where the word at the cursor is defined, here first and then in the folder.
    fn go_to_definition(&mut self) {
        let Some(tab) = self.tab() else { return };
        let head = tab.document.primary().head;
        let word = tab.document.slice(tab.document.word_around(head));
        if !word.chars().all(|c| c.is_alphanumeric() || c == '_') || word.is_empty() {
            return;
        }
        let pattern = format!(r"\b(?:{DEFINES})\s+(?:mut\s+)?({word})\b");
        let Ok(pattern) = Regex::new(&pattern) else {
            return;
        };
        let text = tab.document.text();
        let here = pattern
            .captures_iter(&text)
            .filter_map(|found| found.get(1))
            .map(|name| char_range(&tab.document, name.range()))
            .filter(|range| !(range.start..=range.end).contains(&head))
            // Prefer the closest one above, which is how local names work.
            .min_by_key(|range| (range.start > head, head.abs_diff(range.start)));
        if let Some(range) = here {
            let (line, column) = tab.document.position(range.start);
            self.remember_place();
            self.go_to(line, column, 0);
        } else if let Some(workspace) = &self.workspace {
            let search = Search::start(&workspace.root, pattern, self.wake.clone());
            self.definition = Some((word, search));
        } else {
            self.inform(format!("No definition found for {word}"));
        }
    }

    fn update_definition(&mut self) {
        let Some((_, search)) = &mut self.definition else {
            return;
        };
        search.update();
        if search.running {
            return;
        }
        let Some((word, mut search)) = self.definition.take() else {
            return;
        };
        match search.found.as_slice() {
            [] => self.inform(format!("No definition found for {word}")),
            [only] => {
                let (path, line) = (only.path.clone(), only.line);
                self.open_at(&path, line, only.column, 0);
            }
            _ => {
                self.search.query = word;
                self.search.error = None;
                self.search.pattern = None;
                search.running = false;
                self.search.search = Some(search);
                self.sidebar = Some(Sidebar::Search);
            }
        }
    }

    pub fn open_found(&mut self, found: &Found) {
        self.open_at(&found.path, found.line, found.column, found.length);
    }

    // ---- Each frame ----

    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        crate::widgets::notice_keys(&ctx);
        self.window_events(&ctx);
        if let Some(workspace) = &mut self.workspace {
            workspace.update();
        }
        if let Some(search) = &mut self.search.search {
            search.update();
        }
        self.update_definition();
        self.update_terminals(&ctx);
        self.record_keys(&ctx);
        self.shortcuts(&ctx);
        self.update_commits();
        self.update_agent();
        for index in [Some(self.active), self.other_side()].into_iter().flatten() {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.changes.update(&tab.document, &self.wake);
            }
        }
        self.update_comparison();
        self.update_matches();
        self.draw(ui);
        self.update_code_help(&ctx);
        if let Some(wait) = self.recovery.update(&self.tabs, &self.wake) {
            ctx.request_repaint_after(wait);
        }
        if self.recovery.newly_failed() {
            self.fail("Can't keep copies of unsaved text, so save often");
        }

        let nothing_focused = ctx.memory(|memory| memory.focused().is_none());
        let covered = self.covered();
        if !covered {
            let free = self.focus_editor || nothing_focused;
            if self.terminal_wants_focus(free) {
                ctx.memory_mut(|memory| memory.request_focus(terminal_id()));
            } else if free {
                let editor = self.editor();
                ctx.memory_mut(|memory| memory.request_focus(editor));
            }
        }
        self.focus_editor = false;
        self.update_title(&ctx);
        if self.merged {
            crate::title_bar::remember(&ctx, crate::panels::BAR);
        }
        if self.quitting {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Whether something is open in front of the text.
    fn covered(&self) -> bool {
        self.picker.is_some()
            || self.question.is_some()
            || self.naming.is_some()
            || self.options.is_some()
    }

    fn window_events(&mut self, ctx: &Context) {
        let (focused, closing, size, maximized, dropped) = ctx.input(|input| {
            let window = input.viewport();
            let dropped: Vec<PathBuf> = input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            (
                input.focused,
                window.close_requested(),
                window.inner_rect.map(|rect| (rect.width(), rect.height())),
                window.maximized.unwrap_or(false),
                dropped,
            )
        });
        self.maximized = maximized;
        if !maximized && size.is_some() {
            self.window = size;
        }
        if focused && !self.had_focus {
            self.check_disk();
        }
        self.had_focus = focused;
        for path in dropped {
            self.open_argument(&path);
        }
        if closing {
            let dirty = self.tabs.iter().any(|tab| tab.document.is_dirty());
            if dirty && !self.quitting {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.picker = None;
                self.naming = None;
                self.question = Some(Question::Quit);
            } else {
                self.save_session();
                self.recovery.finish();
            }
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let mut parts = Vec::new();
        if let Some(tab) = self.tab() {
            let mark = if tab.document.is_dirty() { "● " } else { "" };
            parts.push(format!("{mark}{}", tab.title()));
        }
        if let Some(workspace) = &self.workspace {
            parts.push(workspace.name());
        }
        parts.push("Raiju".into());
        let title = parts.join(" — ");
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.see_through {
            return [0.0; 4];
        }
        self.theme().panel.to_normalized_gamma_f32()
    }
}

/// What to put in place of each match. With a regular expression, `$1` is its first group.
fn replacements(
    document: &Document,
    pattern: &Regex,
    replacement: &str,
    regex: bool,
) -> Vec<(Range<usize>, String)> {
    let text = document.text();
    let matches = pattern.captures_iter(&text);
    let matches = matches.filter(|found| !found[0].is_empty());
    matches
        .map(|found| {
            let mut new = String::new();
            if regex {
                found.expand(replacement, &mut new);
            } else {
                new.push_str(replacement);
            }
            (char_range(document, found.get_match().range()), new)
        })
        .collect()
}

fn char_range(document: &Document, bytes: Range<usize>) -> Range<usize> {
    document.byte_to_char(bytes.start)..document.byte_to_char(bytes.end)
}

/// Lines that define something, with the part worth reading.
fn symbols(document: &Document) -> Vec<(usize, String)> {
    let pattern = r"^\s*(?:(?:pub(?:\([^)]*\))?|export|default|async|unsafe|public|private|protected|static|abstract|final|const)\s+)*(?:fn|struct|enum|trait|impl|union|type|mod|macro_rules!|class|interface|def|function|func|namespace|module|object|record)\b[^{;=]*|^#{1,6}\s.*";
    let Ok(pattern) = Regex::new(pattern) else {
        return Vec::new();
    };
    (0..document.line_count())
        .filter(|line| document.line_len(*line) < 1_000)
        .filter_map(|line| {
            let text = document.line(line).to_string();
            let found = pattern.find(&text)?;
            Some((line, found.as_str().trim().to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests;
