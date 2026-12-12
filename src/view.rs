//! Draws one document and turns mouse and keyboard input into edits.
//! Only the lines on screen are ever laid out, so file size doesn't matter.

use std::{ops::Range, sync::Arc};

use eframe::egui::{
    self, Align, Color32, CursorIcon, Event, EventFilter, FontId, Galley, Id, ImeEvent, Key,
    Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui,
    text::{CCursor, LayoutJob, TextFormat},
    vec2,
};

use crate::{
    document::{Document, Motion, Selection, TAB_WIDTH, cell_width},
    git::{Change, Changes},
    hover::Piece,
    syntax::{Highlighter, Token, language_for},
    theme::Theme,
};

/// Lines longer than this are laid out only where they are visible.
const LONG_LINE: usize = 1_000;
/// Lines coloured per frame when jumping far into a big file.
const SCAN_BUDGET: usize = 20_000;
const SCROLLBAR: f32 = 12.0;

pub struct Tab {
    pub document: Document,
    pub highlighter: Highlighter,
    /// The first visible line. Fractions allow smooth scrolling.
    scroll: f64,
    scroll_x: f32,
    /// Set after an edit or a jump, to bring the cursor back into view.
    reveal: Option<Reveal>,
    dragging_bar: bool,
    /// Lines that differ from the last commit.
    pub changes: Changes,
    /// The last letter typed, until the app has looked at it.
    pub typed: Option<char>,
    /// The character under the pointer.
    pub pointed: Option<usize>,
    /// Where the main cursor is on screen.
    pub caret: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Reveal {
    Nearest,
    Centre,
}

impl Tab {
    pub fn new(document: Document) -> Self {
        Self {
            highlighter: Highlighter::new(language_for(document.path.as_deref())),
            document,
            scroll: 0.0,
            scroll_x: 0.0,
            reveal: Some(Reveal::Nearest),
            dragging_bar: false,
            changes: Changes::default(),
            typed: None,
            pointed: None,
            caret: None,
        }
    }

    pub fn title(&self) -> String {
        self.document
            .path
            .as_deref()
            .and_then(|path| path.file_name())
            .map_or("Untitled".into(), |name| name.to_string_lossy().into())
    }

    pub fn reveal(&mut self, how: Reveal) {
        self.reveal = Some(how);
    }

    /// Picks the language again, after the file gets a new name.
    pub fn renamed(&mut self) {
        self.highlighter = Highlighter::new(language_for(self.document.path.as_deref()));
    }
}

pub fn editor_id() -> Id {
    Id::unique("editor")
}

/// Places found by the search bar. `current` is the one the cursor is on.
#[derive(Default)]
pub struct Matches {
    pub ranges: Vec<Range<usize>>,
    pub current: Option<usize>,
}

struct Metrics {
    area: Rect,
    text: Rect,
    row: f32,
    letter: f32,
    font: FontId,
}

impl Metrics {
    fn rows(&self) -> f64 {
        f64::from(self.area.height() / self.row)
    }
}

pub fn show(
    ui: &mut Ui,
    tab: &mut Tab,
    matches: &Matches,
    about: &[Piece],
    theme: &Theme,
    size: f32,
) -> Response {
    let area = ui.available_rect_before_wrap();
    let response = ui.interact(area, editor_id(), Sense::click_and_drag());
    let font = FontId::monospace(size);
    let (letter, natural_row) =
        ui.fonts_mut(|fonts| (fonts.glyph_width(&font, '0'), fonts.row_height(&font)));
    let digits = tab.document.line_count().ilog10().max(2) as f32 + 1.0;
    let gutter = (digits + 3.0) * letter;
    let metrics = Metrics {
        area,
        text: Rect::from_min_max(
            area.min + vec2(gutter, 0.0),
            area.max - vec2(SCROLLBAR, 0.0),
        ),
        row: (natural_row * 1.3).round(),
        letter,
        font,
    };

    if response.has_focus() {
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(editor_id(), filter));
        keyboard(ui, tab, metrics.rows() as usize);
    }
    mouse(ui, tab, &response, &metrics);

