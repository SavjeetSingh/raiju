use std::{fs, io};

pub struct Buffer {
    pub lines: Vec<String>,
}

impl Buffer {
    pub fn open(path: &str) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        let lines = text.lines().map(String::from).collect();
        Ok(Self { lines })
    }
}