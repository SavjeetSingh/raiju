//! Changes that a language server works out: renaming a name everywhere, tidying a file as
//! it is saved, and quick fixes for mistakes.

use std::time::{Duration, Instant};

use serde_json::Value;

use super::{commits::count_of, *};
use crate::{
    code_help::{Answer as Reply, Project, Question as Ask, Ticket, is_library},
    document::Selection,
    edits::{self, FileEdits},
    workspace::path_key,
};

/// Saving waits this long for tidy text, and then goes ahead without it.
const PATIENCE: Duration = Duration::from_secs(2);
const CHANGED: &str = "The code changed in the meantime. Try again";

/// The open files and their revisions when a question was asked. The answer only fits
/// the same text.
pub type Texts = HashMap<String, u64>;

/// A change that fits: the tab or the newly opened document, and what to replace.
pub type Ready = (Option<usize>, Option<Document>, Vec<(Range<usize>, String)>);

/// A file that is saved once its tidy text arrives.
pub struct Tidying {
    ticket: Ticket,
    path: PathBuf,
    revision: u64,
    since: Instant,
}

/// Quick fixes that were asked for, and then the list on screen.
pub struct Fixes {
    ticket: Option<Ticket>,
    path: PathBuf,
    cursor: Selection,
    texts: Texts,
    project: Option<Project>,
    pub items: Vec<Fix>,
    pub chosen: usize,
}

pub struct Fix {
    pub title: String,
    raw: Value,
}

impl App {
    pub(super) fn tab_of(&self, path: &Path) -> Option<usize> {
        let key = path_key(path);
        let same = |tab: &Tab| tab.document.path.as_deref().map(path_key).as_ref() == Some(&key);
        self.tabs.iter().position(same)
    }

    pub(super) fn texts(&self) -> Texts {
        let known = |tab: &Tab| {
            let path = tab.document.path.as_deref()?;
            Some((path_key(path), tab.document.revision))
        };
        self.tabs.iter().filter_map(known).collect()
    }

    /// Says why there is nobody to ask.
    fn why_not(&mut self) -> String {
        let Some(project) = self.project() else {
            return assist::NO_PROJECT.into();
        };
        match self.code_help.status(&project) {
            Status::Off => "Turn on code help first".into(),
            Status::Failed(reason) => reason,
            _ => "Still reading the project".into(),
        }
    }

    // ---- Changing several files ----

    /// Makes all the changes or none. Files that weren't open are opened, so that nothing
    /// is written until the user saves. `word` is what a rename replaces.
    fn change_files(
        &mut self,
        files: Vec<FileEdits>,
        texts: &Texts,
        project: &Project,
        word: Option<&str>,
    ) -> Result<(usize, usize), String> {
        let mut ready = Vec::new();
        for FileEdits { path, edits } in files {
            let name = files::name_of(&path);
            if is_library(&path) || files::inside(&path, &project.folder).is_none() {
                return Err(format!(
                    "This would also change {name}, outside this project"
                ));
            }
            let index = self.tab_of(&path);
            let now = index.map(|index| self.tabs[index].document.revision);
            if now != texts.get(&path_key(&path)).copied() {
                return Err(CHANGED.into());
            }
            let opened = match index {
                Some(_) => None,
                None => {
                    let document = Document::open(&path)
                        .map_err(|error| format!("Can't open {name}: {error}"))?;
                    Some(document)
                }
            };
            let document = match (&opened, index) {
                (Some(document), _) => document,
                (None, Some(index)) => &self.tabs[index].document,
                (None, None) => continue,
            };
            let places = document.fit(&edits).ok_or(CHANGED)?;
            // A file that another program just changed has something else here.
            let expected = |range: &Range<usize>| {
                let old = document.slice(range.clone());
                old.is_empty() || word.is_none_or(|word| old.contains(word))
            };
            if !places.iter().all(|(range, _)| expected(range)) {
                return Err(CHANGED.into());
            }
            ready.push((index, opened, places));
        }

        Ok(self.change_together(ready))
    }

