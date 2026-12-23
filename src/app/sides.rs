//! Two files side by side. The active one has the keyboard, and commands are for that one.

use eframe::egui::{
    Align2, CentralPanel, Frame, Id, Margin, Panel, Rect, Sense, Stroke, UiBuilder, vec2,
};

use super::*;
use crate::{
    icons, menus,
    panels::{GAP, page},
    view::{self, Look},
    widgets::{self, MEDIUM},
};

/// How high the name above a file is.
pub(super) const TITLE: f32 = 34.0;

/// What the side that isn't active shows.
pub struct Beside {
    /// The number of its tab.
    tab: u64,
    /// The active file is on the right.
    pub right_active: bool,
}

impl App {
    /// The editor that commands and typing are for.
    pub fn editor(&self) -> Id {
        if self.comparing.is_some() {
            return compare::comparison_id();
        }
        editor_id(self.beside.as_ref().is_some_and(|it| it.right_active))
    }

    /// The tab on the other side.
    pub fn other_side(&self) -> Option<usize> {
        let wanted = self.beside.as_ref()?.tab;
        let index = self.tabs.iter().position(|tab| tab.id == wanted)?;
        (index != self.active).then_some(index)
    }

    /// Choosing the file on the other side goes there, instead of showing it twice.
    pub(super) fn change_sides(&mut self, index: usize) {
        if self.other_side() == Some(index)
            && let Some(active) = self.tabs.get(self.active).map(|tab| tab.id)
            && let Some(beside) = &mut self.beside
        {
            beside.tab = active;
            beside.right_active = !beside.right_active;
        }
    }

    pub(super) fn toggle_sides(&mut self) {
        if self.beside.take().is_some() {
            return;
        }
        if self.tabs.len() < 2 {
            return self.inform("Open two files first, to see them side by side");
        }
        let next = (self.active + 1) % self.tabs.len();
        self.beside = Some(Beside {
            tab: self.tabs[next].id,
            right_active: false,
        });
        self.inform("Click a side, and then a tab or a file to show it there");
    }

    pub(super) fn go_to_other_side(&mut self) {
        match self.other_side() {
            Some(index) => self.activate(index),
            None => self.toggle_sides(),
        }
    }

    /// Opens a file next to the active one.
    pub fn open_beside(&mut self, path: &Path) {
        let before = self.tab().map(|tab| tab.id);
        if let Some(other) = self.other_side() {
            self.activate(other);
            self.open_file(path);
        } else if self.open_file(path)
            && let Some(tab) = before.filter(|id| self.tab().map(|tab| tab.id) != Some(*id))
            && self.tabs.iter().any(|one| one.id == tab)
        {
            self.beside = Some(Beside {
                tab,
                right_active: true,
            });
        }
    }

    pub(super) fn side_to_save(&self) -> Option<(PathBuf, bool)> {
        let other = self.other_side()?;
        let path = self.tabs[other].document.path.clone()?;
        Some((path, self.beside.as_ref()?.right_active))
    }

    pub(super) fn restore_side(&mut self, saved: Option<(PathBuf, bool)>) {
        let Some((path, right_active)) = saved else {
            return;
        };
        if let Some(index) = self.tab_of(&path).filter(|index| *index != self.active) {
            let tab = self.tabs[index].id;
            self.beside = Some(Beside { tab, right_active });
        }
    }

    // ---- Drawing ----

    pub fn editors(&mut self, ui: &mut Ui, theme: &Theme) {
        let frame = Frame::new();
        let other = self.other_side();
        if other.is_none() {
            self.beside = None;
        }
        let (Some(other), Some(beside)) = (other, &self.beside) else {
            CentralPanel::default().frame(frame).show(ui, |ui| {
                self.one_editor(ui, self.active, false, theme);
            });
            return;
        };
        let (left, right) = match beside.right_active {
            true => (other, self.active),
            false => (self.active, other),
        };
        let width = ui.available_width();
        let most = (width - 140.0).max(140.0);
        Panel::right("right_side")
            .resizable(true)
            .default_size((width / 2.0).floor())
            .size_range(140.0..=most)
            .show_separator_line(false)
            .frame(frame.inner_margin(Margin {
                left: GAP as i8,
                ..Margin::ZERO
            }))
            .show(ui, |ui| self.one_side(ui, right, true, theme));
        CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| self.one_side(ui, left, false, theme));
        // Pressing on the other side makes it the active one. The press itself has already
        // put the cursor in the right place.
        let pressed =
            ui.input(|input| input.pointer.primary_pressed() || input.pointer.secondary_pressed());
        let id = editor_id(self.beside.as_ref().is_some_and(|it| !it.right_active));
        let there = ui.ctx().read_response(id);
        if pressed && there.is_some_and(|response| response.contains_pointer()) {
            self.activate(other);
        }
    }

    /// A side with a title, as the tabs don't tell which file is where.
    fn one_side(&mut self, ui: &mut Ui, index: usize, right: bool, theme: &Theme) {
        ui.spacing_mut().item_spacing.y = 0.0;
        page(ui.painter(), ui.available_rect_before_wrap(), theme);
        let size = vec2(ui.available_width(), TITLE);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let active = index == self.active;
        let name = self.tabs[index].title();
        let painter = ui.painter();
        let (icon, color) = icons::of_file(&name);
        let color = theme.ansi[color].gamma_multiply(if active { 1.0 } else { 0.7 });
        icon.paint(painter, rect.left_center() + vec2(20.0, 0.0), 15.0, color);
        let color = if active { theme.text } else { theme.dim };
        let at = rect.left_center() + vec2(34.0, 0.0);
        let look = widgets::Look(13.0, MEDIUM, color);
        let room = rect.width() - 70.0;
        widgets::write_in(painter, at, Align2::LEFT_CENTER, &name, look, room);
        let line = Stroke::new(1.0, theme.line);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, line);
        if active {
            // Commands and typing are for this side.
            let line = Stroke::new(1.5, theme.accent);
            painter.hline(at.x..=at.x + 22.0, rect.bottom() - 1.0, line);
        }
        let cross = Rect::from_center_size(rect.right_center() - vec2(19.0, 0.0), vec2(20.0, 20.0));
        let over = response.interact_pointer_pos().or(response.hover_pos());
        let on_cross = over.is_some_and(|at| cross.contains(at));
        widgets::cross(painter, cross, on_cross, theme);
        let clicked = response.clicked();
        let area = ui.available_rect_before_wrap();
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            self.one_editor(ui, index, right, theme);
        });
        if clicked && on_cross {
            // The file stays open as a tab. Only its side goes.
            if active && let Some(other) = self.other_side() {
                self.activate(other);
            }
            self.beside = None;
            self.focus_editor = true;
        } else if clicked && !active {
            self.activate(index);
        }
    }

    fn one_editor(&mut self, ui: &mut Ui, index: usize, right: bool, theme: &Theme) {
        let nothing = Matches::default();
        let active = index == self.active;
        // The list of suggestions has the screen to itself.
        let about = match (&self.hover, &self.suggestions) {
            (Some(hover), None) if active && self.fixes.is_none() => hover.pieces.as_slice(),
            _ => &[],
        };
        let look = Look {
            id: editor_id(right),
            matches: if active { &self.matches } else { &nothing },
            about,
            theme,
            size: self.size,
            wrap: self.settings.wrap,
            has_page: self.beside.is_some(),
        };
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        let response = view::show(ui, tab, &look);
        if let Some(command) = menus::for_text(&response, theme) {
            let ctx = ui.ctx().clone();
            self.run(command, &ctx);
        }
    }
}
