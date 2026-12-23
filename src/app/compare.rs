//! Every change in one file: the last commit on the left, and the file as it is now on the
//! right. It is only for looking. Editing happens in the file itself.

use eframe::egui::{
    Align, Align2, CentralPanel, Color32, EventFilter, FontId, Frame, Id, Label, Layout, Modifiers,
    Painter, Pos2, Rect, Response, Sense, Stroke, pos2,
    text::{LayoutJob, TextFormat},
    vec2,
};

use super::*;
use crate::{
    document::cell_width,
    git::{Change, Stretch, side_by_side},
    icons,
    panels::page,
    syntax::{Highlighter, Token},
    view::row_height,
    widgets::{self, MEDIUM, NORMAL, WithHint, hint, icon_button, words},
};

const HEADER: f32 = 42.0;
const TITLES: f32 = 28.0;
const SCROLLBAR: f32 = 12.0;
/// Rows that stay in view above a change when going there.
const ABOVE: f64 = 3.0;
/// Lines coloured per frame when jumping far into a big file.
const SCAN_BUDGET: usize = 20_000;

pub struct Comparison {
    /// The file, if it was deleted. Otherwise it is the active tab.
    gone: Option<Tab>,
    /// The version from the last commit, and the text it was made from.
    old: Option<(Option<Arc<String>>, Document, Highlighter)>,
    /// The first row in view, and as a fraction, how much of it has scrolled away.
    scroll: f64,
    scroll_x: f32,
    /// Which change was gone to last. `None` until the comparison is ready.
    chosen: Option<usize>,
    /// Go to the chosen change once its place is known.
    reveal: bool,
    dragging_bar: bool,
}

pub fn comparison_id() -> Id {
    Id::unique("comparison")
}

/// What a click in the comparison asks for.
enum Wanted {
    Close,
    Step(bool),
    Edit(usize),
}

impl App {
    /// Shows every change in the active file, or goes back to the file.
    pub(super) fn toggle_comparison(&mut self) {
        if self.comparing.take().is_some() {
            return;
        }
        match self.tab().map(|tab| tab.document.path.is_some()) {
            Some(true) => self.compare(None),
            Some(false) => self.inform("Save this file first, to compare it with the last commit"),
            None => self.inform("Open a file first"),
        }
    }

    /// From the list of changed files.
    pub(super) fn compare_file(&mut self, path: &Path, deleted: bool) {
        if deleted {
            let mut document = Document::from_text("");
            document.path = Some(path.to_path_buf());
            self.compare(Some(Tab::new(document)));
        } else if self.open_file(path) {
            self.compare(None);
        }
    }

