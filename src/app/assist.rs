//! The parts of the app that ask a language server about the code: definitions, uses,
//! types on hover, and suggestions.

use std::time::{Duration, Instant};

use super::*;
use crate::{
    code_help::{self, Answer as Reply, Project, Question as Ask, Ticket},
    complete::Suggestions,
    document::Place,
    hover::{self, Hover},
};

/// How long the pointer rests on a name before asking about it.
const REST: Duration = Duration::from_millis(300);
pub(super) const NO_PROJECT: &str = "Open a file in a project that code help supports first";

/// A jump or a list of uses that hasn't been answered yet.
pub struct Looking {
    ticket: Ticket,
    word: String,
    uses: bool,
}

/// Suggestions that haven't arrived yet.
pub struct Waiting {
    ticket: Ticket,
    path: PathBuf,
    start: usize,
    asked_at: usize,
    revision: u64,
}

impl App {
    /// The active file's project, if its language is supported.
    pub fn project(&mut self) -> Option<Project> {
        let file = self.tabs.get(self.active)?.document.path.as_deref();
        let folder = self.workspace.as_ref().map(|space| space.root.as_path());
        self.code_help.project(file, folder)
    }

    pub(super) fn ask(&mut self, at: usize, question: Ask) -> Option<Ticket> {
        let project = self.project()?;
        let document = &self.tabs.get(self.active)?.document;
        self.code_help.ask(&project, document, at, question)
    }

    pub(super) fn toggle_code_help(&mut self) {
        let Some(project) = self.project() else {
            self.fail(NO_PROJECT);
            return;
        };
        match self.code_help.status(&project) {
            Status::Off => self.code_help.turn_on(project),
            _ => self.code_help.turn_off(&project),
        }
    }

    /// Runs the command that installs the active file's language server, in the terminal.
    pub(super) fn install_code_help(&mut self) {
        let Some(project) = self.project() else {
            self.fail(NO_PROJECT);
            return;
        };
        let tool = project.tool;
        if tool.find().is_some() {
            self.inform(format!("{} is already installed", tool.program));
        } else if let Some(command) = tool.install_command() {
            self.run_in_terminal(command.into(), project.folder);
        } else {
            self.inform(tool.missing());
        }
    }

    pub(super) fn next_problem(&mut self) {
        let project = self.project();
        let (Some(project), Some(tab)) = (project, self.tab()) else {
            self.fail(NO_PROJECT);
            return;
        };
        match self.code_help.status(&project) {
            Status::Off => self.inform("Code help is off for this project"),
            Status::Loading => self.inform("Still reading the project"),
            Status::Failed(reason) => self.fail(reason),
            Status::Ready { .. } => match self.code_help.next_problem(&project, &tab.document) {
                Some((path, place)) => self.open_place(&path, &place),
                None => self.inform("No problems found"),
            },
        }
    }

    pub(super) fn open_place(&mut self, path: &Path, place: &Place) {
        self.remember_place();
        if self.open_file(path)
            && let Some(tab) = self.tabs.get_mut(self.active)
        {
            let at = tab.document.range_of(place).start;
            tab.document.select(at, at);
            tab.reveal(Reveal::Centre);
        }
        self.focus_editor = true;
    }

    /// Goes to a problem from the list. An open file knows where it has moved to since.
    pub fn open_problem(&mut self, path: &Path, place: &Place) {
        let moved = self.tab_of(path).and_then(|index| {
            let document = &self.tabs[index].document;
            let problem = document.problems.iter().find(|it| it.place == *place)?;
            Some(document.position(problem.range.start))
        });
        match moved {
            Some((line, column)) => self.open_at(path, line, column, 0),
            None => self.open_place(path, place),
        }
    }

    // ---- Definitions and uses ----

    /// Asks the server where a name comes from, or searches for it when there is none.
    pub(super) fn find_definition(&mut self) {
        if !self.look_up(Ask::Definition) {
            self.go_to_definition();
        }
    }

    pub(super) fn find_uses(&mut self) {
        if self.look_up(Ask::Uses) {
            return;
        }
        let status = match self.project() {
            Some(project) => self.code_help.status(&project),
            None => return self.fail(NO_PROJECT),
        };
        match status {
            Status::Off => self.inform("Turn on code help to find uses"),
            Status::Failed(reason) => self.fail(reason),
            _ => self.inform("Still reading the project"),
        }
    }

