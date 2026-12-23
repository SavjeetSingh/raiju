//! Draws a terminal's screen, and turns keys and the mouse into what its program expects.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, cell::Flags, viewport_to_point},
    vte::ansi::{Color, CursorShape, NamedColor},
};
use eframe::egui::{
    self, Color32, CursorIcon, Event, EventFilter, FontId, Id, ImeEvent, Key, Modifiers,
    PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, ViewportCommand,
    emath::GuiRounding,
    text::{LayoutJob, TextFormat},
    vec2,
};
use regex::Regex;

use crate::{
    clipboard, menus,
    terminal::{Size, Terminal, key_bytes},
    theme::Theme,
};

const LEFT: f32 = 14.0;
const TOP: f32 = 6.0;
const SCROLLBAR: f32 = 12.0;

/// What drawing has to remember from one frame to the next.
#[derive(Default)]
pub struct View {
    /// Scrolling that didn't add up to a whole line yet.
    rest: f32,
    dragging_bar: bool,
    selecting: bool,
    had_focus: bool,
    /// Where the program last heard the mouse was.
    reported: Option<(usize, usize)>,
}

/// Something the app has to do.
#[derive(Debug, PartialEq)]
pub enum Wanted {
    Open {
        path: PathBuf,
        line: usize,
        column: usize,
    },
    Restart,
}

pub fn terminal_id() -> Id {
    Id::unique("terminal")
}

// ---- Colours ----

