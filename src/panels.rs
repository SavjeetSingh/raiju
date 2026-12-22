//! Everything around the text: tabs, sidebar, search bar, pop-ups and status bar.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Align2, CentralPanel, Color32, CornerRadius, FontId, Frame, Id, Key, Layout,
    Margin, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2,
};

use crate::{
    app::{
        Answer, App, PickerAction, Question, Sidebar, Tree,
        files::{What, name_of},
    },
    code_help::Status,
    commands::{self, Command},
    complete::Item,
    document::{Place, Problem},
    glass,
    theme::Theme,
    view,
    workspace::{Found, SearchOptions, read_folder},
};

pub const ROW: f32 = 24.0;

/// How round the page with the text is.
pub const PAGE_CORNER: f32 = 12.0;

/// The rounded shape that marks a row in a list.
pub fn row_pill(row: Rect) -> Rect {
    row.shrink2(vec2(6.0, 0.5))
}

/// The space between the page and the edge of the window.
pub const GAP: f32 = 8.0;

fn gap(panel: Panel, ui: &mut Ui) {
    let panel = panel.exact_size(GAP).resizable(false);
    panel
        .show_separator_line(false)
        .frame(Frame::new())
        .show(ui, |_| {});
}

/// Keeps words readable when something bright is behind the window. It starts from nothing,
/// because Windows draws the title bar above it.
fn calm(ui: &Ui, theme: &Theme) {
    let whole = ui.max_rect();
    let middle = whole.top() + 44.0;
    let mut mesh = egui::Mesh::default();
    for (y, color) in [
        (whole.top(), Color32::TRANSPARENT),
        (middle, theme.calm),
        (whole.bottom(), theme.calm),
    ] {
        mesh.colored_vertex(egui::pos2(whole.left(), y), color);
        mesh.colored_vertex(egui::pos2(whole.right(), y), color);
    }
    for corner in [0, 2] {
        mesh.add_triangle(corner, corner + 1, corner + 2);
        mesh.add_triangle(corner + 1, corner + 2, corner + 3);
    }
    ui.painter().add(mesh);
}

