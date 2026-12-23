//! What changed since the last commit: the list of files in the sidebar, and the old text
//! of one change.

use std::sync::mpsc::Receiver;

use eframe::egui::{
    Align, Align2, Area, FontId, Frame, Id, Layout, Margin, Order, RichText, ScrollArea, Sense,
    TextEdit, vec2,
};

use super::*;
use crate::{
    branches,
    git::{self, Change, Kind, Status as Repository},
    glass, icons, menus,
    panels::{ROW, beside, mark, note},
    widgets::{
        self, BOLD, Look, NORMAL, Pill, WithHint, main_button, wide_button, write, write_in,
    },
};

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Commit,
    Pull,
    Push,
    Switch,
}

/// The Git panel.
#[derive(Default)]
pub struct Commits {
    /// What Git said last: the changed files, or why it can't say.
    pub status: Option<Result<Repository, String>>,
    asking: Option<Receiver<Result<Repository, String>>>,
    /// Something may have changed since it was asked.
    outdated: bool,
    /// Files that stay out of the next commit.
    left_out: HashSet<String>,
    pub message: String,
    working: Option<(Job, Receiver<Result<String, String>>)>,
    /// What the pop-up list shows after `#`.
    pub branches: Option<Result<Vec<Branch>, String>>,
    listing: Option<Receiver<Result<Vec<Branch>, String>>>,
    pub error: Option<String>,
}

impl Commits {
    #[cfg(test)]
    pub fn is_free(&self) -> bool {
        self.working.is_none()
    }
}

impl App {
    /// Asks again the next time the panel is on screen.
    pub fn repository_changed(&mut self) {
        self.commits.outdated = true;
    }

    /// Git only runs while its panel is open.
    pub(super) fn update_commits(&mut self) {
        let commits = &mut self.commits;
        if let Some(status) = git::finished(&mut commits.asking) {
            commits.status = Some(status.unwrap_or_else(|| Err("Git didn't answer".into())));
        }
        if let Some(branches) = git::finished(&mut commits.listing) {
            commits.branches = Some(branches.unwrap_or_else(|| Err("Git didn't answer".into())));
            if let Some(picker) = &mut self.picker {
                picker.made_for = None;
            }
        }
        if let Some((job, receiver)) = self.commits.working.take() {
            let mut receiver = Some(receiver);
            let result = git::finished(&mut receiver);
            self.commits.working = receiver.map(|receiver| (job, receiver));
            if let Some(result) = result {
                self.job_done(
                    job,
                    result.unwrap_or_else(|| Err("Git didn't answer".into())),
                );
            }
        }
        let open = self.sidebar == Some(Sidebar::Git);
        let commits = &mut self.commits;
        let wanted = commits.outdated || commits.status.is_none();
        if let Some(workspace) = self.workspace.as_ref().filter(|_| open && wanted)
            && commits.asking.is_none()
            && commits.working.is_none()
        {
            commits.outdated = false;
            let root = workspace.root.clone();
            commits.asking = Some(git::in_background(&self.wake, move || git::status(&root)));
        }
    }

    fn job_done(&mut self, job: Job, result: Result<String, String>) {
        // Loads the files that Git changed. A tab with unsaved text is left alone, and asks
        // when it is saved.
        self.message = None;
        self.check_disk();
        match result {
            Ok(note) => {
                if job == Job::Commit {
                    self.commits.message.clear();
                    self.commits.left_out.clear();
                }
                // A file that can't be loaded is more important.
                if !matches!(self.message, Some((_, true))) {
                    self.inform(note);
                }
            }
            Err(reason) => self.git_failed(reason),
        }
    }

