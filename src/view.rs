//! Draws one document and turns mouse and keyboard input into edits.
//! Only the lines on screen are ever laid out, so file size doesn't matter.

use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use eframe::egui::{
    self, Align, Color32, CursorIcon, Event, EventFilter, FontId, Galley, Id, ImeEvent, Key,
    Modifiers, Pos2, Rangef, Rect, Response, Sense, Stroke, Ui,
    text::{CCursor, LayoutJob, TextFormat},
    vec2,
};

use crate::{
    clipboard,
    document::{Document, Motion, Selection, cell_width, tab_width},
    git::{Change, Changes},
    hover::Piece,
    icons,
    syntax::{Highlighter, Token, language_for},
    theme::Theme,
    widgets::typed_last,
    wrap::{Rows, width_of},
};

/// Lines longer than this are laid out only where they are visible.
const LONG_LINE: usize = 1_000;
/// Lines coloured per frame when jumping far into a big file.
const SCAN_BUDGET: usize = 20_000;
const SCROLLBAR: f32 = 12.0;
/// The space above the first line.
pub const TOP: f32 = 6.0;
/// How far left of the text, in letters, the marks of changes are,
const MARKS: f32 = 1.4;
/// and how much room the arrows that fold blocks have there.
const FOLD_ARROW: f32 = 0.95;

pub struct Tab {
    /// Different for every tab, and never used again.
    pub id: u64,
    pub document: Document,
    pub highlighter: Highlighter,
    /// The first visible line, and as a fraction, how much of it has scrolled away.
    scroll: f64,
    scroll_x: f32,
    /// Set after an edit or a jump, to bring the cursor back into view.
    reveal: Option<Reveal>,
    dragging_bar: bool,
    /// The button went down on something beside the text, so it selects nothing.
    pressed_beside: bool,
    /// Lines that differ from the last commit.
    pub changes: Changes,
    /// The last letter typed, until the app has looked at it.
    pub typed: Option<char>,
    /// The character under the pointer.
    pub pointed: Option<usize>,
    /// Where the main cursor is on screen.
    pub caret: Option<Rect>,
    /// A line whose change is shown in full, and the version of the text it is for.
    pub shown_change: Option<(usize, u64)>,
    /// Where that change is on screen.
    pub change_spot: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Reveal {
    Nearest,
    Centre,
}

impl Tab {
    pub fn new(document: Document) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            highlighter: Highlighter::new(language_for(document.path.as_deref())),
            document,
            scroll: 0.0,
            scroll_x: 0.0,
            reveal: Some(Reveal::Nearest),
            dragging_bar: false,
            pressed_beside: false,
            changes: Changes::default(),
            typed: None,
            pointed: None,
            caret: None,
            shown_change: None,
            change_spot: None,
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

/// The editor, or the one on the right when two files are side by side.
pub fn editor_id(right: bool) -> Id {
    Id::unique(if right { "editor_right" } else { "editor" })
}

/// How to show a document.
pub struct Look<'a> {
    pub id: Id,
    pub matches: &'a Matches,
    /// What is known about the name under the pointer.
    pub about: &'a [Piece],
    pub theme: &'a Theme,
    pub size: f32,
    pub wrap: bool,
    /// The page is already there, because it also has a title.
    pub has_page: bool,
}

/// Places found by the search bar. `current` is the one the cursor is on.
#[derive(Default)]
pub struct Matches {
    pub ranges: Vec<Range<usize>>,
    pub current: Option<usize>,
}

struct Metrics {
    area: Rect,
    /// Where the first line begins, as long as nothing has scrolled away.
    top: f32,
    text: Rect,
    row: f32,
    letter: f32,
    font: FontId,
    /// How many cells fit in a row, if long lines are to be wrapped.
    wrap: Option<usize>,
}

impl Metrics {
    fn rows(&self) -> f64 {
        f64::from((self.area.bottom() - self.top) / self.row)
    }

    /// Where the scroll bar goes. It stays clear of the round corners.
    fn track(&self) -> Rangef {
        self.area.y_range().shrink(6.0)
    }
}

/// Where lines are on screen, with word wrap and folded blocks taken into account. A place
/// is a line and the rows above it within that line, which can be a fraction.
struct Ground<'a> {
    document: &'a Document,
    wrap: Option<usize>,
    hidden: Vec<Range<usize>>,
}

type Spot = (usize, f64);

