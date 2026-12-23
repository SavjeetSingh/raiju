//! Everything around the text: the bar with the tabs, the sidebar, pop-ups and status bar.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Align2, CentralPanel, Color32, FontId, Frame, Id, Key, Layout, Margin, Painter,
    Panel, Pos2, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
    pos2, text::LayoutJob, vec2,
};

use crate::{
    app::{
        Answer, App, PickerAction, PickerItem, Question, Sidebar, Tree,
        files::{What, name_of},
    },
    code_help::Status,
    commands::{self, Command},
    complete::Item,
    document::{Place, Problem},
    glass,
    icons::{self, Icon},
    menus,
    theme::Theme,
    title_bar, view,
    widgets::{
        self, BOLD, Look, MEDIUM, NORMAL, Pill, WithHint, hairline, hint, icon_button, lay_out,
        main_button, write, write_in,
    },
    workspace::{Found, SearchOptions, read_folder},
};

/// How high a row in a list is.
pub const ROW: f32 = 26.0;

/// How high the bar with the tabs is. Where Raiju draws the title bar, this is it.
pub const BAR: f32 = 42.0;

/// The space between the page and the edge of the window.
pub const GAP: f32 = 8.0;

/// How round the page is.
const PAGE_CORNER: f32 = 12.0;

/// The page that text is on.
pub fn page(painter: &Painter, place: Rect, theme: &Theme) {
    let line = Stroke::new(1.0, theme.line);
    painter.rect(place, PAGE_CORNER, theme.page, line, StrokeKind::Inside);
}

/// Marks a row in a list, if it is chosen or the pointer is on it. While its menu is open, a
/// line around it shows what the menu is about.
pub fn mark(painter: &Painter, row: Rect, response: &Response, chosen: bool, theme: &Theme) {
    let place = row.shrink2(vec2(8.0, 1.0));
    let asked = response.context_menu_opened();
    if chosen || asked || response.hovered() {
        let fill = if chosen {
            theme.raised
        } else {
            theme.current_line
        };
        painter.rect_filled(place, 7.0, fill);
    }
    if asked || response.has_focus() {
        let line = Stroke::new(1.0, theme.focus());
        painter.rect_stroke(place, 7.0, line, StrokeKind::Inside);
    }
}

/// The same in a list that floats, where the rows go from side to side.
fn mark_wide(painter: &Painter, row: Rect, response: &Response, chosen: bool, theme: &Theme) {
    if chosen || response.hovered() {
        let fill = if chosen {
            theme.border
        } else {
            theme.current_line
        };
        painter.rect_filled(row, 8.0, fill);
    }
}

fn gap(panel: Panel, ui: &mut Ui) {
    let panel = panel.exact_size(GAP).resizable(false);
    panel
        .show_separator_line(false)
        .frame(Frame::new())
        .show(ui, |_| {});
}

/// Keeps words readable when something bright is behind the window.
fn calm(ui: &Ui, theme: &Theme, merged: bool) {
    let whole = ui.max_rect();
    if merged {
        ui.painter().rect_filled(whole, 0.0, theme.calm);
        return;
    }
    // It starts from nothing, because Windows draws the title bar above it.
    let middle = whole.top() + 44.0;
    let mut mesh = egui::Mesh::default();
    for (y, color) in [
        (whole.top(), Color32::TRANSPARENT),
        (middle, theme.calm),
        (whole.bottom(), theme.calm),
    ] {
        mesh.colored_vertex(pos2(whole.left(), y), color);
        mesh.colored_vertex(pos2(whole.right(), y), color);
    }
    for corner in [0, 2] {
        mesh.add_triangle(corner, corner + 1, corner + 2);
        mesh.add_triangle(corner + 1, corner + 2, corner + 3);
    }
    ui.painter().add(mesh);
}

/// Words where a list would be, when there is nothing to list.
pub fn note(ui: &mut Ui, text: &str, theme: &Theme) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 8))
        .show(ui, |ui| ui.label(RichText::new(text).color(theme.dim)));
}