impl App {
    pub fn draw(&mut self, ui: &mut Ui) {
        let theme = self.theme();
        if self.see_through {
            calm(ui, theme);
        }
        self.status_bar(ui, theme);
        if self.sidebar.is_some() {
            Panel::left("sidebar")
                .default_size(240.0)
                .size_range(150.0..=600.0)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(Margin {
                    left: 8,
                    right: 6,
                    top: 2,
                    bottom: 2,
                }))
                .show(ui, |ui| {
                    glass::panel(theme).show(ui, |ui| {
                        self.sidebar(ui, theme);
                        ui.set_min_height(ui.available_height());
                    })
                });
        }
        self.agent_panel(ui, theme);
        // The page floats, with the same space on both sides.
        if self.sidebar.is_none() {
            gap(Panel::left("left_gap"), ui);
        }
        if !self.agent.open {
            gap(Panel::right("right_gap"), ui);
        }
        self.terminal_panel(ui, theme);
        if !self.tabs.is_empty() {
            Panel::top("tabs")
                .exact_size(34.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new())
                .show(ui, |ui| self.tab_bar(ui, theme));
            if self.find.is_some() {
                Panel::top("find")
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(Frame::new().inner_margin(Margin::symmetric(10, 6)))
                    .show(ui, |ui| self.find_bar(ui, theme));
            }
        }
        if self.comparing.is_some() {
            self.comparison(ui, theme);
        } else if self.tabs.is_empty() {
            CentralPanel::default()
                .frame(Frame::new().fill(theme.page).corner_radius(PAGE_CORNER))
                .show(ui, |ui| self.welcome(ui, theme));
        } else {
            self.editors(ui, theme);
        }
        self.suggestions(ui, theme);
        self.fix_list(ui, theme);
        self.change_box(ui, theme);
        self.picker(ui, theme);
        self.name_box(ui, theme);
        self.options_window(ui, theme);
        self.question(ui, theme);
    }

    // ---- Tabs ----

    fn tab_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        self.run_buttons(ui, theme);
        let other = self.other_side();
        let mut activate = None;
        let mut close = None;
        ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.horizontal(|ui| {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        let active = index == self.active;
                        let color = if active { theme.text } else { theme.dim };
                        let font = FontId::proportional(13.0);
                        let title = ui.painter().layout_no_wrap(tab.title(), font, color);
                        let size = vec2(title.size().x + 48.0, 34.0);
                        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                        let cross = Rect::from_center_size(
                            rect.right_center() - vec2(17.0, 0.0),
                            vec2(18.0, 18.0),
                        );
                        let on_cross = response.hover_pos().is_some_and(|p| cross.contains(p));
                        let painter = ui.painter();
                        let pill = rect.shrink2(vec2(2.0, 4.0));
                        if active {
                            let edge = Stroke::new(1.0, theme.border);
                            let inside = egui::StrokeKind::Inside;
                            painter.rect(pill, 9.0, theme.raised, edge, inside);
                        } else if Some(index) == other || response.hovered() {
                            painter.rect_filled(pill, 9.0, theme.current_line);
                        }
                        let at =
                            egui::pos2(rect.left() + 14.0, rect.center().y - title.size().y / 2.0);
                        painter.galley(at, title, color);
                        if tab.document.is_dirty() && !on_cross {
                            painter.circle_filled(cross.center(), 3.0, theme.dim);
                        } else if response.hovered() || active {
                            draw_cross(ui, cross, theme, on_cross);
                        }
                        // The pointer may already be gone, as after a tap on a touch screen.
                        let hit_cross = response.clicked()
                            && response
                                .interact_pointer_pos()
                                .is_some_and(|p| cross.contains(p));
                        if response.middle_clicked() || hit_cross {
                            close = Some(index);
                        } else if response.clicked() {
                            activate = Some(index);
                        }
                        if active
                            && ui.memory(|m| m.data.get_temp(Id::unique("shown_tab")))
                                != Some(index)
                        {
                            response.scroll_to_me(None);
                            ui.memory_mut(|m| m.data.insert_temp(Id::unique("shown_tab"), index));
                        }
                        if let Some(path) = &tab.document.path {
                            response.on_hover_text(path.display().to_string());
                        }
                    }
                });
            });
        if let Some(index) = activate {
            self.activate(index);
        }
        if let Some(index) = close {
            self.close_tab(index);
        }
    }

    /// Runs or tests the project, at the right end of the tabs.
    fn run_buttons(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(runner) = self.runner() else { return };
        let buttons = [
            (Command::Test, "Test", runner.test.clone()),
            (Command::Run, "Run", runner.run.clone()),
        ];
        let mut run = None;
        Panel::right("run_buttons")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(112.0)
            .frame(Frame::new())
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    for (command, name, action) in buttons {
                        let Some(action) = action else { continue };
                        let keys = commands::keys_text(commands::entry(command));
                        let hint = format!("{action}   {keys}");
                        if quiet_button(ui, name, false, theme)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            run = Some(command);
                        }
                    }
                });
            });
        if let Some(command) = run {
            let ctx = ui.ctx().clone();
            self.run(command, &ctx);
        }
    }

    // ---- Sidebar ----

    fn sidebar(&mut self, ui: &mut Ui, theme: &Theme) {
        // Otherwise it would shrink to fit what it shows.
        ui.set_min_width(ui.available_width());
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.spacing_mut().button_padding.x = 7.0;
            ui.add_space(6.0);
            for (side, name) in [
                (Sidebar::Files, "Files"),
                (Sidebar::Search, "Search"),
                (Sidebar::Git, "Git"),
                (Sidebar::Problems, "Problems"),
            ] {
                let chosen = self.sidebar == Some(side);
                if quiet_button(ui, name, chosen, theme).clicked() {
                    self.sidebar = Some(side);
                    self.repository_changed();
                    self.search.take_focus = side == Sidebar::Search;
                }
            }
        });
        ui.add_space(7.0);
        match self.sidebar {
            Some(Sidebar::Search) => self.search_panel(ui, theme),
            Some(Sidebar::Git) => self.git_panel(ui, theme),
            Some(Sidebar::Problems) => self.problem_list(ui, theme),
            _ => self.file_tree(ui, theme),
        }
    }

    fn file_tree(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(workspace) = &self.workspace else {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(RichText::new("No folder open").color(theme.dim));
                ui.add_space(6.0);
                if ui.button("Open folder").clicked() {
                    let ctx = ui.ctx().clone();
                    self.run(Command::OpenFolder, &ctx);
                }
            });
            return;
        };
        let mut rows = Vec::new();
        self.tree.rows(&workspace.root, 0, &mut rows);
        let current = self.tab().and_then(|tab| tab.document.path.clone());
        let mut toggle = None;
        let mut open = None;
        let mut beside = None;
        let mut action = None;
        // Behind the rows, for a right-click on the space that is left.
        let root = workspace.root.clone();
        ui.interact(
            ui.available_rect_before_wrap(),
            Id::unique("empty_tree"),
            Sense::click(),
        )
        .context_menu(|ui| new_menu(ui, &root, &mut action));
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for (path, is_folder, depth) in &rows[shown] {
                    let width = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    let selected = current.as_ref() == Some(path);
                    if selected || response.hovered() {
                        let fill = if selected {
                            theme.raised
                        } else {
                            theme.current_line
                        };
                        ui.painter().rect_filled(row_pill(rect), 7.0, fill);
                    }
                    let left = rect.left() + 14.0 + *depth as f32 * 14.0;
                    for level in 0..*depth {
                        let x = rect.left() + 17.0 + level as f32 * 14.0;
                        let line = Stroke::new(1.0, theme.border);
                        ui.painter().vline(x.round() + 0.5, rect.y_range(), line);
                    }
                    if *is_folder {
                        let centre = egui::pos2(left + 3.0, rect.center().y);
                        draw_arrow(ui, centre, self.tree.expanded.contains(path), theme.dim);
                    }
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let color = if *is_folder || selected {
                        theme.text
                    } else {
                        theme.dim
                    };
                    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    clip.text(
                        egui::pos2(left + 14.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(13.0),
                        color,
                    );
                    if response.clicked() {
                        if *is_folder {
                            toggle = Some(path.clone());
                        } else {
                            open = Some(path.clone());
                        }
                    }
                    response.context_menu(|ui| {
                        let folder = if *is_folder {
                            Some(path.as_path())
                        } else {
                            path.parent()
                        };
                        if let Some(folder) = folder {
                            new_menu(ui, folder, &mut action);
                            ui.separator();
                        }
                        if !*is_folder && ui.button("Open to the side").clicked() {
                            beside = Some(path.clone());
                            ui.close();
                        }
                        if ui.button("Rename…").clicked() {
                            action = Some(TreeAction::Name(What::Rename(path.clone())));
                            ui.close();
                        }
                        if ui.button("Delete…").clicked() {
                            action = Some(TreeAction::Delete(path.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Copy path").clicked() {
                            ui.ctx().copy_text(path.display().to_string());
                            ui.close();
                        }
                        if ui.button("Show in file manager").clicked() {
                            show_in_file_manager(path);
                            ui.close();
                        }
                    });
                }
            });
        if let Some(path) = toggle
            && !self.tree.expanded.remove(&path)
        {
            self.tree.expanded.insert(path);
        }
        if let Some(path) = open {
            self.open_file(&path);
        }
        if let Some(path) = beside {
            self.open_beside(&path);
        }
        match action {
            Some(TreeAction::Name(what)) => self.ask_name(what),
            Some(TreeAction::Delete(path)) => self.ask_delete(path),
            None => {}
        }
    }

    fn search_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut changed = false;
        let mut replace = false;
        Frame::new()
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| {
                let input = ui.add(
                    TextEdit::singleline(&mut self.search.query)
                        .hint_text("Search all files")
                        .margin(vec2(8.0, 5.0))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.search.take_focus) {
                    input.request_focus();
                }
                changed |= input.changed();
                let replacing = &mut self.search.replacing;
                ui.horizontal(|ui| {
                    changed |= option_buttons(ui, &mut self.search.options, theme);
                    let color = if *replacing { theme.accent } else { theme.dim };
                    let text = RichText::new("Replace").color(color);
                    let button = egui::Button::new(text).selected(*replacing);
                    if ui.add(button).clicked() {
                        *replacing = !*replacing;
                    }
                });
                if *replacing {
                    ui.add(
                        TextEdit::singleline(&mut self.search.replacement)
                            .hint_text("Replace with")
                            .margin(vec2(8.0, 5.0))
                            .desired_width(f32::INFINITY),
                    );
                    let found = self.search.search.as_ref();
                    let ready = self.search.pattern.is_some()
                        && found.is_some_and(|it| !it.running && !it.found.is_empty());
                    let hint = "The changed files open as tabs. Nothing is written until you save.";
                    let button = ui.add_enabled(ready, egui::Button::new("Replace all"));
                    replace = button.on_hover_text(hint).clicked();
                }
                let status = match (&self.search.error, &self.search.search) {
                    (Some(error), _) => error.clone(),
                    (None, Some(search)) if search.running => "Searching…".into(),
                    (None, Some(search)) => match search.found.len() {
                        0 => "Nothing found".into(),
                        1 => "1 match".into(),
                        count => format!("{count} matches"),
                    },
                    _ => String::new(),
                };
                ui.label(RichText::new(status).small().color(theme.dim));
            });
        if changed {
            self.start_search();
        }
        if replace {
            self.replace_in_files();
        }

        let Some(search) = &self.search.search else {
            return;
        };
        // A heading for each file, then each of its lines with a match.
        enum Row<'a> {
            File(&'a Path),
            Match(usize),
        }
        let mut rows = Vec::new();
        let mut last: Option<&Found> = None;
        for (index, found) in search.found.iter().enumerate() {
            let same_file = last.is_some_and(|last| last.path == found.path);
            if !same_file {
                rows.push(Row::File(&found.path));
            }
            if !same_file || last.is_some_and(|last| last.line != found.line) {
                rows.push(Row::Match(index));
            }
            last = Some(found);
        }
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for row in &rows[shown] {
                    let width = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    if response.hovered() && matches!(row, Row::Match(_)) {
                        ui.painter()
                            .rect_filled(row_pill(rect), 7.0, theme.current_line);
                    }
                    let (text, indent, color, font) = match row {
                        Row::File(path) => {
                            let name = self.workspace.as_ref().map(|space| space.relative(path));
                            (
                                name.unwrap_or_default(),
                                10.0,
                                theme.text,
                                FontId::proportional(12.5),
                            )
                        }
                        Row::Match(index) => {
                            let found = &search.found[*index];
                            let text = format!(
                                "{:>4}  {}",
                                found.line + 1,
                                found.preview.replace('\t', " ")
                            );
                            (text, 10.0, theme.dim, FontId::monospace(12.0))
                        }
                    };
                    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let at = egui::pos2(rect.left() + indent, rect.center().y);
                    clip.text(at, Align2::LEFT_CENTER, text, font, color);
                    if let (Row::Match(index), true) = (row, response.clicked()) {
                        open = Some(*index);
                    }
                }
            });
        if let Some(index) = open
            && let Some(search) = self.search.search.take()
        {
            self.open_found(&search.found[index]);
            self.search.search = Some(search);
        }
    }

    /// Every problem that code help found, by file.
    fn problem_list(&mut self, ui: &mut Ui, theme: &Theme) {
        enum Row {
            File(String),
            Problem(PathBuf, Place, bool, String),
        }
        let mut rows = Vec::new();
        for (path, problems) in self.code_help.problems() {
            let name = match &self.workspace {
                Some(space) => space.relative(path),
                None => name_of(path),
            };
            rows.push(Row::File(name));
            let mut sorted: Vec<&Problem> = problems.iter().collect();
            sorted.sort_by_key(|problem| (!problem.error, problem.place));
            rows.extend(sorted.into_iter().map(|problem| {
                let text = problem.message.lines().next().unwrap_or_default();
                Row::Problem(path.into(), problem.place, problem.error, text.into())
            }));
        }
        if rows.is_empty() {
            let status = self
                .project()
                .map(|project| self.code_help.status(&project));
            let text = match &status {
                None => "Open a file in a project that code help supports",
                Some(Status::Off) => "Code help is off, so nothing looks for problems",
                Some(Status::Loading) => "Reading the project…",
                Some(Status::Failed(reason)) => reason,
                Some(Status::Ready { .. }) => "No problems",
            };
            Frame::new()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| ui.label(RichText::new(text).color(theme.dim)));
            return;
        }
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for row in &rows[shown] {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let left = rect.left_center();
                    let font = FontId::proportional(12.5);
                    match row {
                        Row::File(name) => {
                            let at = left + vec2(10.0, 0.0);
                            clip.text(at, Align2::LEFT_CENTER, name, font, theme.text);
                        }
                        Row::Problem(path, place, error, text) => {
                            if response.hovered() {
                                clip.rect_filled(row_pill(rect), 7.0, theme.current_line);
                            }
                            let color = view::problem_color(*error, theme);
                            clip.circle_filled(left + vec2(16.0, 0.0), 2.5, color);
                            let text = format!("{}  {text}", place.line + 1);
                            let at = left + vec2(26.0, 0.0);
                            clip.text(at, Align2::LEFT_CENTER, text, font, theme.dim);
                            if response.clicked() {
                                open = Some((path.clone(), *place));
                            }
                        }
                    }
                    if let Row::Problem(.., text) = row {
                        response.on_hover_text(text);
                    }
                }
            });
        if let Some((path, place)) = open {
            self.open_problem(&path, &place);
        }
    }

    // ---- Find and replace ----

    fn find_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.matches.ranges.len();
        let current = self.matches.current;
        let Some(find) = &mut self.find else { return };
        let mut next = None;
        let mut replace = None;
        let mut close = false;
        ui.horizontal(|ui| {
            let input = ui.add(
                TextEdit::singleline(&mut find.query)
                    .hint_text("Find")
                    .margin(vec2(8.0, 4.0))
                    .desired_width(280.0),
            );
            if std::mem::take(&mut find.take_focus) {
                input.request_focus();
                select_all_text(ui, input.id, &find.query);
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                next = Some(!ui.input(|i| i.modifiers.shift));
                input.request_focus();
            }
            option_buttons(ui, &mut find.options, theme);
            let status = match (&find.error, current) {
                (Some(error), _) => error.clone(),
                _ if find.query.is_empty() => String::new(),
                (None, _) if count == 0 => "Nothing found".into(),
                (None, Some(index)) => format!("{} of {count}", index + 1),
                (None, None) => format!("{count} matches"),
            };
            let color = if find.error.is_some() {
                theme.error
            } else {
                theme.dim
            };
            ui.label(RichText::new(status).color(color));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                draw_cross(ui, rect, theme, response.hovered());
                close |= response.on_hover_text("Close (Esc)").clicked();
                if ui.button("Next").on_hover_text("Enter").clicked() {
                    next = Some(true);
                }
                if ui.button("Previous").on_hover_text("Shift+Enter").clicked() {
                    next = Some(false);
                }
            });
        });
        if find.replacing {
            ui.horizontal(|ui| {
                let input = ui.add(
                    TextEdit::singleline(&mut find.replacement)
                        .hint_text("Replace with")
                        .margin(vec2(8.0, 4.0))
                        .desired_width(280.0),
                );
                if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    replace = Some(false);
                    input.request_focus();
                }
                if ui.button("Replace").clicked() {
                    replace = Some(false);
                }
                if ui.button("Replace all").clicked() {
                    replace = Some(true);
                }
            });
        }
        if close || ui.input(|input| input.key_pressed(Key::Escape)) {
            self.close_find();
        } else if let Some(forward) = next {
            self.find_next(forward);
        } else if let Some(all) = replace {
            self.replace(all);
        }
    }

    // ---- Pop-ups ----

    fn picker(&mut self, ui: &mut Ui, theme: &Theme) {
        self.fill_picker();
        let Some(picker) = &mut self.picker else {
            return;
        };
        let ctx = ui.ctx().clone();
        let count = picker.items.len();
        let mut moved = false;
        let mut chosen = None;
        let mut close = false;
        ctx.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            if input.consume_key(none, Key::ArrowDown) && count > 0 {
                picker.chosen = (picker.chosen + 1) % count;
                moved = true;
            }
            if input.consume_key(none, Key::ArrowUp) && count > 0 {
                picker.chosen = (picker.chosen + count - 1) % count;
                moved = true;
            }
            if input.consume_key(none, Key::Enter) {
                chosen = Some(picker.chosen);
            }
            close |= input.consume_key(none, Key::Escape);
        });
        let screen = ctx.content_rect();
        let width = 620.0f32.min(screen.width() - 40.0);
        let area = egui::Area::new(Id::unique("picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(
                screen.center().x - width / 2.0,
                screen.top() + 48.0,
            ))
            .show(&ctx, |ui| {
                glass::popup(theme).show(ui, |ui| {
                    ui.set_width(width);
                    let input = ui.add(
                        TextEdit::singleline(&mut picker.query)
                            .hint_text("File name.   > commands   : line   @ symbol   # branch")
                            .margin(vec2(10.0, 8.0))
                            .desired_width(f32::INFINITY),
                    );
                    if !input.has_focus() {
                        input.request_focus();
                        // Put the cursor after the prefix, not before it.
                        place_text_cursor(ui, input.id, picker.query.chars().count());
                    }
                    ui.add_space(4.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if count == 0 {
                        ui.label(RichText::new("  Nothing matches").color(theme.dim));
                    }
                    let tallest = (screen.height() - 160.0).clamp(ROW, 420.0);
                    // The list can grow while it is open, as when branches arrive.
                    let list = ScrollArea::vertical()
                        .max_height(tallest)
                        .min_scrolled_height(tallest);
                    list.show(ui, |ui| {
                        for (index, item) in picker.items.iter().enumerate() {
                            let size = vec2(ui.available_width(), 26.0);
                            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                            let selected = index == picker.chosen;
                            if selected || response.hovered() {
                                let fill = if selected {
                                    theme.selection
                                } else {
                                    theme.current_line
                                };
                                ui.painter().rect_filled(rect, 7.0, fill);
                            }
                            if selected && moved {
                                response.scroll_to_me(None);
                            }
                            let font = FontId::proportional(13.5);
                            let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                            let name = clip.text(
                                rect.left_center() + vec2(10.0, 0.0),
                                Align2::LEFT_CENTER,
                                &item.label,
                                font,
                                theme.text,
                            );
                            let room = Rect::from_min_max(
                                egui::pos2(name.right() + 16.0, rect.top()),
                                rect.max,
                            );
                            clip.with_clip_rect(room.intersect(clip.clip_rect())).text(
                                rect.right_center() - vec2(10.0, 0.0),
                                Align2::RIGHT_CENTER,
                                &item.detail,
                                FontId::proportional(12.0),
                                theme.dim,
                            );
                            if response.clicked() {
                                chosen = Some(index);
                            }
                        }
                    });
                });
            });
        let outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| !area.response.rect.contains(at))
        });
        let action: Option<PickerAction> = chosen
            .and_then(|index| picker.items.get(index))
            .map(|item| item.action.clone());
        if let Some(action) = action {
            self.pick(action, &ctx);
        } else if close || outside {
            self.close_picker();
        }
    }

    // ---- Suggestions ----

    fn suggestions(&mut self, ui: &mut Ui, theme: &Theme) {
        let caret = self.tab().and_then(|tab| tab.caret);
        let (Some(list), Some(caret)) = (&mut self.suggestions, caret) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let width = 460.0f32.min(screen.width() - 20.0);
        let height = ROW * list.shown.len().min(9) as f32 + 8.0;
        let moved = std::mem::take(&mut list.moved);
        let mut clicked = None;
        egui::Area::new(Id::unique("suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(beside(caret, vec2(width, height), screen))
            .constrain(false)
            .show(&ctx, |ui| {
                glass::popup(theme)
                    .inner_margin(5)
                    .radius(12.0)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ScrollArea::vertical()
                            .max_height(height - 8.0)
                            .show(ui, |ui| {
                                for (index, item) in list.shown.iter().enumerate() {
                                    let item = &list.items[*item];
                                    let response =
                                        suggestion(ui, item, index == list.chosen, theme);
                                    if index == list.chosen && moved {
                                        response.scroll_to_me(None);
                                    }
                                    if response.clicked() {
                                        clicked = Some(index);
                                    }
                                }
                            });
                    });
            });
        if let Some(index) = clicked {
            list.chosen = index;
            self.accept_suggestion();
        }
    }

    /// Asks for the name of something new, or a new name.
    /// Quick fixes for the problem at the cursor.
    fn fix_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let caret = self.tab().and_then(|tab| tab.caret);
        let (Some(fixes), Some(caret)) = (self.shown_fixes(), caret) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let font = FontId::proportional(13.5);
        let titles: Vec<_> = fixes
            .items
            .iter()
            .map(|fix| {
                let title = fix.title.clone();
                ui.painter().layout_no_wrap(title, font.clone(), theme.text)
            })
            .collect();
        let widest = titles
            .iter()
            .map(|title| title.size().x)
            .fold(0.0, f32::max);
        let width = (widest + 44.0).clamp(220.0, (screen.width() - 20.0).max(220.0));
        let height = ROW * titles.len().min(9) as f32 + 8.0;
        let mut clicked = None;
        egui::Area::new(Id::unique("fixes"))
            .order(egui::Order::Foreground)
            .fixed_pos(beside(caret, vec2(width, height), screen))
            .constrain(false)
            .show(&ctx, |ui| {
                glass::popup(theme)
                    .inner_margin(5)
                    .radius(12.0)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ScrollArea::vertical()
                            .max_height(height - 8.0)
                            .show(ui, |ui| {
                                for (index, title) in titles.into_iter().enumerate() {
                                    let size = vec2(ui.available_width(), ROW);
                                    let (rect, response) =
                                        ui.allocate_exact_size(size, Sense::click());
                                    let chosen = index == fixes.chosen;
                                    if chosen || response.hovered() {
                                        let fill = if chosen {
                                            theme.selection
                                        } else {
                                            theme.current_line
                                        };
                                        ui.painter().rect_filled(rect, 7.0, fill);
                                    }
                                    let bolt = Rect::from_center_size(
                                        rect.left_center() + vec2(14.0, 0.0),
                                        vec2(10.0, 13.0),
                                    );
                                    let color = if chosen { theme.accent } else { theme.dim };
                                    draw_bolt(ui, bolt, color);
                                    let place =
                                        rect.left_center() + vec2(28.0, -title.size().y / 2.0);
                                    let painter =
                                        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                    painter.galley(place, title, theme.text);
                                    if response.clicked() {
                                        clicked = Some(index);
                                    }
                                }
                            });
                    });
            });
        if let (Some(index), Some(fixes)) = (clicked, &mut self.fixes) {
            fixes.chosen = index;
            self.accept_fix();
        }
    }

    fn name_box(&mut self, ui: &mut Ui, theme: &Theme) {
        let root = self.workspace.as_ref().map(|space| space.root.clone());
        let Some(naming) = &mut self.naming else {
            return;
        };
        let place = |folder: &Path| match &root {
            Some(root) if folder != root => format!(" in {}", name_of(folder)),
            _ => String::new(),
        };
        let (title, button) = match &naming.what {
            What::File(folder) => (format!("New file{}", place(folder)), "Create"),
            What::Folder(folder) => (format!("New folder{}", place(folder)), "Create"),
            What::Rename(path) => (format!("Rename {}", name_of(path)), "Rename"),
            What::Symbol { word, .. } => (format!("Rename {word} everywhere"), "Rename"),
        };
        let mut accept = false;
        let mut cancel = false;
        let modal = glass::modal(Id::unique("name"), ui.ctx(), theme, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(title).size(16.0).strong());
            ui.add_space(10.0);
            let hint = match naming.what {
                What::File(_) => "Name, such as notes.txt or folder/notes.txt",
                _ => "Name",
            };
            let input = ui.add(
                TextEdit::singleline(&mut naming.text)
                    .id(Id::unique("name_text"))
                    .hint_text(hint)
                    .margin(vec2(10.0, 8.0))
                    .desired_width(f32::INFINITY),
            );
            if input.changed() {
                naming.error = None;
            }
            if input.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                accept = true;
            }
            if std::mem::take(&mut naming.fresh) {
                // Keep the ending, as it is rarely the part to change.
                let end = match naming.text.rfind('.') {
                    Some(dot) if dot > 0 => dot,
                    _ => naming.text.len(),
                };
                select_all_text(ui, input.id, &naming.text[..end]);
                input.request_focus();
            }
            let (note, color) = match (&naming.error, &naming.waiting) {
                (_, Some(_)) => ("Finding every use…", theme.dim),
                (Some(error), None) => (error.as_str(), theme.error),
                (None, None) => ("", theme.dim),
            };
            ui.add_space(4.0);
            ui.label(RichText::new(note).color(color));
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                accept |= ui.add(main_button(button, theme.accent, theme)).clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if accept {
            self.accept_name();
            if self.naming.is_some() {
                // Enter took the focus away, and there is something to correct.
                let id = Id::unique("name_text");
                ui.memory_mut(|memory| memory.request_focus(id));
            }
        } else if cancel || modal.should_close() {
            self.close_naming();
        }
    }

    fn question(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(question) = self.question.clone() else {
            return;
        };
        let deleting = matches!(question, Question::Delete(_));
        let asking_later = matches!(question, Question::BringBack(_));
        let name = |index: usize| {
            self.tabs
                .get(index)
                .map(|tab| tab.title())
                .unwrap_or_default()
        };
        let (title, text, save, discard) = match question {
            Question::CloseTab(index) => (
                format!("Save changes to {}?", name(index)),
                "If you don't save, your changes will be lost.".to_string(),
                "Save",
                "Don't save",
            ),
            Question::Quit => {
                let dirty: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|tab| tab.document.is_dirty())
                    .map(|tab| tab.title())
                    .collect();
                (
                    "Save your changes before quitting?".into(),
                    format!("Not saved yet: {}", dirty.join(", ")),
                    "Save all",
                    "Don't save",
                )
            }
            Question::Conflict(index) => (
                format!("{} changed on disk", name(index)),
                "Another program changed this file after you opened it.".to_string(),
                "Keep my version",
                "Load the other version",
            ),
            Question::Run(_) => {
                let unsaved = self.unsaved().into_iter().map(name);
                let unsaved: Vec<String> = unsaved.collect();
                (
                    "Save your changes first?".into(),
                    format!(
                        "Only saved changes take part. Not saved yet: {}",
                        unsaved.join(", ")
                    ),
                    "Save and go on",
                    "Go on without saving",
                )
            }
            Question::BringBack(names) => (
                "Bring back your unsaved text?".into(),
                format!("Raiju stopped before this was saved: {}", names.join(", ")),
                "Bring it back",
                "Throw it away",
            ),
            Question::Delete(path) => {
                let text = if path.is_dir() {
                    "The folder and everything in it go to the recycle bin."
                } else {
                    "It goes to the recycle bin, so you can still get it back."
                };
                (
                    format!("Delete {}?", name_of(&path)),
                    text.to_string(),
                    "Move to recycle bin",
                    "",
                )
            }
        };
        let mut answer = None;
        let modal = glass::modal(Id::unique("question"), ui.ctx(), theme, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(title).size(16.0).strong());
            ui.add_space(6.0);
            ui.label(RichText::new(text).color(theme.dim));
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = if deleting { theme.error } else { theme.accent };
                let save_button = ui.add(main_button(save, color, theme));
                if save_button.clicked() {
                    answer = Some(Answer::Save);
                }
                if !discard.is_empty() && ui.button(discard).clicked() {
                    answer = Some(Answer::Discard);
                }
                let cancel = ui.button(if asking_later { "Later" } else { "Cancel" });
                if cancel.clicked() {
                    answer = Some(Answer::Cancel);
                }
                let editor = self.editor();
                if ui.memory(|memory| memory.focused().is_none_or(|id| id == editor)) {
                    // A stray Enter should never delete anything.
                    let first = if deleting { &cancel } else { &save_button };
                    first.request_focus();
                }
            });
        });
        if modal.should_close() {
            answer = answer.or(Some(Answer::Cancel));
        }
        if let Some(answer) = answer {
            self.answer(answer);
        }
    }

    // ---- Status bar and welcome screen ----

    fn status_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let frame = Frame::new().inner_margin(Margin::symmetric(16, 0));
        let project = self.project();
        let mut run = None;
        Panel::bottom("status")
            .exact_size(26.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                // The right side goes first, and the left side gets the space that remains.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if let Some(tab) = self.tab() {
                        place_in_file(ui, tab, theme);
                    }
                    if let Some(root) = project {
                        run = help_status(ui, self.code_help.status(&root), theme);
                    }
                    let color = if self.terminals.open {
                        theme.text
                    } else {
                        theme.dim
                    };
                    let text = RichText::new("Terminal").size(12.0).color(color);
                    let hint = commands::keys_text(commands::entry(Command::ToggleTerminal));
                    let button = ui.add(egui::Button::new(text).frame(false));
                    if button.on_hover_text(hint).clicked() {
                        run = Some(HelpClick::Run(Command::ToggleTerminal));
                    }
                    let color = if self.agent.open {
                        theme.text
                    } else {
                        theme.dim
                    };
                    let text = RichText::new("Agent").size(12.0).color(color);
                    let hint = commands::keys_text(commands::entry(Command::ToggleAgent));
                    let button = ui.add(egui::Button::new(text).frame(false));
                    if button.on_hover_text(hint).clicked() {
                        run = Some(HelpClick::Run(Command::ToggleAgent));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (text, color) = self.status_text(theme);
                        let text = RichText::new(text).size(12.0).color(color);
                        ui.add(egui::Label::new(text).truncate());
                    });
                });
            });
        match run {
            Some(HelpClick::Run(command)) => {
                let ctx = ui.ctx().clone();
                self.run(command, &ctx);
            }
            Some(HelpClick::Restart) => {
                if let Some(root) = self.project() {
                    self.code_help.restart(&root);
                }
            }
            None => {}
        }
    }

    /// A message, or else the problem at the cursor, or else the file's name.
    fn status_text(&self, theme: &Theme) -> (String, Color32) {
        if let Some((text, is_error)) = &self.message {
            let color = if *is_error { theme.error } else { theme.text };
            return (text.clone(), color);
        }
        let Some(document) = self.tab().map(|tab| &tab.document) else {
            return (String::new(), theme.dim);
        };
        if let Some(problem) = document.problem_at(document.primary().head) {
            let first_line = problem.message.lines().next().unwrap_or_default();
            let color = view::problem_color(problem.error, theme);
            return (first_line.to_string(), color);
        }
        let shown = match (&self.workspace, &document.path) {
            (Some(workspace), Some(path)) => workspace.relative(path),
            (None, Some(path)) => path.display().to_string(),
            (_, None) => String::new(),
        };
        (shown, theme.dim)
    }

    fn welcome(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut run = None;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 170.0).max(20.0));
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 34.0), Sense::hover());
            draw_bolt(ui, rect, theme.accent);
            ui.add_space(10.0);
            ui.heading("Raiju");
            ui.add_space(18.0);
            let width = 340.0;
            for command in [
                Command::OpenFolder,
                Command::OpenFile,
                Command::NewFile,
                Command::FindFile,
                Command::ToggleTerminal,
                Command::ShowCommands,
            ] {
                let entry = commands::entry(command);
                let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 9.0, theme.raised);
                }
                let font = FontId::proportional(13.0);
                let painter = ui.painter();
                let color = theme.text;
                painter.text(
                    rect.left_center() + vec2(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    entry.name,
                    font.clone(),
                    color,
                );
                painter.text(
                    rect.right_center() - vec2(12.0, 0.0),
                    Align2::RIGHT_CENTER,
                    commands::keys_text(entry),
                    font,
                    theme.dim,
                );
                if response.clicked() {
                    run = Some(command);
                }
            }
        });
        if let Some(command) = run {
            let ctx = ui.ctx().clone();
            self.run(command, &ctx);
        }
    }
}

