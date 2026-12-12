mod buffer;
mod screen;

use std::{env, io};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use buffer::Buffer;
use screen::Screen;

fn main() -> io::Result<()> {
    let Some(path) = env::args().nth(1) else {
        println!("Usage: raiju <file>");
        return Ok(());
    };
    let buffer = Buffer::open(&path)?;
    let last = buffer.lines.len().saturating_sub(1);

    let mut screen = Screen::new()?;
    let mut top = 0;

    loop {
        screen.draw(&buffer.lines, top)?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::CONTROL, KeyCode::Char('q')) => break,
                (_, KeyCode::Up) => top = top.saturating_sub(1),
                (_, KeyCode::Down) => top = (top + 1).min(last),
                _ => {}
            }
        }
    }
    Ok(())
}