impl App {
    pub fn draw(&mut self, ui: &mut Ui) {
        let theme = self.theme();
        if self.see_through {
            calm(ui, theme, self.merged);
        }
        if self.sidebar.is_some() {
            Panel::left("sidebar")
                .default_size(256.0)
                .size_range(190.0..=600.0)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(GAP))
                .show(ui, |ui| {
                    glass::panel(theme).show(ui, |ui| {
                        self.sidebar(ui, theme);
                        ui.set_min_height(ui.available_height());
                    })
                });
        } else {
            gap(Panel::left("left_gap"), ui);
        }
        if self.merged || !self.tabs.is_empty() {
            Panel::top("bar")
                .exact_size(BAR)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new())
                .show(ui, |ui| self.bar(ui, theme));
        } else {
            gap(Panel::top("top_gap"), ui);
        }
        self.status_bar(ui, theme);
        self.agent_panel(ui, theme);
        if !self.agent.open {
            gap(Panel::right("right_gap"), ui);
        }
        self.terminal_panel(ui, theme);
        if self.find.is_some() && !self.tabs.is_empty() {
            let around = Margin {
                bottom: 7,
                ..Margin::ZERO
            };
            Panel::top("find")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().inner_margin(around))
                .show(ui, |ui| self.find_bar(ui, theme));
        }
        if self.comparing.is_some() {
            self.comparison(ui, theme);
        } else if self.tabs.is_empty() {
            CentralPanel::default()
                .frame(Frame::new())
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
        if self.merged {
            title_bar::buttons(ui, theme);
        }
    }

    // ---- The bar at the top ----

    /// The tabs, and what runs the project.
    fn bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut press = None;
        let runs = self.runner().map(|runner| {
            [
                (Command::Test, "Test", icons::FLASK, runner.test.clone()),
                (Command::Run, "Run", icons::PLAY, runner.run.clone()),
            ]
        });
        let is_narrow = ui.available_width() < 560.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // The buttons of the window go there.
            ui.add_space(match self.merged {
                true => title_bar::BUTTONS + 6.0,
                false => GAP,
            });
            for (command, name, icon, action) in runs.into_iter().flatten() {
                let Some(action) = action else { continue };
                let mut pill = Pill::new(if is_narrow { "" } else { name }, theme).icon(icon);
                if command == Command::Run {
                    pill = pill.tint(theme.added);
                }
                let button = pill.show(ui, theme);
                if button.with_hint(hint(&action, command)).clicked() {
                    press = Some(command);
                }
            }
            // Something to move the window by. The sidebar has that too.
            let free = self.merged && self.sidebar.is_none();
            ui.add_space(if free { 44.0 } else { 10.0 });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if self.sidebar.is_none() {
                    let hint = hint("Show the sidebar", Command::ToggleSidebar);
                    if icon_button(ui, icons::SIDEBAR, &hint, false, theme).clicked() {
                        press = Some(Command::ToggleSidebar);
                    }
                    ui.add_space(4.0);
                }
                self.tab_list(ui, theme);
            });
        });
        if let Some(command) = press {
            let ctx = ui.ctx().clone();
            self.run(command, &ctx);
        }
    }

    fn tab_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let other = self.other_side();
        let mut activate = None;
        let mut close = None;
        let room = ui.available_width().round();
        // The wheel moves the tabs sideways.
        ui.style_mut().always_scroll_the_only_direction = true;
        let list = ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        list.show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal_centered(|ui| {
                for (index, tab) in self.tabs.iter().enumerate() {
                    let active = index == self.active;
                    let color = if active { theme.text } else { theme.dim };
                    let name = tab.title();
                    let title = lay_out(ui.painter(), &name, Look(13.0, NORMAL, color), 240.0);
                    let (_, place) = ui.allocate_space(vec2(title.size().x + 65.0, 30.0));
                    let response = ui.interact(place, tab_id(tab.id), Sense::click());
                    let cross = tab_cross(place);
                    let on_cross = response.hover_pos().is_some_and(|p| cross.contains(p));
                    widgets::back(ui, place, &response, active, theme);
                    let painter = ui.painter();
                    if Some(index) == other && !response.hovered() {
                        painter.rect_filled(place, 9.0, theme.current_line);
                    }
                    let (icon, paint) = icons::of_file(&name);
                    let fade = if active { 1.0 } else { 0.75 };
                    let paint = theme.ansi[paint].gamma_multiply(fade);
                    icon.paint(painter, place.left_center() + vec2(18.0, 0.0), 15.0, paint);
                    let at = place.left_center() + vec2(31.0, -title.size().y / 2.0);
                    painter.galley(at, title, color);
                    if tab.document.is_dirty() && !on_cross {
                        painter.circle_filled(cross.center(), 3.5, theme.accent);
                    } else if response.hovered() || active {
                        widgets::cross(painter, cross, on_cross, theme);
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
                    // Another active tab comes into view, and so does this one when there is
                    // less room.
                    let shown = Id::unique("shown_tab");
                    if active && ui.data(|data| data.get_temp(shown)) != Some((index, room)) {
                        response.scroll_to_me(None);
                        ui.data_mut(|data| data.insert_temp(shown, (index, room)));
                    }
                    if let Some(path) = &tab.document.path {
                        response.with_hint(path.display().to_string());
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

    // ---- Sidebar ----

    fn sidebar(&mut self, ui: &mut Ui, theme: &Theme) {
        // Otherwise it would shrink to fit what it shows.
        ui.set_min_width(ui.available_width());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.sidebar_header(ui, theme);
            self.sidebar_switch(ui, theme);
        });
        ui.add_space(5.0);
        match self.sidebar {
            Some(Sidebar::Search) => self.search_panel(ui, theme),
            Some(Sidebar::Git) => self.git_panel(ui, theme),
            Some(Sidebar::Problems) => self.problem_list(ui, theme),
            _ => self.file_tree(ui, theme),
        }
    }

    /// The name of the project. It is as high as the bar beside it.
    fn sidebar_header(&mut self, ui: &mut Ui, theme: &Theme) {
        let size = vec2(ui.available_width(), BAR - GAP);
        let (place, _) = ui.allocate_exact_size(size, Sense::hover());
        let (name, root) = match &self.workspace {
            Some(space) => (space.name(), Some(space.root.clone())),
            None => ("Raiju".to_string(), None),
        };
        let mut press = None;
        let mut new = false;
        let builder = egui::UiBuilder::new()
            .max_rect(place.shrink2(vec2(7.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center));
        let buttons = ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let hint = hint("Hide the sidebar", Command::ToggleSidebar);
            if icon_button(ui, icons::SIDEBAR, &hint, false, theme).clicked() {
                press = Some(Command::ToggleSidebar);
            }
            if root.is_some() {
                let hint = "New file in this folder";
                new = icon_button(ui, icons::NEW_FILE, hint, false, theme).clicked();
            }
            ui.min_rect().left()
        });
        let middle = place.center().y;
        let bolt = Rect::from_center_size(pos2(place.left() + 21.0, middle), vec2(10.5, 14.5));
        widgets::bolt(ui.painter(), bolt, theme.accent);
        let look = Look(13.5, BOLD, theme.text);
        let at = pos2(place.left() + 34.0, middle);
        let room = buttons.inner - at.x - 6.0;
        write_in(ui.painter(), at, Align2::LEFT_CENTER, &name, look, room);
        if let Some(command) = press {
            let ctx = ui.ctx().clone();
            self.run(command, &ctx);
        }
        if let Some(root) = root.filter(|_| new) {
            self.ask_name(What::File(root));
        }
    }

    /// What the sidebar shows. The chosen part has its name, and the others only a drawing.
    fn sidebar_switch(&mut self, ui: &mut Ui, theme: &Theme) {
        let parts = [
            (Sidebar::Files, icons::FOLDER, "Files", Command::ShowFiles),
            (
                Sidebar::Search,
                icons::SEARCH,
                "Search",
                Command::SearchFiles,
            ),
            (Sidebar::Git, icons::BRANCH, "Git", Command::ShowGit),
            (
                Sidebar::Problems,
                icons::WARNING,
                "Problems",
                Command::ShowProblems,
            ),
        ];
        let size = vec2(ui.available_width(), 30.0);
        let (track, _) = ui.allocate_exact_size(size, Sense::hover());
        let track = track.shrink2(vec2(8.0, 0.0));
        let painter = ui.painter().clone();
        painter.rect_filled(track, 9.0, theme.track);
        let inside = track.shrink(2.0);
        let look = Look(12.5, MEDIUM, theme.text);
        let chosen = parts.iter().find(|part| self.sidebar == Some(part.0));
        let name = chosen.map_or("", |part| part.2);
        let name = lay_out(&painter, name, look, f32::INFINITY);
        let quarter = inside.width() / 4.0;
        let (mut named, mut others) = (name.size().x + 44.0, 0.0);
        others += (inside.width() - named) / 3.0;
        let has_room = others >= 28.0;
        if !has_room || named < quarter {
            (named, others) = (quarter, quarter);
        }
        let worst = self.worst_problem(theme);
        let line = Stroke::new(1.0, theme.line);
        let mut left = inside.left();
        for (side, icon, part, command) in parts {
            let is_chosen = self.sidebar == Some(side);
            let width = if is_chosen { named } else { others };
            let place = Rect::from_min_size(pos2(left, inside.top()), vec2(width, inside.height()));
            left += width;
            let button = ui.interact(place, widgets::part("sidebar", part), Sense::click());
            if is_chosen {
                painter.rect(place, 7.0, theme.chosen, line, StrokeKind::Inside);
            }
            if button.has_focus() {
                let line = Stroke::new(1.0, theme.focus());
                painter.rect_stroke(place, 7.0, line, StrokeKind::Inside);
            }
            let color = match is_chosen || button.hovered() {
                true => theme.text,
                false => theme.dim,
            };
            let mut centre = place.center();
            if is_chosen && has_room {
                centre.x -= (name.size().x + 6.0) / 2.0;
                let at = pos2(centre.x + 14.0, place.center().y - name.size().y / 2.0);
                painter.galley(at, name.clone(), color);
            }
            icon.paint(&painter, centre, 16.0, color);
            if let Some(color) = worst.filter(|_| side == Sidebar::Problems) {
                painter.circle_filled(centre + vec2(8.0, -5.5), 3.0, color);
            }
            if button.with_hint(hint(part, command)).clicked() {
                self.sidebar = Some(side);
                self.repository_changed();
                self.search.take_focus = side == Sidebar::Search;
            }
        }
    }

    /// The colour for the worst that code help found, if anything.
    fn worst_problem(&self, theme: &Theme) -> Option<Color32> {
        let files = self.code_help.problems();
        let mut all = files.iter().flat_map(|(_, problems)| problems.iter());
        let first = all.next()?;
        let error = first.error || all.any(|problem| problem.error);
        Some(view::problem_color(error, theme))
    }

    fn file_tree(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(workspace) = &self.workspace else {
            ui.vertical_centered(|ui| {
                ui.add_space(26.0);
                let (place, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                icons::FOLDER_OPEN.paint(ui.painter(), place.center(), 30.0, theme.faint);
                ui.add_space(4.0);
                ui.label(RichText::new("No folder open").color(theme.dim));
                ui.add_space(8.0);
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
        let behind = ui.available_rect_before_wrap();
        let behind = ui.interact(behind, Id::unique("empty_tree"), Sense::click());
        menus::menu(&behind, theme, |ui| new_menu(ui, &root, &mut action, theme));
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for (path, is_folder, depth) in &rows[shown] {
                    const STEP: f32 = 16.0;
                    let width = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    let selected = current.as_ref() == Some(path);
                    let painter = ui.painter();
                    mark(painter, rect, &response, selected, theme);
                    let first = rect.left() + 24.0;
                    let left = first + *depth as f32 * STEP;
                    for level in 0..*depth {
                        let x = first + level as f32 * STEP;
                        let line = Stroke::new(1.0, theme.line);
                        painter.vline(x.round() + 0.5, rect.y_range(), line);
                    }
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let (icon, color) = match (*is_folder, self.tree.expanded.contains(path)) {
                        (true, true) => (icons::FOLDER_OPEN, theme.dim),
                        (true, false) => (icons::FOLDER, theme.dim),
                        (false, _) => {
                            let (icon, color) = icons::of_file(&name);
                            (icon, theme.ansi[color].gamma_multiply(0.9))
                        }
                    };
                    icon.paint(painter, pos2(left, rect.center().y), 15.0, color);
                    let color = match *is_folder || selected || response.hovered() {
                        true => theme.text,
                        false => theme.text.lerp_to_gamma(theme.dim, 0.55),
                    };
                    let at = pos2(left + 13.0, rect.center().y);
                    let room = rect.right() - 14.0 - at.x;
                    let look = Look(13.0, NORMAL, color);
                    write_in(painter, at, Align2::LEFT_CENTER, &name, look, room);
                    if response.clicked() {
                        if *is_folder {
                            toggle = Some(path.clone());
                        } else {
                            open = Some(path.clone());
                        }
                    }
                    menus::menu(&response, theme, |ui| {
                        let folder = if *is_folder {
                            Some(path.as_path())
                        } else {
                            path.parent()
                        };
                        if let Some(folder) = folder {
                            new_menu(ui, folder, &mut action, theme);
                            ui.separator();
                        }
                        if !*is_folder && menus::row(ui, "Open to the side", "", theme) {
                            beside = Some(path.clone());
                        }
                        if menus::row(ui, "Rename…", "", theme) {
                            action = Some(TreeAction::Name(What::Rename(path.clone())));
                        }
                        if menus::row(ui, "Delete…", "", theme) {
                            action = Some(TreeAction::Delete(path.clone()));
                        }
                        ui.separator();
                        if menus::row(ui, "Copy path", "", theme) {
                            ui.ctx().copy_text(path.display().to_string());
                        }
                        if menus::row(ui, "Show in file manager", "", theme) {
                            show_in_file_manager(path);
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
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let input = TextEdit::singleline(&mut self.search.query)
                    .hint_text("Search all files")
                    .desired_width(f32::INFINITY);
                let input = menus::search_box(ui, "search", input, theme);
                if std::mem::take(&mut self.search.take_focus) {
                    input.request_focus();
                }
                changed |= input.changed();
                let replacing = &mut self.search.replacing;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    changed |= option_buttons(ui, &mut self.search.options, theme);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::quiet_button(ui, "Replace", *replacing, theme).clicked() {
                            *replacing = !*replacing;
                        }
                    });
                });
                if *replacing {
                    let input = TextEdit::singleline(&mut self.search.replacement)
                        .hint_text("Replace with")
                        .desired_width(f32::INFINITY);
                    menus::text_box(ui, "search_replacement", input, theme);
                    let found = self.search.search.as_ref();
                    let ready = self.search.pattern.is_some()
                        && found.is_some_and(|it| !it.running && !it.found.is_empty());
                    let hint = "The changed files open as tabs. Nothing is written until you save.";
                    let button = Pill::new("Replace all", theme).wide(ui.available_width());
                    let button = ui.add_enabled_ui(ready, |ui| button.show(ui, theme)).inner;
                    replace = button.with_hint(hint).clicked();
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
                if !status.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new(status).small().color(theme.dim));
                    });
                }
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
        // A heading for each file with the number of matches, then each line with a match.
        enum Row<'a> {
            File(&'a Path, usize),
            Match(&'a Found, usize),
        }
        let mut rows = Vec::new();
        let mut index = 0;
        for file in search.found.chunk_by(|a, b| a.path == b.path) {
            rows.push(Row::File(&file[0].path, file.len()));
            for line in file.chunk_by(|a, b| a.line == b.line) {
                rows.push(Row::Match(&line[0], index));
                index += line.len();
            }
        }
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for row in &rows[shown] {
                    let width = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    let painter = ui.painter();
                    match row {
                        Row::File(path, count) => {
                            let name = self.workspace.as_ref().map(|space| space.relative(path));
                            let name = name.unwrap_or_else(|| name_of(path));
                            file_heading(painter, rect, &name, Some(*count), theme);
                        }
                        Row::Match(found, index) => {
                            mark(painter, rect, &response, false, theme);
                            let at = pos2(rect.left() + 40.0, rect.center().y);
                            let number = Look(11.5, NORMAL, theme.faint);
                            let line = (found.line + 1).to_string();
                            write(painter, at, Align2::RIGHT_CENTER, &line, number);
                            found_line(painter, rect.with_min_x(at.x + 8.0), found, theme);
                            if response.clicked() {
                                open = Some(*index);
                            }
                        }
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
            File(String, usize),
            Problem(PathBuf, Place, bool, String),
        }
        let mut rows = Vec::new();
        for (path, problems) in self.code_help.problems() {
            let name = match &self.workspace {
                Some(space) => space.relative(path),
                None => name_of(path),
            };
            rows.push(Row::File(name, problems.len()));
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
            return note(ui, text, theme);
        }
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .auto_shrink(false)
            .show_rows(ui, ROW, rows.len(), |ui, shown| {
                for row in &rows[shown] {
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let painter = ui.painter();
                    let (path, place, error, text) = match row {
                        Row::File(name, count) => {
                            file_heading(painter, rect, name, Some(*count), theme);
                            continue;
                        }
                        Row::Problem(path, place, error, text) => (path, place, *error, text),
                    };
                    mark(painter, rect, &response, false, theme);
                    let color = view::problem_color(error, theme);
                    painter.circle_filled(rect.left_center() + vec2(24.0, 0.0), 3.0, color);
                    let end = rect.right_center() - vec2(16.0, 0.0);
                    let line = (place.line + 1).to_string();
                    let number = Look(11.5, NORMAL, theme.faint);
                    let line = write(painter, end, Align2::RIGHT_CENTER, &line, number);
                    let at = rect.left_center() + vec2(37.0, 0.0);
                    let look = Look(12.5, NORMAL, theme.dim);
                    let room = line.left() - at.x - 8.0;
                    write_in(painter, at, Align2::LEFT_CENTER, text, look, room);
                    if response.clicked() {
                        open = Some((path.clone(), *place));
                    }
                    menus::copies(&response, "Copy this problem", text, theme);
                    response.with_hint(text);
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
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        let wide = 300.0f32.min(ui.available_width() / 2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let input = TextEdit::singleline(&mut find.query)
                .hint_text("Find")
                .desired_width(wide);
            let input = menus::search_box(ui, "find_text", input, theme);
            if std::mem::take(&mut find.take_focus) {
                input.request_focus();
                select_all_text(ui, input.id, &find.query);
            }
            if input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                next = Some(!ui.input(|i| i.modifiers.shift));
                input.request_focus();
            }
            ui.add_space(6.0);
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
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= icon_button(ui, icons::CROSS, "Close (Esc)", false, theme).clicked();
                for (icon, hint, forward) in [
                    (icons::NEXT, "Next (Enter)", true),
                    (icons::PREVIOUS, "Previous (Shift+Enter)", false),
                ] {
                    if icon_button(ui, icon, hint, false, theme).clicked() {
                        next = Some(forward);
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(status).color(color)).truncate());
                });
            });
        });
        if find.replacing {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let input = TextEdit::singleline(&mut find.replacement)
                    .hint_text("Replace with")
                    .desired_width(wide);
                let input = menus::text_box(ui, "find_replacement", input, theme);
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
        if close || (!menu_open && ui.input(|input| input.key_pressed(Key::Escape))) {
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
        // While the box has its menu open, the keys and the mouse are for that.
        let menu_open = egui::Popup::is_any_open(&ctx);
        ctx.input_mut(|input| {
            if menu_open {
                return;
            }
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
        let width = 640.0f32.min(screen.width() - 40.0);
        let top = (screen.height() * 0.1).clamp(20.0, 90.0);
        let area = egui::Area::new(Id::unique("picker"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(screen.center().x - width / 2.0, screen.top() + top))
            .show(&ctx, |ui| {
                glass::popup(theme).inner_margin(0).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let around = Margin {
                        left: 46,
                        right: 16,
                        top: 14,
                        bottom: 14,
                    };
                    let input = TextEdit::singleline(&mut picker.query)
                        .hint_text("Go to a file")
                        .font(FontId::proportional(15.0))
                        .frame(Frame::new().inner_margin(around))
                        .desired_width(f32::INFINITY);
                    let input = menus::bare_box(ui, "picker_text", input, theme);
                    let at = input.rect.left_center() + vec2(26.0, 0.0);
                    icons::SEARCH.paint(ui.painter(), at, 17.0, theme.dim);
                    if !input.has_focus() && !menu_open {
                        input.request_focus();
                        // Put the cursor after the prefix, not before it.
                        place_text_cursor(ui, input.id, picker.query.chars().count());
                    }
                    hairline(ui, theme);
                    let tallest = screen.height() - top - 150.0;
                    let tallest = tallest.clamp(PICKED, PICKED * 12.0);
                    // The list can grow while it is open, as when branches arrive.
                    let list = ScrollArea::vertical()
                        .max_height(tallest)
                        .min_scrolled_height(tallest);
                    list.show(ui, |ui| {
                        Frame::new().inner_margin(6).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if count == 0 {
                                note(ui, "Nothing matches", theme);
                            }
                            for (index, item) in picker.items.iter().enumerate() {
                                let size = vec2(ui.available_width(), PICKED);
                                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                                let selected = index == picker.chosen;
                                if selected && moved {
                                    response.scroll_to_me(None);
                                }
                                if ui.is_rect_visible(rect) {
                                    mark_wide(ui.painter(), rect, &response, selected, theme);
                                    picked(ui.painter(), rect, item, theme);
                                }
                                if response.clicked() {
                                    chosen = Some(index);
                                }
                            }
                        });
                    });
                    hairline(ui, theme);
                    if picker_modes(ui, &mut picker.query, theme) {
                        // Go on typing after the sign.
                        place_text_cursor(ui, input.id, picker.query.chars().count());
                    }
                });
            });
        let outside = ctx.input(|input| {
            !menu_open
                && input.pointer.any_pressed()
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

    /// Quick fixes for the problem at the cursor.
    fn fix_list(&mut self, ui: &mut Ui, theme: &Theme) {
        let caret = self.tab().and_then(|tab| tab.caret);
        let (Some(fixes), Some(caret)) = (self.shown_fixes(), caret) else {
            return;
        };
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let look = Look(13.0, NORMAL, theme.text);
        let titles: Vec<_> = fixes
            .items
            .iter()
            .map(|fix| lay_out(ui.painter(), &fix.title, look, f32::INFINITY))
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
                                    let painter =
                                        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                                    mark_wide(&painter, rect, &response, chosen, theme);
                                    let bolt = Rect::from_center_size(
                                        rect.left_center() + vec2(15.0, 0.0),
                                        vec2(9.5, 13.0),
                                    );
                                    let color = if chosen { theme.accent } else { theme.dim };
                                    widgets::bolt(&painter, bolt, color);
                                    let place =
                                        rect.left_center() + vec2(29.0, -title.size().y / 2.0);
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

    /// Asks for the name of something new, or a new name.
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
            ui.label(widgets::title(title, theme));
            ui.add_space(12.0);
            let hint = match naming.what {
                What::File(_) => "Name, such as notes.txt or folder/notes.txt",
                _ => "Name",
            };
            let input = TextEdit::singleline(&mut naming.text)
                .hint_text(hint)
                .desired_width(f32::INFINITY);
            let input = menus::text_box(ui, "name_text", input, theme);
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
            ui.label(widgets::title(title, theme));
            ui.add_space(6.0);
            ui.label(RichText::new(text).color(theme.dim));
            ui.add_space(18.0);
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
        let mut press = None;
        Panel::bottom("status")
            .exact_size(29.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: 6,
                right: 6,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                let items = self.status_items(theme);
                // The right side goes first, and the left side gets the space that remains.
                // With little space, the least important things go.
                let widths: Vec<f32> = items
                    .iter()
                    .map(|item| item.pill(theme).width(ui.painter()))
                    .collect();
                let mut room = ui.available_width() - 100.0;
                let mut kept = vec![false; items.len()];
                let mut order: Vec<usize> = (0..items.len()).collect();
                order.sort_by_key(|index| items[*index].rank);
                for index in order {
                    room -= widths[index];
                    kept[index] = room >= 0.0;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (item, _) in items.iter().zip(kept).filter(|(_, kept)| *kept) {
                        let Some(click) = &item.click else {
                            let look = Look(12.0, NORMAL, item.color);
                            let words = widgets::words(&item.text, look);
                            ui.add_space(9.0);
                            ui.label(words).with_hint(&item.hint);
                            ui.add_space(9.0);
                            continue;
                        };
                        let button = item.pill(theme).show(ui, theme);
                        if button.with_hint(&item.hint).clicked() {
                            press = Some(click.clone());
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(8.0);
                        let (text, color) = self.status_text(theme);
                        let text = widgets::words(text, Look(12.0, NORMAL, color));
                        ui.add(egui::Label::new(text).truncate());
                    });
                });
            });
        match press {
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

    /// What is in the status bar, from the right.
    fn status_items(&mut self, theme: &Theme) -> Vec<StatusItem> {
        let toggle = |text: &str, what, icon, command, on: bool, rank| StatusItem {
            text: text.into(),
            icon: Some(icon),
            color: if on { theme.text } else { theme.dim },
            hint: hint(what, command),
            click: Some(HelpClick::Run(command)),
            rank,
        };
        let mut items = vec![
            toggle("", "Settings", icons::SLIDERS, Command::Settings, false, 5),
            toggle(
                "Agent",
                "Claude, in a panel beside the code",
                icons::SPARK,
                Command::ToggleAgent,
                self.agent.open,
                2,
            ),
            toggle(
                "Terminal",
                "A place for commands, below the code",
                icons::TERMINAL,
                Command::ToggleTerminal,
                self.terminals.open,
                1,
            ),
        ];
        if let Some(tab) = self.tab() {
            let document = &tab.document;
            let quiet = |text: String, hint: &str, rank| StatusItem {
                text,
                icon: None,
                color: theme.dim,
                hint: hint.into(),
                click: None,
                rank,
            };
            let language = tab.highlighter.language.name.into();
            items.push(quiet(language, "The language of this file", 6));
            let ending = document.line_ending().into();
            items.push(quiet(ending, "What each line ends with", 8));
            let indent = document.indent_name();
            items.push(quiet(indent, "What the Tab key adds", 7));
            let primary = document.primary();
            let (line, column) = document.position(primary.head);
            let mut place = format!("Line {}, column {}", line + 1, column + 1);
            let cursors = document.selections().len();
            if cursors > 1 {
                place = format!("{cursors} cursors");
            } else if !primary.is_empty() {
                place += &format!(" ({} selected)", primary.range().len());
            }
            items.push(StatusItem {
                click: Some(HelpClick::Run(Command::GoToLine)),
                hint: hint("Go to a line", Command::GoToLine),
                ..quiet(place, "", 4)
            });
        }
        if let Some(root) = self.project() {
            items.push(help_status(self.code_help.status(&root), theme));
        }
        items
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
        const WIDE: f32 = 380.0;
        const HIGH: f32 = 36.0;
        let mut run = None;
        page(ui.painter(), ui.max_rect(), theme);
        let commands = [
            (icons::FOLDER_OPEN, Command::OpenFolder),
            (icons::FILE, Command::OpenFile),
            (icons::NEW_FILE, Command::NewFile),
            (icons::SEARCH, Command::FindFile),
            (icons::TERMINAL, Command::ToggleTerminal),
            (icons::LIST, Command::ShowCommands),
        ];
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let high = 148.0 + HIGH * commands.len() as f32;
            ui.add_space(((ui.available_height() - high) * 0.45).max(20.0));
            let (rect, _) = ui.allocate_exact_size(vec2(36.0, 48.0), Sense::hover());
            let light = theme
                .accent
                .gamma_multiply(if theme.dark { 0.17 } else { 0.13 });
            widgets::glow(ui.painter(), rect.center(), 210.0, light);
            widgets::bolt(ui.painter(), rect, theme.accent);
            ui.add_space(12.0);
            let name = widgets::words("Raiju", Look(27.0, BOLD, theme.text));
            ui.label(name.variation(b"opsz", 32.0));
            ui.add_space(3.0);
            let about = "Open something to get started";
            ui.label(widgets::words(about, Look(13.5, NORMAL, theme.dim)));
            ui.add_space(26.0);
            for (icon, command) in commands {
                let entry = commands::entry(command);
                let size = vec2(WIDE.min(ui.available_width() - 20.0), HIGH);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                widgets::back(ui, rect.shrink2(vec2(0.0, 1.0)), &response, false, theme);
                let painter = ui.painter();
                let color = match response.hovered() {
                    true => theme.accent,
                    false => theme.dim,
                };
                icon.paint(painter, rect.left_center() + vec2(22.0, 0.0), 17.0, color);
                let at = rect.left_center() + vec2(42.0, 0.0);
                let look = Look(13.5, NORMAL, theme.text);
                write(painter, at, Align2::LEFT_CENTER, entry.name, look);
                let end = rect.right_center() - vec2(12.0, 0.0);
                widgets::keycaps(painter, end, &commands::keys_text(entry), theme);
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

fn new_menu(ui: &mut Ui, folder: &Path, action: &mut Option<TreeAction>, theme: &Theme) {
    if menus::row(ui, "New file…", "", theme) {
        *action = Some(TreeAction::Name(What::File(folder.to_path_buf())));
    }
    if menus::row(ui, "New folder…", "", theme) {
        *action = Some(TreeAction::Name(What::Folder(folder.to_path_buf())));
    }
}

/// What egui knows a tab by. `tab` is its own number.
pub fn tab_id(tab: u64) -> Id {
    Id::unique("tab").with(tab)
}

/// Where the cross of a tab is.
pub fn tab_cross(tab: Rect) -> Rect {
    Rect::from_center_size(tab.right_center() - vec2(16.0, 0.0), vec2(20.0, 20.0))
}

/// The name of a file above what was found in it, with the folder it is in and how much
/// there is.
fn file_heading(painter: &Painter, row: Rect, name: &str, count: Option<usize>, theme: &Theme) {
    let (folder, name) = name.rsplit_once('/').unwrap_or(("", name));
    let (icon, color) = icons::of_file(name);
    let color = theme.ansi[color].gamma_multiply(0.9);
    icon.paint(painter, row.left_center() + vec2(24.0, 0.0), 15.0, color);
    let mut end = row.right() - 16.0;
    if let Some(count) = count {
        let at = pos2(end, row.center().y);
        let look = Look(11.5, NORMAL, theme.faint);
        let shown = write(painter, at, Align2::RIGHT_CENTER, &count.to_string(), look);
        end = shown.left() - 8.0;
    }
    let at = row.left_center() + vec2(37.0, 0.0);
    let look = Look(12.5, MEDIUM, theme.text);
    let shown = write_in(painter, at, Align2::LEFT_CENTER, name, look, end - at.x);
    let at = pos2(shown.right() + 7.0, row.center().y);
    if end - at.x > 24.0 {
        let look = Look(11.5, NORMAL, theme.faint);
        write_in(painter, at, Align2::LEFT_CENTER, folder, look, end - at.x);
    }
}

/// A line with something that was found in it, which is marked.
fn found_line(painter: &Painter, place: Rect, found: &Found, theme: &Theme) {
    let mut job = LayoutJob::default();
    let line = found.preview.replace('\t', " ");
    let split = |at: usize| {
        let at = line.char_indices().nth(at);
        at.map_or(line.len(), |(at, _)| at)
    };
    let from = split(found.in_preview);
    let to = split(found.in_preview + found.length);
    for (part, color, back) in [
        (&line[..from], theme.dim, Color32::TRANSPARENT),
        (&line[from..to], theme.text, theme.found),
        (&line[to..], theme.dim, Color32::TRANSPARENT),
    ] {
        let mut format = egui::TextFormat::simple(FontId::monospace(12.0), color);
        format.background = back;
        job.append(part, 0.0, format);
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(place.width() - 14.0);
    let words = painter.layout_job(job);
    let at = pos2(place.left(), place.center().y - words.size().y / 2.0);
    painter.galley(at, words, theme.dim);
}

fn option_buttons(ui: &mut Ui, options: &mut SearchOptions, theme: &Theme) -> bool {
    let mut changed = false;
    for (on, label, hint) in [
        (&mut options.case, "Aa", "Match upper and lower case"),
        (&mut options.word, "Word", "Match whole words only"),
        (&mut options.regex, ".*", "Use a regular expression"),
    ] {
        let button = widgets::quiet_button(ui, label, *on, theme);
        if button.with_hint(hint).clicked() {
            *on = !*on;
            changed = true;
        }
    }
    changed
}

/// How high a row in the list of files and commands is.
const PICKED: f32 = 34.0;

/// Draws one thing that can be picked.
fn picked(painter: &Painter, row: Rect, item: &PickerItem, theme: &Theme) {
    let quiet = |icon| Some((icon, theme.dim));
    let icon: Option<(Icon, Color32)> = match &item.action {
        PickerAction::Open(_) => {
            let (icon, color) = icons::of_file(&item.label);
            Some((icon, theme.ansi[color]))
        }
        PickerAction::Run(_) => quiet(icons::PROMPT),
        PickerAction::Line(_) => quiet(icons::LIST),
        PickerAction::Branch(_) => quiet(icons::BRANCH),
        PickerAction::NewBranch(_) => quiet(icons::PLUS),
        // The branch that you are on.
        PickerAction::Nothing if !item.detail.is_empty() => quiet(icons::CHECK),
        PickerAction::Nothing => None,
    };
    let (mut at, color) = match icon {
        Some((icon, color)) => {
            icon.paint(painter, row.left_center() + vec2(20.0, 0.0), 16.0, color);
            (row.left_center() + vec2(40.0, 0.0), theme.text)
        }
        None => (row.left_center() + vec2(12.0, 0.0), theme.dim),
    };
    let end = row.right_center() - vec2(12.0, 0.0);
    let mut room = end.x - at.x;
    if matches!(item.action, PickerAction::Run(_)) {
        room = widgets::keycaps(painter, end, &item.detail, theme) - 12.0 - at.x;
    }
    let look = Look(13.5, NORMAL, color);
    let name = write_in(painter, at, Align2::LEFT_CENTER, &item.label, look, room);
    at.x = name.right() + 16.0;
    if !matches!(item.action, PickerAction::Run(_)) && end.x - at.x > 24.0 {
        let look = Look(12.0, NORMAL, theme.dim);
        let detail = &item.detail;
        write_in(
            painter,
            end,
            Align2::RIGHT_CENTER,
            detail,
            look,
            end.x - at.x,
        );
    }
}

/// What the list can show, and the sign that chooses it. Returns whether one was clicked.
fn picker_modes(ui: &mut Ui, query: &mut String, theme: &Theme) -> bool {
    const MODES: [(&str, &str); 5] = [
        ("", "Files"),
        (">", "Commands"),
        (":", "Line"),
        ("@", "Names"),
        ("#", "Branches"),
    ];
    let signs = MODES.iter().skip(1).map(|(sign, _)| *sign);
    let now = signs.into_iter().find(|sign| query.starts_with(sign));
    let now = now.unwrap_or("");
    let mut changed = false;
    let margin = Margin::symmetric(9, 6);
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (sign, name) in MODES {
                let text = match sign {
                    "" => name.to_string(),
                    _ => format!("{sign}  {name}"),
                };
                let pill = Pill::new(&text, theme).size(12.0).on(sign == now);
                if pill.show(ui, theme).clicked() {
                    *query = format!("{sign}{}", &query[now.len()..]);
                    changed = true;
                }
            }
        });
    });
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
    pos2(left, top)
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

fn suggestion(ui: &mut Ui, item: &Item, chosen: bool, theme: &Theme) -> Response {
    let size = vec2(ui.available_width(), ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    mark_wide(&clip, rect, &response, chosen, theme);
    let name = clip.text(
        rect.left_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        &item.label,
        FontId::monospace(12.5),
        theme.text,
    );
    let look = Look(11.5, NORMAL, theme.dim);
    let end = rect.right_center() - vec2(10.0, 0.0);
    let kind = write(&clip, end, Align2::RIGHT_CENTER, item.kind, look);
    let at = pos2(name.right() + 14.0, rect.center().y);
    let room = kind.left() - 10.0 - at.x;
    if room > 0.0 {
        let look = Look(11.5, NORMAL, theme.faint);
        write_in(&clip, at, Align2::LEFT_CENTER, &item.detail, look, room);
    }
    response
}

#[derive(Clone)]
enum HelpClick {
    Run(Command),
    Restart,
}

struct StatusItem {
    text: String,
    icon: Option<Icon>,
    color: Color32,
    hint: String,
    click: Option<HelpClick>,
    /// With little space, the ones with a high number go first.
    rank: u8,
}

impl StatusItem {
    fn pill(&self, theme: &Theme) -> Pill<'_> {
        let pill = Pill::new(&self.text, theme).size(12.0).color(self.color);
        match self.icon {
            Some(icon) => pill.icon(icon),
            None => pill,
        }
    }
}

/// What code help found in the project, and what a click on it does.
fn help_status(status: Status, theme: &Theme) -> StatusItem {
    let some = |count: usize, name: &str| match count {
        1 => format!("1 {name}"),
        _ => format!("{count} {name}s"),
    };
    let (text, color, icon, hint, click) = match status {
        Status::Off => (
            "Turn on code help".to_string(),
            theme.dim,
            icons::PULSE,
            "Finds mistakes, suggests names and explains them. This can run code from the \
             project, such as build scripts, so only turn it on for code you trust."
                .to_string(),
            Some(HelpClick::Run(Command::ToggleCodeHelp)),
        ),
        Status::Loading => (
            "Reading the project…".to_string(),
            theme.dim,
            icons::PULSE,
            "Big projects can take a minute the first time.".to_string(),
            None,
        ),
        Status::Failed(reason) => (
            "Code help stopped".to_string(),
            theme.error,
            icons::WARNING,
            format!("{reason}\n\nClick to try again."),
            Some(HelpClick::Restart),
        ),
        Status::Ready { errors, warnings } => {
            let hint = "Some mistakes only show up after saving. Click or press F8 to go to \
                        the next one.";
            let (text, color, icon) = match (errors, warnings) {
                (0, 0) => ("No problems".to_string(), theme.dim, icons::CHECK),
                (0, _) => (some(warnings, "warning"), theme.warning, icons::WARNING),
                (_, 0) => (some(errors, "error"), theme.error, icons::WARNING),
                _ => {
                    let both = [some(errors, "error"), some(warnings, "warning")];
                    (both.join(", "), theme.error, icons::WARNING)
                }
            };
            let click = HelpClick::Run(Command::NextProblem);
            (text, color, icon, hint.to_string(), Some(click))
        }
    };
    StatusItem {
        text,
        icon: Some(icon),
        color,
        hint,
        click,
        rank: 3,
    }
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