    fn compare(&mut self, gone: Option<Tab>) {
        self.close_find();
        self.suggestions = None;
        self.waiting = None;
        self.fixes = None;
        self.hover = None;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            // These are places in the text, which isn't on screen any more.
            (tab.caret, tab.pointed) = (None, None);
            (tab.shown_change, tab.change_spot) = (None, None);
        }
        self.comparing = Some(Comparison {
            gone,
            old: None,
            scroll: 0.0,
            scroll_x: 0.0,
            chosen: None,
            reveal: false,
            dragging_bar: false,
        });
        self.focus_editor = true;
    }

    /// Commands that work on the text go back to it first. Returns whether nothing is left
    /// to do.
    pub(super) fn command_while_comparing(&mut self, command: Command) -> bool {
        use Command::*;
        let Some(comparison) = &mut self.comparing else {
            return false;
        };
        let text = matches!(
            command,
            Find | Replace | FindNext | FindPrevious | ShowChange | UndoChange | SideBySide
        );
        match command {
            NextChange => comparison.step(true),
            CloseTab if comparison.gone.is_some() => self.comparing = None,
            _ if text || commands::entry(command).in_text => {
                self.comparing = None;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// Asks Git about a deleted file. Those of open files are kept up to date anyway.
    pub(super) fn update_comparison(&mut self) {
        if let Some(gone) = self.comparing.as_mut().and_then(|it| it.gone.as_mut()) {
            gone.changes.update(&gone.document, &self.wake);
            if gone.changes.is_ready(&gone.document) && gone.changes.committed().is_none() {
                // It was committed, so there is nothing left of it.
                self.comparing = None;
            }
        }
    }

    pub(super) fn comparison_outdated(&mut self) {
        if let Some(gone) = self.comparing.as_mut().and_then(|it| it.gone.as_mut()) {
            gone.changes.refresh();
        }
    }

    pub fn comparison(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(mut comparison) = self.comparing.take() else {
            return;
        };
        let mut gone = comparison.gone.take();
        let deleted = gone.is_some();
        let Some(tab) = gone.as_mut().or(self.tabs.get_mut(self.active)) else {
            return;
        };
        let path = tab.document.path.clone().unwrap_or_default();
        let name = match &self.workspace {
            Some(workspace) => workspace.relative(&path),
            None => files::name_of(&path),
        };
        let size = self.size;
        let shown = CentralPanel::default().frame(Frame::new()).show(ui, |ui| {
            comparison.show(ui, tab, &name, deleted, size, theme)
        });
        comparison.gone = gone;
        self.comparing = Some(comparison);
        match shown.inner {
            Some(Wanted::Close) => {
                self.comparing = None;
                self.focus_editor = true;
            }
            Some(Wanted::Step(forward)) => {
                if let Some(comparison) = &mut self.comparing {
                    comparison.step(forward);
                }
                self.focus_editor = true;
            }
            Some(Wanted::Edit(line)) if !deleted => self.go_to(line, 0, 0),
            _ => {}
        }
    }
}

impl Comparison {
    /// Goes to the next or the previous change.
    fn step(&mut self, forward: bool) {
        // The number is brought within bounds when the changes are at hand.
        self.chosen = self.chosen.map(|at| match forward {
            true => at + 1,
            false => at.checked_sub(1).unwrap_or(usize::MAX),
        });
        self.reveal = true;
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        tab: &mut Tab,
        name: &str,
        deleted: bool,
        size: f32,
        theme: &Theme,
    ) -> Option<Wanted> {
        ui.spacing_mut().item_spacing.y = 0.0;
        let ready = tab.changes.is_ready(&tab.document);
        let committed = tab.changes.committed().cloned();
        let (old, mut old_colors) = match self.old.take() {
            Some((text, document, colors)) if text == committed => (document, colors),
            _ => {
                let text = committed.as_ref().map_or("", |text| text.as_str());
                let colors = Highlighter::new(tab.highlighter.language);
                (Document::from_text(text), colors)
            }
        };
        let is_new = tab.changes.committed().is_none();
        let old_count = if is_new { 0 } else { old.line_count() };
        let marks = &tab.changes.marks;
        let stretches = side_by_side(marks, old_count, tab.document.line_count());
        let changes: Vec<&Stretch> = stretches.iter().filter(|it| it.change.is_some()).collect();

        if ready {
            let first = self.chosen.is_none();
            let last = changes.len().saturating_sub(1);
            self.chosen = Some(match self.chosen {
                Some(usize::MAX) => last,
                Some(at) if at > last => 0,
                at => at.unwrap_or(0),
            });
            self.reveal |= first;
        }
        let chosen = self.chosen.and_then(|at| changes.get(at).copied());

        let mut wanted = None;
        page(ui.painter(), ui.available_rect_before_wrap(), theme);
        let (header, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::hover());
        let builder = egui::UiBuilder::new()
            .max_rect(header.shrink2(vec2(9.0, 4.0)))
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| {
            let close = if deleted { "Close" } else { "Edit this file" };
            if ui.button(close).with_hint("Esc").clicked() {
                wanted = Some(Wanted::Close);
            }
            ui.add_space(4.0);
            ui.add_enabled_ui(changes.len() > 1, |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let next = hint("Next change", Command::NextChange);
                for (icon, hint, forward) in [
                    (icons::NEXT, next.as_str(), true),
                    (icons::PREVIOUS, "Previous change", false),
                ] {
                    if icon_button(ui, icon, hint, false, theme).clicked() {
                        wanted = Some(Wanted::Step(forward));
                    }
                }
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                let (icon, color) = icons::of_file(&files::name_of(Path::new(name)));
                let (place, _) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::hover());
                let centre = place.center() + vec2(2.0, 0.0);
                icon.paint(ui.painter(), centre, 15.0, theme.ansi[color]);
                let small = |text: String, color| words(text, widgets::Look(12.5, NORMAL, color));
                ui.scope(|ui| {
                    // What comes after the name always fits.
                    ui.set_max_width((ui.available_width() - 190.0).max(60.0));
                    let look = widgets::Look(13.0, MEDIUM, theme.text);
                    ui.add(Label::new(words(name, look)).truncate());
                });
                if !ready {
                    ui.label(small("Comparing…".into(), theme.dim));
                } else if changes.is_empty() {
                    let text = "The same as in the last commit";
                    ui.label(small(text.into(), theme.dim));
                } else {
                    let added: usize = changes.iter().map(|it| it.new.len()).sum();
                    let removed: usize = changes.iter().map(|it| it.old.len()).sum();
                    let at = self.chosen.unwrap_or(0) + 1;
                    let place = format!("Change {at} of {}", changes.len());
                    ui.label(small(place, theme.dim));
                    if added > 0 {
                        ui.label(small(format!("+{added}"), theme.added));
                    }
                    if removed > 0 {
                        ui.label(small(format!("−{removed}"), theme.error));
                    }
                }
            });
        });

        let area = ui.available_rect_before_wrap();
        let response = ui.interact(area, comparison_id(), Sense::click_and_drag());
        let middle = (area.center().x - SCROLLBAR / 2.0).round();
        let titles = Rect::from_min_size(area.min, vec2(area.width(), TITLES));
        // The last rows stay clear of the round corners.
        let body = Rect::from_min_max(titles.left_bottom(), area.max - vec2(0.0, 8.0));
        let now = match (deleted, tab.document.is_dirty()) {
            (true, _) => "Deleted",
            (_, true) => "Now, not saved yet",
            _ => "Now",
        };
        let before = match is_new && ready {
            true => "Not in the last commit",
            false => "Last commit",
        };
        for (left, title) in [(area.left(), before), (middle, now)] {
            ui.painter().with_clip_rect(titles).text(
                pos2(left + 15.0, titles.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(12.0),
                theme.dim,
            );
        }
        let line = Stroke::new(1.0, theme.line);
        for y in [titles.top() + 0.5, titles.bottom() - 0.5] {
            ui.painter().hline(area.x_range(), y, line);
        }

        // Where everything is.
        let font = FontId::monospace(size);
        let letter = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let row = row_height(size);
        let digits = old_count.max(tab.document.line_count()).ilog10().max(2) as f32 + 1.0;
        let gutter = (digits + 2.0) * letter;
        let bar_left = area.right() - SCROLLBAR;
        let sides = [
            Rect::from_min_max(body.min, pos2(middle, body.bottom())),
            Rect::from_min_max(pos2(middle, body.top()), pos2(bar_left, body.bottom())),
        ];
        let total = stretches.last().map_or(0, |last| last.top + last.rows);
        let visible = f64::from(body.height() / row);
        let most = (total as f64 - visible + 1.0).max(0.0);

        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        let across = self.keys_and_wheel(ui, &response, row, visible, total);
        let pressed = ui.input(|input| input.pointer.press_origin());
        if response.is_pointer_button_down_on()
            && pressed.is_some_and(|at| at.x >= bar_left && body.contains(at))
        {
            self.dragging_bar = true;
        }
        self.dragging_bar &= response.is_pointer_button_down_on();
        if self.dragging_bar
            && let Some(at) = response.interact_pointer_pos()
        {
            let part = f64::from((at.y - body.top()) / body.height());
            self.scroll = part * total as f64 - visible / 2.0;
        }
        if std::mem::take(&mut self.reveal)
            && let Some(chosen) = chosen
        {
            self.scroll = chosen.top as f64 - ABOVE;
            self.scroll_x = 0.0;
        }
        self.scroll = self.scroll.clamp(0.0, most);

        // Only the rows in view are laid out.
        let first = self.scroll as usize;
        let last = (first + visible.ceil() as usize + 1).min(total);
        let rows: Vec<(usize, &Stretch)> = (first..last)
            .map(|at| {
                let after = stretches.partition_point(|it| it.top + it.rows <= at);
                (at, &stretches[after])
            })
            .collect();
        if across != 0.0 {
            let longest = rows.iter().flat_map(|(at, stretch)| {
                let [before, now] = stretch.lines(*at);
                [
                    before.map(|line| old.line_len(line)),
                    now.map(|line| tab.document.line_len(line)),
                ]
            });
            let longest = longest.flatten().max().unwrap_or(0) as f32 + 4.0;
            let room = sides[1].width().min(sides[0].width()) - gutter;
            let most = (longest * letter - room).max(0.0);
            self.scroll_x = (self.scroll_x - across).clamp(0.0, most);
        }
        if let Some(from) = tab.document.take_changed_from() {
            tab.highlighter.changed_from(from);
        }
        if let Some((at, stretch)) = rows.last() {
            // Past the end of one version, that version has no line in this row.
            let within = (at - stretch.top).min(stretch.rows);
            let old_line = stretch.old.start + within;
            let new_line = stretch.new.start + within;
            let done = old_colors.read_to(&old, old_line, SCAN_BUDGET)
                & tab
                    .highlighter
                    .read_to(&tab.document, new_line, SCAN_BUDGET);
            if !done {
                ui.ctx().request_repaint();
            }
        }

        let painter = ui.painter().with_clip_rect(body);
        let columns = [
            (sides[0], &old, &old_colors, theme.error),
            (sides[1], &tab.document, &tab.highlighter, theme.added),
        ];
        for (at, stretch) in &rows {
            let top = body.top() + ((*at as f64 - self.scroll) * f64::from(row)) as f32;
            let lines = stretch.lines(*at);
            let differs = match lines {
                [Some(before), Some(now)] if stretch.change.is_some() => {
                    different_part(&text_of(&old, before), &text_of(&tab.document, now))
                }
                _ => None,
            };
            for (index, (side, document, colors, tint)) in columns.iter().enumerate() {
                let strip =
                    Rect::from_min_max(pos2(side.left(), top), pos2(side.right(), top + row));
                let is_chosen = chosen.is_some_and(|it| it.top == stretch.top);
                if stretch.change.is_some() {
                    let fill = match lines[index] {
                        Some(_) => tint.gamma_multiply(0.16),
                        None => theme.current_line,
                    };
                    painter.rect_filled(strip, 0.0, fill);
                    if is_chosen && lines[index].is_some() {
                        let mark = Rect::from_min_size(strip.min, vec2(3.0, row));
                        painter.rect_filled(mark, 0.0, *tint);
                    }
                }
                let Some(line) = lines[index] else { continue };
                painter.text(
                    pos2(strip.left() + gutter - 1.2 * letter, strip.center().y),
                    Align2::RIGHT_CENTER,
                    line + 1,
                    font.clone(),
                    theme.faint,
                );
                let text = Rect::from_min_max(pos2(strip.left() + gutter, top), strip.max);
                let strong = differs.as_ref().map(|parts| parts[index].clone());
                Line {
                    document,
                    colors,
                    line,
                    strong: strong.map(|part| (part, tint.gamma_multiply(0.34))),
                }
                .paint(&painter, text, self.scroll_x, &font, letter, theme);
            }
        }
        ui.painter().vline(middle - 0.5, area.y_range(), line);

        // The scroll bar, with a mark for each change.
        let height = f64::from(body.height());
        let y = |row: f64| body.top() + (row / total.max(1) as f64 * height) as f32;
        for change in &changes {
            let from = y(change.top as f64);
            let to = y((change.top + change.rows) as f64).max(from + 2.0);
            let mark = Rect::from_min_max(pos2(bar_left + 3.0, from), pos2(area.right() - 3.0, to));
            let color = match change.change {
                Some(Change::Added) => theme.added,
                Some(Change::Deleted) => theme.error,
                _ => theme.changed,
            };
            painter.rect_filled(mark, 1.0, color);
        }
        if most > 0.0 {
            let length = ((visible / total as f64 * height) as f32).max(28.0);
            let top = (self.scroll / most) as f32 * (body.height() - length);
            let thumb = Rect::from_min_size(
                pos2(bar_left + 3.0, body.top() + top),
                vec2(SCROLLBAR - 6.0, length),
            );
            painter.rect_filled(thumb, 3.0, theme.border);
        }

        if response.double_clicked()
            && let Some(at) = response.interact_pointer_pos()
            && body.contains(at)
            && at.x < bar_left
        {
            let down = f64::from((at.y - body.top()) / row) + self.scroll;
            let under = rows.iter().find(|(at, _)| *at == down as usize);
            if let Some((at, stretch)) = under {
                let [_, now] = stretch.lines(*at);
                let last = tab.document.line_count() - 1;
                wanted = Some(Wanted::Edit(now.unwrap_or(stretch.new.end).min(last)));
            }
        }
        self.old = Some((committed, old, old_colors));
        wanted
    }

    /// Returns how far to move sideways.
    fn keys_and_wheel(
        &mut self,
        ui: &Ui,
        response: &Response,
        row: f32,
        visible: f64,
        total: usize,
    ) -> f32 {
        let mut across = 0.0;
        if response.has_focus() {
            let filter = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
            let pressed = |key| {
                let count = |input: &mut egui::InputState| {
                    input.count_and_consume_key(Modifiers::NONE, key)
                };
                ui.input_mut(count) as f32
            };
            let page = (visible - 2.0).max(1.0);
            for (key, by) in [
                (Key::ArrowUp, -1.0),
                (Key::ArrowDown, 1.0),
                (Key::PageUp, -page),
                (Key::PageDown, page),
                (Key::Home, -(total as f64)),
                (Key::End, total as f64),
            ] {
                self.scroll += by * f64::from(pressed(key));
            }
            across += 4.0 * row * (pressed(Key::ArrowLeft) - pressed(Key::ArrowRight));
        }
        if response.contains_pointer() {
            let delta = ui.input(|input| input.smooth_scroll_delta());
            self.scroll -= f64::from(delta.y / row);
            across += delta.x;
        }
        across
    }
}

