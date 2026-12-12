# Lesson 1: Screen and keys

**Goal:** Raiju takes over the terminal, reacts to keys, and quits with Ctrl+Q.

Type the code rather than pasting it. The compiler errors you hit are part of
the lesson.

## The idea

A terminal normally waits for Enter before giving your program any input, and
it prints each key for you. An editor needs every key immediately, so we use:

- **Raw mode:** keys come straight to us, and nothing is printed automatically.
- **Alternate screen:** a separate blank page. When we leave it, your old
  terminal contents come back.

Both must be switched off on exit, or the terminal is left broken.

## Step 1: create `src/screen.rs`

```rust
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

    pub fn draw(&mut self, text: &str) -> io::Result<()> {
        let mut out = stdout();
        queue!(out, Clear(ClearType::All), MoveTo(0, 0), Print(text))?;
        out.flush()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(stdout(), LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
```

What to notice:

- `io::Result<Self>` means "a `Screen`, or an I/O error". The `?` returns
  early if there was an error.
- `Drop` is the key idea. Rust calls `drop` automatically when a `Screen` goes
  out of scope, whether by a normal exit, an error, or a panic. So the terminal
  always gets restored.
- `let screen = Self;` comes *before* entering the alternate screen. If that
  next line fails, `screen` is dropped and raw mode is still switched off.
- `queue!` collects commands and `flush` sends them. `execute!` does both at once.
- `&str` borrows the text. `draw` only needs to read it, not own it.

## Step 2: replace everything in `src/main.rs`

```rust
mod screen;

use std::io;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use screen::Screen;

fn main() -> io::Result<()> {
    let mut screen = Screen::new()?;
    let mut message = String::from("Welcome to Raiju! Press Ctrl+Q to quit.");

    loop {
        screen.draw(&message)?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match (key.modifiers, key.code) {
                (KeyModifiers::CONTROL, KeyCode::Char('q')) => break,
                (_, KeyCode::Char(c)) => message = format!("You pressed: {c}"),
                _ => {}
            }
        }
    }

    Ok(())
}
```

What to notice:

- `mod screen;` tells Rust that `src/screen.rs` exists. Without it the file is
  ignored.
- The loop is the heart of every editor: **draw, wait for an event, update,
  repeat.**
- `event::read()` sleeps until something happens, so an idle Raiju uses almost
  no CPU.
- Windows reports a key going down *and* coming up. The `KeyEventKind::Press`
  check stops each key counting twice.
- `match` tries its arms from top to bottom. Ctrl+Q must come before the
  general `Char(c)` arm, which would otherwise catch it.

## Step 3: run it

```powershell
cargo run
```

Press some letters, then Ctrl+Q. Your terminal should look as it did before.

Useful while you work:

- `cargo check` finds errors quickly without building the program.
- `cargo clippy` suggests better Rust.
- `cargo fmt` tidies the formatting.

## Challenges

Try these without looking up the answer. Ask for a hint if you get stuck.

1. Show `You pressed: Up` and so on for the four arrow keys.
2. Show the new size when the window is resized. Hint: `event::read()` can
   return more than `Event::Key`, so the `if let` might become a `match`.
3. Count the key presses and show the total beside the message.

## Check yourself

1. What would happen to your terminal if `Drop` were removed?
2. Why does `draw` take `&str` and not `String`?
3. Why is the Ctrl+Q arm first?

When you are done, ask Claude to review your code and answers. Lesson 2 opens
real files.