/// Colours by their number: 16 from the theme, then a cube, then greys.
pub fn indexed(theme: &Theme, index: usize) -> Color32 {
    let level = |step: usize| if step == 0 { 0 } else { 55 + 40 * step as u8 };
    match index {
        0..=15 => theme.ansi[index],
        16..=231 => {
            let cube = index - 16;
            Color32::from_rgb(level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
        232..=255 => Color32::from_gray(8 + 10 * (index - 232) as u8),
        257 | 268 => theme.panel,
        258 => theme.accent,
        259..=266 => blend(theme.ansi[index - 259], theme.panel, 0.4),
        _ => theme.text,
    }
}

fn blend(color: Color32, other: Color32, part: f32) -> Color32 {
    color.lerp_to_gamma(other, part)
}

/// `None` is the colour behind everything.
fn background(color: Color, theme: &Theme) -> Option<Color32> {
    match color {
        // Shells use black to mean "nothing special here".
        Color::Named(NamedColor::Background | NamedColor::Black) => None,
        Color::Named(name) => Some(indexed(theme, name as usize)),
        Color::Indexed(index) => Some(indexed(theme, index.into())),
        Color::Spec(rgb) => Some(Color32::from_rgb(rgb.r, rgb.g, rgb.b)),
    }
}

fn foreground(color: Color, flags: Flags, theme: &Theme) -> Color32 {
    let color = match color {
        // Bold text uses the brighter half of the theme's colours.
        Color::Named(name) if flags.contains(Flags::BOLD) && (name as usize) < 8 => {
            indexed(theme, name as usize + 8)
        }
        Color::Named(name) => indexed(theme, name as usize),
        Color::Indexed(index) => indexed(theme, index.into()),
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
    };
    if flags.contains(Flags::DIM) {
        blend(color, theme.panel, 0.4)
    } else {
        color
    }
}

/// Programs choose colours without knowing the theme. Moves letters towards black or
/// white when they would be hard to read.
fn readable(color: Color32, behind: Color32) -> Color32 {
    let light = |color: Color32| {
        let part = |level: u8| (f32::from(level) / 255.0).powi(2);
        0.21 * part(color.r()) + 0.72 * part(color.g()) + 0.07 * part(color.b()) + 0.05
    };
    let back = light(behind);
    let contrast = |color: Color32| {
        let front = light(color);
        front.max(back) / front.min(back)
    };
    const ENOUGH: f32 = 3.5;
    if contrast(color) >= ENOUGH {
        return color;
    }
    let goal = if contrast(Color32::WHITE) > contrast(Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    (1..=10)
        .map(|step| color.lerp_to_gamma(goal, step as f32 / 10.0))
        .find(|color| contrast(*color) >= ENOUGH)
        .unwrap_or(goal)
}

// ---- Layout ----

struct Grid {
    origin: Pos2,
    letter: f32,
    row: f32,
    size: Size,
    pixels: f32,
}

impl Grid {
    fn new(ui: &Ui, area: Rect, font: &FontId) -> Self {
        let pixels = ui.ctx().pixels_per_point();
        // Measured over many letters, because a tiny error would add up along a line.
        let sample =
            ui.painter()
                .layout_no_wrap("0".repeat(100), font.clone(), Color32::PLACEHOLDER);
        let letter = sample.size().x / 100.0;
        let natural = ui.fonts_mut(|fonts| fonts.row_height(font));
        let row = (natural * 1.18 * pixels).round() / pixels;
        let origin = (area.min + vec2(LEFT, TOP)).round_to_pixels(pixels);
        let fits = |space: f32, one: f32| (space / one).max(1.0) as usize;
        Self {
            origin,
            letter,
            row,
            size: Size {
                rows: fits(area.bottom() - TOP - origin.y, row).clamp(2, 1_000),
                columns: fits(area.right() - SCROLLBAR - origin.x, letter).clamp(10, 1_000),
            },
            pixels,
        }
    }

    /// Whole pixels, so that neighbours touch without a seam.
    fn rect(&self, row: usize, columns: Range<usize>) -> Rect {
        let x = |column: usize| self.origin.x + column as f32 * self.letter;
        let y = |row: usize| self.origin.y + row as f32 * self.row;
        Rect::from_min_max(
            egui::pos2(x(columns.start), y(row)),
            egui::pos2(x(columns.end), y(row + 1)),
        )
        .round_to_pixels(self.pixels)
    }

    /// The row and column under a point, and the half of the letter.
    fn cell(&self, at: Pos2) -> (usize, usize, Side) {
        let x = ((at.x - self.origin.x) / self.letter).max(0.0);
        let y = ((at.y - self.origin.y) / self.row).max(0.0);
        let side = if x.fract() < 0.5 && (x as usize) < self.size.columns {
            Side::Left
        } else {
            Side::Right
        };
        let column = (x as usize).min(self.size.columns - 1);
        ((y as usize).min(self.size.rows - 1), column, side)
    }
}

/// How many letters fit in an area.
pub fn size_in(ui: &Ui, area: Rect, size: f32) -> Size {
    Grid::new(ui, area, &FontId::monospace(size)).size
}

/// Draws the terminal in the space that is left. `folders` are where the names of files
/// in its output may start from.
pub fn show(
    ui: &mut Ui,
    terminal: &mut Terminal,
    theme: &Theme,
    size: f32,
    folders: &[PathBuf],
) -> Option<Wanted> {
    let area = ui.available_rect_before_wrap();
    let response = ui.interact(area, terminal_id(), Sense::click_and_drag());
    let font = FontId::monospace(size);
    let grid = Grid::new(ui, area, &font);
    terminal.resize(grid.size);

    let mut wanted = None;
    let focused = response.has_focus();
    if focused {
        // While its menu is open, the keys are for that.
        let typing = !response.context_menu_opened();
        let filter = EventFilter {
            tab: typing,
            horizontal_arrows: typing,
            vertical_arrows: typing,
            escape: typing,
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(terminal_id(), filter));
        if typing {
            wanted = keyboard(ui, terminal);
        }
    }
    if focused != terminal.view.had_focus {
        terminal.view.had_focus = focused;
        if terminal.mode().contains(TermMode::FOCUS_IN_OUT) {
            terminal.send(if focused { "\x1b[I" } else { "\x1b[O" });
        }
    }
    let link = mouse(ui, terminal, &response, &grid, folders, theme);
    paint(ui, terminal, theme, &grid, &font, focused);
    if let Some((row, columns, target)) = link {
        let under = grid.rect(row, columns);
        let line = Stroke::new(1.0, theme.accent);
        ui.painter()
            .hline(under.x_range(), under.bottom() - 1.5, line);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() {
            match target {
                Link::Web(address) => ui.ctx().open_url(egui::OpenUrl::new_tab(address)),
                Link::File(open) => wanted = Some(open),
            }
        }
    }
    scrollbar(ui, terminal, theme, area, &response);
    wanted
}

// ---- Input ----

fn keyboard(ui: &mut Ui, terminal: &mut Terminal) -> Option<Wanted> {
    let (events, held) = ui.input(|input| (input.events.clone(), input.modifiers));
    let words = clipboard::words_selected(ui.ctx());
    for event in events {
        match event {
            Event::Copy | Event::Cut if words => continue,
            Event::Text(_) | Event::Paste(_) if words => clipboard::unselect_words(ui.ctx()),
            _ => {}
        }
        if terminal.ended.is_some() {
            if matches!(
                event,
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                }
            ) {
                return Some(Wanted::Restart);
            }
            continue;
        }
        match event {
            Event::Text(text) if held.alt => terminal.type_text(format!("\x1b{text}")),
            Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) => terminal.type_text(text),
            Event::Paste(text) => terminal.paste(&text),
            // Ctrl+C copies what is selected, and otherwise stops the program.
            Event::Copy => match terminal.selected_text() {
                Some(text) => {
                    ui.ctx().copy_text(text);
                    terminal.term.lock().selection = None;
                }
                None => terminal.type_text("\x03"),
            },
            Event::Cut => terminal.type_text("\x18"),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if modifiers.command && modifiers.shift && matches!(key, Key::C | Key::V) {
                    if key == Key::V {
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    } else if let Some(text) = terminal.selected_text() {
                        ui.ctx().copy_text(text);
                    }
                } else if let Some(bytes) = key_bytes(key, modifiers, terminal.mode()) {
                    terminal.type_text(bytes);
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns what Ctrl+click would open, with its place on the screen.
fn mouse(
    ui: &mut Ui,
    terminal: &mut Terminal,
    response: &Response,
    grid: &Grid,
    folders: &[PathBuf],
    theme: &Theme,
) -> Option<(usize, Range<usize>, Link)> {
    let mode = terminal.mode();
    let held = ui.input(|input| input.modifiers);
    // Full-screen programs can ask for the mouse. Shift takes it back.
    let reports = mode.intersects(TermMode::MOUSE_MODE) && !held.shift;
    if !reports {
        menu(response, terminal, theme);
    }
    let pointer = ui.input(|input| input.pointer.interact_pos())?;
    let over = response.contains_pointer();
    let pressed = over && ui.input(|input| input.pointer.primary_pressed());
    let down = ui.input(|input| input.pointer.primary_down());
    if over && ui.input(|input| input.pointer.any_pressed()) {
        response.request_focus();
    }
    let (row, column, side) = grid.cell(pointer);

    let bar = response.rect.right() - SCROLLBAR;
    if pressed {
        terminal.view.dragging_bar = pointer.x >= bar && !mode.contains(TermMode::ALT_SCREEN);
    }
    if !down {
        terminal.view.dragging_bar = false;
        terminal.view.selecting = false;
    }
    if terminal.view.dragging_bar {
        let mut term = terminal.term.lock();
        let total = term.total_lines() as f32;
        let part = (pointer.y - response.rect.top()) / response.rect.height();
        let first = part * total - grid.size.rows as f32 / 2.0;
        let offset = term.history_size() as f32 - first;
        let now = term.grid().display_offset() as i32;
        term.scroll_display(Scroll::Delta(offset.max(0.0) as i32 - now));
        return None;
    }
    if over {
        wheel(ui, terminal, grid, mode, reports, (row, column), held);
    }
    if reports {
        report(ui, terminal, mode, over, (row, column), held);
        return None;
    }
    if over && pointer.x < bar {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }

    if over && held.command {
        let line = line_text(terminal, row);
        if let Some((columns, link)) = link_at(&line, column, folders) {
            return Some((row, columns, link));
        }
    }
    let mut term = terminal.term.lock();
    let offset = term.grid().display_offset();
    let point = viewport_to_point(offset, Point::new(row, Column(column)));
    if response.triple_clicked() {
        term.selection = Some(Selection::new(SelectionType::Lines, point, side));
    } else if response.double_clicked() {
        term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
    } else if pressed {
        term.selection = Some(Selection::new(SelectionType::Simple, point, side));
        terminal.view.selecting = true;
    } else if terminal.view.selecting && response.dragged() {
        // Past an edge, keep scrolling so that more can be selected.
        let beyond = if pointer.y < response.rect.top() {
            1
        } else if pointer.y > response.rect.bottom() {
            -1
        } else {
            0
        };
        if beyond != 0 {
            term.scroll_display(Scroll::Delta(beyond));
            ui.ctx().request_repaint();
        }
        let offset = term.grid().display_offset();
        let point = viewport_to_point(offset, Point::new(row, Column(column)));
        if let Some(selection) = &mut term.selection {
            selection.update(point, side);
        }
    }
    None
}

fn menu(response: &Response, terminal: &mut Terminal, theme: &Theme) {
    menus::menu(response, theme, |ui| {
        let selected = terminal.selected_text();
        if menus::row_if(ui, selected.is_some(), "Copy", "Ctrl+C", theme) {
            response.request_focus();
            ui.ctx().copy_text(selected.unwrap_or_default());
        }
        if menus::row(ui, "Paste", "Ctrl+V", theme) {
            response.request_focus();
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
        }
        ui.separator();
        if menus::row(ui, "Clear", "", theme) {
            response.request_focus();
            terminal.clear();
        }
    });
}

fn wheel(
    ui: &Ui,
    terminal: &mut Terminal,
    grid: &Grid,
    mode: TermMode,
    reports: bool,
    (row, column): (usize, usize),
    held: Modifiers,
) {
    terminal.view.rest += ui.input(|input| input.smooth_scroll_delta()).y / grid.row;
    let lines = terminal.view.rest.trunc() as i32;
    if lines == 0 {
        return;
    }
    terminal.view.rest -= lines as f32;
    let up = lines > 0;
    if reports {
        let button = if up { 64 } else { 65 };
        let one = mouse_bytes(mode, button, true, row, column, held);
        terminal.send(one.repeat(lines.unsigned_abs() as usize));
    } else if mode.contains(TermMode::ALT_SCREEN) {
        // A full-screen program has no history here, so move inside it instead.
        if mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = if up { Key::ArrowUp } else { Key::ArrowDown };
            let one = key_bytes(key, Modifiers::NONE, mode).unwrap_or_default();
            terminal.send(one.repeat(lines.unsigned_abs() as usize));
        }
    } else {
        terminal.term.lock().scroll_display(Scroll::Delta(lines));
    }
}

/// Tells the program what the mouse did.
fn report(
    ui: &Ui,
    terminal: &mut Terminal,
    mode: TermMode,
    over: bool,
    (row, column): (usize, usize),
    held: Modifiers,
) {
    let buttons = [
        PointerButton::Primary,
        PointerButton::Middle,
        PointerButton::Secondary,
    ];
    let mut holding = None;
    for (code, button) in buttons.into_iter().enumerate() {
        let (pressed, released, down) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.button_pressed(button),
                pointer.button_released(button),
                pointer.button_down(button),
            )
        });
        if (pressed && over) || released {
            terminal.send(mouse_bytes(mode, code as u8, pressed, row, column, held));
            terminal.view.reported = Some((row, column));
        }
        if down {
            holding = Some(code as u8);
        }
    }
    let wants_moves = mode.contains(TermMode::MOUSE_MOTION)
        || (mode.contains(TermMode::MOUSE_DRAG) && holding.is_some());
    if over && wants_moves && terminal.view.reported != Some((row, column)) {
        terminal.view.reported = Some((row, column));
        // 3 is no button, and 32 marks a move.
        let code = holding.unwrap_or(3) + 32;
        terminal.send(mouse_bytes(mode, code, true, row, column, held));
    }
}

fn mouse_bytes(
    mode: TermMode,
    button: u8,
    pressed: bool,
    row: usize,
    column: usize,
    held: Modifiers,
) -> Vec<u8> {
    let held = 4 * u8::from(held.shift) + 8 * u8::from(held.alt) + 16 * u8::from(held.ctrl);
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        let (column, row) = (column + 1, row + 1);
        return format!("\x1b[<{};{column};{row}{end}", button + held).into_bytes();
    }
    // The old way has one byte for each number, and can't say which button was let go.
    let button = if pressed { button } else { 3 };
    match (u8::try_from(column + 33), u8::try_from(row + 33)) {
        (Ok(column), Ok(row)) => vec![27, b'[', b'M', 32 + button + held, column, row],
        _ => Vec::new(),
    }
}

