//! Splits a line into the rows it takes on screen when word wrap is on. It counts in
//! cells, the width of one letter, so nothing has to be drawn to find out.

use ropey::RopeSlice;

use crate::document::cell_width;

/// Longer lines are cut into equal pieces, because looking for spaces would be slow.
const LONGEST: usize = 20_000;
const NARROWEST: usize = 10;

#[derive(Debug, PartialEq)]
pub enum Rows {
    One,
    /// Every row has this many characters.
    Equal {
        width: usize,
        length: usize,
    },
    /// The column that each row starts at, and the empty cells before every row but the
    /// first, which keep it lined up with the indented text above it.
    At {
        starts: Vec<usize>,
        hang: usize,
    },
}

/// Chinese, Japanese and Korean characters and most emoji are twice as wide.
pub fn width_of(c: char, cell: usize) -> usize {
    if c >= '\u{1100}' && !('\u{2000}'..'\u{2e80}').contains(&c) {
        2
    } else {
        cell_width(c, cell)
    }
}

impl Rows {
    /// `width` is how many cells fit, or `None` when word wrap is off.
    pub fn of(line: RopeSlice, width: Option<usize>) -> Self {
        let Some(width) = width else { return Self::One };
        let width = width.max(NARROWEST);
        let length = line.len_chars();
        if length > LONGEST {
            return Self::Equal { width, length };
        }
        // Even if all were the widest there is, they would fit.
        if length * 4 <= width {
            return Self::One;
        }
        let letters: Vec<char> = line.chars().collect();
        let indent = letters
            .iter()
            .take_while(|c| c.is_whitespace())
            .fold(0, |cell, c| cell + width_of(*c, cell));
        let hang = indent.min(width / 2);
        let mut starts = vec![0];
        let (mut at, mut cell) = (0, 0);
        // The last place in this row where a word starts.
        let mut word: Option<usize> = None;
        let mut seen_word = false;
        while at < letters.len() {
            let c = letters[at];
            let wide = width_of(c, cell);
            let row = starts[starts.len() - 1];
            // Spaces may stick out, as nobody can see them.
            if cell + wide > width && at > row && c != ' ' {
                let next = word.unwrap_or(at);
                starts.push(next);
                (at, cell, word, seen_word) = (next, hang, None, false);
                continue;
            }
            cell += wide;
            at += 1;
            if !c.is_whitespace() {
                seen_word = true;
            } else if seen_word {
                word = Some(at);
            }
        }
        if starts.len() == 1 {
            return Self::One;
        }
        Self::At { starts, hang }
    }

    pub fn count(&self) -> usize {
        match self {
            Self::One => 1,
            Self::Equal { width, length } => length.div_ceil(*width).max(1),
            Self::At { starts, .. } => starts.len(),
        }
    }

    pub fn start(&self, row: usize) -> usize {
        match self {
            Self::One => 0,
            Self::Equal { width, .. } => row * width,
            Self::At { starts, .. } => starts[row],
        }
    }

    /// Where a row ends, in a line of `length` characters.
    pub fn end(&self, row: usize, length: usize) -> usize {
        if row + 1 < self.count() {
            self.start(row + 1)
        } else {
            length
        }
    }

    /// The empty cells before a row.
    pub fn hang(&self, row: usize) -> usize {
        match self {
            Self::At { hang, .. } if row > 0 => *hang,
            _ => 0,
        }
    }

    pub fn row_of(&self, column: usize) -> usize {
        match self {
            Self::One => 0,
            Self::Equal { width, .. } => (column / width).min(self.count() - 1),
            Self::At { starts, .. } => starts.partition_point(|start| *start <= column) - 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use ropey::Rope;

    use super::*;

    fn rows(text: &str, width: usize) -> Vec<String> {
        let rope = Rope::from_str(text);
        let rows = Rows::of(rope.slice(..), Some(width));
        (0..rows.count())
            .map(|row| {
                let text = rope.slice(rows.start(row)..rows.end(row, rope.len_chars()));
                format!("{}{text}", "_".repeat(rows.hang(row)))
            })
            .collect()
    }

    #[test]
    fn breaks_between_words_and_keeps_the_indent() {
        assert_eq!(rows("short", 10), ["short"]);
        assert_eq!(
            rows("one two three four", 10),
            ["one two ", "three four"],
            "a row may be completely full"
        );
        assert_eq!(rows("  one two three", 10), ["  one two ", "__three"]);
        assert_eq!(rows("abcdefghijklmno", 10), ["abcdefghij", "klmno"]);
        assert_eq!(rows("ab    cdefghijkl", 10), ["ab    ", "cdefghijkl"]);
        assert_eq!(rows("漢字漢字漢字", 10), ["漢字漢字漢", "字"]);
        assert_eq!(
            rows("                  x", 10)
                .concat()
                .matches('x')
                .count(),
            1
        );
        assert_eq!(rows("", 10), [""]);
    }

    #[test]
    fn every_column_is_in_one_row() {
        for text in ["one two three four five six", &"x".repeat(LONGEST + 5)] {
            let rope = Rope::from_str(text);
            let rows = Rows::of(rope.slice(..), Some(12));
            let mut next = 0;
            for row in 0..rows.count() {
                assert_eq!(rows.start(row), next);
                next = rows.end(row, rope.len_chars());
                assert_eq!(rows.row_of(rows.start(row)), row);
                assert_eq!(rows.row_of(next - 1), row);
            }
            assert_eq!(next, rope.len_chars());
            assert_eq!(rows.row_of(next), rows.count() - 1);
        }
    }
}