impl<'a> Ground<'a> {
    fn new(document: &'a Document, wrap: Option<usize>) -> Self {
        Self {
            document,
            wrap,
            hidden: document.hidden(),
        }
    }

    /// Every line takes one row, so simple sums will do.
    fn is_plain(&self) -> bool {
        self.wrap.is_none() && self.hidden.is_empty()
    }

    fn rows(&self, line: usize) -> Rows {
        Rows::of(self.document.line(line), self.wrap)
    }

    fn count(&self, line: usize) -> f64 {
        self.rows(line).count() as f64
    }

    fn hiding(&self, line: usize) -> Option<&Range<usize>> {
        let after = self.hidden.partition_point(|lines| lines.end <= line);
        self.hidden.get(after).filter(|lines| lines.contains(&line))
    }

    /// The line itself, or the one that stays in view when it is hidden.
    fn shown(&self, line: usize) -> usize {
        self.hiding(line).map_or(line, |lines| lines.start - 1)
    }

    fn next(&self, line: usize) -> Option<usize> {
        let next = self.hiding(line + 1).map_or(line + 1, |lines| lines.end);
        (next < self.document.line_count()).then_some(next)
    }

    fn previous(&self, line: usize) -> Option<usize> {
        Some(self.shown(line.checked_sub(1)?))
    }

    fn spot(&self, scroll: f64) -> Spot {
        let last = self.document.line_count() - 1;
        let line = (scroll.max(0.0) as usize).min(last);
        let shown = self.shown(line);
        if shown != line {
            return (shown, 0.0);
        }
        let part = (scroll.max(0.0) - line as f64).clamp(0.0, 1.0);
        let count = if self.is_plain() {
            1.0
        } else {
            self.count(line)
        };
        (line, part * count)
    }

    fn scroll(&self, (line, row): Spot) -> f64 {
        if self.is_plain() {
            return line as f64 + row;
        }
        line as f64 + row / self.count(line)
    }

    /// The place some rows further down, or up if `by` is negative.
    fn walk(&self, (mut line, row): Spot, by: f64) -> Spot {
        let mut row = row + by;
        if self.is_plain() {
            let last = self.document.line_count() - 1;
            let at = (line as f64 + row).clamp(0.0, last as f64);
            return (at as usize, at.fract());
        }
        while row < 0.0 {
            let Some(previous) = self.previous(line) else {
                return (line, 0.0);
            };
            line = previous;
            row += self.count(line);
        }
        loop {
            let count = self.count(line);
            let Some(next) = self.next(line) else {
                return (line, row.min(count - 1.0));
            };
            if row < count {
                return (line, row);
            }
            row -= count;
            line = next;
        }
    }
}

/// A line that is at least partly in view.
struct Placed {
    line: usize,
    top: f32,
    rows: Rows,
}

impl Placed {
    fn bottom(&self, metrics: &Metrics) -> f32 {
        self.top + self.rows.count() as f32 * metrics.row
    }

    /// The rows of it that are in view.
    fn in_view(&self, metrics: &Metrics) -> Range<usize> {
        let count = self.rows.count();
        let above = |y: f32| ((y - self.top) / metrics.row).max(0.0) as usize;
        let first = above(metrics.area.top()).min(count - 1);
        let last = above(metrics.area.bottom()) + 1;
        first..last.clamp(first + 1, count)
    }
}

fn lines_in_view(ground: &Ground, metrics: &Metrics, scroll: f64) -> Vec<Placed> {
    let (line, row) = ground.spot(scroll);
    // The end of what has scrolled away still shows in the space above the first line.
    let above = f64::from((metrics.top - metrics.area.top()) / metrics.row);
    let above = if line == 0 { above.min(row) } else { above };
    let (line, row) = ground.walk((line, row), -above);
    let mut top = f64::from(metrics.top) - (above + row) * f64::from(metrics.row);
    let mut placed = Vec::new();
    let mut next = Some(line);
    while let Some(line) = next.filter(|_| top < f64::from(metrics.area.bottom())) {
        let rows = ground.rows(line);
        let height = rows.count() as f64 * f64::from(metrics.row);
        placed.push(Placed {
            line,
            top: top as f32,
            rows,
        });
        top += height;
        next = ground.next(line);
    }
    placed
}