    if let Some(from) = tab.document.take_changed_from() {
        tab.highlighter.changed_from(from);
    }
    wheel(ui, tab, &response, &metrics);
    if let Some(how) = tab.reveal.take() {
        bring_into_view(tab, &metrics, how);
    }
    let last_line = tab.document.line_count() - 1;
    tab.scroll = tab.scroll.clamp(0.0, last_line as f64);

    let first = tab.scroll as usize;
    let last = (first + metrics.rows() as usize + 1).min(last_line);
    if !tab.highlighter.read_to(&tab.document, last, SCAN_BUDGET) {
        ui.ctx().request_repaint();
    }
    let (problems, caret) = paint(
        ui,
        tab,
        matches,
        theme,
        &metrics,
        first..last + 1,
        &response,
    );
    let pointed = response.hover_pos().and_then(|pointer| {
        let under = |(place, _): &&(Rect, usize)| place.contains(pointer);
        problems.iter().find(under)
    });
    let problem = pointed.map(|(_, index)| *index);
    if problem.is_some() || !about.is_empty() {
        explain(&response, &tab.document, problem, about, theme);
    }
    tab.caret = caret;
    tab.pointed = response
        .hover_pos()
        .and_then(|pointer| character_at(ui, tab, &metrics, pointer));
    response
}

// ---- Input ----

fn keyboard(ui: &mut Ui, tab: &mut Tab, rows: usize) {
    let events = ui.input(|input| input.events.clone());
    for event in events {
        let document = &mut tab.document;
        let handled = match event {
            Event::Text(text) => {
                for c in text.chars() {
                    document.type_char(c);
                }
                tab.typed = text.chars().last();
                true
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                document.paste(&text);
                true
            }
            Event::Paste(text) => {
                document.paste(&text);
                true
            }
            Event::Copy => {
                ui.ctx().copy_text(document.copy());
                false
            }
            Event::Cut => {
                ui.ctx().copy_text(document.cut());
                true
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => press(document, key, modifiers, rows),
            _ => false,
        };
        if handled {
            tab.reveal = Some(Reveal::Nearest);
        }
    }
}

/// Keys for moving and deleting. Everything else is a command, listed in `commands.rs`.
fn press(document: &mut Document, key: Key, modifiers: Modifiers, rows: usize) -> bool {
    let ctrl = modifiers.command;
    if modifiers.alt {
        return false;
    }
    let motion = match key {
        Key::ArrowLeft if ctrl => Motion::WordLeft,
        Key::ArrowRight if ctrl => Motion::WordRight,
        Key::ArrowLeft => Motion::Left,
        Key::ArrowRight => Motion::Right,
        Key::ArrowUp if !ctrl => Motion::Up(1),
        Key::ArrowDown if !ctrl => Motion::Down(1),
        Key::PageUp => Motion::Up(rows.saturating_sub(2).max(1)),
        Key::PageDown => Motion::Down(rows.saturating_sub(2).max(1)),
        Key::Home if ctrl => Motion::DocumentStart,
        Key::End if ctrl => Motion::DocumentEnd,
        Key::Home => Motion::LineStart,
        Key::End => Motion::LineEnd,
        _ => {
            match key {
                Key::Enter => document.new_line(),
                Key::Backspace if ctrl => document.delete_word(false),
                Key::Delete if ctrl => document.delete_word(true),
                Key::Backspace => document.backspace(),
                Key::Delete => document.delete_forward(),
                Key::Tab if ctrl => return false,
                Key::Tab if modifiers.shift => document.outdent(),
                Key::Tab => document.indent(),
                Key::Escape => document.collapse(),
                _ => return false,
            }
            return true;
        }
    };
    document.move_by(motion, modifiers.shift);
    true
}

fn mouse(ui: &mut Ui, tab: &mut Tab, response: &Response, metrics: &Metrics) {
    let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) else {
        return;
    };
    let pressed = response.contains_pointer() && ui.input(|input| input.pointer.primary_pressed());
    let down = ui.input(|input| input.pointer.primary_down());
    let modifiers = ui.input(|input| input.modifiers);
    let on_bar = pointer.x >= metrics.text.right();

    if response.contains_pointer() {
        ui.ctx()
            .set_cursor_icon(if pointer.x < metrics.text.left() || on_bar {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            });
    }
    if pressed {
        response.request_focus();
        tab.dragging_bar = on_bar;
    }
    if !down {
        tab.dragging_bar = false;
    }
    if tab.dragging_bar {
        let part = (pointer.y - metrics.area.top()) / metrics.area.height();
        tab.scroll = f64::from(part) * tab.document.line_count() as f64 - metrics.rows() / 2.0;
        return;
    }

    let at = position_at(ui, tab, metrics, pointer);
    let document = &mut tab.document;
    if response.triple_clicked() || (pressed && pointer.x < metrics.text.left()) {
        let line = document.line_range(document.line_of(at));
        document.select(line.start, line.end);
    } else if response.double_clicked() {
        let word = document.word_around(at);
        document.select(word.start, word.end);
    } else if pressed && modifiers.alt {
        document.add_selection(Selection::caret(at));
    } else if pressed && modifiers.shift {
        document.select(document.primary().anchor, at);
    } else if pressed {
        document.select(at, at);
    } else if response.dragged() && down {
        let mut all = document.selections().to_vec();
        if let Some(primary) = all.last_mut() {
            *primary = Selection::new(primary.anchor, at);
        }
        document.set_selections(all);
        if !metrics.area.y_range().contains(pointer.y) {
            tab.reveal = Some(Reveal::Nearest);
            ui.ctx().request_repaint();
        }
    }
}