// ---- Links ----

#[derive(Debug, PartialEq)]
enum Link {
    Web(String),
    File(Wanted),
}

/// The letters in a row, with the column each one is in.
fn line_text(terminal: &Terminal, row: usize) -> Vec<(char, usize)> {
    let term = terminal.term.lock();
    let grid = term.grid();
    let line = viewport_to_point(grid.display_offset(), Point::new(row, Column(0))).line;
    if row >= grid.screen_lines() {
        return Vec::new();
    }
    (0..grid.columns())
        .map(|column| (&grid[line][Column(column)], column))
        .filter(|(cell, _)| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
        .map(|(cell, column)| (cell.c, column))
        .collect()
}

/// A web address, or a file that exists with perhaps a line and column after it.
fn link_at(
    line: &[(char, usize)],
    column: usize,
    folders: &[PathBuf],
) -> Option<(Range<usize>, Link)> {
    static WEB: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>()\[\]]*[^\s"'<>()\[\].,:;!?]"#).ok());
    static FILE: LazyLock<Option<Regex>> = LazyLock::new(|| {
        let name = r#"((?:[A-Za-z]:)?[\w.\-/\\@+~]+)"#;
        let place = r#"(?::(\d+)(?::(\d+))?|\((\d+),(\d+)\)|", line (\d+))?"#;
        Regex::new(&format!("{name}{place}")).ok()
    });
    let text: String = line.iter().map(|(c, _)| *c).collect();
    let columns = |bytes: Range<usize>| {
        let count = |byte: usize| text[..byte].chars().count();
        let last = line[count(bytes.end) - 1].1;
        line[count(bytes.start)].1..last + 1
    };
    let here = |bytes: &Range<usize>| columns(bytes.clone()).contains(&column);

    if let Some(found) = WEB
        .as_ref()?
        .find_iter(&text)
        .find(|web| here(&web.range()))
    {
        let address = Link::Web(found.as_str().into());
        return Some((columns(found.range()), address));
    }
    let found = FILE
        .as_ref()?
        .captures_iter(&text)
        .find(|found| here(&found.get_match().range()))?;
    let number = |groups: &[usize]| {
        let group = groups.iter().find_map(|group| found.get(*group));
        let number: Option<usize> = group.and_then(|group| group.as_str().parse().ok());
        number.unwrap_or(1).saturating_sub(1)
    };
    let name = Path::new(found.get(1)?.as_str());
    let path = folders
        .iter()
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())?;
    let open = Wanted::Open {
        path,
        line: number(&[2, 4, 6]),
        column: number(&[3, 5]),
    };
    Some((columns(found.get_match().range()), Link::File(open)))
}

