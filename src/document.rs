//! The text being edited: contents, cursors, undo history, and saving.
//! Nothing here knows about windows or drawing.

use std::{
    cell::Cell,
    fs,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    time::SystemTime,
};

use ropey::{Rope, RopeSlice};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

thread_local! {
    /// Everything that counts cells runs on the main thread.
    static TAB_WIDTH: Cell<usize> = const { Cell::new(4) };
}

/// How many cells a tab takes. Also the size of one step in a file that has none yet.
pub fn tab_width() -> usize {
    TAB_WIDTH.get()
}

pub fn set_tab_width(width: usize) {
    TAB_WIDTH.set(width.clamp(1, 16));
}

/// A cursor, or a selection when `anchor` and `head` differ. Both are character positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// The column that up and down try to return to after passing a short line.
    goal: Option<usize>,
}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            goal: None,
        }
    }

    pub fn goal(&self) -> Option<usize> {
        self.goal
    }

    pub fn caret(at: usize) -> Self {
        Self::new(at, at)
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up(usize),
    Down(usize),
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

#[derive(Clone, Debug, PartialEq)]
struct Edit {
    range: Range<usize>,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Type,
    Delete,
    Other,
}

struct Change {
    id: u64,
    /// Changes in the same group are undone together.
    group: u64,
    kind: Kind,
    forward: Vec<Edit>,
    backward: Vec<Edit>,
    before: Vec<Selection>,
    after: Vec<Selection>,
}

/// What a column number counts. They differ only after characters such as emoji.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Units {
    #[default]
    Characters,
    Utf16,
}

/// A stretch of text as a language server describes it. Lines and columns count from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub units: Units,
}

/// A mistake found in the code.
#[derive(Clone, Debug)]
pub struct Problem {
    /// Where it is now. Moves along as the text around it changes.
    pub range: Range<usize>,
    /// Where it was when it was reported.
    pub place: Place,
    pub error: bool,
    pub message: String,
    /// Found by checking the saved files, so it says nothing new until the next save.
    pub from_save: bool,
    /// In the server's own words, which it wants to hear again when asked for a fix.
    pub raw: Value,
}

/// What the file looked like on disk when we last read or wrote it.
type DiskStamp = Option<(SystemTime, u64)>;

/// What has to be remembered about a file, besides its text, to save it the same way.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Format {
    crlf: bool,
    bom: bool,
    stamp: DiskStamp,
}

pub struct Document {
    pub path: Option<PathBuf>,
    rope: Rope,
    /// Never empty and never overlapping. The last one is the primary cursor.
    selections: Vec<Selection>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    next_id: u64,
    saved_id: u64,
    group_open: bool,
    crlf: bool,
    bom: bool,
    stamp: DiskStamp,
    indent: String,
    /// Increases on every change to the text.
    pub revision: u64,
    changed_from: Option<usize>,
    pub problems: Vec<Problem>,
    /// Folded blocks, from the end of the line that stays to the end of the last hidden one.
    folds: Vec<Range<usize>>,
    /// The text was read again, so `problems` must be filled in again.
    pub problems_outdated: bool,
}

impl Document {
    pub fn from_text(text: &str) -> Self {
        let (bom, text) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        // Only treat the file as CRLF when every line agrees. Files with mixed
        // endings keep their exact characters, so saving never rewrites other lines.
        let crlf_count = text.matches("\r\n").count();
        let crlf = crlf_count > 0 && crlf_count == text.matches('\n').count();
        let rope = if crlf {
            Rope::from_str(&text.replace("\r\n", "\n"))
        } else {
            Rope::from_str(text)
        };
        Self {
            path: None,
            indent: detect_indent(&rope),
            rope,
            selections: vec![Selection::caret(0)],
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved_id: 0,
            group_open: false,
            crlf,
            bom,
            stamp: None,
            revision: 0,
            changed_from: Some(0),
            problems: Vec::new(),
            folds: Vec::new(),
            problems_outdated: true,
        }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let stamp = disk_stamp(path);
        let bytes = fs::read(path)?;
        if bytes.contains(&0) {
            return Err(io::Error::other("this looks like a binary file"));
        }
        let text = String::from_utf8(bytes)
            .map_err(|_| io::Error::other("this file is not UTF-8 text"))?;
        let mut document = Self::from_text(&text);
        document.path = Some(path.to_path_buf());
        document.stamp = stamp;
        Ok(document)
    }

    /// Writes to a temporary file first, so a crash can't leave a half-written file.
    pub fn save_as(&mut self, path: &Path) -> io::Result<()> {
        // Follow links, so saving through one updates the real file.
        let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let name = target
            .file_name()
            .ok_or_else(|| io::Error::other("the path has no file name"))?;
        let temporary = target.with_file_name(format!(
            ".{}.{}.raiju-tmp",
            name.to_string_lossy(),
            std::process::id()
        ));
        let result = self.write_then_replace(&temporary, &target);
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        self.path = Some(path.to_path_buf());
        self.stamp = disk_stamp(path);
        self.saved_id = self.last_change();
        self.group_open = false;
        Ok(())
    }

    fn write_then_replace(&self, temporary: &Path, target: &Path) -> io::Result<()> {
        let existing = fs::metadata(target).ok();
        if existing
            .as_ref()
            .is_some_and(|file| file.permissions().readonly())
        {
            return Err(io::Error::other("the file is read-only"));
        }
        let mut out = io::BufWriter::new(fs::File::create(temporary)?);
        if self.bom {
            out.write_all("\u{feff}".as_bytes())?;
        }
        for chunk in self.rope.chunks() {
            if self.crlf {
                out.write_all(chunk.replace('\n', "\r\n").as_bytes())?;
            } else {
                out.write_all(chunk.as_bytes())?;
            }
        }
        out.into_inner()
            .map_err(|error| error.into_error())?
            .sync_all()?;
        if let Some(existing) = existing {
            fs::set_permissions(temporary, existing.permissions())?;
        }
        fs::rename(temporary, target)
    }

    pub fn format(&self) -> Format {
        Format {
            crlf: self.crlf,
            bom: self.bom,
            stamp: self.stamp,
        }
    }

