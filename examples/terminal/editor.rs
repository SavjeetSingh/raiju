use crate::buffer::Buffer;

pub struct Editor {
    pub buffer: Buffer,
    pub row: usize,
    pub column: usize,
    pub top: usize,
}

impl Editor {
    pub fn new(buffer: Buffer) -> Self {
        Self {
            buffer,
            row: 0,
            column: 0,
            top: 0,
        }
    }

    pub fn scroll(&mut self, height: usize) {
        if self.row < self.top {
            self.top = self.row;
        }
        if self.row >= self.top + height {
            self.top = self.row + 1 - height;
        }
    }

    pub fn up(&mut self, how_many: usize) {
        self.row = self.row.saturating_sub(how_many);
        self.column = self.column.min(self.line_length());
    }

    pub fn down(&mut self, how_many: usize) {
        let last = self.buffer.lines.len() - 1;
        self.row = (self.row + how_many).min(last);
        self.column = self.column.min(self.line_length());
    }

    pub fn left(&mut self) {
        self.column = self.column.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.column = (self.column + 1).min(self.line_length());
    }

    pub fn line_length(&self) -> usize {
        self.buffer.lines[self.row].chars().count()
    }

    pub fn insert(&mut self, c: char) {
        self.buffer.insert(self.row, self.column, c);
        self.column += 1;
    }
}