// ---- Painting ----

#[derive(Clone, Copy, PartialEq)]
struct Style {
    color: Color32,
    italic: bool,
    underlined: bool,
    crossed: bool,
}

/// Letters next to each other that look the same.
struct Run {
    row: usize,
    start: usize,
    end: usize,
    text: String,
    style: Style,
}

fn paint(ui: &Ui, terminal: &Terminal, theme: &Theme, grid: &Grid, font: &FontId, focused: bool) {
    let mut fills: Vec<(usize, Range<usize>, Color32)> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut shapes: Vec<(usize, usize, char, Color32)> = Vec::new();

    // Copy what is needed first, so the shell isn't kept waiting while it is drawn.
    let term = terminal.term.lock();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    for item in content.display_iter {
        let (cell, column) = (item.cell, item.point.column.0);
        let row = (item.point.line.0 + offset) as usize;
        if row >= grid.size.rows || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let width = if cell.flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
        let mut color = foreground(cell.fg, cell.flags, theme);
        let mut behind = background(cell.bg, theme);
        if cell.flags.contains(Flags::INVERSE) {
            (color, behind) = (behind.unwrap_or(theme.panel), Some(color));
        }
        if content
            .selection
            .is_some_and(|all| all.contains(item.point))
        {
            behind = Some(theme.selection);
        }
        if let Some(fill) = behind {
            match fills.last_mut() {
                Some((last, columns, same))
                    if *last == row && columns.end == column && *same == fill =>
                {
                    columns.end += width;
                }
                _ => fills.push((row, column..column + width, fill)),
            }
        }

        let shown = if cell.flags.contains(Flags::DIM) {
            color
        } else {
            readable(color, behind.unwrap_or(theme.panel))
        };
        let style = Style {
            color: shown,
            italic: cell.flags.contains(Flags::ITALIC),
            underlined: cell.flags.intersects(Flags::ALL_UNDERLINES),
            crossed: cell.flags.contains(Flags::STRIKEOUT),
        };
        let blank = matches!(cell.c, ' ' | '\t' | '\0') && !style.underlined && !style.crossed;
        if blank || cell.flags.contains(Flags::HIDDEN) {
            continue;
        }
        if drawn_as_shape(cell.c) {
            shapes.push((row, column, cell.c, color));
            continue;
        }
        // Only plain letters are sure to be one column wide, so others go alone.
        let plain = cell.c.is_ascii();
        match runs.last_mut() {
            Some(run)
                if plain
                    && run.row == row
                    && run.style == style
                    && run.text.is_ascii()
                    && (run.end == column || !(style.underlined || style.crossed)) =>
            {
                run.text.extend(std::iter::repeat_n(' ', column - run.end));
                run.text.push(cell.c);
                run.end = column + 1;
            }
            _ => {
                let mut text = String::from(cell.c);
                text.extend(cell.zerowidth().into_iter().flatten());
                runs.push(Run {
                    row,
                    start: column,
                    end: column + width,
                    text,
                    style,
                });
            }
        }
    }
    let cursor = content.cursor;
    let cursor_row = cursor.point.line.0 + offset;
    let under_cursor = term.grid()[cursor.point].clone();
    drop(term);

    let painter = ui.painter_at(ui.available_rect_before_wrap());
    for (row, columns, color) in fills {
        painter.rect_filled(grid.rect(row, columns), 0.0, color);
    }
    for (row, column, c, color) in shapes {
        shape(&painter, grid.rect(row, column..column + 1), c, color);
    }
    let write = |row: usize, start: usize, text: &str, style: Style| {
        let line = |wanted: bool| Stroke::new(if wanted { 1.0 } else { 0.0 }, style.color);
        let format = TextFormat {
            font_id: font.clone(),
            color: style.color,
            italics: style.italic,
            underline: line(style.underlined),
            strikethrough: line(style.crossed),
            ..TextFormat::default()
        };
        let galley = painter.layout_job(LayoutJob::single_section(text.to_string(), format));
        let place = grid.rect(row, start..start + 1);
        let x = grid.origin.x + start as f32 * grid.letter;
        let y = place.center().y - galley.size().y / 2.0;
        painter.galley(egui::pos2(x, y), galley, style.color);
    };
    for run in &runs {
        write(run.row, run.start, &run.text, run.style);
    }

    let Ok(row) = usize::try_from(cursor_row) else {
        return;
    };
    if row >= grid.size.rows || terminal.ended.is_some() {
        return;
    }
    let column = cursor.point.column.0;
    let wide = usize::from(under_cursor.flags.contains(Flags::WIDE_CHAR));
    let place = grid.rect(row, column..column + 1 + wide);
    if focused {
        ui.output_mut(|output| {
            output.ime = Some(egui::output::IMEOutput {
                purpose: Default::default(),
                rect: ui.available_rect_before_wrap(),
                cursor_rect: place,
                should_interrupt_composition: false,
            });
        });
    }
    match cursor.shape {
        CursorShape::Hidden => {}
        _ if !focused => {
            let line = Stroke::new(1.0, theme.faint);
            painter.rect_stroke(place, 2.0, line, StrokeKind::Inside);
        }
        CursorShape::Beam => {
            let bar = Rect::from_min_size(place.min, vec2(2.0, place.height()));
            painter.rect_filled(bar, 1.0, theme.accent);
        }
        CursorShape::Underline => {
            let bar = place.with_min_y(place.bottom() - 2.0);
            painter.rect_filled(bar, 1.0, theme.accent);
        }
        _ => {
            painter.rect_filled(place, 2.0, theme.accent);
            let style = Style {
                color: theme.panel,
                italic: false,
                underlined: false,
                crossed: false,
            };
            write(row, column, &under_cursor.c.to_string(), style);
        }
    }
}

