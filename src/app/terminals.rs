//! The panel at the bottom that holds the terminals, with a tab for each.

use eframe::egui::{
    Align, Align2, Frame, Id, Layout, Margin, Panel, Rect, ScrollArea, Sense, Vec2, vec2,
};

use super::*;
use crate::{
    document::Selection,
    glass, icons,
    screen::{self, Wanted, terminal_id},
    terminal::{Program, Size, Terminal},
    widgets::{self, Look, NORMAL, hint, icon_button, lay_out, write},
};
use std::time::{Duration, Instant};

const HEADER: f32 = 38.0;

pub struct Terminals {
    pub list: Vec<Terminal>,
    pub active: usize,
    pub open: bool,
    /// What new ones run.
    pub program: Program,
    /// Finds Claude Code. Tests use something else.
    pub find_claude: fn() -> Option<PathBuf>,
    /// A new one starts in the next frame.
    wanted: bool,
    /// What it runs, if not the usual program.
    other: Option<Program>,
    /// A command for the new one, and the folder to run it in.
    to_run: Option<(String, PathBuf)>,
    take_focus: bool,
    /// Where the cursor was in the code when a command was run from the terminal.
    pub left_from: Option<(usize, Option<Selection>)>,
    /// When to look for files that a command changed.
    look_at: Option<Instant>,
    looked: Option<Instant>,
}

impl Default for Terminals {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            active: 0,
            open: false,
            program: Program::usual(),
            find_claude: crate::tools::claude_code,
            wanted: false,
            other: None,
            to_run: None,
            take_focus: false,
            left_from: None,
            look_at: None,
            looked: None,
        }
    }
}

impl App {
    pub(super) fn toggle_terminal(&mut self, ctx: &Context) {
        let focused = ctx.memory(|memory| memory.has_focus(terminal_id()));
        if self.terminals.open && focused {
            self.hide_terminals();
        } else if self.terminals.list.is_empty() {
            self.new_terminal();
        } else {
            self.terminals.open = true;
            self.terminals.take_focus = true;
        }
    }

    fn hide_terminals(&mut self) {
        self.terminals.open = false;
        self.focus_editor = true;
    }

    /// The shell starts once the panel is drawn, because it has to know its size.
    pub(super) fn new_terminal(&mut self) {
        self.terminals.wanted = true;
        self.terminals.other = None;
        self.terminals.open = true;
    }

    /// Claude Code is a program of its own. The user signs in there with their Claude plan,
    /// and Raiju never sees that.
    pub(super) fn open_claude_code(&mut self) {
        let folder = self.terminal_folder();
        let mut list = self.terminals.list.iter();
        let open =
            |one: &Terminal| one.program.is_agent && one.ended.is_none() && one.folder == folder;
        if let Some(index) = list.position(open) {
            self.show_terminal(index);
        } else if let Some(path) = (self.terminals.find_claude)() {
            let mut program = Program::new("Claude Code", &path, &[]);
            program.is_agent = true;
            self.new_terminal();
            self.terminals.to_run = None;
            self.terminals.other = Some(program);
        } else {
            return self.fail(
                "Claude Code isn't installed. Get it at https://code.claude.com/docs/en/setup",
            );
        }
        if !self.unsaved().is_empty() {
            self.inform("Claude Code only sees saved files, and you have unsaved changes");
        }
    }

    /// Runs a command in a fresh terminal, which replaces the last one that was made for
    /// this. One that the user typed something in is left alone.
    pub(super) fn run_in_terminal(&mut self, command: String, folder: PathBuf) {
        let last = self.terminals.list.iter().position(|one| one.for_project);
        if let Some(index) = last {
            self.close_terminal(index);
        }
        self.terminals.to_run = Some((command, folder));
        self.new_terminal();
    }

    fn start_wanted(&mut self, size: Size) {
        if !std::mem::take(&mut self.terminals.wanted) {
            return;
        }
        let to_run = self.terminals.to_run.take();
        let other = self.terminals.other.take();
        let program = other.unwrap_or_else(|| self.terminals.program.clone());
        // The first number that is free again.
        let same = self.terminals.list.iter();
        let same = same.filter(|one| one.program.name == program.name);
        let taken: Vec<usize> = same.map(|one| one.number).collect();
        let number = (1..).find(|number| !taken.contains(number)).unwrap_or(1);
        let folder = match &to_run {
            Some((_, folder)) => folder.clone(),
            None => self.terminal_folder(),
        };
        if let Some(mut terminal) = self.start_terminal(program, number, size, &folder) {
            let last = self.terminals.list.len();
            if let Some((command, _)) = &to_run {
                terminal.run(command);
            }
            self.terminals.list.push(terminal);
            self.show_terminal(last);
            // After a run, the keyboard stays with the code.
            self.terminals.take_focus = to_run.is_none();
        } else if self.terminals.list.is_empty() {
            self.hide_terminals();
        }
    }