    /// Makes changes that were checked already. Each file comes with its tab, or with its
    /// text if it isn't open yet. Returns how many places and files changed.
    pub(super) fn change_together(&mut self, ready: Vec<Ready>) -> (usize, usize) {
        let files = ready.len();
        let mut count = 0;
        self.together.clear();
        for (index, opened, places) in ready {
            count += places.len();
            let index = index.unwrap_or(self.tabs.len());
            if let Some(document) = opened {
                self.tabs.push(Tab::new(document));
            }
            let document = &mut self.tabs[index].document;
            document.replace_ranges(places);
            if let Some(path) = &document.path {
                self.together.push((path_key(path), document.last_change()));
            }
        }
        (count, files)
    }

    /// Undoes or redoes one step. Changes that were made together in several files go
    /// together, except in files that have been edited since.
    pub(super) fn step_through(&mut self, redo: bool) {
        let step = |document: &Document| {
            let id = match redo {
                true => document.next_redo()?,
                false => document.last_change(),
            };
            Some((path_key(document.path.as_deref()?), id))
        };
        let together = |tab: &Tab| step(&tab.document).is_some_and(|s| self.together.contains(&s));
        let mut steps: Vec<usize> = vec![self.active];
        if self.tab().is_some_and(together) {
            steps = (0..self.tabs.len())
                .filter(|index| together(&self.tabs[*index]))
                .collect();
        }
        for index in &steps {
            if let Some(tab) = self.tabs.get_mut(*index) {
                match redo {
                    true => tab.document.redo(),
                    false => tab.document.undo(),
                }
                tab.reveal(Reveal::Nearest);
            }
        }
        if steps.len() > 1 {
            let done = if redo { "Redid" } else { "Undid" };
            self.inform(format!("{done} the change in {} files", steps.len()));
        }
    }

    // ---- Renaming a name ----