fn wheel(ui: &mut Ui, tab: &mut Tab, response: &Response, metrics: &Metrics) {
    if !response.contains_pointer() {
        return;
    }
    let delta = ui.input(|input| input.smooth_scroll_delta());
    tab.scroll -= f64::from(delta.y / metrics.row);
    if delta.x != 0.0 {
        let first = tab.scroll.max(0.0) as usize;
        let last = (first + metrics.rows() as usize + 1).min(tab.document.line_count());
        let widest = (first..last)
            .map(|line| tab.document.line_len(line))
            .max()
            .unwrap_or(0);
        let most = (widest as f32 + 4.0) * metrics.letter - metrics.text.width();
        tab.scroll_x = (tab.scroll_x - delta.x).clamp(0.0, most.max(0.0));
    }
}

fn bring_into_view(tab: &mut Tab, metrics: &Metrics, how: Reveal) {
    let (line, column) = tab.document.position(tab.document.primary().head);
    let rows = metrics.rows();
    let line_at = line as f64;
    let margin = 3.0f64.min(rows / 4.0);
    let visible = line_at >= tab.scroll && line_at + 1.0 <= tab.scroll + rows;
    if how == Reveal::Centre && !visible {
        tab.scroll = line_at - rows / 2.0;
    }
    tab.scroll = tab
        .scroll
        .max(line_at + 1.0 + margin - rows)
        .min((line_at - margin).max(0.0));

    // Very long lines are drawn without widening tabs, so a column is a cell there.
    let cells = if tab.document.line_len(line) > LONG_LINE {
        column
    } else {
        let before = tab.document.line(line);
        before
            .chars()
            .take(column)
            .fold(0, |cell, c| cell + cell_width(c, cell))
    };
    let x = cells as f32 * metrics.letter;
    let width = metrics.text.width();
    let margin = (4.0 * metrics.letter).min(width / 4.0);
    tab.scroll_x = tab
        .scroll_x
        .max(x + margin - width)
        .min((x - margin).max(0.0));
}

// ---- Layout ----