fn scrollbar(ui: &Ui, terminal: &Terminal, theme: &Theme, area: Rect, response: &Response) {
    let term = terminal.term.lock();
    let (history, rows) = (term.history_size() as f32, term.screen_lines() as f32);
    let offset = term.grid().display_offset() as f32;
    drop(term);
    if history == 0.0 {
        return;
    }
    let total = history + rows;
    let length = (rows / total * area.height()).max(28.0);
    let top = (history - offset) / history * (area.height() - length);
    let hovered = response.hover_pos();
    let active = terminal.view.dragging_bar
        || hovered.is_some_and(|pointer| pointer.x >= area.right() - SCROLLBAR);
    let thumb = Rect::from_min_size(
        egui::pos2(area.right() - SCROLLBAR + 3.0, area.top() + top),
        vec2(SCROLLBAR - 6.0, length),
    );
    let color = if active { theme.faint } else { theme.border };
    ui.painter().rect_filled(thumb, 3.0, color);
}

// ---- Lines and blocks ----
// Programs draw tables and bars with special letters. Drawn as shapes, they fill their
// whole cell and join up, which letters from a font don't.

/// For each line letter: the thickness of its parts going up, right, down and left.
/// 1 is thin, 2 is thick and 3 is double.
const LINES: &[(char, [u8; 4])] = &[
    ('─', [0, 1, 0, 1]),
    ('│', [1, 0, 1, 0]),
    ('┌', [0, 1, 1, 0]),
    ('┐', [0, 0, 1, 1]),
    ('└', [1, 1, 0, 0]),
    ('┘', [1, 0, 0, 1]),
    ('├', [1, 1, 1, 0]),
    ('┤', [1, 0, 1, 1]),
    ('┬', [0, 1, 1, 1]),
    ('┴', [1, 1, 0, 1]),
    ('┼', [1, 1, 1, 1]),
    ('╴', [0, 0, 0, 1]),
    ('╵', [1, 0, 0, 0]),
    ('╶', [0, 1, 0, 0]),
    ('╷', [0, 0, 1, 0]),
    ('━', [0, 2, 0, 2]),
    ('┃', [2, 0, 2, 0]),
    ('┏', [0, 2, 2, 0]),
    ('┓', [0, 0, 2, 2]),
    ('┗', [2, 2, 0, 0]),
    ('┛', [2, 0, 0, 2]),
    ('┣', [2, 2, 2, 0]),
    ('┫', [2, 0, 2, 2]),
    ('┳', [0, 2, 2, 2]),
    ('┻', [2, 2, 0, 2]),
    ('╋', [2, 2, 2, 2]),
    ('╸', [0, 0, 0, 2]),
    ('╹', [2, 0, 0, 0]),
    ('╺', [0, 2, 0, 0]),
    ('╻', [0, 0, 2, 0]),
    ('═', [0, 3, 0, 3]),
    ('║', [3, 0, 3, 0]),
    ('╔', [0, 3, 3, 0]),
    ('╗', [0, 0, 3, 3]),
    ('╚', [3, 3, 0, 0]),
    ('╝', [3, 0, 0, 3]),
    ('╠', [3, 3, 3, 0]),
    ('╣', [3, 0, 3, 3]),
    ('╦', [0, 3, 3, 3]),
    ('╩', [3, 3, 0, 3]),
    ('╬', [3, 3, 3, 3]),
];