    pub(super) fn ask_new_name(&mut self) {
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return;
        };
        let range = document.word_around(document.primary().head);
        let word = document.slice(range.clone());
        if !is_name(&word) {
            return self.inform("Put the cursor on a name first");
        }
        let project = self.project();
        let ready = project
            .is_some_and(|project| matches!(self.code_help.status(&project), Status::Ready { .. }));
        if !ready {
            let reason = self.why_not();
            return self.inform(reason);
        }
        let at = range.start;
        self.ask_name(What::Symbol { word, at });
    }

    /// Sends the new name to the server. The box stays open until the answer is here.
    pub(super) fn rename_everywhere(&mut self, at: usize, name: &str) -> Result<(), String> {
        if !is_name(name) {
            return Err("A name can only have letters, numbers and _".into());
        }
        let texts = self.texts();
        let Some(ticket) = self.ask(at, Ask::Rename(name.into())) else {
            return Err(self.why_not());
        };
        if let Some(naming) = &mut self.naming {
            naming.error = None;
            naming.waiting = Some((ticket, texts));
        }
        Ok(())
    }

    fn take_rename(&mut self, texts: &Texts, reply: &Reply) {
        let Some(What::Symbol { word, .. }) = self.naming.as_ref().map(|it| it.what.clone()) else {
            return;
        };
        let changed = match (&reply.error, &reply.value) {
            (Some(error), _) => Err(error.clone()),
            (None, Some(value)) => edits::read_files(value, reply.units),
            (None, None) => Ok(Vec::new()),
        }
        .and_then(|files| match files.is_empty() {
            true => Err(format!(
                "{word} can't be renamed, or the project is still being read"
            )),
            false => self.change_files(files, texts, &reply.project, Some(&word)),
        });
        match changed {
            Ok((places, files)) => {
                let name = self.naming.take().map(|it| it.text).unwrap_or_default();
                self.focus_editor = true;
                let places = count_of(places, "place");
                self.inform(match files {
                    1 => format!("Renamed {word} to {} in {places}", name.trim()),
                    _ => format!(
                        "Renamed {word} to {} in {places}, in {files} files. {}",
                        name.trim(),
                        save_hint()
                    ),
                });
            }
            Err(error) => {
                if let Some(naming) = &mut self.naming {
                    naming.error = Some(first_line(&error));
                }
            }
        }
    }

    // ---- Tidying while saving ----

    /// Saves a file, tidied first if its server can do that.
    pub(super) fn save_tidy(&mut self, index: usize) {
        if let Some(ticket) = self.ask_tidy(index) {
            let document = &self.tabs[index].document;
            let Some(path) = document.path.clone() else {
                return;
            };
            self.tidying.retain(|other| other.path != path);
            self.tidying.push(Tidying {
                ticket,
                path,
                revision: document.revision,
                since: Instant::now(),
            });
        } else {
            self.save(index, false);
        }
    }

    fn ask_tidy(&mut self, index: usize) -> Option<Ticket> {
        let document = &self.tabs.get(index)?.document;
        // A conflict is settled first, with the text as it is.
        if !self.format_on_save || document.changed_on_disk() {
            return None;
        }
        let folder = self.workspace.as_ref().map(|space| space.root.as_path());
        let project = self.code_help.project(document.path.as_deref(), folder)?;
        self.code_help.ask(&project, document, 0, Ask::Format)
    }

    pub(super) fn save_all(&mut self) {
        let dirty = |index: &usize| self.tabs[*index].document.is_dirty();
        let dirty: Vec<usize> = (0..self.tabs.len()).filter(dirty).collect();
        if dirty.is_empty() {
            self.inform("Everything is saved");
        }
        for index in dirty {
            self.save_tidy(index);
        }
    }

    fn take_tidy(&mut self, tidying: &Tidying, reply: Option<&Reply>) {
        let Some(index) = self.tab_of(&tidying.path) else {
            return;
        };
        let document = &mut self.tabs[index].document;
        // If more was typed meanwhile, save that as it is.
        if document.revision == tidying.revision
            && let Some(reply) = reply
            && let Some(value) = &reply.value
            && let Some(list) = edits::read_list(value, reply.units)
            && let Some(places) = document.fit(&list)
        {
            document.replace_ranges(places);
        }
        self.save(index, false);
    }

    /// Saves without tidying when the server takes too long.
    fn update_tidying(&mut self, ctx: &Context) {
        let late = |it: &mut Tidying| it.since.elapsed() >= PATIENCE;
        let late: Vec<Tidying> = self.tidying.extract_if(.., late).collect();
        for tidying in late {
            self.take_tidy(&tidying, None);
        }
        if let Some(next) = self.tidying.iter().map(|it| it.since).min() {
            ctx.request_repaint_after(PATIENCE.saturating_sub(next.elapsed()));
        }
    }

    // ---- Quick fixes ----

    pub(super) fn ask_fixes(&mut self) {
        self.suggestions = None;
        let Some(tab) = self.tab() else { return };
        let cursor = tab.document.primary();
        let path = tab.document.path.clone().unwrap_or_default();
        let texts = self.texts();
        match self.ask(cursor.head, Ask::Fixes) {
            Some(ticket) => {
                self.fixes = Some(Fixes {
                    ticket: Some(ticket),
                    path,
                    cursor,
                    texts,
                    project: None,
                    items: Vec::new(),
                    chosen: 0,
                });
            }
            None => {
                let reason = self.why_not();
                self.inform(reason);
            }
        }
    }

    /// The answer is a list of fixes, or all of the one that was chosen.
    fn take_fixes(&mut self, mut fixes: Fixes, reply: &Reply) {
        if !fixes.items.is_empty() {
            let edit = reply.value.as_ref().map(|value| &value["edit"]);
            self.fix(&fixes, edit.unwrap_or(&Value::Null), &reply.project);
            return;
        }
        let list = reply.value.as_ref().and_then(Value::as_array);
        let mut found: Vec<(bool, Fix)> = list
            .into_iter()
            .flatten()
            // Some only name a command of the server's own, which Raiju doesn't run.
            .filter(|raw| raw["edit"].is_object() || !raw["data"].is_null())
            .filter(|raw| raw["disabled"].is_null())
            .filter_map(|raw| {
                let title = first_line(raw["title"].as_str()?);
                let raw = raw.clone();
                Some((raw["isPreferred"] != true, Fix { title, raw }))
            })
            .collect();
        found.sort_by_key(|(later, _)| *later);
        if found.is_empty() {
            return self.inform("No quick fix found here");
        }
        fixes.items = found.into_iter().map(|(_, fix)| fix).collect();
        fixes.project = Some(reply.project.clone());
        fixes.ticket = None;
        self.fixes = Some(fixes);
    }

    pub fn accept_fix(&mut self) {
        self.focus_editor = true;
        let Some(mut fixes) = self.fixes.take() else {
            return;
        };
        let (Some(item), Some(project)) = (fixes.items.get(fixes.chosen), &fixes.project) else {
            return;
        };
        if item.raw["edit"].is_object() {
            self.fix(&fixes, &item.raw["edit"], project);
            return;
        }
        // The list only has names. Ask for the changes themselves.
        fixes.ticket = self
            .code_help
            .resolve(project, "codeAction/resolve", &item.raw);
        self.fixes = Some(fixes);
    }

    fn fix(&mut self, fixes: &Fixes, edit: &Value, project: &Project) {
        let units = self.code_help.units(project);
        let done = edits::read_files(edit, units).and_then(|files| match files.is_empty() {
            true => Err("This fix needs something that Raiju can't do yet".into()),
            false => self.change_files(files, &fixes.texts, project, None),
        });
        match done {
            Ok((_, 1)) => {}
            Ok((_, files)) => self.inform(format!("Changed {files} files. {}", save_hint())),
            Err(error) => self.fail(first_line(&error)),
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.reveal(Reveal::Nearest);
        }
    }

    /// The list that can be shown. It is gone once its place in the code is.
    pub fn shown_fixes(&self) -> Option<&Fixes> {
        self.fixes
            .as_ref()
            .filter(|fixes| !fixes.items.is_empty() && fixes.ticket.is_none())
    }

    fn update_fixes(&mut self) {
        let covered = self.covered();
        let Some(fixes) = &self.fixes else { return };
        let fits = self.tab().is_some_and(|tab| {
            let document = &tab.document;
            document.path.as_ref() == Some(&fixes.path)
                && document.primary() == fixes.cursor
                && fixes.texts.get(&path_key(&fixes.path)) == Some(&document.revision)
        });
        if covered || !fits {
            self.fixes = None;
        }
    }

    /// Keys that belong to the list while it is open. Returns whether it used the key.
    pub(super) fn fix_key(&mut self, key: Key) -> bool {
        if self.shown_fixes().is_none() {
            return false;
        }
        let Some(fixes) = &mut self.fixes else {
            return false;
        };
        let count = fixes.items.len();
        match key {
            Key::ArrowDown => fixes.chosen = (fixes.chosen + 1) % count,
            Key::ArrowUp => fixes.chosen = (fixes.chosen + count - 1) % count,
            Key::Escape => self.fixes = None,
            Key::Enter | Key::Tab => self.accept_fix(),
            _ => return false,
        }
        true
    }

    // ---- Each frame ----

    /// Returns whether the answer was for something here.
    pub(super) fn take_repair(&mut self, reply: &Reply) -> bool {
        let mine = |ticket: Ticket| ticket == reply.ticket;
        if let Some(index) = self.tidying.iter().position(|it| mine(it.ticket)) {
            let tidying = self.tidying.remove(index);
            self.take_tidy(&tidying, Some(reply));
        } else if let Some(fixes) = self.fixes.take_if(|it| it.ticket.is_some_and(mine)) {
            self.take_fixes(fixes, reply);
        } else if let Some(naming) = &mut self.naming
            && let Some((_, texts)) = naming.waiting.take_if(|(ticket, _)| mine(*ticket))
        {
            self.take_rename(&texts, reply);
        } else {
            return false;
        }
        true
    }

    pub(super) fn update_repairs(&mut self, ctx: &Context) {
        self.update_tidying(ctx);
        self.update_fixes();
    }
}

fn is_name(text: &str) -> bool {
    let starts_well = !text.starts_with(|c: char| c.is_numeric());
    let allowed = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    !text.is_empty() && starts_well && text.chars().all(allowed)
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

pub(super) fn save_hint() -> String {
    let keys = commands::keys_text(commands::entry(Command::SaveAll));
    format!("{keys} saves them all")
}