/// A line ready to draw, and the means to convert between columns and x positions.
struct Line {
    galley: Arc<Galley>,
    /// The first column that was laid out. Not 0 only in very long lines.
    first: usize,
    letter: f32,
    /// Where each column sits in the drawn text, when tabs make them differ.
    drawn: Option<Vec<usize>>,
}

impl Line {
    fn x(&self, column: usize) -> f32 {
        let start = self.first as f32 * self.letter;
        let Some(within) = column.checked_sub(self.first) else {
            return column as f32 * self.letter;
        };
        let at = match &self.drawn {
            Some(drawn) => drawn[within.min(drawn.len() - 1)],
            None => within,
        };
        start + self.galley.pos_from_cursor(CCursor::new(at)).min.x
    }

    fn column(&self, x: f32) -> usize {
        let x = x - self.first as f32 * self.letter;
        let at: usize = self.galley.cursor_from_pos(vec2(x, 1.0)).index.into();
        let Some(drawn) = &self.drawn else {
            return self.first + at;
        };
        let after = drawn.partition_point(|position| *position < at);
        // Inside a tab, go to whichever side is closer.
        let closer_before =
            after > 0 && after < drawn.len() && at - drawn[after - 1] < drawn[after] - at;
        self.first + after.min(drawn.len() - 1) - usize::from(closer_before)
    }
}

fn layout(ui: &Ui, tab: &Tab, metrics: &Metrics, line: usize, theme: Option<&Theme>) -> Line {
    let slice = tab.document.line(line);
    let length = slice.len_chars();
    let (first, take) = if length > LONG_LINE {
        let first = (tab.scroll_x / metrics.letter) as usize;
        let first = first.saturating_sub(10).min(length);
        let columns = (metrics.text.width() / metrics.letter) as usize + 30;
        (first, columns.min(length - first))
    } else {
        (0, length)
    };
    let text = slice.slice(first..first + take).to_string();
    let from = slice.char_to_byte(first);

    let mut job = LayoutJob {
        break_on_newline: false,
        ..Default::default()
    };
    let mut drawn = text.contains('\t').then(Vec::new);
    let mut cell = 0;
    let mut add = |piece: &str, color: Color32| {
        let format = TextFormat {
            font_id: metrics.font.clone(),
            line_height: Some(metrics.row),
            valign: Align::Center,
            color,
            ..Default::default()
        };
        match &mut drawn {
            None => job.append(piece, 0.0, format),
            Some(drawn) => {
                let mut wide = String::with_capacity(piece.len() + TAB_WIDTH);
                for c in piece.chars() {
                    drawn.push(cell);
                    let width = cell_width(c, cell);
                    if c == '\t' {
                        wide.extend(std::iter::repeat_n(' ', width));
                    } else {
                        wide.push(c);
                    }
                    cell += width;
                }
                job.append(&wide, 0.0, format);
            }
        }
    };
    let spans = match theme {
        Some(_) => tab.highlighter.spans(&tab.document, line),
        None => Vec::new(),
    };
    let color = |token| theme.map_or(Color32::PLACEHOLDER, |theme| theme.token(token));
    let mut done = 0;
    for (range, token) in spans {
        // Long lines are cut, so move each span into the part being shown.
        let start = range.start.saturating_sub(from).clamp(done, text.len());
        let end = range.end.saturating_sub(from).clamp(start, text.len());
        add(&text[done..start], color(Token::Plain));
        add(&text[start..end], color(token));
        done = end;
    }
    add(&text[done..], color(Token::Plain));
    if let Some(drawn) = &mut drawn {
        drawn.push(cell);
    }
    Line {
        galley: ui.fonts_mut(|fonts| fonts.layout_job(job)),
        first,
        letter: metrics.letter,
        drawn,
    }
}

fn position_at(ui: &Ui, tab: &Tab, metrics: &Metrics, pointer: Pos2) -> usize {
    let row = f64::from((pointer.y - metrics.area.top()) / metrics.row) + tab.scroll;
    let line = (row.max(0.0) as usize).min(tab.document.line_count() - 1);
    let x = pointer.x - metrics.text.left() + tab.scroll_x;
    let column = layout(ui, tab, metrics, line, None).column(x.max(0.0));
    tab.document.offset(line, column)
}