    fn start_terminal(
        &mut self,
        program: Program,
        number: usize,
        size: Size,
        folder: &Path,
    ) -> Option<Terminal> {
        match Terminal::start(program, number, folder, size, self.wake.clone()) {
            Ok(terminal) => Some(terminal),
            Err(error) => {
                self.fail(format!("Can't start a terminal: {error}"));
                None
            }
        }
    }

    /// The open folder, or else the one the active file is in.
    fn terminal_folder(&self) -> PathBuf {
        let open = self.workspace.as_ref().map(|space| space.root.clone());
        let file = || Some(self.tab()?.document.path.as_ref()?.parent()?.to_path_buf());
        let home = || {
            let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
            home.map(PathBuf::from)
        };
        open.or_else(file)
            .filter(|folder| folder.is_dir())
            .or_else(home)
            .unwrap_or_default()
    }

    fn show_terminal(&mut self, index: usize) {
        self.terminals.active = index;
        self.terminals.open = true;
        self.terminals.take_focus = true;
    }

    pub(super) fn close_terminal(&mut self, index: usize) {
        if index >= self.terminals.list.len() {
            return;
        }
        self.terminals.list.remove(index);
        if index < self.terminals.active {
            self.terminals.active -= 1;
        }
        let last = self.terminals.list.len().checked_sub(1);
        match last {
            Some(last) => self.terminals.active = self.terminals.active.min(last),
            None => self.hide_terminals(),
        }
    }

    pub(super) fn update_terminals(&mut self, ctx: &Context) {
        let theme = self.theme();
        let mut wrote = false;
        for terminal in &mut self.terminals.list {
            wrote |= terminal.update(ctx, theme);
        }
        self.look_for_changes(wrote, ctx);
        while let Some(index) = self.terminals.list.iter().position(|one| one.finished) {
            self.close_terminal(index);
        }
    }

    /// Commands change files. Look once their output pauses, and not too often, because a
    /// program may write all day.
    fn look_for_changes(&mut self, wrote: bool, ctx: &Context) {
        let now = Instant::now();
        let terminals = &mut self.terminals;
        if wrote {
            let pause = now + Duration::from_millis(400);
            let rested = terminals.looked.map(|last| last + Duration::from_secs(2));
            terminals.look_at = Some(rested.map_or(pause, |rested| rested.max(pause)));
        }
        let Some(look_at) = terminals.look_at else {
            return;
        };
        if now < look_at {
            ctx.request_repaint_after(look_at - now);
            return;
        }
        terminals.look_at = None;
        terminals.looked = Some(now);
        self.check_disk();
    }

    /// The active file, and the cursor in it.
    pub(super) fn place(&self) -> (usize, Option<Selection>) {
        let cursor = self.tab().map(|tab| tab.document.primary());
        (self.active, cursor)
    }

    /// `free` means that the keyboard would go to the editor. It goes back to the terminal
    /// instead if a command that ran from there didn't move to another place in the code.
    pub(super) fn terminal_wants_focus(&mut self, free: bool) -> bool {
        let left_from = self.terminals.left_from.take();
        let back = free && left_from == Some(self.place());
        (std::mem::take(&mut self.terminals.take_focus) || back) && self.terminals.open
    }

    // ---- Drawing ----