    /// Puts back text that was never saved. It keeps what the file looked like on disk
    /// back then, so saving still notices if another program changed it since.
    pub fn bring_back(&mut self, text: &str, format: Format) {
        self.crlf = format.crlf;
        self.bom = format.bom;
        self.stamp = format.stamp;
        self.replace_ranges(vec![(0..self.len(), text.to_string())]);
        self.select(0, 0);
    }

    /// True when another program changed the file since we last read or wrote it.
    pub fn changed_on_disk(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|path| disk_stamp(path).is_some_and(|now| Some(now) != self.stamp))
    }

    /// Reads the file again, keeping the cursor close to where it was.
    pub fn reload(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        let (line, column) = self.position(self.primary().head);
        let revision = self.revision;
        *self = Self::open(&path)?;
        self.revision = revision + 1;
        self.go_to(line, column);
        Ok(())
    }

    /// The number of the change that undo would take back. 0 is none.
    pub fn last_change(&self) -> u64 {
        self.undo.last().map_or(0, |change| change.id)
    }

    /// The number of the change that redo would make again.
    pub fn next_redo(&self) -> Option<u64> {
        self.redo.last().map(|change| change.id)
    }

    pub fn is_dirty(&self) -> bool {
        self.last_change() != self.saved_id
    }

    pub fn line_ending(&self) -> &'static str {
        if self.crlf { "CRLF" } else { "LF" }
    }

    pub fn indent_name(&self) -> String {
        if self.indent == "\t" {
            "Tabs".into()
        } else {
            format!("Spaces: {}", self.indent.len())
        }
    }

    /// How many spaces make one step, or `None` for tabs.
    pub fn indent_width(&self) -> Option<usize> {
        (self.indent != "\t").then_some(self.indent.len())
    }

    /// The first line changed since the last call, so colours can be recomputed from there.
    pub fn take_changed_from(&mut self) -> Option<usize> {
        self.changed_from.take()
    }

    /// Replaces the known problems with a new report about this text.
    pub fn show_problems(&mut self, report: &[Problem]) {
        let old = std::mem::take(&mut self.problems);
        let unsaved = self.is_dirty();
        self.problems = report
            .iter()
            .map(|new| {
                // With unsaved edits, these places still describe the saved file. If we
                // were already following the problem, we know better where it is now.
                let followed = old.iter().find(|old| {
                    unsaved
                        && new.from_save
                        && old.from_save
                        && old.place == new.place
                        && old.message == new.message
                });
                let range =
                    followed.map_or_else(|| self.range_of(&new.place), |old| old.range.clone());
                Problem {
                    range,
                    ..new.clone()
                }
            })
            .collect();
        self.problems_outdated = false;
    }

    /// The problem at a position, errors first.
    pub fn problem_at(&self, at: usize) -> Option<&Problem> {
        self.problems
            .iter()
            .filter(|problem| problem.range.start <= at && at <= problem.range.end)
            .min_by_key(|problem| (!problem.error, problem.range.len()))
    }

    /// The problem at a position, or else the closest one on its line.
    pub fn problem_near(&self, at: usize) -> Option<&Problem> {
        let line = self.line_of(at);
        let on_line = |problem: &&Problem| self.line_of(problem.range.start) == line;
        let distance = |problem: &&Problem| at.abs_diff(problem.range.start);
        self.problem_at(at)
            .or_else(|| self.problems.iter().filter(on_line).min_by_key(distance))
    }

    // ---- Reading ----

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// The text as it is now, for other threads. Copying it costs next to nothing.
    pub fn snapshot(&self) -> Rope {
        self.rope.clone()
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn line(&self, line: usize) -> RopeSlice<'_> {
        let start = self.line_start(line);
        self.rope.slice(start..start + self.line_len(line))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line)
    }

    /// Characters in a line, not counting its line ending.
    pub fn line_len(&self, line: usize) -> usize {
        let slice = self.rope.line(line);
        let mut len = slice.len_chars();
        if len > 0 && slice.char(len - 1) == '\n' {
            len -= 1;
            if len > 0 && slice.char(len - 1) == '\r' {
                len -= 1;
            }
        }
        len
    }

    fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line_len(line)
    }

    pub fn line_of(&self, at: usize) -> usize {
        self.rope.char_to_line(at.min(self.len()))
    }

    /// The line and column of a character position, both counted from 0.
    pub fn position(&self, at: usize) -> (usize, usize) {
        let line = self.line_of(at);
        (line, at.min(self.len()) - self.line_start(line))
    }

    pub fn offset(&self, line: usize, column: usize) -> usize {
        let line = line.min(self.line_count() - 1);
        self.line_start(line) + column.min(self.line_len(line))
    }

    /// Like `offset`, for a column counted in other units.
    pub fn offset_in(&self, line: usize, column: usize, units: Units) -> usize {
        if units == Units::Characters || line >= self.line_count() {
            return self.offset(line, column);
        }
        let text = self.line(line);
        self.offset(line, text.utf16_cu_to_char(column.min(text.len_utf16_cu())))
    }

    /// Like `position`, with the column counted in other units.
    pub fn position_in(&self, at: usize, units: Units) -> (usize, usize) {
        let (line, column) = self.position(at);
        match units {
            Units::Characters => (line, column),
            Units::Utf16 => (line, self.line(line).char_to_utf16_cu(column)),
        }
    }

    pub fn range_of(&self, place: &Place) -> Range<usize> {
        let start = self.offset_in(place.line, place.column, place.units);
        let end = self.offset_in(place.end_line, place.end_column, place.units);
        start..end.max(start)
    }

    /// Turns places into positions, in order, and leaves out changes that change nothing.
    /// `None` if they don't fit this text, which means they were made for another.
    pub fn fit(&self, edits: &[(Place, String)]) -> Option<Vec<(Range<usize>, String)>> {
        let exact = |line: usize, column: usize, units: Units| {
            // The end of the text can be written as the start of one more line.
            if line == self.line_count() && column == 0 {
                return Some(self.len());
            }
            let at = (line < self.line_count()).then(|| self.offset_in(line, column, units))?;
            (self.position_in(at, units) == (line, column)).then_some(at)
        };
        let mut fitted = Vec::with_capacity(edits.len());
        for (place, text) in edits {
            let start = exact(place.line, place.column, place.units)?;
            let end = exact(place.end_line, place.end_column, place.units)?;
            if end < start {
                return None;
            }
            if self.slice(start..end) != *text {
                fitted.push((start..end, text.clone()));
            }
        }
        fitted.sort_by_key(|(range, _)| (range.start, range.end));
        let overlap = |pair: &[(Range<usize>, String)]| pair[1].0.start < pair[0].0.end;
        (!fitted.windows(2).any(overlap)).then_some(fitted)
    }

    pub fn byte_to_char(&self, byte: usize) -> usize {
        self.rope.byte_to_char(byte)
    }

    fn char_to_byte(&self, at: usize) -> usize {
        self.rope.char_to_byte(at)
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope.slice(range).to_string()
    }

    fn char_at(&self, at: usize) -> Option<char> {
        self.rope.get_char(at)
    }

    fn char_before(&self, at: usize) -> Option<char> {
        at.checked_sub(1).and_then(|at| self.char_at(at))
    }

    // ---- Cursors ----

    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    pub fn primary(&self) -> Selection {
        self.selections[self.selections.len() - 1]
    }

    pub fn set_selections(&mut self, selections: Vec<Selection>) {
        let len = self.len();
        self.selections = selections
            .into_iter()
            .map(|s| Selection {
                anchor: s.anchor.min(len),
                head: s.head.min(len),
                goal: s.goal,
            })
            .collect();
        if self.selections.is_empty() {
            self.selections.push(Selection::caret(0));
        }
        self.group_open = false;
        self.merge_selections();
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        self.set_selections(vec![Selection::new(anchor, head)]);
    }

    pub fn add_selection(&mut self, selection: Selection) {
        let mut all = self.selections.clone();
        all.push(selection);
        self.set_selections(all);
    }

    pub fn go_to(&mut self, line: usize, column: usize) {
        let at = self.offset(line, column);
        self.select(at, at);
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    /// Back to a single plain cursor, one step at a time.
    pub fn collapse(&mut self) {
        let primary = self.primary();
        if self.selections.len() > 1 {
            self.set_selections(vec![primary]);
        } else {
            self.select(primary.head, primary.head);
        }
    }

    /// Overlapping selections become one. The primary one stays last.
    fn merge_selections(&mut self) {
        if self.selections.len() < 2 {
            return;
        }
        let primary = self.primary();
        let mut merged: Vec<Selection> = Vec::with_capacity(self.selections.len());
        for next in self.sorted_selections() {
            let touches = merged.last().is_some_and(|last| {
                next.start() < last.end()
                    || (next.start() == last.end() && (next.is_empty() || last.is_empty()))
            });
            if !touches {
                merged.push(next);
                continue;
            }
            if let Some(last) = merged.last_mut() {
                let (start, end) = (last.start(), last.end().max(next.end()));
                *last = if next.range() == (start..end) {
                    next
                } else if next.head < next.anchor {
                    Selection::new(end, start)
                } else {
                    Selection::new(start, end)
                };
            }
        }
        let index = merged
            .iter()
            .position(|s| s.start() <= primary.start() && s.end() >= primary.end())
            .unwrap_or(merged.len() - 1);
        let keep = merged.remove(index);
        merged.push(keep);
        self.selections = merged;
    }

    fn sorted_selections(&self) -> Vec<Selection> {
        let mut sorted = self.selections.clone();
        sorted.sort_by_key(|s| (s.start(), s.end()));
        sorted
    }

    pub fn move_by(&mut self, motion: Motion, extend: bool) {
        let moved = self
            .selections
            .iter()
            .map(|s| {
                let (head, goal) = match motion {
                    Motion::Left if !extend && !s.is_empty() => (s.start(), None),
                    Motion::Right if !extend && !s.is_empty() => (s.end(), None),
                    Motion::Up(count) => self.vertical(s, count, false),
                    Motion::Down(count) => self.vertical(s, count, true),
                    _ => (self.horizontal(s.head, motion), None),
                };
                Selection {
                    anchor: if extend { s.anchor } else { head },
                    head,
                    goal,
                }
            })
            .collect();
        self.set_selections(moved);
    }

    /// Moves every cursor to a place that was worked out on screen, with its goal.
    pub fn place_heads(&mut self, heads: Vec<(usize, usize)>, extend: bool) {
        let moved = self
            .selections
            .iter()
            .zip(heads)
            .map(|(s, (head, goal))| Selection {
                anchor: if extend { s.anchor } else { head },
                head,
                goal: Some(goal),
            })
            .collect();
        self.set_selections(moved);
    }

    fn vertical(&self, s: &Selection, count: usize, down: bool) -> (usize, Option<usize>) {
        let (line, column) = self.position(s.head);
        let goal = s.goal.unwrap_or_else(|| self.cell_of(line, column));
        let last = self.line_count() - 1;
        let head = match down {
            false if line == 0 => 0,
            true if line == last => self.len(),
            false => self.at_cell(line.saturating_sub(count), goal),
            true => self.at_cell((line + count).min(last), goal),
        };
        (head, Some(goal))
    }

    fn horizontal(&self, at: usize, motion: Motion) -> usize {
        let line = self.line_of(at);
        match motion {
            Motion::Left => self.previous_grapheme(at),
            Motion::Right => self.next_grapheme(at),
            Motion::WordLeft => self.word_left(at),
            Motion::WordRight => self.word_right(at),
            Motion::LineStart => {
                // First go to the indented text, then to the real start of the line.
                let text = self.line_start(line) + self.leading_space(line);
                if at == text {
                    self.line_start(line)
                } else {
                    text
                }
            }
            Motion::LineEnd => self.line_end(line),
            Motion::DocumentStart => 0,
            Motion::DocumentEnd => self.len(),
            Motion::Up(_) | Motion::Down(_) => at,
        }
    }

    fn next_grapheme(&self, at: usize) -> usize {
        let line = self.line_of(at);
        let end = self.line_end(line);
        if at >= end {
            return if line + 1 < self.line_count() {
                self.line_start(line + 1)
            } else {
                self.len()
            };
        }
        let near = self.slice(at..end.min(at + 32));
        at + near.graphemes(true).next().map_or(1, |g| g.chars().count())
    }

    fn previous_grapheme(&self, at: usize) -> usize {
        let line = self.line_of(at);
        let start = self.line_start(line);
        if at == start {
            return if line > 0 { self.line_end(line - 1) } else { 0 };
        }
        let near = self.slice(start.max(at.saturating_sub(32))..at);
        at - near
            .graphemes(true)
            .next_back()
            .map_or(1, |g| g.chars().count())
    }

    fn word_right(&self, at: usize) -> usize {
        let end = self.line_end(self.line_of(at));
        if at >= end {
            return self.next_grapheme(at);
        }
        let mut at = at;
        while at < end && self.class_at(at) == Class::Space {
            at += 1;
        }
        if at < end {
            let class = self.class_at(at);
            while at < end && self.class_at(at) == class {
                at += 1;
            }
        }
        at
    }

    fn word_left(&self, at: usize) -> usize {
        let start = self.line_start(self.line_of(at));
        if at <= start {
            return self.previous_grapheme(at);
        }
        let mut at = at;
        while at > start && self.class_at(at - 1) == Class::Space {
            at -= 1;
        }
        if at > start {
            let class = self.class_at(at - 1);
            while at > start && self.class_at(at - 1) == class {
                at -= 1;
            }
        }
        at
    }

    fn class_at(&self, at: usize) -> Class {
        self.char_at(at).map_or(Class::Space, class)
    }

    pub fn word_around(&self, at: usize) -> Range<usize> {
        let line = self.line_of(at);
        let (first, last) = (self.line_start(line), self.line_end(line));
        if first == last {
            return first..last;
        }
        let mut probe = at.clamp(first, last - 1);
        if probe > first
            && self.class_at(probe) != Class::Word
            && self.class_at(probe - 1) == Class::Word
        {
            probe -= 1;
        }
        let class = self.class_at(probe);
        let (mut start, mut end) = (probe, probe + 1);
        while start > first && self.class_at(start - 1) == class {
            start -= 1;
        }
        while end < last && self.class_at(end) == class {
            end += 1;
        }
        start..end
    }

    /// Where the name that ends at `at` starts. The same as `at` when there is none.
    pub fn word_start(&self, at: usize) -> usize {
        let mut start = at;
        while self
            .char_before(start)
            .is_some_and(|c| class(c) == Class::Word)
        {
            start -= 1;
        }
        start
    }

    /// A whole line, including its line ending.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        let end = if line + 1 < self.line_count() {
            self.line_start(line + 1)
        } else {
            self.len()
        };
        self.line_start(line)..end
    }

    pub fn leading_space(&self, line: usize) -> usize {
        self.line(line)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count()
    }

    /// How far across the screen a column is, once tabs are widened.
    fn cell_of(&self, line: usize, column: usize) -> usize {
        self.line(line)
            .chars()
            .take(column)
            .fold(0, |cell, c| cell + cell_width(c, cell))
    }

    fn at_cell(&self, line: usize, goal: usize) -> usize {
        let mut cell = 0;
        let mut column = 0;
        for c in self.line(line).chars() {
            let width = cell_width(c, cell);
            if cell + width > goal {
                break;
            }
            cell += width;
            column += 1;
        }
        self.line_start(line) + column
    }

    pub fn add_cursor_vertically(&mut self, down: bool) {
        let sorted = self.sorted_selections();
        let edge = if down {
            sorted[sorted.len() - 1]
        } else {
            sorted[0]
        };
        let line = self.line_of(edge.head);
        if (down && line + 1 == self.line_count()) || (!down && line == 0) {
            return;
        }
        let (head, goal) = self.vertical(&edge, 1, down);
        self.add_selection(Selection {
            anchor: head,
            head,
            goal,
        });
    }

    /// Selects the word under the cursor, then adds the next place it appears.
    pub fn select_next_occurrence(&mut self) {
        let primary = self.primary();
        if primary.is_empty() {
            let word = self.word_around(primary.head);
            if !word.is_empty() && self.class_at(word.start) != Class::Space {
                self.add_selection(Selection::new(word.start, word.end));
            }
            return;
        }
        let text = self.text();
        let needle = self.slice(primary.range());
        let from = self.char_to_byte(primary.end());
        let found = text[from..]
            .match_indices(&needle)
            .map(|(byte, _)| from + byte)
            .chain(text.match_indices(&needle).map(|(byte, _)| byte))
            .map(|byte| self.byte_to_char(byte))
            .find(|start| !self.selections.iter().any(|s| s.range().contains(start)));
        if let Some(start) = found {
            let length = needle.chars().count();
            self.add_selection(Selection::new(start, start + length));
        }
    }

    pub fn select_all_occurrences(&mut self) {
        if self.primary().is_empty() {
            self.select_next_occurrence();
        }
        let needle = self.slice(self.primary().range());
        if needle.is_empty() {
            return;
        }
        let length = needle.chars().count();
        let found = self
            .text()
            .match_indices(&needle)
            .map(|(byte, _)| self.byte_to_char(byte))
            .map(|start| Selection::new(start, start + length))
            .collect();
        self.set_selections(found);
    }

    pub fn select_lines(&mut self) {
        let lines = self
            .selections
            .iter()
            .map(|s| {
                let start = self.line_start(self.line_of(s.start()));
                Selection::new(start, self.line_range(self.line_of(s.end())).end)
            })
            .collect();
        self.set_selections(lines);
    }

    /// The bracket at the cursor and its partner.
    pub fn matching_bracket(&self) -> Option<(usize, usize)> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        const LIMIT: usize = 100_000;
        let head = self.primary().head;
        for at in [Some(head), head.checked_sub(1)].into_iter().flatten() {
            let Some(c) = self.char_at(at) else { continue };
            let Some((open, close)) = PAIRS.into_iter().find(|(a, b)| c == *a || c == *b) else {
                continue;
            };
            let mut depth = 0i32;
            let mut closes = |here: char, same: char, other: char| {
                depth += i32::from(here == same) - i32::from(here == other);
                depth == 0
            };
            let steps = if c == open {
                self.rope
                    .chars_at(at)
                    .take(LIMIT)
                    .position(|here| closes(here, open, close))
            } else {
                self.rope
                    .chars_at(at + 1)
                    .reversed()
                    .take(LIMIT)
                    .position(|here| closes(here, close, open))
            };
            return steps.map(|steps| (at, if c == open { at + steps } else { at - steps }));
        }
        None
    }

    // ---- Folding ----

    /// How far a line is indented, or `None` if it is blank.
    fn depth(&self, line: usize) -> Option<usize> {
        let space = self.leading_space(line);
        (space < self.line_len(line)).then(|| self.cell_of(line, space))
    }

    /// Whether the lines below are indented further, and so belong to this one.
    pub fn can_fold(&self, line: usize) -> bool {
        const BLANK: usize = 100;
        let Some(depth) = self.depth(line) else {
            return false;
        };
        let below = (line + 1..self.line_count()).take(BLANK);
        below
            .filter_map(|line| self.depth(line))
            .next()
            .is_some_and(|next| next > depth)
    }

    /// The last line of the block that starts at `line`.
    fn block_end(&self, line: usize) -> Option<usize> {
        let depth = self.depth(line).filter(|_| self.can_fold(line))?;
        let mut last = line;
        for below in line + 1..self.line_count() {
            match self.depth(below) {
                Some(next) if next > depth => last = below,
                Some(_) => break,
                None => {}
            }
        }
        (last > line).then_some(last)
    }

    pub fn is_folded(&self, line: usize) -> bool {
        let end = self.line_end(line);
        self.folds.iter().any(|fold| fold.start == end)
    }

    /// Folds or unfolds the block that starts at `line`, or else the one around it.
    pub fn toggle_fold(&mut self, line: usize) {
        let end = self.line_end(line);
        let before = self.folds.len();
        self.folds.retain(|fold| fold.start != end);
        if self.folds.len() < before {
            return;
        }
        let around = || {
            let depth = self.depth(line)?;
            let outer = |above: &usize| self.depth(*above).is_some_and(|other| other < depth);
            (0..line).rev().find(outer)
        };
        let header = match self.can_fold(line) {
            true => Some(line),
            false => around(),
        };
        if let Some(header) = header {
            self.fold(header);
        }
        self.leave_folds();
    }

    /// Folds every outermost block.
    pub fn fold_all(&mut self) {
        self.folds.clear();
        let mut line = 0;
        while line < self.line_count() {
            line = self.fold(line).unwrap_or(line) + 1;
        }
        self.leave_folds();
    }

    pub fn unfold_all(&mut self) {
        self.folds.clear();
    }

    fn fold(&mut self, line: usize) -> Option<usize> {
        let last = self.block_end(line)?;
        self.folds.push(self.line_end(line)..self.line_end(last));
        Some(last)
    }

    /// Takes cursors out of hidden lines, to the line that still shows.
    fn leave_folds(&mut self) {
        let out = |at: usize| {
            let around = self.folds.iter().filter(|fold| inside_fold(fold, at));
            around.map(|fold| fold.start).min()
        };
        let moved: Vec<Selection> = self
            .selections
            .iter()
            .map(|s| match (out(s.anchor), out(s.head)) {
                (None, None) => *s,
                (_, Some(head)) => Selection::caret(head),
                (Some(_), None) => Selection::caret(s.head),
            })
            .collect();
        if moved != self.selections {
            self.set_selections(moved);
        }
    }

    /// Opens every fold that has a cursor in it.
    pub fn unfold_cursors(&mut self) {
        let heads = &self.selections;
        self.folds
            .retain(|fold| !heads.iter().any(|s| inside_fold(fold, s.head)));
    }

    /// The hidden lines, in order.
    pub fn hidden(&self) -> Vec<Range<usize>> {
        let mut hidden: Vec<Range<usize>> = self
            .folds
            .iter()
            .map(|fold| self.line_of(fold.start) + 1..self.line_of(fold.end) + 1)
            .filter(|lines| !lines.is_empty())
            .collect();
        hidden.sort_by_key(|lines| lines.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(hidden.len());
        for lines in hidden {
            match merged.last_mut() {
                Some(last) if lines.start <= last.end => last.end = last.end.max(lines.end),
                _ => merged.push(lines),
            }
        }
        merged
    }

    // ---- Editing ----

    /// Replaces text. Every change to the document goes through here.
    /// `edits` must be in order and must not overlap. Returns the edits that reverse it.
    fn apply(&mut self, edits: &[Edit]) -> Vec<Edit> {
        let mut backward = Vec::with_capacity(edits.len());
        let mut added = 0;
        let mut removed = 0;
        for edit in edits {
            let start = edit.range.start + added - removed;
            let length = edit.text.chars().count();
            backward.push(Edit {
                range: start..start + length,
                text: self.slice(edit.range.clone()),
            });
            added += length;
            removed += edit.range.len();
        }
        if let Some(first) = edits.first() {
            let line = self.line_of(first.range.start);
            self.changed_from = Some(self.changed_from.map_or(line, |from| from.min(line)));
        }
        for problem in &mut self.problems {
            let Range { start, end } = problem.range;
            let start_now = position_after(edits, start);
            // Follow the last letter, so text typed after a problem stays out of it.
            let end_now = match end > start {
                true => position_after(edits, end - 1) + 1,
                false => start_now,
            };
            problem.range = start_now..end_now.max(start_now);
        }
        // A change in hidden lines opens them, so that nothing changes out of sight.
        self.folds.retain_mut(|fold| {
            let untouched = edits.iter().all(|edit| {
                let before = edit.range.end < fold.start
                    || (edit.range.end == fold.start && !edit.text.contains('\n'));
                before || edit.range.start > fold.end
            });
            *fold = position_after(edits, fold.start)..position_after(edits, fold.end);
            untouched
        });
        for edit in edits.iter().rev() {
            self.rope.remove(edit.range.clone());
            self.rope.insert(edit.range.start, &edit.text);
        }
        self.revision += 1;
        backward
    }

    /// Applies edits as one undo step. `after` says where the cursors go, and by
    /// default they move along with the text around them.
    fn change(&mut self, edits: Vec<Edit>, after: Option<Vec<Selection>>, kind: Kind) {
        let edits = join_overlaps(edits);
        if edits.is_empty() {
            return;
        }
        let before = self.selections.clone();
        let after = after.unwrap_or_else(|| {
            let moved = |at| position_after(&edits, at);
            before
                .iter()
                .map(|s| Selection::new(moved(s.anchor), moved(s.head)))
                .collect()
        });
        let joins_previous = self.group_open
            && kind != Kind::Other
            && self.undo.last().is_some_and(|last| last.kind == kind)
            && !self.starts_new_word(&edits[0]);
        let backward = self.apply(&edits);
        let id = self.next_id;
        self.next_id += 1;
        let group = match self.undo.last() {
            Some(last) if joins_previous => last.group,
            _ => id,
        };
        self.set_selections(after);
        self.undo.push(Change {
            id,
            group,
            kind,
            forward: edits,
            backward,
            before,
            after: self.selections.clone(),
        });
        self.redo.clear();
        self.group_open = true;
    }

    /// Undo steps back one word at a time, not one letter or one paragraph.
    fn starts_new_word(&self, edit: &Edit) -> bool {
        let typed = edit.text.chars().next().map(class);
        let before = self.char_before(edit.range.start).map(class);
        typed.is_some_and(|c| c != Class::Space) && before == Some(Class::Space)
    }

    pub fn undo(&mut self) {
        let Some(group) = self.undo.last().map(|change| change.group) else {
            return;
        };
        while let Some(change) = self.undo.pop_if(|change| change.group == group) {
            self.apply(&change.backward);
            self.set_selections(change.before.clone());
            self.redo.push(change);
        }
    }

    pub fn redo(&mut self) {
        let Some(group) = self.redo.last().map(|change| change.group) else {
            return;
        };
        while let Some(change) = self.redo.pop_if(|change| change.group == group) {
            self.apply(&change.forward);
            self.set_selections(change.after.clone());
            self.undo.push(change);
        }
    }

    /// Types one character at every cursor, closing brackets and quotes when that helps.
    pub fn type_char(&mut self, c: char) {
        let closer = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '"' | '`' => Some(c),
            _ => None,
        };
        let carets = self.selections.iter().all(Selection::is_empty);

        let types_over = matches!(c, ')' | ']' | '}' | '"' | '`')
            && carets
            && self
                .selections
                .iter()
                .all(|s| self.char_at(s.head) == Some(c));
        if types_over {
            self.move_by(Motion::Right, false);
            return;
        }

        if let Some(closer) = closer {
            if self.selections.iter().all(|s| !s.is_empty()) {
                self.surround(c, closer);
                return;
            }
            if carets && self.selections.iter().all(|s| self.can_close(s.head, c)) {
                self.insert_around_carets(c, closer);
                return;
            }
        }
        self.replace_selections(&c.to_string(), Kind::Type);
    }

    /// Whether adding a closing partner after `c` would help here and not get in the way.
    fn can_close(&self, at: usize, c: char) -> bool {
        let next_ok = self
            .char_at(at)
            .is_none_or(|next| next.is_whitespace() || ")]},;".contains(next));
        let is_quote = matches!(c, '"' | '`');
        let before_ok = self
            .char_before(at)
            .is_none_or(|before| class(before) != Class::Word && before != c);
        next_ok && (!is_quote || before_ok)
    }

    fn surround(&mut self, open: char, close: char) {
        let edits: Vec<Edit> = self
            .sorted_selections()
            .iter()
            .flat_map(|s| [(s.start(), open), (s.end(), close)])
            .map(|(at, c)| Edit {
                range: at..at,
                text: c.into(),
            })
            .collect();
        // Adjacent selections would put two edits at one position, so count
        // each selection's own shift instead of asking `position_after`.
        let sorted = self.sorted_selections();
        let after = self
            .selections
            .iter()
            .map(|s| {
                let index = sorted.iter().position(|other| other == s).unwrap_or(0);
                let shift = 2 * index + 1;
                Selection::new(s.anchor + shift, s.head + shift)
            })
            .collect();
        self.change(edits, Some(after), Kind::Other);
    }

    fn insert_around_carets(&mut self, open: char, close: char) {
        let edits = self.edit_each(|_| format!("{open}{close}"));
        let after = self
            .selections
            .iter()
            .map(|s| Selection::caret(position_after(&edits, s.head) - 1))
            .collect();
        self.change(edits, Some(after), Kind::Type);
    }

    fn edit_each(&self, text: impl Fn(&Selection) -> String) -> Vec<Edit> {
        self.sorted_selections()
            .iter()
            .map(|s| Edit {
                range: s.range(),
                text: text(s),
            })
            .collect()
    }

    fn replace_selections(&mut self, text: &str, kind: Kind) {
        let edits = self.edit_each(|_| text.to_string());
        self.change_to_carets(edits, kind);
    }

    /// Applies one edit per selection, leaving a cursor after each.
    fn change_to_carets(&mut self, edits: Vec<Edit>, kind: Kind) {
        let after = self
            .selections
            .iter()
            .map(|s| Selection::caret(position_after(&edits, s.end())))
            .collect();
        self.change(edits, Some(after), kind);
    }

    /// Pastes. One line goes to each cursor when the counts match.
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n");
        let lines: Vec<&str> = text.lines().collect();
        if self.selections.len() > 1 && lines.len() == self.selections.len() {
            let edits = self
                .sorted_selections()
                .iter()
                .zip(lines)
                .map(|(s, line)| Edit {
                    range: s.range(),
                    text: line.into(),
                })
                .collect();
            self.change_to_carets(edits, Kind::Other);
        } else {
            self.replace_selections(&text, Kind::Other);
        }
    }

    /// Pastes whole lines above the ones with a cursor, which stays where it is in its line.
    pub fn paste_lines(&mut self, text: &str) {
        if !self.nothing_selected() {
            return self.paste(text);
        }
        let lines: Vec<usize> = self.line_blocks().into_iter().flatten().collect();
        let parts: Vec<&str> = text.split_inclusive('\n').collect();
        // One line goes to each cursor when the counts match.
        let each = parts.len() == lines.len();
        let edits = lines.iter().enumerate().map(|(index, line)| {
            let start = self.line_start(*line);
            Edit {
                range: start..start,
                text: if each { parts[index] } else { text }.into(),
            }
        });
        self.change(edits.collect(), None, Kind::Other);
    }

    pub fn nothing_selected(&self) -> bool {
        self.selections.iter().all(Selection::is_empty)
    }

    /// The selected text, or whole lines when nothing is selected.
    pub fn copy(&self) -> String {
        if self.nothing_selected() {
            return self
                .line_blocks()
                .into_iter()
                .flatten()
                .map(|line| self.line(line).to_string() + "\n")
                .collect();
        }
        let parts: Vec<String> = self
            .sorted_selections()
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| self.slice(s.range()))
            .collect();
        parts.join("\n")
    }

    pub fn cut(&mut self) -> String {
        let text = self.copy();
        if self.nothing_selected() {
            self.delete_lines();
        } else {
            self.replace_selections("", Kind::Other);
        }
        text
    }

    pub fn new_line(&mut self) {
        let mut edits = Vec::new();
        let mut carets = Vec::new();
        for s in &self.selections {
            let (line, column) = self.position(s.start());
            let space = self.leading_space(line).min(column);
            let indent = self.line(line).slice(..space).to_string();
            let before = self.char_before(s.start());
            let next = self.char_at(s.end());
            let opens = matches!(before, Some('{' | '[' | '('));
            let closes = matches!(
                (before, next),
                (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')'))
            );
            let extra = if opens { self.indent.as_str() } else { "" };
            let tail = if closes {
                format!("\n{indent}")
            } else {
                String::new()
            };
            carets.push((s.end(), tail.chars().count()));
            edits.push(Edit {
                range: s.range(),
                text: format!("\n{indent}{extra}{tail}"),
            });
        }
        edits.sort_by_key(|edit| edit.range.start);
        let after = carets
            .into_iter()
            .map(|(end, back)| Selection::caret(position_after(&edits, end) - back))
            .collect();
        self.change(edits, Some(after), Kind::Other);
    }

    pub fn backspace(&mut self) {
        self.delete_with(|document, at| {
            let (line, column) = document.position(at);
            let only_spaces = column > 0
                && document.indent != "\t"
                && document
                    .line(line)
                    .slice(..column)
                    .chars()
                    .all(|c| c == ' ');
            if only_spaces {
                let width = document.indent.len();
                return at - ((column - 1) % width + 1)..at;
            }
            let pair = matches!(
                (document.char_before(at), document.char_at(at)),
                (Some('('), Some(')'))
                    | (Some('['), Some(']'))
                    | (Some('{'), Some('}'))
                    | (Some('"'), Some('"'))
                    | (Some('`'), Some('`'))
            );
            document.previous_grapheme(at)..at + usize::from(pair)
        });
    }

    pub fn delete_forward(&mut self) {
        self.delete_with(|document, at| at..document.next_grapheme(at));
    }

    pub fn delete_word(&mut self, forward: bool) {
        self.delete_with(|document, at| {
            if forward {
                at..document.word_right(at)
            } else {
                document.word_left(at)..at
            }
        });
    }

    fn delete_with(&mut self, around: impl Fn(&Self, usize) -> Range<usize>) {
        let edits = self
            .sorted_selections()
            .iter()
            .map(|s| {
                if s.is_empty() {
                    around(self, s.head)
                } else {
                    s.range()
                }
            })
            .filter(|range| !range.is_empty())
            .map(deletion)
            .collect();
        self.change(edits, None, Kind::Delete);
    }

    /// Groups of neighbouring lines touched by the cursors, in order.
    fn line_blocks(&self) -> Vec<Range<usize>> {
        let mut blocks: Vec<Range<usize>> = Vec::new();
        for s in self.sorted_selections() {
            let first = self.line_of(s.start());
            let mut last = self.line_of(s.end());
            // A selection that stops at the start of a line doesn't include that line.
            if last > first && s.end() == self.line_start(last) {
                last -= 1;
            }
            match blocks.last_mut() {
                Some(block) if first <= block.end => block.end = block.end.max(last + 1),
                _ => blocks.push(first..last + 1),
            }
        }
        blocks
    }

    pub fn delete_lines(&mut self) {
        let edits = self
            .line_blocks()
            .into_iter()
            .map(|block| {
                let end = self.line_range(block.end - 1).end;
                let is_last = block.end == self.line_count();
                let start = if is_last && block.start > 0 {
                    self.line_end(block.start - 1)
                } else {
                    self.line_start(block.start)
                };
                deletion(start..end)
            })
            .filter(|edit| !edit.range.is_empty())
            .collect();
        self.change(edits, None, Kind::Other);
    }

    pub fn duplicate_lines(&mut self) {
        let edits = self
            .line_blocks()
            .into_iter()
            .map(|block| {
                let start = self.line_start(block.start);
                let text = self.slice(start..self.line_end(block.end - 1));
                Edit {
                    range: start..start,
                    text: text + "\n",
                }
            })
            .collect();
        self.change(edits, None, Kind::Other);
    }

    /// Swaps each block of lines with its neighbour above or below.
    pub fn move_lines(&mut self, down: bool) {
        let blocks = self.line_blocks();
        let at_edge = if down {
            blocks.iter().any(|block| block.end == self.line_count())
        } else {
            blocks.iter().any(|block| block.start == 0)
        };
        if at_edge {
            return;
        }
        let mut edits = Vec::new();
        let mut shifts = Vec::new();
        for block in &blocks {
            let own = self.line_start(block.start)..self.line_end(block.end - 1);
            let neighbour = if down { block.end } else { block.start - 1 };
            let other = self.line_start(neighbour)..self.line_end(neighbour);
            let (own_text, other_text) = (self.slice(own.clone()), self.slice(other.clone()));
            edits.push(if down {
                Edit {
                    range: own.start..other.end,
                    text: format!("{other_text}\n{own_text}"),
                }
            } else {
                Edit {
                    range: other.start..own.end,
                    text: format!("{own_text}\n{other_text}"),
                }
            });
            // The gap is the neighbour's text plus the line ending between them.
            let between = self.slice(own.end.min(other.end)..own.start.max(other.start));
            shifts.push((own, other.len() + 1, between.chars().count()));
        }
        let moved = |at: usize| {
            let found = shifts
                .iter()
                .find(|(own, _, gap)| at >= own.start && at <= own.end + gap);
            match found {
                Some((own, shift, _)) if down => at.min(own.end) + shift,
                Some((own, _, gap)) => {
                    let line = self.line_of(own.start) - 1;
                    at.min(own.end) - self.line_len(line) - gap
                }
                None => at,
            }
        };
        let after = self
            .selections
            .iter()
            .map(|s| Selection::new(moved(s.anchor), moved(s.head)))
            .collect();
        self.change(edits, Some(after), Kind::Other);
    }

    /// Indents whole lines when something is selected, otherwise inserts up to the next stop.
    pub fn indent(&mut self) {
        if self.selections.iter().all(Selection::is_empty) {
            let edits = self.edit_each(|s| {
                if self.indent == "\t" {
                    return "\t".into();
                }
                let width = self.indent.len();
                let (line, column) = self.position(s.head);
                " ".repeat(width - self.cell_of(line, column) % width)
            });
            self.change_to_carets(edits, Kind::Other);
            return;
        }
        let edits = self
            .line_blocks()
            .into_iter()
            .flatten()
            .filter(|line| self.line_len(*line) > 0)
            .map(|line| Edit {
                range: self.line_start(line)..self.line_start(line),
                text: self.indent.clone(),
            })
            .collect();
        self.change(edits, None, Kind::Other);
    }

    pub fn outdent(&mut self) {
        let width = if self.indent == "\t" {
            tab_width()
        } else {
            self.indent.len()
        };
        let edits = self
            .line_blocks()
            .into_iter()
            .flatten()
            .map(|line| {
                let text = self.line(line);
                let remove = if text.get_char(0) == Some('\t') {
                    1
                } else {
                    text.chars().take(width).take_while(|c| *c == ' ').count()
                };
                let start = self.line_start(line);
                deletion(start..start + remove)
            })
            .filter(|edit| !edit.range.is_empty())
            .collect();
        self.change(edits, None, Kind::Other);
    }

    pub fn toggle_comment(&mut self, marker: &str) {
        let lines: Vec<usize> = self
            .line_blocks()
            .into_iter()
            .flatten()
            .filter(|line| self.leading_space(*line) < self.line_len(*line))
            .collect();
        let Some(column) = lines.iter().map(|line| self.leading_space(*line)).min() else {
            return;
        };
        // The text after the indentation, long enough to see the marker and one space.
        let head = |line: usize| -> String {
            self.line(line)
                .chars()
                .skip(self.leading_space(line))
                .take(marker.len() + 1)
                .collect()
        };
        let commented = lines.iter().all(|line| head(*line).starts_with(marker));
        let edits = lines
            .iter()
            .map(|line| {
                if commented {
                    let start = self.line_start(*line) + self.leading_space(*line);
                    let space = usize::from(head(*line)[marker.len()..].starts_with(' '));
                    deletion(start..start + marker.len() + space)
                } else {
                    let start = self.line_start(*line) + column;
                    Edit {
                        range: start..start,
                        text: format!("{marker} "),
                    }
                }
            })
            .collect();
        self.change(edits, None, Kind::Other);
    }

    /// Replaces several places at once, as a single undo step.
    pub fn replace_ranges(&mut self, replacements: Vec<(Range<usize>, String)>) {
        let edits = replacements
            .into_iter()
            .map(|(range, text)| Edit { range, text })
            .collect();
        self.change(edits, None, Kind::Other);
    }

    /// Replaces whole lines with others. Either can be none at all.
    pub fn replace_lines(&mut self, lines: Range<usize>, new: &[&str]) {
        let mut text = new.join("\n");
        let count = self.line_count();
        let range = if lines.is_empty() {
            if new.is_empty() {
                return;
            }
            if lines.start < count {
                text.push('\n');
                let at = self.line_start(lines.start);
                at..at
            } else {
                text.insert(0, '\n');
                self.len()..self.len()
            }
        } else if !new.is_empty() {
            self.line_start(lines.start)..self.line_end(lines.end - 1)
        } else if lines.end == count && lines.start > 0 {
            self.line_end(lines.start - 1)..self.len()
        } else {
            self.line_start(lines.start)..self.line_range(lines.end - 1).end
        };
        self.replace_ranges(vec![(range, text)]);
    }

    /// Makes several edits as one step, leaving the cursor after the one that ends at `at`.
    pub fn complete(&mut self, mut edits: Vec<(Range<usize>, String)>, at: usize) {
        edits.sort_by_key(|(range, _)| range.start);
        let edits: Vec<Edit> = edits
            .into_iter()
            .map(|(range, text)| Edit { range, text })
            .collect();
        let after = Selection::caret(position_after(&edits, at));
        self.change(edits, Some(vec![after]), Kind::Other);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Space,
    Word,
    Symbol,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Symbol
    }
}