impl Tree {
    /// Lists the visible rows, reading each folder from disk the first time it is shown.
    fn rows(&mut self, folder: &Path, depth: usize, rows: &mut Vec<(PathBuf, bool, usize)>) {
        let entries = self
            .folders
            .entry(folder.to_path_buf())
            .or_insert_with(|| read_folder(folder))
            .clone();
        for (path, is_folder) in entries {
            let open = is_folder && self.expanded.contains(&path);
            rows.push((path.clone(), is_folder, depth));
            if open {
                self.rows(&path, depth + 1, rows);
            }
        }
    }
}

enum TreeAction {
    Name(What),
    Delete(PathBuf),
}

fn new_menu(ui: &mut Ui, folder: &Path, action: &mut Option<TreeAction>) {
    if ui.button("New file…").clicked() {
        *action = Some(TreeAction::Name(What::File(folder.to_path_buf())));
        ui.close();
    }
    if ui.button("New folder…").clicked() {
        *action = Some(TreeAction::Name(What::Folder(folder.to_path_buf())));
        ui.close();
    }
}

fn option_buttons(ui: &mut Ui, options: &mut SearchOptions, theme: &Theme) -> bool {
    let mut changed = false;
    for (on, label, hint) in [
        (&mut options.case, "Aa", "Match upper and lower case"),
        (&mut options.word, "Word", "Match whole words only"),
        (&mut options.regex, ".*", "Use a regular expression"),
    ] {
        let color = if *on { theme.accent } else { theme.dim };
        let button = egui::Button::new(RichText::new(label).color(color)).selected(*on);
        if ui.add(button).on_hover_text(hint).clicked() {
            *on = !*on;
            changed = true;
        }
    }
    changed
}