    fn look_up(&mut self, question: Ask) -> bool {
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return false;
        };
        let head = document.primary().head;
        let word = document.slice(document.word_around(head)).trim().into();
        let uses = question == Ask::Uses;
        let Some(ticket) = self.ask(head, question) else {
            return false;
        };
        self.looking = Some(Looking { ticket, word, uses });
        true
    }

    fn found_places(&mut self, looking: Looking, reply: &Reply) {
        let places = code_help::places(reply);
        for (path, _) in &places {
            self.code_help.visit(path, &reply.project);
        }
        match places.as_slice() {
            [] if looking.uses => self.inform(format!("No uses found for {}", looking.word)),
            [] => self.inform(format!("No definition found for {}", looking.word)),
            [(path, place)] if !looking.uses => {
                let (path, place) = (path.clone(), *place);
                if self.is_here(&path, &place) {
                    self.inform(format!("This is where {} is defined", looking.word));
                } else {
                    self.open_place(&path, &place);
                }
            }
            _ => self.list_places(looking.word, places),
        }
    }

    fn is_here(&self, path: &Path, place: &Place) -> bool {
        self.tab().is_some_and(|tab| {
            let open = tab.document.path.as_deref().map(workspace::path_key);
            let range = tab.document.range_of(place);
            open == Some(workspace::path_key(path))
                && (range.start..=range.end).contains(&tab.document.primary().head)
        })
    }

    /// Shows places in the search panel. Open files are read from memory, as they may
    /// have unsaved changes.
    fn list_places(&mut self, word: String, places: Vec<(PathBuf, Place)>) {
        let mut files: Vec<(PathBuf, Option<String>, Vec<Place>)> = Vec::new();
        for (path, place) in places {
            match files.last_mut() {
                Some((last, _, places)) if *last == path => places.push(place),
                _ => {
                    let open = self.tab_of(&path);
                    let text = open.map(|index| self.tabs[index].document.text());
                    files.push((path, text, vec![place]));
                }
            }
        }
        self.search.query = word;
        self.search.error = None;
        self.search.pattern = None;
        self.search.search = Some(Search::listing(files, self.wake.clone()));
        self.sidebar = Some(Sidebar::Search);
    }

    // ---- Each frame ----

    pub(super) fn update_code_help(&mut self, ctx: &Context) {
        let folder = self.workspace.as_ref().map(|space| space.root.as_path());
        if let Some(wait) = self.code_help.update(&mut self.tabs, folder) {
            ctx.request_repaint_after(wait);
        }
        for reply in self.code_help.take_answers() {
            self.take_reply(&reply);
            ctx.request_repaint();
        }
        self.update_hover(ctx);
        self.update_suggestions(ctx);
        self.update_repairs(ctx);
    }

    fn take_reply(&mut self, reply: &Reply) {
        if self.take_repair(reply) {
            return;
        }
        if let Some(looking) = self.looking.take_if(|it| it.ticket == reply.ticket) {
            self.found_places(looking, reply);
        } else if let Some(waiting) = self.waiting.take_if(|it| it.ticket == reply.ticket) {
            self.take_suggestions(&waiting, reply);
        } else if let Some(hover) = &mut self.hover
            && hover.ticket == Some(reply.ticket)
        {
            hover.pieces = reply.value.as_ref().map(hover::read).unwrap_or_default();
        } else if let Some(list) = &mut self.suggestions
            && let Some((ticket, index)) = list.resolving
            && ticket == reply.ticket
            && let Some(value) = &reply.value
        {
            list.add_details(index, value, reply.units);
        }
    }

    fn update_hover(&mut self, ctx: &Context) {
        let pointed = self.tab().and_then(|tab| {
            let at = tab.pointed?;
            let document = &tab.document;
            let word = document.word_around(at);
            let text = document.slice(word.clone());
            let is_name = text.chars().all(|c| c.is_alphanumeric() || c == '_');
            let known = || Some((document.path.clone()?, document.revision, word.clone()));
            (is_name && word.contains(&at)).then(known).flatten()
        });
        let Some((path, revision, word)) = pointed else {
            self.hover = None;
            return;
        };
        let same = self.hover.as_ref().is_some_and(|hover| {
            (&hover.path, hover.revision, &hover.word) == (&path, revision, &word)
        });
        if !same {
            self.hover = Some(Hover {
                path,
                revision,
                word: word.clone(),
                since: Instant::now(),
                ticket: None,
                pieces: Vec::new(),
            });
        }
        let Some(hover) = self.hover.as_ref().filter(|hover| hover.ticket.is_none()) else {
            return;
        };
        let rested = hover.since.elapsed();
        if rested < REST {
            ctx.request_repaint_after(REST - rested);
            return;
        }
        let ticket = self.ask(word.start, Ask::Hover);
        if let Some(hover) = &mut self.hover {
            // No question has number 0. Without a server there is no point asking again.
            hover.ticket = Some(ticket.unwrap_or(0));
        }
    }

    // ---- Suggestions ----

    /// Brings up suggestions without typing anything first.
    pub(super) fn suggest(&mut self) {
        let one_cursor = |tab: &Tab| tab.document.selections().len() == 1;
        if self.tab().is_some_and(one_cursor) {
            self.ask_for_suggestions();
        }
    }

    fn ask_for_suggestions(&mut self) {
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return;
        };
        let head = document.primary().head;
        let (start, revision) = (document.word_start(head), document.revision);
        let Some(path) = document.path.clone() else {
            return;
        };
        // One question at a time. The answer asks again if more was typed meanwhile.
        if let Some(waiting) = &self.waiting
            && waiting.start == start
            && waiting.path == path
        {
            return;
        }
        self.waiting = self.ask(head, Ask::Complete).map(|ticket| Waiting {
            ticket,
            path,
            start,
            asked_at: head,
            revision,
        });
    }

    fn take_suggestions(&mut self, waiting: &Waiting, reply: &Reply) {
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return;
        };
        let head = document.primary().head;
        let same_word = document.path.as_ref() == Some(&waiting.path)
            && document.selections().len() == 1
            && document.primary().is_empty()
            && document.word_start(head) == waiting.start
            && head >= waiting.asked_at;
        if !same_word {
            return;
        }
        let project = reply.project.clone();
        let (value, units) = (reply.value.as_ref(), reply.units);
        let mut list = value
            .and_then(|value| Suggestions::new(value, units, project, document, waiting.asked_at));
        // Keep the choice when a newer list arrives.
        if let (Some(list), Some(old)) = (&mut list, &self.suggestions)
            && old.chosen > 0
            && let Some(item) = old.chosen_item()
        {
            let same = |index: &usize| list.items[*index].label == item.label;
            list.chosen = list.shown.iter().position(same).unwrap_or(0);
        }
        let ask_again = document.revision != waiting.revision
            && value.is_none_or(|value| value["isIncomplete"] == true);
        self.suggestions = list;
        if ask_again {
            self.ask_for_suggestions();
        }
    }

    fn update_suggestions(&mut self, ctx: &Context) {
        let typed = self
            .tabs
            .get_mut(self.active)
            .and_then(|tab| tab.typed.take());
        if let Some(c) = typed {
            self.suggest_after(c);
        }
        let covered = self.covered();
        let Some(list) = &mut self.suggestions else {
            return;
        };
        let Some(document) = self.tabs.get(self.active).map(|tab| &tab.document) else {
            self.suggestions = None;
            return;
        };
        if covered || !list.still_fit(document) {
            self.close_suggestions();
            return;
        }
        if list.refresh(document) {
            ctx.request_repaint();
        }
        if list.shown.is_empty() {
            self.suggestions = None;
            return;
        }
        if let Some((index, item)) = list.needs_details() {
            let ticket = self
                .code_help
                .resolve(&list.project, "completionItem/resolve", &item);
            list.resolving = ticket.map(|ticket| (ticket, index));
        }
    }

    fn suggest_after(&mut self, c: char) {
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return;
        };
        let head = document.primary().head;
        if document.selections().len() != 1 {
            return;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = document.word_start(head);
            let first = document.slice(start..head).chars().next();
            let is_number = first.is_none_or(char::is_numeric);
            let has_all = self
                .suggestions
                .as_ref()
                .is_some_and(|list| !list.incomplete && list.start == start);
            if !is_number && !has_all {
                self.ask_for_suggestions();
            }
            return;
        }
        // One colon alone is a type or a label. Two are a path.
        let one_colon = c == ':' && document.slice(head.saturating_sub(2)..head) != "::";
        // The same goes for `>`, which only leads to a name in an arrow: `->`.
        let no_arrow = c == '>' && document.slice(head.saturating_sub(2)..head) != "->";
        self.close_suggestions();
        if !one_colon
            && !no_arrow
            && let Some(project) = self.project()
            && self.code_help.is_trigger(&project, c)
        {
            self.ask_for_suggestions();
        }
    }

    fn close_suggestions(&mut self) {
        self.suggestions = None;
        self.waiting = None;
    }

    pub fn accept_suggestion(&mut self) {
        let list = self.suggestions.take();
        self.waiting = None;
        if let (Some(list), Some(tab)) = (list, self.tabs.get_mut(self.active)) {
            list.accept(&mut tab.document);
            tab.reveal(Reveal::Nearest);
        }
        self.focus_editor = true;
    }

    /// Keys that belong to the list while it is open. Returns whether it used the key.
    pub(super) fn suggestion_key(&mut self, key: Key) -> bool {
        let Some(list) = &mut self.suggestions else {
            return false;
        };
        match key {
            Key::ArrowDown => list.move_by(true),
            Key::ArrowUp => list.move_by(false),
            Key::Escape => self.close_suggestions(),
            Key::Enter | Key::Tab => {
                let document = self.tabs.get(self.active).map(|tab| &tab.document);
                if document.is_none_or(|document| list.already_typed(document)) {
                    self.close_suggestions();
                    return false;
                }
                self.accept_suggestion();
            }
            _ => return false,
        }
        true
    }
}
