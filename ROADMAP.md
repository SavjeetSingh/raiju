# Raiju roadmap

Each stage ends with something you can run. Do them in order.

| # | Stage | You build | Rust you learn |
|---|-------|-----------|----------------|
| 1 | Screen and keys | Full-screen window, key loop, clean exit | modules, `Result`, `?`, `match`, `Drop` |
| 2 | Open a file | `raiju file.rs` shows a file and scrolls | structs, `Vec`, `String`, slices, borrowing |
| 3 | Edit text | Cursor, insert, delete, new lines | `&mut`, UTF-8, enums, unit tests |
| 4 | Save safely | Ctrl+S, unsaved-changes warning | file I/O, error handling |
| 5 | Make it fast | Rope storage, redraw only what changed | crates, benchmarking, ownership |
| 6 | Undo and redo | Ctrl+Z, Ctrl+Y | enums holding data, stacks |
| 7 | Select and search | Selection, clipboard, find | ranges, iterators |
| 8 | Syntax colours | Highlighting with tree-sitter | lifetimes, larger libraries |
| 9 | Many files | Tabs and a fuzzy file finder | traits, collections |
| 10 | Code intelligence | Errors and completion via LSP | threads, channels, JSON |

After stage 4 you can use Raiju for small real edits.

## How the code will be organised

| File | Job | Arrives in |
|------|-----|-----------|
| `src/main.rs` | Starts the app, runs the event loop | stage 1 |
| `src/screen.rs` | The only file that draws to the terminal | stage 1 |
| `src/buffer.rs` | The text itself. Knows nothing about the screen | stage 2 |
| `src/editor.rs` | Cursor, scrolling, and what each key does | stage 3 |

The important rule: **`buffer.rs` never draws, and `screen.rs` never edits text.**
That lets you test editing without a screen, change how text is stored in
stage 5 without rewriting the rest, and add a graphical window later.

## What keeps it fast

1. Sleep until a key arrives. Never run a busy loop.
2. Draw only the lines that are visible, however large the file is.
3. Collect all drawing commands, then send them to the terminal once.
4. Measure with `--release` before optimising anything.
