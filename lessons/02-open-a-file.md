# Lesson 2: Open a file

**Goal:** `raiju some_file.rs` shows the file, and the arrow keys scroll it.

There are three steps, and each one runs. Read the syntax first, then type the
code.

## New syntax

**A struct** groups values under one name, like a form with labelled boxes:

```rust
struct Player {
    name: String,
    score: u32,
}

let p = Player { name: String::from("Sam"), score: 10 };
println!("{}", p.score);   // a dot reaches inside
```

**`impl`** holds the functions that belong to a struct. `Self` is short for the
struct's own name. A function without `self` is called with `::`, as in
`Player::new()`. One with `self` is called with a dot, as in `p.jump()`.

**`Vec<String>`** is a list of texts that can grow. `names.len()` is its length.

**`&`** means "borrow": let a function look at something without giving it away.

## Step 1: read the file

Create `src/buffer.rs`. A **buffer** is the editor's copy of a file in memory.

```rust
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
```

- `fs::read_to_string(path)?` reads the whole file. If that fails, `?` returns
  the error.
- `text.lines()` splits the text into lines, `.map(String::from)` turns each
  one into its own `String`, and `.collect()` gathers them into the list.
- `pub` lets other files use something. Without it, it's private to this file.

Now replace all of `src/main.rs` with this short test version. Your lesson 1
loop comes back in step 3.

```rust
mod buffer;

use std::{env, io};

use buffer::Buffer;

fn main() -> io::Result<()> {
    let Some(path) = env::args().nth(1) else {
        println!("Usage: raiju <file>");
        return Ok(());
    };
    let buffer = Buffer::open(&path)?;

    println!("{path} has {} lines", buffer.lines.len());
    Ok(())
}
```

- `env::args()` is what was typed on the command line. Item 0 is the program
  itself, so `nth(1)` is the file name.
- There may be no file name, so `nth(1)` gives an `Option`: either
  `Some(value)` or `None`. `let Some(path) = ... else { ... }` means "take the
  value out, or run this block and leave".

Run it. Everything after `--` goes to Raiju instead of Cargo:

```powershell
cargo run -- src/main.rs
```

You should see `src/main.rs has 16 lines`. Cargo may warn that `crossterm` is
unused. That goes away in step 3.

## Step 2: draw many lines

In `src/screen.rs`, replace only the `draw` function:

```rust
    pub fn draw(&mut self, lines: &[String], top: usize) -> io::Result<()> {
        let (columns, rows) = terminal::size()?;
        let mut out = stdout();
        queue!(out, Clear(ClearType::All))?;

        for (row, line) in lines.iter().skip(top).take(rows as usize).enumerate() {
            let line = line.replace('\t', "    ");
            let visible: String = line.chars().take(columns as usize).collect();
            queue!(out, MoveTo(0, row as u16), Print(visible))?;
        }
        out.flush()
    }
```

`top` is the number of the first visible line. Scrolling just changes `top`.

- `terminal::size()?` gives the window's width and height.
- Read the `for` line from left to right: go through the lines, `skip` the ones
  above the window, `take` only as many as fit, and `enumerate` them so each
  comes with its row number: 0, 1, 2...
- `&[String]` means "borrow a list of texts".
- `as usize` and `as u16` convert between number types. Rust never does this
  silently.
- Tabs become four spaces, and long lines are cut at the window's edge.

This is why Raiju stays fast: a million-line file still draws only one
screenful.

## Step 3: scroll

Replace all of `src/main.rs`:

```rust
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
```

It's the same loop as lesson 1: draw, read once, update. What's new:

- The file opens *before* `Screen::new()`, so an error such as a missing file
  prints in your normal terminal.
- Lines are counted from 0, so in a 10-line file the `last` line is 9.
- `top` is a `usize`, which can't go below 0. `0 - 1` would crash, so
  `top.saturating_sub(1)` subtracts but stops at 0.
- `(top + 1).min(last)` picks the smaller number, so you can't go past the end.
- `if let` is back because we only care about one kind of event. A resize still
  works: the loop goes round and draws at the new size.

```powershell
cargo run -- src/main.rs
```

Scroll with the Up and Down arrows, then quit with Ctrl+Q.

## Exercises

Fill in each `____`. All the new arms go above `_ => {}`.

**1. Page Up and Page Down** move 20 lines:

```rust
(_, KeyCode::PageUp) => top = top.saturating_sub(____),
(_, KeyCode::PageDown) => top = (top + ____).min(____),
```

**2. Home and End** jump to the first and last line:

```rust
(_, KeyCode::Home) => top = ____,
(_, KeyCode::End) => top = ____,
```

**3. Think about it:** pressing End leaves one line at the top and empty space
below. What would `top` need to be to fill the window instead? Words are
enough, no code needed.

When you are done, say "review". In lesson 3 you get a cursor and start typing.
