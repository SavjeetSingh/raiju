use std::io::{self, Write, stdout};

use crossterm::{
    cursor::MoveTo,
    execute, queue,
    style::Print,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

use crate::editor::Editor;

pub struct Screen;

impl Screen {
    pub fn new() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let screen = Self;
        execute!(stdout(), EnterAlternateScreen)?;
        Ok(screen)
    }

    pub fn height(&self) -> io::Result<usize> {
        let (_, rows) = terminal::size()?;
        Ok((rows as usize).max(1))
    }

    pub fn draw(&mut self, editor: &Editor) -> io::Result<()> {
        let (columns, rows) = terminal::size()?;
        let lines = &editor.buffer.lines;
        let mut out = stdout();
        queue!(out, Clear(ClearType::All))?;

        let on_screen = lines.iter().skip(editor.top).take(rows as usize);
        for (row, line) in on_screen.enumerate() {
            let line = line.replace('\t', "    ");
            let visible: String = line.chars().take(columns as usize).collect();
            queue!(out, MoveTo(0, row as u16), Print(visible))?;
        }

        let before: String = lines[editor.row].chars().take(editor.column).collect();
        let x = before.replace('\t', "    ").chars().count();
        let y = editor.row - editor.top;
        queue!(out, MoveTo(x as u16, y as u16))?;
        out.flush()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