    /// Commits the ticked files as they are on disk.
    pub fn commit(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|space| space.root.clone()) else {
            return;
        };
        let Some(Ok(status)) = &self.commits.status else {
            return;
        };
        let left_out = &self.commits.left_out;
        let wanted = status
            .files
            .iter()
            .filter(|it| !left_out.contains(&it.name));
        let files: Vec<git::ChangedFile> = wanted.cloned().collect();
        let message = self.commits.message.trim().to_string();
        if files.is_empty() || message.is_empty() || self.commits.working.is_some() {
            return;
        }
        // What is on screen would not be what is committed.
        let unsaved = self.unsaved().into_iter().find(|index| {
            let path = self.tabs[*index].document.path.as_deref();
            let Some(key) = path.map(workspace::path_key) else {
                return false;
            };
            // An entry can be a whole new folder.
            let covers = |it: &git::ChangedFile| {
                Path::new(&key).starts_with(workspace::path_key(&root.join(&it.name)))
            };
            files.iter().any(covers)
        });
        if let Some(index) = unsaved {
            let name = self.tabs[index].title();
            self.commits.error = Some(format!("{name} has unsaved changes. Save it first"));
            return;
        }
        self.commits.error = None;
        let count = count_of(files.len(), what(files.iter()));
        self.start(Job::Commit, move || {
            git::commit(&root, &files, &message).map(|()| format!("Committed {count}"))
        });
    }

    fn start(&mut self, job: Job, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
        self.commits.error = None;
        self.commits.working = Some((job, git::in_background(&self.wake, work)));
    }

    /// Shows what went wrong, also when the panel is closed.
    fn git_failed(&mut self, reason: String) {
        if self.sidebar == Some(Sidebar::Git) {
            self.commits.error = Some(reason);
        } else {
            self.fail(reason.lines().next().unwrap_or_default());
        }
    }

    /// The open folder, unless Git is busy with it.
    fn free_folder(&mut self) -> Option<PathBuf> {
        let Some(workspace) = &self.workspace else {
            self.fail("Open a folder first");
            return None;
        };
        if self.commits.working.is_some() {
            self.inform("Git is still busy");
            return None;
        }
        Some(workspace.root.clone())
    }

    /// Git is about to change files. Text that isn't saved would end up on top of them.
    fn all_is_saved(&mut self) -> bool {
        let Some(index) = self.unsaved().first().copied() else {
            return true;
        };
        let name = self.tabs[index].title();
        self.git_failed(format!("{name} has unsaved changes. Save it first"));
        false
    }

    pub(super) fn pull(&mut self) {
        if let Some(root) = self.free_folder()
            && self.all_is_saved()
        {
            self.start(Job::Pull, move || branches::pull(&root));
        }
    }

    pub(super) fn push(&mut self) {
        if let Some(root) = self.free_folder() {
            self.start(Job::Push, move || branches::push(&root));
        }
    }

    pub(super) fn switch_branch(&mut self, to: Branch) {
        if let Some(root) = self.free_folder()
            && self.all_is_saved()
        {
            self.start(Job::Switch, move || branches::switch(&root, &to));
        }
    }

    /// The files stay as they are, so unsaved text is no problem.
    pub(super) fn create_branch(&mut self, name: String) {
        if let Some(root) = self.free_folder() {
            self.start(Job::Switch, move || branches::create(&root, &name));
        }
    }

    /// Opens the pop-up list with branches.
    pub(super) fn pick_branch(&mut self) {
        match self.workspace {
            Some(_) => self.show_picker("#"),
            None => self.fail("Open a folder first"),
        }
    }

    /// Forgets the list, so that it is made again when it is needed.
    pub(super) fn forget_branches(&mut self) {
        self.commits.branches = None;
        self.commits.listing = None;
    }

    pub(super) fn look_for_branches(&mut self) {
        let commits = &mut self.commits;
        if commits.branches.is_some() || commits.listing.is_some() {
            return;
        }
        match &self.workspace {
            Some(workspace) => {
                let root = workspace.root.clone();
                let work = move || branches::list(&root);
                commits.listing = Some(git::in_background(&self.wake, work));
            }
            None => commits.branches = Some(Err("Open a folder first".into())),
        }
    }

    /// What the pop-up list shows for branches.
    pub(super) fn branch_items(&self, query: &str) -> Vec<PickerItem> {
        let item = |label: String, detail: &str, action| PickerItem {
            label,
            detail: detail.into(),
            action,
        };
        let branches = match &self.commits.branches {
            Some(Ok(branches)) => branches,
            Some(Err(reason)) => {
                let reason = reason.lines().next().unwrap_or_default();
                return vec![item(reason.into(), "", PickerAction::Nothing)];
            }
            None => {
                return vec![item(
                    "Looking for branches…".into(),
                    "",
                    PickerAction::Nothing,
                )];
            }
        };
        let names: Vec<&str> = branches.iter().map(|it| it.name.as_str()).collect();
        let found = workspace::fuzzy_find(query, &names, 500);
        let (current, others): (Vec<&Branch>, Vec<&Branch>) = found
            .into_iter()
            .map(|index| &branches[index])
            .partition(|it| it.current);
        let mut items: Vec<PickerItem> = others
            .into_iter()
            .map(|it| {
                let detail = match &it.remote {
                    Some(remote) => format!("only on {remote}"),
                    None => String::new(),
                };
                item(it.name.clone(), &detail, PickerAction::Branch(it.clone()))
            })
            .collect();
        let here = |it: &Branch| item(it.name.clone(), "you are here", PickerAction::Nothing);
        items.extend(current.into_iter().map(here));
        // Git doesn't allow spaces in a name.
        let name = query.split_whitespace().collect::<Vec<_>>().join("-");
        if name.is_empty() {
            let hint = "Type a name to make a new branch".into();
            items.push(item(hint, "", PickerAction::Nothing));
        } else if !names.contains(&name.as_str()) {
            let label = format!("Make a new branch: {name}");
            items.push(item(label, "starts here", PickerAction::NewBranch(name)));
        }
        items
    }

    pub fn git_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        let status = match (&self.workspace, &self.commits.status) {
            (None, _) => return note(ui, "Open a folder to see what changed in it", theme),
            (_, None) => return note(ui, "Looking for changes…", theme),
            (_, Some(Err(reason))) => return note(ui, reason, theme),
            (_, Some(Ok(status))) => status,
        };
        let total = status.files.len();
        let left_out = &self.commits.left_out;
        let is_wanted = |it: &&git::ChangedFile| !left_out.contains(&it.name);
        let wanted = status.files.iter().filter(is_wanted).count();
        let kind = what(status.files.iter().filter(is_wanted));
        let job = self.commits.working.as_ref().map(|(job, _)| *job);
        let busy = job.is_some();
        let mut commit = false;
        let mut press = None;
        Frame::new()
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let text = match job {
                    Some(Job::Switch) => "Switching…".into(),
                    _ => format!("On {}", status.branch),
                };
                let branch = ui.add_enabled_ui(!busy, |ui| {
                    widgets::dropdown(ui, Some(icons::BRANCH), &text, theme)
                });
                let hint = "Switch to another branch";
                if branch.inner.with_hint(hint).clicked() {
                    press = Some(Command::SwitchBranch);
                }
                let half = (ui.available_width() - 6.0) / 2.0;
                ui.horizontal(|ui| {
                    let with = |name: &str, count| match count {
                        0 => name.to_string(),
                        _ => format!("{name} {count}"),
                    };
                    let mut button = |ready, icon, text: String| {
                        let pill = Pill::new(&text, theme).icon(icon).wide(half);
                        ui.add_enabled_ui(ready, |ui| pill.show(ui, theme)).inner
                    };
                    let text = match job {
                        Some(Job::Pull) => "Pulling…".into(),
                        _ => with("Pull", status.behind),
                    };
                    let pull = button(!busy && status.online, icons::DOWN, text);
                    let pull = pull.with_hint("Get new commits from online");
                    let hint = "This branch isn't online yet";
                    if pull.on_disabled_hover_text(hint).clicked() {
                        press = Some(Command::Pull);
                    }
                    let text = match job {
                        Some(Job::Push) => "Pushing…".into(),
                        _ => with("Push", status.ahead),
                    };
                    let push = button(!busy, icons::UP, text);
                    if push.with_hint("Put your commits online").clicked() {
                        press = Some(Command::Push);
                    }
                });
                let input = TextEdit::multiline(&mut self.commits.message)
                    .hint_text("What did you change?")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY);
                menus::text_box(ui, "commit_message", input, theme);
                let ready = wanted > 0 && !busy && !self.commits.message.trim().is_empty();
                let text = match (job, wanted) {
                    (Some(Job::Commit), _) => "Committing…".into(),
                    (_, 0) => "Commit".into(),
                    _ => format!("Commit {}", count_of(wanted, kind)),
                };
                let button = match ready {
                    true => main_button(&text, theme.accent, theme),
                    false => egui::Button::new(text),
                };
                let button = ui.add_enabled_ui(ready, |ui| wide_button(ui, button));
                commit = button.inner.clicked();
                if let Some(error) = &self.commits.error {
                    ui.label(RichText::new(error).color(theme.error));
                }
            });
        if total == 0 {
            note(ui, "Nothing changed", theme);
        }
        ui.add_space(4.0);

        let mut flip = None;
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, total, |ui, shown| {
                for file in &status.files[shown] {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let painter = ui.painter();
                    mark(painter, rect, &response, false, theme);
                    let ticked = !self.commits.left_out.contains(&file.name);
                    let centre = rect.left_center() + vec2(23.0, 0.0);
                    let square = egui::Rect::from_center_size(centre, vec2(15.0, 15.0));
                    tick_box(painter, square, ticked, theme);
                    let (word, color) = match file.kind {
                        Kind::New => ("new", theme.added),
                        Kind::Changed => ("changed", theme.changed),
                        Kind::Deleted => ("deleted", theme.error),
                        Kind::Conflict => ("conflict", theme.warning),
                    };
                    let end = rect.right_center() - vec2(16.0, 0.0);
                    let look = Look(11.5, NORMAL, color);
                    let kind = write(painter, end, Align2::RIGHT_CENTER, word, look);
                    let end = kind.left() - 8.0;
                    let (parent, name) = split_name(&file.name);
                    let color = if ticked { theme.text } else { theme.dim };
                    let look = Look(13.0, NORMAL, color);
                    let at = rect.left_center() + vec2(38.0, 0.0);
                    let name = write_in(painter, at, Align2::LEFT_CENTER, name, look, end - at.x);
                    let at = egui::pos2(name.right() + 7.0, rect.center().y);
                    if end - at.x > 24.0 {
                        let look = Look(11.5, NORMAL, theme.faint);
                        write_in(painter, at, Align2::LEFT_CENTER, parent, look, end - at.x);
                    }
                    if response.clicked() {
                        let at = response.interact_pointer_pos();
                        if at.is_some_and(|at| at.x < rect.left() + 35.0) {
                            flip = Some(file.name.clone());
                        } else if !file.name.ends_with('/') {
                            open = Some((file.name.clone(), file.kind));
                        }
                    }
                    response.with_hint(&file.name);
                }
            });
        if let Some(name) = flip
            && !self.commits.left_out.remove(&name)
        {
            self.commits.left_out.insert(name);
        }
        if let (Some((name, kind)), Some(workspace)) = (open, &self.workspace) {
            let path = workspace.root.join(name);
            match kind {
                Kind::Changed | Kind::Deleted => {
                    self.compare_file(&path, kind == Kind::Deleted);
                }
                // There is no single old version to put beside these.
                Kind::New | Kind::Conflict => {
                    self.open_file(&path);
                }
            }
        }
        if commit {
            self.commit();
        }
        match press {
            Some(Command::Pull) => self.pull(),
            Some(Command::Push) => self.push(),
            Some(_) => self.pick_branch(),
            None => {}
        }
    }

    // ---- One change ----

    /// Goes to the next change in this file, and shows what it was before.
    pub(super) fn next_change(&mut self) {
        let Some(tab) = self.tab() else { return };
        let line = tab.document.line_of(tab.document.primary().head);
        let last = tab.document.line_count() - 1;
        let starts = tab.changes.marks.iter().map(|it| it.new.start.min(last));
        let starts: Vec<usize> = starts.collect();
        let next = starts.iter().find(|start| **start > line);
        let Some(next) = next.or(starts.first()).copied() else {
            return self.inform("Nothing changed here since the last commit");
        };
        self.remember_place();
        self.go_to(next, 0, 0);
        self.show_change();
    }

    pub(super) fn show_change(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let line = tab.document.line_of(tab.document.primary().head);
        if tab.changes.at_line(&tab.document, line).is_some() {
            tab.shown_change = Some((line, tab.document.revision));
        } else {
            self.inform("This line is the same as in the last commit");
        }
    }

    /// Puts back the old text of the change at the cursor, or of the one that is shown.
    pub fn undo_change(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let here = tab.document.line_of(tab.document.primary().head);
        let shown = tab.shown_change.take();
        let line = shown
            .filter(|(_, revision)| *revision == tab.document.revision)
            .map_or(here, |(line, _)| line);
        let Some(hunk) = tab.changes.at_line(&tab.document, line).cloned() else {
            return self.inform("This line is the same as in the last commit");
        };
        tab.changes.put_back(&mut tab.document, &hunk);
        tab.reveal(Reveal::Nearest);
        self.focus_editor = true;
        self.inform("Put back the text from the last commit");
    }

    /// The old text of a change, beside its mark.
    pub fn change_box(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let (Some((line, _)), Some(spot)) = (tab.shown_change, tab.change_spot) else {
            return;
        };
        let Some(hunk) = tab.changes.at_line(&tab.document, line) else {
            return;
        };
        let old = tab.changes.old_lines(hunk);
        let (title, button) = match hunk.change {
            Change::Added => ("These lines are new", "Remove them"),
            Change::Changed => ("In the last commit", "Put this back"),
            Change::Deleted => ("Deleted since the last commit", "Put this back"),
        };
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let font = FontId::monospace(self.size);
        let row = ui.fonts_mut(|fonts| fonts.row_height(&font)) + 2.0;
        let width = 620.0f32.min(screen.width() - 40.0);
        let text_height = (row * old.len() as f32).min(260.0);
        let mut put_back = false;
        let mut close = false;
        Area::new(Id::unique("change"))
            .order(Order::Foreground)
            .fixed_pos(beside(spot, vec2(width, text_height + 70.0), screen))
            .constrain(false)
            .show(&ctx, |ui| {
                glass::popup(theme).show(ui, |ui| {
                    ui.set_width(width);
                    // As high as the button, so that all of it is in one line.
                    ui.spacing_mut().interact_size.y = 27.0;
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(widgets::words(title, Look(13.0, BOLD, theme.text)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let cross = icons::CROSS;
                            close = widgets::icon_button(ui, cross, "Close (Esc)", false, theme)
                                .clicked();
                            put_back = ui.button(button).clicked();
                        });
                    });
                    if old.is_empty() {
                        return;
                    }
                    Frame::new()
                        .fill(theme.well)
                        .corner_radius(8)
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ScrollArea::both()
                                .max_height(text_height)
                                .auto_shrink([false, true])
                                .show_rows(ui, row - 2.0, old.len(), |ui, shown| {
                                    for line in &old[shown] {
                                        let line = line.replace('\t', "    ");
                                        let line: String = line.chars().take(1_000).collect();
                                        let text = RichText::new(line).font(font.clone());
                                        ui.add(egui::Label::new(text).extend());
                                    }
                                });
                        });
                });
            });
        if put_back {
            self.undo_change();
        } else if close {
            self.close_change();
        }
    }

    /// Returns whether one was open.
    pub(super) fn close_change(&mut self) -> bool {
        self.focus_editor = true;
        let tab = self.tabs.get_mut(self.active);
        tab.is_some_and(|tab| tab.shown_change.take().is_some() && tab.change_spot.is_some())
    }
}

/// The folder that an entry is in, and its own name. A folder's name keeps its slash.
fn split_name(path: &str) -> (&str, &str) {
    let end = path.strip_suffix('/').unwrap_or(path);
    match end.rfind('/') {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// What to call these when counting them.
fn what<'a>(mut files: impl Iterator<Item = &'a git::ChangedFile>) -> &'static str {
    match files.any(|file| file.name.ends_with('/')) {
        true => "item",
        false => "file",
    }
}

fn tick_box(painter: &egui::Painter, square: egui::Rect, ticked: bool, theme: &Theme) {
    let fill = if ticked { theme.border } else { theme.well };
    let line = egui::Stroke::new(1.0, if ticked { theme.dim } else { theme.faint });
    painter.rect(square, 4.5, fill, line, egui::StrokeKind::Inside);
    if ticked {
        icons::CHECK.paint(painter, square.center(), 12.0, theme.text);
    }
}

pub fn count_of(number: usize, name: &str) -> String {
    match number {
        1 => format!("1 {name}"),
        _ => format!("{number} {name}s"),
    }
}