pub fn show(ui: &mut Ui, tab: &mut Tab, look: &Look) -> Response {
    let area = ui.available_rect_before_wrap();
    let response = ui.interact(area, look.id, Sense::click_and_drag());
    let font = FontId::monospace(look.size);
    let letter = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
    let digits = tab.document.line_count().ilog10().max(2) as f32 + 1.0;
    let gutter = (digits + 3.0) * letter;
    let text = Rect::from_min_max(
        area.min + vec2(gutter, 0.0),
        area.max - vec2(SCROLLBAR, 0.0),
    );
    // One cell stays free for a cursor at the end.
    let fits = ((text.width() / letter).max(1.0) as usize).saturating_sub(1);
    let metrics = Metrics {
        area,
        top: area.top() + TOP,
        text,
        row: row_height(look.size),
        letter,
        font,
        wrap: look.wrap.then_some(fits),
    };

    if response.has_focus() {
        // While its menu is open, the keys are for that.
        let typing = !response.context_menu_opened();
        let filter = EventFilter {
            tab: typing,
            horizontal_arrows: typing,
            vertical_arrows: typing,
            escape: typing,
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(look.id, filter));
        if typing {
            keyboard(ui, tab, &metrics);
        }
    }
    mouse(ui, tab, &response, &metrics);

    if let Some(from) = tab.document.take_changed_from() {
        tab.highlighter.changed_from(from);
    }
    wheel(ui, tab, &response, &metrics);
    tab.document.unfold_cursors();
    if let Some(how) = tab.reveal.take() {
        bring_into_view(tab, &metrics, how);
    }
    let ground = Ground::new(&tab.document, metrics.wrap);
    tab.scroll = ground.scroll(ground.walk(ground.spot(tab.scroll), 0.0));
    let placed = lines_in_view(&ground, &metrics, tab.scroll);
    let last = placed.last().map_or(0, |placed| placed.line);
    if !tab.highlighter.read_to(&tab.document, last, SCAN_BUDGET) {
        ui.ctx().request_repaint();
    }
    let painted = paint(ui, tab, look, &metrics, &placed, &response);
    let pointed = response.hover_pos().and_then(|pointer| {
        let under = |(place, _): &&(Rect, usize)| place.contains(pointer);
        painted.problems.iter().find(under)
    });
    let problem = pointed.map(|(_, index)| *index);
    let known = problem.is_some() || !look.about.is_empty();
    if known && !typed_last(ui.ctx()) {
        explain(&response, &tab.document, problem, look.about, look.theme);
    }
    tab.caret = painted.caret;
    tab.change_spot = painted.change;
    tab.pointed = response
        .hover_pos()
        .and_then(|pointer| character_at(ui, tab, &metrics, &placed, pointer));
    response
}

// ---- Input ----

fn keyboard(ui: &mut Ui, tab: &mut Tab, metrics: &Metrics) {
    let events = ui.input(|input| input.events.clone());
    let words = clipboard::words_selected(ui.ctx());
    for event in events {
        let document = &mut tab.document;
        let handled = match event {
            Event::Copy | Event::Cut if words => false,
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
                clipboard::paste(ui.ctx(), document, &text);
                true
            }
            Event::Copy => {
                clipboard::copy(ui.ctx(), document);
                false
            }
            Event::Cut => {
                clipboard::cut(ui.ctx(), document);
                true
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => press(document, key, modifiers, metrics),
            _ => false,
        };
        if handled {
            tab.reveal = Some(Reveal::Nearest);
            if words {
                clipboard::unselect_words(ui.ctx());
            }
        }
    }
}

/// How far apart rows are, for text of this size. The same for every font.
pub fn row_height(size: f32) -> f32 {
    (size * 1.55).round()
}

/// Keys for moving and deleting. Everything else is a command, listed in `commands.rs`.
fn press(document: &mut Document, key: Key, modifiers: Modifiers, metrics: &Metrics) -> bool {
    let rows = metrics.rows() as usize;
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
    let by = match motion {
        Motion::Up(count) => -(count as f64),
        Motion::Down(count) => count as f64,
        _ => 0.0,
    };
    let ground = Ground::new(document, metrics.wrap);
    if by == 0.0 || ground.is_plain() {
        document.move_by(motion, modifiers.shift);
        return true;
    }
    let heads = document.selections().iter();
    let heads = heads.map(|s| by_rows(&ground, s, by)).collect();
    document.place_heads(heads, modifiers.shift);
    true
}