/// Which quarters are filled: top left, top right, bottom left, bottom right.
/// These are the letters from ▖ to ▟, in order.
const QUARTERS: [[bool; 4]; 10] = {
    const O: bool = false;
    const X: bool = true;
    [
        [O, O, X, O],
        [O, O, O, X],
        [X, O, O, O],
        [X, O, X, X],
        [X, O, O, X],
        [X, X, X, O],
        [X, X, O, X],
        [O, X, O, O],
        [O, X, X, O],
        [O, X, X, X],
    ]
};

fn arms(c: char) -> Option<[u8; 4]> {
    let found = LINES.iter().find(|(line, _)| *line == c);
    found.map(|(_, arms)| *arms)
}

fn drawn_as_shape(c: char) -> bool {
    matches!(c, '▀'..='▟' | '╭'..='╰') || (('─'..='╿').contains(&c) && arms(c).is_some())
}

fn shape(painter: &egui::Painter, cell: Rect, c: char, color: Color32) {
    let fill = |left: f32, top: f32, right: f32, bottom: f32| {
        let at = |x: f32, y: f32| cell.min + cell.size() * vec2(x, y);
        let part = Rect::from_min_max(at(left, top), at(right, bottom));
        painter.rect_filled(part.round_to_pixels(painter.pixels_per_point()), 0.0, color);
    };
    let eighths = |from: char| (c as u32 - from as u32 + 1) as f32 / 8.0;
    match c {
        '▀' => fill(0.0, 0.0, 1.0, 0.5),
        '▁'..='█' => fill(0.0, 1.0 - eighths('▁'), 1.0, 1.0),
        '▉'..='▏' => fill(0.0, 0.0, 1.0 - eighths('▉'), 1.0),
        '▐' => fill(0.5, 0.0, 1.0, 1.0),
        '░'..='▓' => {
            let part = (c as u32 - '░' as u32 + 1) as f32 * 0.25;
            painter.rect_filled(cell, 0.0, color.gamma_multiply(part));
        }
        '▔' => fill(0.0, 0.0, 1.0, 0.125),
        '▕' => fill(0.875, 0.0, 1.0, 1.0),
        '▖'..='▟' => {
            let quarters = QUARTERS[(c as u32 - '▖' as u32) as usize];
            for (index, _) in quarters.iter().enumerate().filter(|(_, filled)| **filled) {
                let (x, y) = ((index % 2) as f32 * 0.5, (index / 2) as f32 * 0.5);
                fill(x, y, x + 0.5, y + 0.5);
            }
        }
        '╭'..='╰' => corner(painter, cell, c, color),
        _ => {
            if let Some(arms) = arms(c) {
                lines(painter, cell, arms, color);
            }
        }
    }
}

