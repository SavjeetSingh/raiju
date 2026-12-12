# Raiju roadmap

## Working now

Tabs, file tree, undo and redo, many cursors, find and replace, search in all
files, go to file / line / symbol / definition, syntax colours, dark and light
themes, safe saving, and reopening where you left off. In Rust projects, code help
underlines mistakes as you type (rust-analyzer finds them).

## Next, most useful first

1. **More code help**: exact go-to-definition and types on hover, then
   completion, then other languages. Go to definition is currently a smart text
   search, so it can pick the wrong match.
2. **Git**: mark changed lines beside the line numbers.
3. **File tree**: create, rename and delete files.
4. **Terminal** inside the window.
5. **Word wrap**, and showing text while it is composed (Chinese, Japanese...).

## How the code is organised

| File | Job |
|------|-----|
| `src/main.rs` | Opens the window |
| `src/app.rs` | Open files, saving, and what each command does |
| `src/document.rs` | The text: cursors, editing, undo, saving |
| `src/view.rs` | Shows a document; handles typing and the mouse |
| `src/panels.rs` | Tabs, sidebar, find bar, pop-ups, status bar |
| `src/code_help.rs` | Rust mistakes: when to check, and what was found |
| `src/server.rs` | Runs rust-analyzer and talks to it |
| `src/commands.rs` | The list of commands and their keys |
| `src/syntax.rs` | Syntax colours |
| `src/workspace.rs` | Listing and searching a folder |
| `src/theme.rs` | Colours and fonts |
| `examples/terminal/` | The terminal editor from the lessons |

## Lessons (paused)

Lessons 1 to 3 are complete. Run that editor with
`cargo run --example terminal -- src/main.rs`.
Where a lesson says `src/`, look in `examples/terminal/`.
