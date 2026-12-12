# Lesson 3: A cursor and typing

**Goal:** move a cursor around a file and type letters into it.

There are three steps, and you can run Raiju after each one. It's fine to do
one step per day.

**Your files are safe.** Raiju can't save yet, so typing only changes the copy
in memory. Press Ctrl+Q and the changes are gone.

## The idea

Until now Raiju remembered one number, `top`. Now it must remember four things:

| Name | Meaning |
|------|---------|
| `buffer` | the text |
| `row` | which line the cursor is on |
| `column` | how many letters along that line |
| `top` | the first line on screen |

We put them together in one struct called `Editor`. Each key then asks the
editor to do something, such as `editor.up(1)`.

## New syntax

**Methods** are functions that belong to a struct. The first word in the
brackets says what they may do with it:

```rust
impl Player {
    fn show(&self) {            // &self: may look, not change
        println!("{}", self.score);
    }
    fn win(&mut self) {         // &mut self: may change it
        self.score += 10;
    }
}

player.win();                   // call it with a dot
```

Inside a method, `self` is the thing itself, so `self.score` is its score.

**Square brackets** pick one item from a list, counting from 0: `lines[2]` is
the third line.

**`if`** runs code only when something is true:

```rust
if score > 100 {
    println!("You win!");
}
```

## Step 1: show a cursor

**1a.** In `src/buffer.rs`, replace the `let lines = ...` line with this:

```rust
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
```

An empty file has no lines, but a cursor needs one to sit on. So we add a blank
one.

**1b.** Create `src/editor.rs`:

```rust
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
}
```

`scroll` keeps the cursor on screen:

- If the cursor is above the window, the window moves up to it.
- If it's below, the window moves down just enough. `row + 1 - height` is your
  answer from lesson 2: lines minus window height.

`crate::` means "starting from this project".

**1c.** In `src/screen.rs`, add this line below the other `use` lines:

```rust
use crate::editor::Editor;
```

Then replace the whole `draw` function with these two functions:

```rust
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
```

The first half of `draw` is what you had. The new part puts the cursor in
place:

- `before` is the text to the left of the cursor. Its width tells us how far
  across to go. Tabs count as four, because that's how we draw them.
- `row` counts from the top of the *file*, but the terminal counts from the top
  of the *window*. That's why we subtract: `editor.row - editor.top`.

**1d.** Replace all of `src/main.rs`:

```rust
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
                _ => {}
            }
        }
    }
    Ok(())
}
```

```powershell
cargo run -- src/main.rs
```

You should see the file with the cursor in the top left corner. Only Ctrl+Q
works for now.

## Step 2: move the cursor

**2a.** In `src/editor.rs`, add these methods after `scroll`, but **before the
very last `}`**. That last bracket closes `impl Editor`.

```rust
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
```

You already know both patterns from lesson 2: `saturating_sub` stops at 0, and
`.min(...)` stops at the end.

In `up` and `down`, the second line handles short lines. If you're at column 40
and move to a line with 5 letters, the cursor goes to column 5.

**2b.** In `src/main.rs`, add these above `_ => {}`:

```rust
(_, KeyCode::Up) => editor.up(1),
(_, KeyCode::Down) => editor.down(1),
(_, KeyCode::PageUp) => editor.up(20),
(_, KeyCode::PageDown) => editor.down(20),
(_, KeyCode::Left) => editor.left(),
(_, KeyCode::Right) => editor.right(),
```

Run it again. Use the arrows and Page Up/Down, and scroll past the bottom of
the window. The cursor should always stay visible.

## Step 3: type letters

**3a.** In `src/buffer.rs`, add this method after `open`, before the last `}`:

```rust
    pub fn insert(&mut self, row: usize, column: usize, c: char) {
        let line = &mut self.lines[row];
        let position = byte_position(line, column);
        line.insert(position, c);
    }
```

Then add this function at the very end of the file, **after** the last `}`:

```rust
fn byte_position(line: &str, column: usize) -> usize {
    match line.char_indices().nth(column) {
        Some((position, _)) => position,
        None => line.len(),
    }
}
```

Why is that needed? Rust stores text as bytes, and some letters take more than
one: `a` is 1 byte and `é` is 2. The cursor counts *letters*, but Rust's
`insert` wants a *byte* position. This function converts one to the other.

- `char_indices()` gives each letter with its byte position.
- `nth(column)` picks the one at the cursor.
- `None` means the cursor is at the end of the line, so we use the full length.

**3b.** In `src/editor.rs`, add this method before the last `}`:

```rust
    pub fn insert(&mut self, c: char) {
        self.buffer.insert(self.row, self.column, c);
        self.column += 1;
    }
```

The buffer changes the text, then the editor moves the cursor one place right.

**3c.** In `src/main.rs`, add this above `_ => {}`:

```rust
(KeyModifiers::NONE | KeyModifiers::SHIFT, KeyCode::Char(c)) => editor.insert(c),
```

`|` means "or": type the letter if there is no modifier **or** if Shift is
held. This solves the problem from lesson 1, where Ctrl+A would have typed an
"a".

Run it and type something. You're editing text in your own editor!

## Exercises

Fill in each `____`. The arms go in `src/main.rs`, above `_ => {}`.

**1. Home and End** now move along the line. Home goes to column 0. End goes to
the end of the line, and there is already a method that tells you its length:

```rust
(_, KeyCode::Home) => editor.column = ____,
(_, KeyCode::End) => editor.column = editor.____(),
```

**2. Tab** types four spaces. `for _ in 0..4` means "do this 4 times":

```rust
(_, KeyCode::Tab) => {
    for _ in 0..4 {
        editor.insert('____');
    }
}
```

A single letter or space uses single quotes: `'a'`.

**3. Think about it:** in other editors, what happens when you press Backspace
at the very start of a line? Words are enough.

## If something goes wrong

- `expected one of ...` or `unclosed delimiter`: usually a method was added
  outside the last `}`, or a `}` is missing.
- `no method named ...`: check the spelling, and that step 2a or 3b is saved.
- Very long lines are still cut at the window's edge, so the cursor stops there.
  We'll fix that later.

Say "review" after any step. Lesson 4 adds Enter, Backspace and your first
automatic tests.