/// The character under the pointer, or `None` past the end of a line.
fn character_at(ui: &Ui, tab: &Tab, metrics: &Metrics, pointer: Pos2) -> Option<usize> {
    if !metrics.text.contains(pointer) {
        return None;
    }
    let row = f64::from((pointer.y - metrics.area.top()) / metrics.row) + tab.scroll;
    let line = row as usize;
    if line >= tab.document.line_count() {
        return None;
    }
    let x = pointer.x - metrics.text.left() + tab.scroll_x;
    let drawn = layout(ui, tab, metrics, line, None);
    let length = tab.document.line_len(line);
    let nearest = drawn.column(x.max(0.0));
    // That is the closest gap between letters. Step back to the letter itself.
    let column = nearest - usize::from(nearest > 0 && drawn.x(nearest) > x);
    (column < length && x < drawn.x(length)).then(|| tab.document.line_start(line) + column)
}

// ---- Painting ----

/// Shows the problems under the pointer, and what is known about the name there.
fn explain(
    response: &Response,
    document: &Document,
    problem: Option<usize>,
    about: &[Piece],
    theme: &Theme,
) {
    egui::Tooltip::for_enabled(response)
        .at_pointer()
        .show(|ui| {
            ui.set_max_width(560.0);
            if let Some(index) = problem {
                let pointed = &document.problems[index].range;
                let overlaps =
                    |range: &Range<usize>| range.start <= pointed.end && pointed.start <= range.end;
                let here = document.problems.iter().filter(|p| overlaps(&p.range));
                for problem in here.take(4) {
                    let color = problem_color(problem.error, theme);
                    ui.label(egui::RichText::new(&problem.message).color(color));
                }
            }
            for (index, piece) in about.iter().enumerate() {
                if index > 0 || problem.is_some() {
                    ui.separator();
                }
                match piece {
                    Piece::Code(text) => ui.label(egui::RichText::new(text).monospace()),
                    Piece::Words(text) => ui.label(egui::RichText::new(text).color(theme.dim)),
                };
            }
        });
}

pub fn problem_color(error: bool, theme: &Theme) -> Color32 {
    if error { theme.error } else { theme.warning }
}

/// A wavy line along the bottom of `place`.
fn wave(painter: &egui::Painter, place: Rect, color: Color32) {
    const STEP: f32 = 2.5;
    let count = (place.width() / STEP).ceil() as usize;
    let points = (0..=count).map(|index| {
        let x = (place.left() + index as f32 * STEP).min(place.right());
        let y = place.bottom() - if index % 2 == 0 { 1.0 } else { 3.0 };
        egui::pos2(x, y)
    });
    painter.line(points.collect(), Stroke::new(1.2, color));
}