/// Where a list goes: below the line with the cursor, or above it when there is no room.
pub fn beside(caret: Rect, size: egui::Vec2, screen: Rect) -> Pos2 {
    let below = caret.bottom() + 4.0;
    let top = if below + size.y + 30.0 < screen.bottom() {
        below
    } else {
        (caret.top() - size.y - 4.0).max(screen.top())
    };
    let most_left = (screen.right() - size.x - 10.0).max(screen.left());
    let left = (caret.left() - 12.0).clamp(screen.left(), most_left);
    egui::pos2(left, top)
}

/// Only words, until the pointer is on it.
pub fn quiet_button(ui: &mut Ui, name: &str, chosen: bool, theme: &Theme) -> egui::Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for style in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            style.bg_stroke = Stroke::NONE;
            style.weak_bg_fill = Color32::TRANSPARENT;
            style.corner_radius = CornerRadius::same(9);
        }
        if chosen {
            widgets.inactive.weak_bg_fill = theme.raised;
        }
        widgets.hovered.weak_bg_fill = theme.raised;
        widgets.active.weak_bg_fill = theme.border;
        let color = if chosen { theme.text } else { theme.dim };
        ui.add(egui::Button::new(RichText::new(name).color(color)))
    })
    .inner
}

/// The one button in a dialog that does what the dialog is about.
pub fn main_button<'a>(name: &str, color: Color32, theme: &Theme) -> egui::Button<'a> {
    let text = if theme.dark {
        theme.panel
    } else {
        Color32::WHITE
    };
    egui::Button::new(RichText::new(name).color(text))
        .fill(color)
        .stroke(Stroke::NONE)
}

