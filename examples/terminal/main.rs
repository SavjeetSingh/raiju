mod buffer;
mod editor;
mod screen;

use std::{env, io};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use buffer::Buffer;
use editor::Editor;
use screen::Screen;

fn main() -> io::Result<()> {
    let Some(path) = env::args().nth(1) else {
        println!("Usage: raiju <file>");
        return Ok(());
    };
    let mut editor = Editor::new(Buffer::open(&path)?);
    let mut screen = Screen::new()?;

    loop {
        editor.scroll(screen.height()?);
        screen.draw(&editor)?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::CONTROL, KeyCode::Char('q')) => break,
                (_, KeyCode::Up) => editor.up(1),
                (_, KeyCode::Down) => editor.down(1),
                (_, KeyCode::PageUp) => editor.up(20),
                (_, KeyCode::PageDown) => editor.down(20),
                (_, KeyCode::Left) => editor.left(),
                (_, KeyCode::Right) => editor.right(),
                (KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c)) => editor.insert(c),
                (_, KeyCode::Home) => editor.column = 0,
                (_, KeyCode::End) => editor.column = editor.line_length(),
                (_, KeyCode::Tab) => {
                    for _ in 0..4 {
                        editor.insert(' ');
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