pub fn cell_width(c: char, cell: usize) -> usize {
    if c == '\t' {
        let width = tab_width();
        width - cell % width
    } else {
        1
    }
}

/// The end of the line that stays is still in view.
fn inside_fold(fold: &Range<usize>, at: usize) -> bool {
    fold.start < at && at <= fold.end
}

fn deletion(range: Range<usize>) -> Edit {
    Edit {
        range,
        text: String::new(),
    }
}

/// Where a position ends up after `edits` are applied.
fn position_after(edits: &[Edit], at: usize) -> usize {
    let mut added = 0;
    let mut removed = 0;
    for edit in edits {
        if at < edit.range.start {
            break;
        }
        added += edit.text.chars().count();
        if at < edit.range.end {
            return edit.range.start + added - removed;
        }
        removed += edit.range.len();
    }
    at + added - removed
}

fn join_overlaps(edits: Vec<Edit>) -> Vec<Edit> {
    let mut joined: Vec<Edit> = Vec::with_capacity(edits.len());
    for edit in edits {
        match joined.last_mut() {
            Some(last) if edit.range.start < last.range.end => {
                last.range.end = last.range.end.max(edit.range.end);
                last.text += &edit.text;
            }
            _ => joined.push(edit),
        }
    }
    joined
}

fn disk_stamp(path: &Path) -> DiskStamp {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

fn detect_indent(rope: &Rope) -> String {
    let mut counts = [0usize; 9];
    let mut previous = 0;
    for line in rope.lines().take(2000) {
        match line.get_char(0) {
            Some('\t') => return "\t".into(),
            Some(c) if c != '\n' => {
                let spaces = line.chars().take_while(|c| *c == ' ').count();
                let step = spaces.abs_diff(previous);
                if step < counts.len() {
                    counts[step] += 1;
                }
                previous = spaces;
            }
            _ => {}
        }
    }
    if counts[2] + counts[4] + counts[8] == 0 {
        return " ".repeat(tab_width());
    }
    let width = [8, 2, 4]
        .into_iter()
        .max_by_key(|width| counts[*width])
        .unwrap_or(4);
    " ".repeat(width)
}

#[cfg(test)]
mod tests;