fn place_text_cursor(ui: &Ui, id: Id, at: usize) {
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let cursor = egui::text::CCursor::new(at);
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
    state.store(ui.ctx(), id);
}

fn select_all_text(ui: &Ui, id: Id, text: &str) {
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let (start, end) = (
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(text.chars().count()),
    );
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(start, end)));
    state.store(ui.ctx(), id);
}

pub fn draw_cross(ui: &Ui, rect: Rect, theme: &Theme, hovered: bool) {
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, 6.0, theme.border);
    }
    let color = if hovered { theme.text } else { theme.dim };
    let inner = Rect::from_center_size(rect.center(), vec2(7.0, 7.0));
    let stroke = Stroke::new(1.3, color);
    painter.line_segment([inner.left_top(), inner.right_bottom()], stroke);
    painter.line_segment([inner.right_top(), inner.left_bottom()], stroke);
}

fn draw_arrow(ui: &Ui, centre: Pos2, open: bool, color: Color32) {
    let points = if open {
        [vec2(-3.5, -2.0), vec2(0.0, 2.0), vec2(3.5, -2.0)]
    } else {
        [vec2(-2.0, -3.5), vec2(2.0, 0.0), vec2(-2.0, 3.5)]
    };
    let [a, b, c] = points.map(|offset| centre + offset);
    let stroke = Stroke::new(1.3, color);
    ui.painter().line_segment([a, b], stroke);
    ui.painter().line_segment([b, c], stroke);
}