/// Returns where problems were drawn, with their positions in the document's list, and
/// where the main cursor was drawn.
fn paint(
    ui: &mut Ui,
    tab: &Tab,
    matches: &Matches,
    theme: &Theme,
    metrics: &Metrics,
    lines: Range<usize>,
    response: &Response,
) -> (Vec<(Rect, usize)>, Option<Rect>) {
    let document = &tab.document;
    let painter = ui.painter_at(metrics.area);
    painter.rect_filled(metrics.area, 0.0, theme.editor);
    let text_clip = Rect::from_min_max(metrics.text.min - vec2(2.0, 0.0), metrics.text.max);
    let inside = painter.with_clip_rect(text_clip.intersect(painter.clip_rect()));
    let origin = metrics.text.left() - tab.scroll_x;
    let top = |line: usize| {
        metrics.area.top() + ((line as f64 - tab.scroll) * f64::from(metrics.row)) as f32
    };

    let primary = document.primary();
    let cursor_line = document.line_of(primary.head);
    let focused = response.has_focus();
    let brackets = document.matching_bracket();
    let window = document.line_start(lines.start)..document.line_range(lines.end - 1).end;
    let first_match = matches
        .ranges
        .partition_point(|range| range.end <= window.start);
    let mut guide_depth = 0;
    let mut problems = Vec::new();
    let mut main_caret = None;
    // Warnings first, so errors are drawn over them.
    let mut near: Vec<usize> = (0..document.problems.len())
        .filter(|index| {
            let range = &document.problems[*index].range;
            range.start <= window.end && range.end >= window.start
        })
        .collect();
    near.sort_by_key(|index| document.problems[*index].error);

    // Between the line numbers and the text.
    let marks_left = metrics.text.left() - 1.4 * metrics.letter;
    let shown = lines.clone();
    for line in lines {
        let y = top(line);
        let start = document.line_start(line);
        let length = document.line_len(line);
        let end = start + length;
        let drawn = layout(ui, tab, metrics, line, Some(theme));
        let row = |from: f32, to: f32| {
            Rect::from_min_max(
                egui::pos2(origin + from, y),
                egui::pos2(origin + to, y + metrics.row),
            )
        };

        if line == cursor_line && primary.is_empty() {
            let whole = Rect::from_min_size(
                egui::pos2(metrics.area.left(), y),
                vec2(metrics.area.width(), metrics.row),
            );
            painter.rect_filled(whole, 0.0, theme.current_line);
        }

        let indent = document.leading_space(line).min(LONG_LINE);
        if length > 0 {
            guide_depth = (drawn.x(indent) / metrics.letter).round() as usize;
        }
        for cell in (TAB_WIDTH..guide_depth).step_by(TAB_WIDTH) {
            let x = origin + cell as f32 * metrics.letter;
            inside.vline(x, y..=y + metrics.row, Stroke::new(1.0, theme.border));
        }

        for (index, range) in matches.ranges.iter().enumerate().skip(first_match) {
            if range.start > end {
                break;
            }
            if range.end <= start {
                continue;
            }
            let color = if matches.current == Some(index) {
                theme.found_current
            } else {
                theme.found
            };
            let from = drawn.x(range.start.max(start) - start);
            let to = drawn.x(range.end.min(end) - start);
            inside.rect_filled(row(from, to), 2.0, color);
        }

        for selection in document.selections().iter().filter(|s| !s.is_empty()) {
            if selection.start() > end || selection.end() < start {
                continue;
            }
            let from = drawn.x(selection.start().max(start) - start);
            let mut to = drawn.x(selection.end().min(end) - start);
            if selection.end() > end {
                to += metrics.letter * 0.6;
            }
            inside.rect_filled(row(from, to), 2.0, theme.selection);
        }

        if let Some((a, b)) = brackets.filter(|_| focused) {
            for at in [a, b].into_iter().filter(|at| (start..end).contains(at)) {
                let place = row(drawn.x(at - start), drawn.x(at - start + 1));
                let stroke = Stroke::new(1.0, theme.faint);
                inside.rect_stroke(place, 2.0, stroke, egui::StrokeKind::Inside);
            }
        }

        let x = origin + drawn.first as f32 * metrics.letter;
        inside.galley(egui::pos2(x, y), drawn.galley.clone(), theme.text);

        for index in &near {
            let problem = &document.problems[*index];
            let range = &problem.range;
            let first_line = range.start >= start;
            // A problem over several lines skips the space before each one.
            let from = if first_line {
                range.start
            } else {
                start + indent
            };
            let to = range.end.min(end);
            if range.start > end || range.end < start || (!first_line && to <= from) {
                continue;
            }
            let from = drawn.x(from - start);
            // Something missing has no width, so always mark at least one letter.
            let to = drawn
                .x(to.max(range.start) - start)
                .max(from + metrics.letter);
            let place = row(from, to).intersect(metrics.text);
            if place.is_positive() {
                wave(&inside, place, problem_color(problem.error, theme));
                problems.push((place, *index));
            }
        }

        for selection in document.selections() {
            if selection.head < start || selection.head > end {
                continue;
            }
            let x = origin + drawn.x(selection.head - start);
            let caret =
                Rect::from_min_size(egui::pos2(x - 1.0, y + 1.0), vec2(2.0, metrics.row - 2.0));
            let color = if focused { theme.accent } else { theme.faint };
            inside.rect_filled(caret, 0.0, color);
            if selection.head == primary.head && text_clip.intersects(caret) {
                main_caret = Some(caret);
            }
            if focused && selection.head == primary.head {
                ui.output_mut(|output| {
                    output.ime = Some(egui::output::IMEOutput {
                        purpose: Default::default(),
                        rect: metrics.text,
                        cursor_rect: caret,
                        should_interrupt_composition: false,
                    });
                });
            }
        }

        let number_color = if line == cursor_line {
            theme.dim
        } else {
            theme.faint
        };
        painter.text(
            egui::pos2(
                metrics.text.left() - 2.0 * metrics.letter,
                y + metrics.row / 2.0,
            ),
            egui::Align2::RIGHT_CENTER,
            line + 1,
            metrics.font.clone(),
            number_color,
        );
    }
    for (range, change) in &tab.changes.marks {
        if range.start > shown.end || range.end < shown.start {
            continue;
        }
        if *change == Change::Deleted {
            // A small arrow pointing at the gap.
            let y = top(range.start).max(metrics.area.top() + 1.0);
            let points = [(0.0, -4.5), (6.0, 0.0), (0.0, 4.5)]
                .map(|(x, down)| egui::pos2(marks_left + x, y + down));
            let arrow = egui::Shape::convex_polygon(points.into(), theme.error, Stroke::NONE);
            painter.add(arrow);
            continue;
        }
        let from = top(range.start.max(shown.start));
        let to = top(range.end.min(shown.end));
        let bar = Rect::from_min_max(
            egui::pos2(marks_left, from),
            egui::pos2(marks_left + 3.0, to),
        );
        let color = if *change == Change::Added {
            theme.added
        } else {
            theme.changed
        };
        painter.rect_filled(bar, 0.0, color);
    }
    scrollbar(tab, matches, theme, metrics, &painter, response);
    // Errors were drawn last, so look at them first.
    problems.reverse();
    (problems, main_caret)
}