    pub fn terminal_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        if !self.terminals.open {
            return;
        }
        let tallest = (ui.available_height() - 120.0).max(120.0);
        Panel::bottom("terminal")
            .resizable(true)
            .default_size(280.0f32.min(tallest))
            .size_range(110.0..=tallest)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                top: 8,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                let glass = glass::panel(theme).inner_margin(Margin {
                    left: 0,
                    right: 2,
                    top: 0,
                    bottom: 8,
                });
                glass.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    // Without this, the panel would shrink to fit its header.
                    ui.set_min_height(ui.available_height());
                    let font = (self.size * 0.93).round();
                    let mut area = ui.available_rect_before_wrap();
                    area.min.y += HEADER;
                    let size = screen::size_in(ui, area, font);
                    self.start_wanted(size);
                    self.terminal_header(ui, theme);
                    let folder = self.workspace.as_ref().map(|space| space.root.clone());
                    let Some(terminal) = self.terminals.list.get_mut(self.terminals.active) else {
                        return;
                    };
                    if let Some(reason) = &terminal.ended {
                        ended(ui, reason, theme);
                    }
                    let mut folders = vec![terminal.folder.clone()];
                    folders.extend(folder);
                    match screen::show(ui, terminal, theme, font, &folders) {
                        Some(Wanted::Open { path, line, column }) => {
                            self.open_at(&path, line, column, 0);
                        }
                        Some(Wanted::Restart) => self.restart_terminal(size),
                        None => {}
                    }
                })
            });
    }

    fn restart_terminal(&mut self, size: Size) {
        let index = self.terminals.active;
        let old = &self.terminals.list[index];
        let (program, number) = (old.program.clone(), old.number);
        let folder = self.terminal_folder();
        if let Some(terminal) = self.start_terminal(program, number, size, &folder) {
            self.terminals.list[index] = terminal;
        }
    }

    fn terminal_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut action = None;
        let (header, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::hover());
        let layout = Layout::right_to_left(Align::Center);
        let inside = header.shrink2(vec2(7.0, 5.0));
        let builder = egui::UiBuilder::new().max_rect(inside).layout(layout);
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let hide = hint("Hide", Command::ToggleTerminal);
            if icon_button(ui, icons::NEXT, &hide, false, theme).clicked() {
                action = Some(Action::Hide);
            }
            let new = hint("New terminal", Command::NewTerminal);
            if icon_button(ui, icons::PLUS, &new, false, theme).clicked() {
                action = Some(Action::New);
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // The wheel moves the tabs sideways.
                ui.style_mut().always_scroll_the_only_direction = true;
                ScrollArea::horizontal()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.horizontal_centered(|ui| {
                            for (index, terminal) in self.terminals.list.iter().enumerate() {
                                let active = index == self.terminals.active;
                                action = tab(ui, terminal, index, active, theme).or(action.take());
                            }
                        });
                    });
            });
        });
        match action {
            Some(Action::Hide) => self.hide_terminals(),
            Some(Action::New) => self.new_terminal(),
            Some(Action::Show(index)) => self.show_terminal(index),
            Some(Action::Close(index)) => {
                self.close_terminal(index);
                self.terminals.take_focus = self.terminals.open;
            }
            None => {}
        }
    }
}

enum Action {
    Hide,
    New,
    Show(usize),
    Close(usize),
}

/// A pill with a small prompt sign, the name, and a cross while the pointer is on it.
fn tab(
    ui: &mut Ui,
    terminal: &Terminal,
    index: usize,
    active: bool,
    theme: &Theme,
) -> Option<Action> {
    let color = if active { theme.text } else { theme.dim };
    let look = Look(12.5, NORMAL, color);
    let title = lay_out(ui.painter(), &terminal.name(), look, 190.0);
    let size = vec2(title.size().x + 62.0, ui.available_height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    widgets::back(ui, rect, &response, active, theme);
    let painter = ui.painter();
    let prompt = match (&terminal.ended, active) {
        (Some(_), _) => theme.error,
        (None, true) => theme.accent,
        (None, false) => theme.dim,
    };
    let icon = match terminal.program.is_agent {
        true => icons::SPARK,
        false => icons::PROMPT,
    };
    icon.paint(painter, rect.left_center() + vec2(18.0, 0.0), 14.0, prompt);
    let place = rect.left_center() + vec2(31.0, -title.size().y / 2.0);
    painter.galley(place, title, color);

    let cross = Rect::from_center_size(rect.right_center() - vec2(15.0, 0.0), vec2(18.0, 18.0));
    let on_cross = response
        .interact_pointer_pos()
        .or(response.hover_pos())
        .is_some_and(|pointer| cross.contains(pointer));
    if response.hovered() || active {
        widgets::cross(painter, cross, on_cross, theme);
    }
    if response.middle_clicked() || (response.clicked() && on_cross) {
        Some(Action::Close(index))
    } else if response.clicked() {
        Some(Action::Show(index))
    } else {
        None
    }
}

/// A line above the last output, saying that there won't be more.
fn ended(ui: &mut Ui, reason: &str, theme: &Theme) {
    Panel::bottom(Id::unique("terminal_ended"))
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin::symmetric(14, 8)))
        .show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            let painter = ui.painter();
            let look = Look(12.5, NORMAL, theme.error);
            let first = write(
                painter,
                rect.left_center(),
                Align2::LEFT_CENTER,
                reason,
                look,
            );
            let at = first.right_center() + vec2(12.0, 0.0);
            let look = Look(12.5, NORMAL, theme.dim);
            write(
                painter,
                at,
                Align2::LEFT_CENTER,
                "Press Enter to start again",
                look,
            );
        });
}
