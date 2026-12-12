use std::{fs, io};

pub struct Buffer {
    pub lines: Vec<String>,
}

impl Buffer {
    pub fn open(path: &str) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        Ok(Self { lines })
    }
    pub fn insert(&mut self, row: usize, column: usize, c: char) {
        let line = &mut self.lines[row];
        let position = byte_position(line, column);
        line.insert(position, c);
    }
}

fn byte_position(line: &str, column: usize) -> usize {
    match line.char_indices().nth(column) {
        Some((position, _)) => position,
        None => line.len(),
    }
}