fn scrollbar(
    tab: &Tab,
    matches: &Matches,
    theme: &Theme,
    metrics: &Metrics,
    painter: &egui::Painter,
    response: &Response,
) {
    let document = &tab.document;
    let total = document.line_count() as f64 + metrics.rows() - 1.0;
    let height = f64::from(metrics.area.height());
    let y = |line: f64| metrics.area.top() + (line / total * height) as f32;
    let (left, right) = (metrics.text.right(), metrics.area.right());

    if document.line_count() as f64 > metrics.rows() {
        let length = (metrics.rows() / total * height).max(28.0) as f32;
        let thumb = Rect::from_min_size(
            egui::pos2(
                left + 3.0,
                y(tab.scroll).min(metrics.area.bottom() - length),
            ),
            vec2(SCROLLBAR - 6.0, length),
        );
        let active = tab.dragging_bar || response.hover_pos().is_some_and(|p| p.x >= left);
        painter.rect_filled(thumb, 3.0, if active { theme.faint } else { theme.border });
    }
    for error in [false, true] {
        let all = document.problems.iter().filter(|p| p.error == error);
        for problem in all {
            let mark = y(document.line_of(problem.range.start) as f64);
            let color = problem_color(error, theme);
            painter.hline(left + 3.0..=right - 3.0, mark, Stroke::new(2.0, color));
        }
    }
    // A mark for each search result. Beyond a few thousand they would only overlap.
    let step = matches.ranges.len().div_ceil(2_000).max(1);
    for range in matches.ranges.iter().step_by(step) {
        let mark = y(document.line_of(range.start) as f64);
        painter.hline(
            left + 3.0..=right - 3.0,
            mark,
            Stroke::new(2.0, theme.accent),
        );
    }
}