/// The thickness of a thin line, in whole pixels.
fn thin(painter: &egui::Painter, cell: Rect) -> f32 {
    let pixels = painter.pixels_per_point();
    (cell.height() / 16.0 * pixels).round().max(1.0) / pixels
}

fn lines(painter: &egui::Painter, cell: Rect, arms: [u8; 4], color: Color32) {
    let thin = thin(painter, cell);
    let centre = middle(painter, cell, thin);
    for (side, weight) in arms.into_iter().enumerate() {
        let (offsets, width): (&[f32], f32) = match weight {
            1 => (&[0.0], thin),
            2 => (&[0.0], thin * 2.0),
            3 => (&[-1.5, 1.5], thin),
            _ => continue,
        };
        // Start a little before the middle, so corners have no notch.
        let spread = if weight == 3 { 1.5 * thin } else { 0.0 };
        let back = width / 2.0 + spread;
        for offset in offsets {
            let shift = offset * thin;
            let (x, y) = (centre.x + shift, centre.y + shift);
            let half = width / 2.0;
            let part = match side {
                0 => [x - half, cell.top(), x + half, centre.y + back],
                1 => [centre.x - back, y - half, cell.right(), y + half],
                2 => [x - half, centre.y - back, x + half, cell.bottom()],
                _ => [cell.left(), y - half, centre.x + back, y + half],
            };
            let [left, top, right, bottom] = part;
            let part = Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom));
            painter.rect_filled(part, 0.0, color);
        }
    }
}

