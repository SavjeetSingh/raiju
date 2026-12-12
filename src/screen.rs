use std::io::{self, Write, stdout};

use crossterm::{
    cursor::MoveTo,
    execute, queue,
    style::Print,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

pub struct Screen;

impl Screen {
    pub fn new() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let screen = Self;
        execute!(stdout(), EnterAlternateScreen)?;
        Ok(screen)
    }

    pub fn draw(&mut self, lines: &[String], top: usize) -> io::Result<()> {
        let (columns, rows) = terminal::size()?;
        let mut out = stdout();
        queue!(out, Clear(ClearType::All))?;

        for (row, line) in lines.iter().skip(top).take(rows as usize).enumerate() {
            let line = line.replace('\t', "   ");
            let visible:String = line.chars().take(columns as usize).collect();
            queue!(out, MoveTo(0, row as u16), Print(visible))?;
        }
        out.flush()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