/// Where a cursor goes when it moves some rows up or down, and the cell it aims for.
fn by_rows(ground: &Ground, s: &Selection, by: f64) -> (usize, usize) {
    let document = ground.document;
    let (line, column) = document.position(s.head);
    let rows = ground.rows(line);
    let row = rows.row_of(column);
    let letters = |line: usize, range: Range<usize>| -> Vec<char> {
        document.line(line).slice(range).chars().collect()
    };
    let goal = s.goal().unwrap_or_else(|| {
        let before = letters(line, rows.start(row)..column);
        let hang = rows.hang(row);
        before
            .iter()
            .fold(hang, |cell, c| cell + width_of(*c, cell))
    });
    let from = (ground.shown(line), row as f64);
    let (line, row) = ground.walk(from, by);
    if (line, row) == from {
        let edge = if by < 0.0 { 0 } else { document.len() };
        return (edge, goal);
    }
    let (rows, row) = (ground.rows(line), row as usize);
    let end = rows.end(row, document.line_len(line));
    let mut column = rows.start(row);
    let mut cell = rows.hang(row);
    for c in letters(line, column..end) {
        cell += width_of(c, cell);
        if cell > goal {
            break;
        }
        column += 1;
    }
    // The end of a row is also the start of the next one, and counts as that.
    if row + 1 < rows.count() {
        column = column.min(end - 1);
    }
    (document.line_start(line) + column, goal)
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
    let menu = ui.input(|input| input.pointer.secondary_pressed());
    if menu && response.contains_pointer() && !on_bar {
        response.request_focus();
        // The menu is for what is selected, if that is where the pointer is.
        let at = position_at(ui, tab, metrics, pointer);
        let around = |s: &Selection| !s.is_empty() && (s.start()..=s.end()).contains(&at);
        if !tab.document.selections().iter().any(around) {
            tab.document.select(at, at);
        }
    }
    if tab.pressed_beside {
        tab.pressed_beside = down;
        return;
    }
    if tab.dragging_bar {
        let part = (pointer.y - metrics.track().min) / metrics.track().span();
        let middle = f64::from(part) * tab.document.line_count() as f64;
        tab.scroll = (middle - metrics.rows() / 2.0).max(0.0);
        return;
    }

    if pressed && press_beside(tab, metrics, pointer) {
        tab.pressed_beside = true;
        return;
    }
    if pressed {
        tab.shown_change = None;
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

/// Clicks beside the text: on the mark of a change, on the arrow that folds a block, or on
/// the dots after a folded one. Returns whether there was one.
fn press_beside(tab: &mut Tab, metrics: &Metrics, pointer: Pos2) -> bool {
    let ground = Ground::new(&tab.document, metrics.wrap);
    let placed = lines_in_view(&ground, metrics, tab.scroll);
    let Some(placed) = placed.iter().find(|one| pointer.y < one.bottom(metrics)) else {
        return false;
    };
    let line = placed.line;
    let left = metrics.text.left();
    let folded = tab.document.is_folded(line);
    if pointer.x >= left {
        if !folded || placed.rows.count() > 1 {
            return false;
        }
        let letters = tab.document.line(line);
        let cells = letters
            .chars()
            .fold(0, |cell, c| cell + cell_width(c, cell));
        let end = left - tab.scroll_x + cells as f32 * metrics.letter;
        let on_dots = (end..end + 4.0 * metrics.letter).contains(&pointer.x);
        if on_dots {
            tab.document.toggle_fold(line);
        }
        return on_dots;
    }
    if pointer.x >= left - FOLD_ARROW * metrics.letter {
        let folds = folded || tab.document.can_fold(line);
        if folds {
            tab.document.toggle_fold(line);
        }
        return folds;
    }
    let on_marks = pointer.x >= left - (MARKS + 0.5) * metrics.letter;
    if !on_marks || tab.changes.at_line(&tab.document, line).is_none() {
        return false;
    }
    let shown = (line, tab.document.revision);
    tab.shown_change = (tab.shown_change != Some(shown)).then_some(shown);
    true
}

fn wheel(ui: &mut Ui, tab: &mut Tab, response: &Response, metrics: &Metrics) {
    if !response.contains_pointer() {
        return;
    }
    let delta = ui.input(|input| input.smooth_scroll_delta());
    if delta.y != 0.0 {
        let ground = Ground::new(&tab.document, metrics.wrap);
        let rows = -f64::from(delta.y / metrics.row);
        tab.scroll = ground.scroll(ground.walk(ground.spot(tab.scroll), rows));
    }
    if delta.x != 0.0 && metrics.wrap.is_none() {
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
    let ground = Ground::new(&tab.document, metrics.wrap);
    let target = (line, ground.rows(line).row_of(column) as f64);
    let above = |by: f64| ground.scroll(ground.walk(target, -by));
    let margin = 3.0f64.min(rows / 4.0);
    let visible = ground.scroll(target) >= tab.scroll && above(rows - 1.0) <= tab.scroll;
    if how == Reveal::Centre && !visible {
        tab.scroll = above(rows / 2.0);
    }
    tab.scroll = tab
        .scroll
        .max(above(rows - 1.0 - margin))
        .min(above(margin));
    if metrics.wrap.is_some() {
        tab.scroll_x = 0.0;
        return;
    }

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

/// One row of a line, ready to draw, and the means to convert between columns and x
/// positions.
struct Row {
    galley: Arc<Galley>,
    /// The columns that belong to this row.
    columns: Range<usize>,
    /// The first column that was laid out. Only in very long lines is it not the first.
    first: usize,
    /// Where that is.
    left: f32,
    letter: f32,
    /// Where each column sits in the drawn text, when tabs make them differ.
    drawn: Option<Vec<usize>>,
}

impl Row {
    fn x(&self, column: usize) -> f32 {
        let Some(within) = column.checked_sub(self.first) else {
            return self.left - (self.first - column) as f32 * self.letter;
        };
        let at = match &self.drawn {
            Some(drawn) => drawn[within.min(drawn.len() - 1)],
            None => within,
        };
        self.left + self.galley.pos_from_cursor(CCursor::new(at)).min.x
    }

    fn column(&self, x: f32) -> usize {
        let within = vec2(x - self.left, 1.0);
        let at: usize = self.galley.cursor_from_pos(within).index.into();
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

/// Lays out some rows of a line.
fn layout(
    ui: &Ui,
    tab: &Tab,
    metrics: &Metrics,
    line: usize,
    rows: &Rows,
    wanted: Range<usize>,
    theme: Option<&Theme>,
) -> Vec<Row> {
    let slice = tab.document.line(line);
    let length = slice.len_chars();
    let spans = match theme {
        Some(_) => tab.highlighter.spans(&tab.document, line),
        None => Vec::new(),
    };
    let color = |token| theme.map_or(Color32::PLACEHOLDER, |theme| theme.token(token));
    wanted
        .map(|row| {
            let columns = rows.start(row)..rows.end(row, length);
            let hang = rows.hang(row);
            let (laid_out, left) = if metrics.wrap.is_none() && length > LONG_LINE {
                let first = (tab.scroll_x / metrics.letter) as usize;
                let first = first.saturating_sub(10).min(length);
                let count = (metrics.text.width() / metrics.letter) as usize + 30;
                (first..(first + count).min(length), first)
            } else {
                (columns.clone(), hang)
            };
            let text = slice.slice(laid_out.clone()).to_string();
            let from = slice.char_to_byte(laid_out.start);
            let mut pieces = Vec::new();
            let mut done = 0;
            for (range, token) in &spans {
                // Only part of the line is laid out, so move each span into that part.
                let start = range.start.saturating_sub(from).clamp(done, text.len());
                let end = range.end.saturating_sub(from).clamp(start, text.len());
                pieces.push((&text[done..start], color(Token::Plain)));
                pieces.push((&text[start..end], color(*token)));
                done = end;
            }
            pieces.push((&text[done..], color(Token::Plain)));
            let (galley, drawn) = lay_out(ui, metrics, &pieces, hang);
            Row {
                galley,
                columns,
                first: laid_out.start,
                left: left as f32 * metrics.letter,
                letter: metrics.letter,
                drawn,
            }
        })
        .collect()
}

/// Lays out coloured text, with tabs widened. `hang` is how many cells come before it.
fn lay_out(
    ui: &Ui,
    metrics: &Metrics,
    pieces: &[(&str, Color32)],
    hang: usize,
) -> (Arc<Galley>, Option<Vec<usize>>) {
    let mut job = LayoutJob {
        break_on_newline: false,
        ..Default::default()
    };
    let has_tabs = pieces.iter().any(|(piece, _)| piece.contains('\t'));
    let mut drawn = has_tabs.then(Vec::new);
    let mut cell = hang;
    for (piece, color) in pieces {
        let format = TextFormat {
            font_id: metrics.font.clone(),
            line_height: Some(metrics.row),
            valign: Align::Center,
            color: *color,
            ..Default::default()
        };
        let Some(drawn) = &mut drawn else {
            job.append(piece, 0.0, format);
            continue;
        };
        let mut wide = String::with_capacity(piece.len() + tab_width());
        for c in piece.chars() {
            drawn.push(cell - hang);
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
    if let Some(drawn) = &mut drawn {
        drawn.push(cell - hang);
    }
    (ui.fonts_mut(|fonts| fonts.layout_job(job)), drawn)
}

fn position_at(ui: &Ui, tab: &Tab, metrics: &Metrics, pointer: Pos2) -> usize {
    let ground = Ground::new(&tab.document, metrics.wrap);
    let down = f64::from((pointer.y - metrics.top) / metrics.row);
    let (line, row) = ground.walk(ground.spot(tab.scroll), down);
    let rows = ground.rows(line);
    let row = (row as usize).min(rows.count() - 1);
    let x = pointer.x - metrics.text.left() + tab.scroll_x;
    let laid_out = layout(ui, tab, metrics, line, &rows, row..row + 1, None);
    let mut column = laid_out[0].column(x.max(0.0));
    if row + 1 < rows.count() {
        column = column.min(laid_out[0].columns.end - 1);
    }
    tab.document.offset(line, column)
}

/// The character under the pointer, or `None` past the end of a line.
fn character_at(
    ui: &Ui,
    tab: &Tab,
    metrics: &Metrics,
    placed: &[Placed],
    pointer: Pos2,
) -> Option<usize> {
    if !metrics.text.contains(pointer) {
        return None;
    }
    let under = |one: &&Placed| pointer.y >= one.top && pointer.y < one.bottom(metrics);
    let Placed { line, top, rows } = placed.iter().find(under)?;
    let row = ((pointer.y - top) / metrics.row) as usize;
    let row = row.min(rows.count() - 1);
    let laid_out = layout(ui, tab, metrics, *line, rows, row..row + 1, None);
    let drawn = laid_out.first()?;
    let Range { start, end } = drawn.columns;
    let x = pointer.x - metrics.text.left() + tab.scroll_x;
    let nearest = drawn.column(x);
    // That is the closest gap between letters. Step back to the letter itself.
    let column = nearest - usize::from(nearest > start && drawn.x(nearest) > x);
    let on_text = column < end && x >= drawn.x(start) && x < drawn.x(end);
    on_text.then(|| tab.document.line_start(*line) + column)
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

/// Where things were drawn that the pointer or a pop-up needs to find.
struct Painted {
    /// With their positions in the document's list.
    problems: Vec<(Rect, usize)>,
    /// The main cursor.
    caret: Option<Rect>,
    /// The change that is shown in full.
    change: Option<Rect>,
}

fn paint(
    ui: &mut Ui,
    tab: &Tab,
    look: &Look,
    metrics: &Metrics,
    placed: &[Placed],
    response: &Response,
) -> Painted {
    let (theme, matches) = (look.theme, look.matches);
    let document = &tab.document;
    let painter = ui.painter_at(metrics.area);
    if !look.has_page {
        crate::panels::page(&painter, metrics.area, theme);
    }
    let text_clip = Rect::from_min_max(metrics.text.min - vec2(2.0, 0.0), metrics.text.max);
    let inside = painter.with_clip_rect(text_clip.intersect(painter.clip_rect()));
    let origin = metrics.text.left() - tab.scroll_x;

    let primary = document.primary();
    let cursor_line = document.line_of(primary.head);
    let focused = response.has_focus();
    let brackets = document.matching_bracket();
    let first_line = placed.first().map_or(0, |one| one.line);
    let last_line = placed.last().map_or(0, |one| one.line);
    let window = document.line_start(first_line)..document.line_range(last_line).end;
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
    let in_gutter = response
        .hover_pos()
        .is_some_and(|pointer| pointer.x < metrics.text.left());

    for one in placed {
        let line = one.line;
        let start = document.line_start(line);
        let length = document.line_len(line);
        let end = start + length;
        let shown = one.in_view(metrics);
        let last_shown = shown.end == one.rows.count();
        let drawn = layout(
            ui,
            tab,
            metrics,
            line,
            &one.rows,
            shown.clone(),
            Some(theme),
        );
        let top = |row: usize| one.top + row as f32 * metrics.row;
        // Where a stretch of the line is: one piece for each row it is in.
        let pieces = |from: usize, to: usize| -> Vec<Rect> {
            let rows = shown.clone().zip(&drawn);
            rows.filter_map(|(row, drawn)| {
                let Range { start, end } = drawn.columns;
                let is_last = row + 1 == one.rows.count();
                if to < start
                    || from > end
                    || (from == end && !is_last)
                    || (to == start && from < to)
                {
                    return None;
                }
                Some(Rect::from_min_max(
                    egui::pos2(origin + drawn.x(from.max(start)), top(row)),
                    egui::pos2(origin + drawn.x(to.min(end)), top(row) + metrics.row),
                ))
            })
            .collect()
        };

        if line == cursor_line && primary.is_empty() {
            let whole = Rect::from_min_max(
                egui::pos2(metrics.area.left(), one.top),
                egui::pos2(metrics.area.right(), one.bottom(metrics)),
            );
            painter.rect_filled(whole.shrink2(vec2(5.0, 0.0)), 6.0, theme.current_line);
        }

        let indent = document.leading_space(line).min(LONG_LINE);
        if length > 0 {
            let space = document.line(line);
            let space = space.chars().take(indent);
            guide_depth = space.fold(0, |cell, c| cell + cell_width(c, cell));
        }
        for cell in (tab_width()..guide_depth).step_by(tab_width()) {
            let x = origin + cell as f32 * metrics.letter;
            let stroke = Stroke::new(1.0, theme.line);
            inside.vline(x, one.top..=one.bottom(metrics), stroke);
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
            for place in pieces(range.start.max(start) - start, range.end.min(end) - start) {
                inside.rect_filled(place, 2.0, color);
            }
        }

        for selection in document.selections().iter().filter(|s| !s.is_empty()) {
            if selection.start() > end || selection.end() < start {
                continue;
            }
            let from = selection.start().max(start) - start;
            let mut places = pieces(from, selection.end().min(end) - start);
            if selection.end() > end
                && last_shown
                && let Some(last) = places.last_mut()
            {
                last.max.x += metrics.letter * 0.6;
            }
            for place in places {
                inside.rect_filled(place, 2.0, theme.selection);
            }
        }

        if let Some((a, b)) = brackets.filter(|_| focused) {
            for at in [a, b].into_iter().filter(|at| (start..end).contains(at)) {
                for place in pieces(at - start, at - start + 1) {
                    let stroke = Stroke::new(1.0, theme.faint);
                    inside.rect_stroke(place, 2.0, stroke, egui::StrokeKind::Inside);
                }
            }
        }

        for (row, drawn) in shown.clone().zip(&drawn) {
            let at = egui::pos2(origin + drawn.left, top(row));
            inside.galley(at, drawn.galley.clone(), theme.text);
        }

        let folded = document.is_folded(line);
        if folded && let Some(last) = drawn.last().filter(|_| last_shown) {
            let x = origin + last.x(length) + 0.5 * metrics.letter;
            let pill = Rect::from_min_size(
                egui::pos2(x, top(shown.end - 1) + 0.2 * metrics.row),
                vec2(3.0 * metrics.letter, 0.6 * metrics.row),
            );
            inside.rect_filled(pill, 4.0, theme.border);
            for step in [-1.0, 0.0, 1.0] {
                let dot = pill.center() + vec2(step * 0.7 * metrics.letter, 0.0);
                inside.circle_filled(dot, 1.3, theme.dim);
            }
        }
        if folded || (in_gutter && document.can_fold(line)) {
            let centre = egui::pos2(
                metrics.text.left() - FOLD_ARROW / 2.0 * metrics.letter,
                one.top + metrics.row / 2.0,
            );
            let arrow = if folded { icons::OPENS } else { icons::NEXT };
            arrow.paint(&painter, centre, 12.0, theme.dim);
        }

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
            for mut place in pieces(from - start, to.max(range.start) - start) {
                // Something missing has no width, so always mark at least one letter.
                place.max.x = place.max.x.max(place.min.x + metrics.letter);
                let place = place.intersect(metrics.text);
                if place.is_positive() {
                    wave(&inside, place, problem_color(problem.error, theme));
                    problems.push((place, *index));
                }
            }
        }

        for selection in document.selections() {
            if selection.head < start || selection.head > end {
                continue;
            }
            let column = selection.head - start;
            let row = one.rows.row_of(column);
            let Some(drawn) = row.checked_sub(shown.start).and_then(|row| drawn.get(row)) else {
                continue;
            };
            let at = egui::pos2(origin + drawn.x(column) - 1.0, top(row) + 1.0);
            let caret = Rect::from_min_size(at, vec2(2.0, metrics.row - 2.0));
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
                one.top + metrics.row / 2.0,
            ),
            egui::Align2::RIGHT_CENTER,
            line + 1,
            metrics.font.clone(),
            number_color,
        );
    }
    let change = change_marks(tab, theme, metrics, placed, &painter);
    scrollbar(tab, matches, theme, metrics, placed, &painter, response);
    // Errors were drawn last, so look at them first.
    problems.reverse();
    Painted {
        problems,
        caret: main_caret,
        change,
    }
}

/// Draws a bar beside lines that changed since the last commit. Returns where the change
/// is that is shown in full.
fn change_marks(
    tab: &Tab,
    theme: &Theme,
    metrics: &Metrics,
    placed: &[Placed],
    painter: &egui::Painter,
) -> Option<Rect> {
    let left = metrics.text.left() - MARKS * metrics.letter;
    let (first, last) = (placed.first()?.line, placed.last()?.line);
    let chosen = tab
        .shown_change
        .filter(|(_, revision)| *revision == tab.document.revision)
        .and_then(|(line, _)| tab.changes.at_line(&tab.document, line));
    let mut spot = None;
    let marks = &tab.changes.marks;
    let start = marks.partition_point(|hunk| hunk.new.end < first);
    for hunk in &marks[start..] {
        let range = &hunk.new;
        if range.start > last + 1 {
            break;
        }
        let from = placed.partition_point(|one| one.line < range.start);
        let to = placed.partition_point(|one| one.line < range.end);
        let place = if hunk.change == Change::Deleted {
            let gap = match placed.get(from) {
                Some(one) if one.line == range.start => one.top,
                Some(_) => continue,
                None => placed.last()?.bottom(metrics),
            };
            // A small arrow pointing at the gap.
            let y = gap.max(metrics.area.top() + 1.0);
            let points = [(0.0, -3.5), (4.5, 0.0), (0.0, 3.5)]
                .map(|(x, down)| egui::pos2(left + x, y + down));
            let arrow = egui::Shape::convex_polygon(points.into(), theme.error, Stroke::NONE);
            painter.add(arrow);
            Rect::from_min_max(egui::pos2(left, y), egui::pos2(left + 3.0, y))
        } else if from < to {
            let bar = Rect::from_min_max(
                egui::pos2(left, placed[from].top),
                egui::pos2(left + 2.0, placed[to - 1].bottom(metrics)),
            );
            let color = if hunk.change == Change::Added {
                theme.added
            } else {
                theme.changed
            };
            painter.rect_filled(bar, 0.0, color);
            bar
        } else {
            continue;
        };
        if chosen == Some(hunk) {
            spot = Some(place.intersect(metrics.area));
        }
    }
    spot
}

fn scrollbar(
    tab: &Tab,
    matches: &Matches,
    theme: &Theme,
    metrics: &Metrics,
    placed: &[Placed],
    painter: &egui::Painter,
    response: &Response,
) {
    let document = &tab.document;
    let total = document.line_count() as f64 + metrics.rows() - 1.0;
    let track = metrics.track();
    let height = f64::from(track.span());
    let y = |line: f64| track.min + (line / total * height) as f32;
    let (left, right) = (metrics.text.right(), metrics.area.right());

    let last = document.line_count() - 1;
    let ends = |one: &Placed| one.line == last && one.bottom(metrics) <= metrics.area.bottom();
    if tab.scroll > 0.0 || !placed.last().is_some_and(ends) {
        let shown = match metrics.wrap {
            None => metrics.rows(),
            Some(_) => placed.len() as f64,
        };
        let length = (shown / total * height).clamp(28.0, height.max(28.0)) as f32;
        let thumb = Rect::from_min_size(
            egui::pos2(left + 3.0, y(tab.scroll).min(track.max - length)),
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
