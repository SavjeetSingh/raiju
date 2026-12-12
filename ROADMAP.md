# Raiju roadmap

## Working now

- Tabs, undo and redo, many cursors, find and replace, search in all files, go to
  file / line / symbol, syntax colours, dark and light themes, safe saving, and
  reopening where you left off.
- **Code help**, once turned on for a project: underlined mistakes, suggestions
  while typing, types on hover, exact go to definition (F12) and all uses
  (Shift+F12). Rust uses rust-analyzer. TypeScript, JavaScript, Python, Go and
  C/C++ need their own server too, and Raiju says how to install it.
- **Git**: marks beside lines that changed since the last commit.
- **Files**: right-click the file list to create, rename or delete.

Code help has been tried with the real servers for Rust, TypeScript and Python.
Go and C/C++ haven't been tried yet.

## Next, most useful first

1. **Terminal** inside the window.
2. **More code help**: rename a name everywhere, format on save, quick fixes.
3. **More Git**: see the old text of a change and undo just that change.
4. **Word wrap**, and showing text while it is composed (Chinese, Japanese...).

## How the code is organised

| File | Job |
|------|-----|
| `src/main.rs` | Opens the window |
| `src/app.rs` | Open files, saving, and what each command does |
| `src/document.rs` | The text: cursors, editing, undo, saving |
| `src/view.rs` | Shows a document; handles typing and the mouse |
| `src/panels.rs` | Tabs, sidebar, find bar, pop-ups, status bar |
| `src/app/assist.rs` | Definitions, uses, hover and suggestions |
| `src/app/files.rs` | Creating, renaming and deleting files |
| `src/code_help.rs` | Keeps language servers up to date, and asks them things |
| `src/server.rs` | Runs one language server and talks to it |
| `src/tools.rs` | The languages, and which server each one uses |
| `src/complete.rs` | The list of suggestions |
| `src/hover.rs` | Types and documentation for the name under the pointer |
| `src/git.rs` | Lines that changed since the last commit |
| `src/commands.rs` | The list of commands and their keys |
| `src/syntax.rs` | Syntax colours |
| `src/workspace.rs` | Listing and searching a folder |
| `src/theme.rs` | Colours and fonts |
| `examples/terminal/` | The terminal editor from the lessons |

## Lessons (paused)

Lessons 1 to 3 are complete. Run that editor with
`cargo run --example terminal -- src/main.rs`.
Where a lesson says `src/`, look in `examples/terminal/`.