/// The middle of a cell, placed so that a thin line through it covers whole pixels.
fn middle(painter: &egui::Painter, cell: Rect, thin: f32) -> Pos2 {
    let pixels = painter.pixels_per_point();
    let corner = cell.center() - vec2(thin, thin) / 2.0;
    corner.round_to_pixels(pixels) + vec2(thin, thin) / 2.0
}

/// A rounded corner: ╭ ╮ ╯ ╰.
fn corner(painter: &egui::Painter, cell: Rect, c: char, color: Color32) {
    let thin = thin(painter, cell);
    let centre = middle(painter, cell, thin);
    let (across, down) = match c {
        '╭' => (1.0, 1.0),
        '╮' => (-1.0, 1.0),
        '╯' => (-1.0, -1.0),
        _ => (1.0, -1.0),
    };
    let side = if across > 0.0 {
        cell.right()
    } else {
        cell.left()
    };
    let end = if down > 0.0 {
        cell.bottom()
    } else {
        cell.top()
    };
    let round = (cell.width() / 2.0).min(cell.height() / 2.0);
    let mut points = vec![egui::pos2(centre.x, end)];
    points.extend((0..=8).map(|step| {
        let turn = step as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
        egui::pos2(
            centre.x + across * round * (1.0 - turn.cos()),
            centre.y + down * round * (1.0 - turn.sin()),
        )
    }));
    points.push(egui::pos2(side, centre.y));
    painter.add(Shape::line(points, Stroke::new(thin, color)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(text: &str, word: &str, folders: &[PathBuf]) -> Option<(String, Link)> {
        let line: Vec<(char, usize)> = text.chars().zip(0..).collect();
        let at = text[..text.find(word).unwrap()].chars().count();
        let (columns, link) = link_at(&line, at, folders)?;
        let shown = text.chars().skip(columns.start).take(columns.len());
        Some((shown.collect(), link))
    }

    #[test]
    fn finds_files_and_web_addresses() {
        let here = [PathBuf::from(env!("CARGO_MANIFEST_DIR"))];
        let path = here[0].join("src/main.rs");
        let open = |line, column| {
            let path = path.clone();
            Link::File(Wanted::Open { path, line, column })
        };
        let (shown, link) = find("  ╭ --> src/main.rs:10:5", "src", &here).unwrap();
        assert_eq!((shown.as_str(), link), ("src/main.rs:10:5", open(9, 4)));
        let python = "File \"src/main.rs\", line 7, in x";
        assert_eq!(find(python, "main", &here).unwrap().1, open(6, 0));
        let old = "src/main.rs(3,2): error";
        assert_eq!(find(old, "main", &here).unwrap().1, open(2, 1));
        assert_eq!(
            find("src/main.rs is it", "src", &here).unwrap().1,
            open(0, 0)
        );
        assert!(find("src/nothing.rs:1", "src", &here).is_none());
        let web = find("see (https://a.b/c?d=1).", "a.b", &here).unwrap();
        assert_eq!(web.1, Link::Web("https://a.b/c?d=1".into()));
    }

    #[test]
    fn colours_cover_every_number() {
        let theme = &crate::theme::STORM;
        assert_eq!(indexed(theme, 1), theme.ansi[1]);
        assert_eq!(indexed(theme, 196), Color32::from_rgb(255, 0, 0));
        assert_eq!(indexed(theme, 255), Color32::from_gray(238));
        for index in 0..269 {
            indexed(theme, index);
        }
    }

    #[test]
    fn hard_to_read_colours_are_changed() {
        for theme in [&crate::theme::STORM, &crate::theme::DAYLIGHT] {
            assert_eq!(readable(theme.text, theme.panel), theme.text);
            for fill in theme.ansi {
                assert_ne!(readable(fill, fill), fill);
            }
        }
        let grey = Color32::from_gray(128);
        assert_eq!(readable(Color32::BLACK, grey), Color32::BLACK);
    }

    #[test]
    fn the_mouse_is_reported_both_ways() {
        let none = Modifiers::NONE;
        let new = mouse_bytes(TermMode::SGR_MOUSE, 0, false, 4, 299, none);
        assert_eq!(new, b"\x1b[<0;300;5m");
        let old = |column| mouse_bytes(TermMode::NONE, 0, true, 0, column, none);
        assert_eq!(old(0), [27, b'[', b'M', 32, 33, 33]);
        assert!(old(299).is_empty(), "too far for the old way");
    }
}