/// The lightning bolt, as points in a 1 by 1 square. The app icon uses it too.
pub const BOLT: [[f32; 2]; 6] = [
    [0.62, 0.0],
    [0.08, 0.56],
    [0.46, 0.56],
    [0.36, 1.0],
    [0.92, 0.40],
    [0.54, 0.40],
];

fn suggestion(ui: &mut Ui, item: &Item, chosen: bool, theme: &Theme) -> egui::Response {
    let size = vec2(ui.available_width(), ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if chosen || response.hovered() {
        let fill = if chosen {
            theme.selection
        } else {
            theme.current_line
        };
        ui.painter().rect_filled(rect, 7.0, fill);
    }
    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let name = clip.text(
        rect.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        &item.label,
        FontId::monospace(12.5),
        theme.text,
    );
    let small = FontId::proportional(11.5);
    let kind = clip.text(
        rect.right_center() - vec2(8.0, 0.0),
        Align2::RIGHT_CENTER,
        item.kind,
        small.clone(),
        theme.dim,
    );
    let room = Rect::from_min_max(
        egui::pos2(name.right() + 14.0, rect.top()),
        egui::pos2(kind.left() - 10.0, rect.bottom()),
    );
    if room.is_positive() {
        clip.with_clip_rect(room.intersect(clip.clip_rect())).text(
            room.left_center(),
            Align2::LEFT_CENTER,
            &item.detail,
            small,
            theme.dim,
        );
    }
    response
}

fn place_in_file(ui: &mut Ui, tab: &view::Tab, theme: &Theme) {
    let quiet = |text: String| RichText::new(text).size(12.0).color(theme.dim);
    let document = &tab.document;
    ui.label(quiet(tab.highlighter.language.name.into()));
    ui.label(quiet(document.line_ending().into()));
    ui.label(quiet(document.indent_name()));
    let primary = document.primary();
    let (line, column) = document.position(primary.head);
    let mut place = format!("Line {}, column {}", line + 1, column + 1);
    let cursors = document.selections().len();
    if cursors > 1 {
        place = format!("{cursors} cursors");
    } else if !primary.is_empty() {
        place += &format!(" ({} selected)", primary.range().len());
    }
    ui.label(quiet(place));
}

enum HelpClick {
    Run(Command),
    Restart,
}

/// What code help found in the project. Returns what a click on it should do.
fn help_status(ui: &mut Ui, status: Status, theme: &Theme) -> Option<HelpClick> {
    let some = |count: usize, name: &str| match count {
        1 => format!("1 {name}"),
        _ => format!("{count} {name}s"),
    };
    let (text, color, hint, click) = match status {
        Status::Off => (
            "Turn on code help".to_string(),
            theme.dim,
            "Finds mistakes, suggests names and explains them. This can run code from the \
             project, such as build scripts, so only turn it on for code you trust."
                .to_string(),
            Some(HelpClick::Run(Command::ToggleCodeHelp)),
        ),
        Status::Loading => (
            "Reading the project…".to_string(),
            theme.dim,
            "Big projects can take a minute the first time.".to_string(),
            None,
        ),
        Status::Failed(reason) => (
            "Code help stopped".to_string(),
            theme.error,
            format!("{reason}\n\nClick to try again."),
            Some(HelpClick::Restart),
        ),
        Status::Ready { errors, warnings } => {
            let hint = "Some mistakes only show up after saving. Click or press F8 to go to \
                        the next one.";
            let (text, color) = match (errors, warnings) {
                (0, 0) => ("No problems".to_string(), theme.dim),
                (0, _) => (some(warnings, "warning"), theme.warning),
                (_, 0) => (some(errors, "error"), theme.error),
                _ => {
                    let both = [some(errors, "error"), some(warnings, "warning")];
                    (both.join(", "), theme.error)
                }
            };
            let click = HelpClick::Run(Command::NextProblem);
            (text, color, hint.to_string(), Some(click))
        }
    };
    let text = RichText::new(text).size(12.0).color(color);
    let button = ui
        .add(egui::Button::new(text).frame(false))
        .on_hover_text(hint);
    click.filter(|_| button.clicked())
}

fn draw_bolt(ui: &Ui, rect: Rect, color: Color32) {
    let at = |index: usize| rect.min + rect.size() * egui::Vec2::from(BOLT[index]);
    // Two halves, because only convex shapes can be filled directly.
    for half in [[0, 1, 2, 5], [2, 3, 4, 5]] {
        let points = half.map(at).to_vec();
        ui.painter()
            .add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    }
    // Each half has soft edges, which would show as a thin line where they meet.
    ui.painter()
        .line_segment([at(2), at(5)], Stroke::new(1.5, color));
}

fn show_in_file_manager(path: &Path) {
    let mut command = if cfg!(windows) {
        let mut command = std::process::Command::new("explorer");
        command.arg(format!("/select,{}", path.display()));
        command
    } else {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(program);
        command.arg(path.parent().unwrap_or(path));
        command
    };
    let _ = command.spawn();
}