fn text_of(document: &Document, line: usize) -> String {
    let length = document.line_len(line);
    document.line(line).slice(..length).to_string()
}

/// The part of two lines that isn't the same, in letters. `None` when nearly everything
/// differs, because then a mark would only be in the way.
fn different_part(old: &str, new: &str) -> Option<[Range<usize>; 2]> {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b).take_while(|(a, b)| a == b).count()
    };
    let (old_length, new_length) = (old.chars().count(), new.chars().count());
    let shorter = old_length.min(new_length);
    let start = same(&mut old.chars(), &mut new.chars());
    let end = same(&mut old.chars().rev(), &mut new.chars().rev()).min(shorter - start);
    let indent = new.chars().take_while(|c| c.is_whitespace()).count();
    let alike = start.saturating_sub(indent) + end;
    (alike * 4 >= shorter && alike > 0).then(|| [start..old_length - end, start..new_length - end])
}

/// One line to draw.
struct Line<'a> {
    document: &'a Document,
    colors: &'a Highlighter,
    line: usize,
    /// A part to mark, and its colour.
    strong: Option<(Range<usize>, Color32)>,
}

impl Line<'_> {
    /// Lays out only what is between the left and the right edge.
    fn paint(
        self,
        painter: &Painter,
        place: Rect,
        scroll_x: f32,
        font: &FontId,
        letter: f32,
        theme: &Theme,
    ) {
        let painter = painter.with_clip_rect(place.intersect(painter.clip_rect()));
        let first = (scroll_x / letter) as usize;
        let last = first + (place.width() / letter) as usize + 2;
        let x = |cell: usize| place.left() + cell as f32 * letter - scroll_x;
        let spans = self.colors.spans(self.document, self.line);
        let mut spans = spans.iter().peekable();
        let mut job = LayoutJob {
            break_on_newline: false,
            ..Default::default()
        };
        let mut piece = String::new();
        let mut piece_color = theme.text;
        let mut add = |piece: &mut String, color| {
            let format = TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            };
            job.append(piece, 0.0, format);
            piece.clear();
        };
        let (mut cell, mut byte) = (0, 0);
        let mut marked: Option<(usize, usize)> = None;
        let length = self.document.line_len(self.line);
        let text = self.document.line(self.line);
        for (index, c) in text.chars().take(length).enumerate() {
            if cell >= last {
                break;
            }
            let width = cell_width(c, cell);
            if self
                .strong
                .as_ref()
                .is_some_and(|(part, _)| part.contains(&index))
            {
                let from = marked.map_or(cell, |(from, _)| from);
                marked = Some((from, cell + width));
            }
            while spans.next_if(|(range, _)| range.end <= byte).is_some() {}
            let token = spans
                .peek()
                .filter(|(range, _)| range.contains(&byte))
                .map_or(Token::Plain, |(_, token)| *token);
            let color = theme.token(token);
            if color != piece_color {
                add(&mut piece, piece_color);
                piece_color = color;
            }
            for at in cell..cell + width {
                if (first..last).contains(&at) {
                    piece.push(if c == '\t' { ' ' } else { c });
                }
            }
            cell += width;
            byte += c.len_utf8();
        }
        add(&mut piece, piece_color);
        if let (Some((from, to)), Some((_, color))) = (marked, self.strong) {
            let mark = Rect::from_min_max(
                Pos2::new(x(from), place.top()),
                Pos2::new(x(to), place.bottom()),
            );
            painter.rect_filled(mark, 3.0, color);
        }
        let galley = painter.layout_job(job);
        let at = pos2(x(first), place.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, theme.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_part_that_differs_is_marked() {
        assert_eq!(
            different_part("let a = 1;", "let a = 25;"),
            Some([8..9, 8..10])
        );
        // The same letters must not count at both ends.
        assert_eq!(different_part("aa", "aaa"), Some([2..2, 2..3]));
        assert_eq!(different_part("one", "two"), None);
        assert_eq!(different_part("", "two"), None);
        assert_eq!(different_part("    old()", "    new(x, y);"), None);
    }
}
