//! What changed since the last commit: the list of files in the sidebar, and the old text
//! of one change.

use std::sync::mpsc::Receiver;

use eframe::egui::{
    Align2, Area, Color32, FontId, Frame, Id, Margin, Order, RichText, ScrollArea, Sense, TextEdit,
    vec2,
};

use super::*;
use crate::{
    git::{self, Change, Kind, Status as Repository},
    panels::{ROW, beside, popup_frame},
};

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
    committing: Option<(String, Receiver<Result<(), String>>)>,
    pub error: Option<String>,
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
        let committed = commits.committing.take().and_then(|(count, receiver)| {
            let mut receiver = Some(receiver);
            let result = git::finished(&mut receiver);
            commits.committing = receiver.map(|receiver| (count.clone(), receiver));
            Some((count, result?))
        });
        match committed {
            Some((count, Some(Ok(())))) => {
                self.commits.message.clear();
                self.commits.left_out.clear();
                for tab in &mut self.tabs {
                    tab.changes.refresh();
                }
                self.inform(format!("Committed {count}"));
                self.commits.outdated = true;
            }
            Some((_, failed)) => {
                let reason = failed.and_then(Result::err);
                self.commits.error = Some(reason.unwrap_or_else(|| "Git didn't answer".into()));
                self.commits.outdated = true;
            }
            None => {}
        }
        let open = self.sidebar == Some(Sidebar::Git);
        let commits = &mut self.commits;
        let wanted = commits.outdated || commits.status.is_none();
        if let Some(workspace) = self.workspace.as_ref().filter(|_| open && wanted)
            && commits.asking.is_none()
            && commits.committing.is_none()
        {
            commits.outdated = false;
            let root = workspace.root.clone();
            commits.asking = Some(git::in_background(&self.wake, move || git::status(&root)));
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
        if files.is_empty() || message.is_empty() || self.commits.committing.is_some() {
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
        let work = move || git::commit(&root, &files, &message);
        self.commits.committing = Some((count, git::in_background(&self.wake, work)));
    }

    pub fn git_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        let note = |ui: &mut Ui, text: &str| {
            Frame::new()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| ui.label(RichText::new(text).color(theme.dim)));
        };
        let status = match (&self.workspace, &self.commits.status) {
            (None, _) => return note(ui, "Open a folder to see what changed in it"),
            (_, None) => return note(ui, "Looking for changes…"),
            (_, Some(Err(reason))) => return note(ui, reason),
            (_, Some(Ok(status))) => status,
        };
        let total = status.files.len();
        let left_out = &self.commits.left_out;
        let is_wanted = |it: &&git::ChangedFile| !left_out.contains(&it.name);
        let wanted = status.files.iter().filter(is_wanted).count();
        let kind = what(status.files.iter().filter(is_wanted));
        let busy = self.commits.committing.is_some();
        let mut commit = false;
        Frame::new()
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(format!("On {}", status.branch)).color(theme.dim));
                ui.add(
                    TextEdit::multiline(&mut self.commits.message)
                        .id(Id::unique("commit_message"))
                        .hint_text("What did you change?")
                        .margin(vec2(8.0, 5.0))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                let ready = wanted > 0 && !busy && !self.commits.message.trim().is_empty();
                let text = match (busy, wanted) {
                    (true, _) => "Committing…".into(),
                    (false, 0) => "Commit".into(),
                    (false, _) => format!("Commit {}", count_of(wanted, kind)),
                };
                commit = ui.add_enabled(ready, egui::Button::new(text)).clicked();
                if let Some(error) = &self.commits.error {
                    ui.label(RichText::new(error).color(theme.error));
                }
                if total == 0 {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Nothing changed").color(theme.dim));
                }
            });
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
                    if response.hovered() {
                        ui.painter().rect_filled(rect, 0.0, theme.current_line);
                    }
                    let ticked = !self.commits.left_out.contains(&file.name);
                    let centre = rect.left_center() + vec2(18.0, 0.0);
                    let square = egui::Rect::from_center_size(centre, vec2(13.0, 13.0));
                    tick_box(ui, square, ticked, theme);
                    let (word, color) = match file.kind {
                        Kind::New => ("new", theme.added),
                        Kind::Changed => ("changed", theme.changed),
                        Kind::Deleted => ("deleted", theme.error),
                        Kind::Conflict => ("conflict", theme.warning),
                    };
                    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let kind = clip.text(
                        rect.right_center() - vec2(10.0, 0.0),
                        Align2::RIGHT_CENTER,
                        word,
                        FontId::proportional(11.5),
                        color,
                    );
                    let room = rect.with_max_x(kind.left() - 8.0);
                    let clip = clip.with_clip_rect(room.intersect(clip.clip_rect()));
                    let (parent, name) = split_name(&file.name);
                    let name = clip.text(
                        rect.left_center() + vec2(32.0, 0.0),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(13.0),
                        if ticked { theme.text } else { theme.dim },
                    );
                    clip.text(
                        egui::pos2(name.right() + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        parent,
                        FontId::proportional(11.5),
                        theme.faint,
                    );
                    if response.clicked() {
                        let at = response.interact_pointer_pos();
                        if at.is_some_and(|at| at.x < rect.left() + 30.0) {
                            flip = Some(file.name.clone());
                        } else if file.kind != Kind::Deleted && !file.name.ends_with('/') {
                            open = Some(file.name.clone());
                        }
                    }
                    response.on_hover_text(&file.name);
                }
            });
        if let Some(name) = flip
            && !self.commits.left_out.remove(&name)
        {
            self.commits.left_out.insert(name);
        }
        if let (Some(name), Some(workspace)) = (open, &self.workspace) {
            let path = workspace.root.join(name);
            self.open_file(&path);
        }
        if commit {
            self.commit();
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
                popup_frame(theme).show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).color(theme.dim));
                        put_back = ui.button(button).clicked();
                        close = ui.button("Close").clicked();
                    });
                    if old.is_empty() {
                        return;
                    }
                    Frame::new()
                        .fill(theme.editor)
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

fn tick_box(ui: &Ui, square: egui::Rect, ticked: bool, theme: &Theme) {
    let painter = ui.painter();
    let fill = if ticked {
        theme.accent
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(square, 3.0, fill);
    let border = egui::Stroke::new(1.0, if ticked { theme.accent } else { theme.faint });
    painter.rect_stroke(square, 3.0, border, egui::StrokeKind::Inside);
    if ticked {
        let points = [(-3.0, 0.0), (-1.0, 2.5), (3.5, -2.5)];
        let points = points.map(|(x, y)| square.center() + vec2(x, y));
        painter.line(points.to_vec(), egui::Stroke::new(1.6, theme.panel));
    }
}

pub fn count_of(number: usize, name: &str) -> String {
    match number {
        1 => format!("1 {name}"),
        _ => format!("{number} {name}s"),
    }
}
