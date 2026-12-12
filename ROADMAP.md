# Raiju roadmap

## Working now

Tabs, file tree, undo and redo, many cursors, find and replace, search in all
files, go to file / line / symbol / definition, syntax colours, dark and light
themes, safe saving, and reopening where you left off.

## Next, most useful first

1. **Code intelligence**: errors, completion and exact go-to-definition, by
   talking to language servers such as rust-analyzer. Go to definition is
   currently a smart text search, so it can pick the wrong match.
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
| `src/commands.rs` | The list of commands and their keys |
| `src/syntax.rs` | Syntax colours |
| `src/workspace.rs` | Listing and searching a folder |
| `src/theme.rs` | Colours and fonts |
| `examples/terminal/` | The terminal editor from the lessons |

## Lessons (paused)

Lessons 1 to 3 are complete. Run that editor with
`cargo run --example terminal -- src/main.rs`.
Where a lesson says `src/`, look in `examples/terminal/`.
