# Raiju roadmap

## Working now

- Tabs, undo and redo, many cursors, find and replace, search in all files, go to
  file / line / symbol, syntax colours, dark and light themes, safe saving, and
  reopening where you left off. On Windows 11 the tabs are in the title bar.
- **Copy and paste** (Ctrl+C, Ctrl+X, Ctrl+V), also to and from other programs. A
  right-click brings up a menu for it in the text, in a terminal, in a box to type in and
  in the chat with the agent. With nothing selected, it copies or cuts the whole line, and
  pasting puts that above the line with the cursor.
- **Code help**, once turned on for a project: underlined mistakes, suggestions
  while typing, types on hover, exact go to definition (F12) and all uses
  (Shift+F12). It knows Rust, TypeScript, JavaScript, Python, Go, C/C++, C#, Java, Kotlin,
  PHP, Ruby, Swift, Dart, Lua, shell scripts, HTML, CSS, JSON and YAML. Each needs its own
  server: “Install code help for this language” in the list of commands adds it.
- **Repairs**, also part of code help: rename a name everywhere (F2), quick fixes for an
  underlined mistake (Ctrl+.), and tidying the code on save. Python's server can't tidy.
  "Turn tidying on save on or off" is in the command list. Ctrl+Alt+S saves every file.
- **Git**: marks beside lines that changed since the last commit. Click a mark, or press
  Alt+F3, to see the old text and put it back. The Git panel (Ctrl+Shift+G) lists the
  changed files and commits the ticked ones. A new folder is one row. It also pulls,
  pushes, and switches or makes branches. A pull that can't be done in full changes nothing.
- **Every change side by side** (Ctrl+Alt+D, or click a changed file in the Git panel): the
  last commit on the left, and the file now on the right. Alt+F3 goes to the next change.
  Double-click a line to edit it, or press Esc to go back to the file.
- **Run and test** (F5, Shift+F5): for Rust, Go, npm and Python projects, in the terminal.
- **Problems** (Ctrl+Shift+M): every mistake that code help found, by file.
- **Replace in all files** (Ctrl+Shift+H): changes open tabs only, so you save when ready.
- **Two files side by side** (Ctrl+\; F6 goes to the other side).
- **Word wrap** (Alt+Z) and **folding** (Ctrl+Shift+[, or the arrows beside the lines).
- **Crash recovery**: unsaved text is copied to Raiju's own folder while you type, and
  offered back if Raiju didn't close normally.
- **Settings** (Ctrl+,): look, font, tab size, word wrap and keyboard shortcuts.
- **AI agent** (Ctrl+Shift+A): Claude reads the folder, changes files and runs commands.
  Off until you turn it on for a folder, and it needs your own Claude account. Its changes
  stay unsaved in open tabs with one button to undo them, and every command asks first.
- **Claude Code**: “Open Claude Code” in the list of commands starts Anthropic's own program
  in the terminal, where you sign in with your Claude plan. It saves its changes right away.
- **Terminal** (Ctrl+`): runs PowerShell in the open folder, with tabs, the theme's
  colours, scrollback and full-screen programs. Ctrl+click opens a file or web address
  from the output. Ctrl+C copies when text is selected, and stops the program otherwise.
- **Files**: right-click the file list to create, rename or delete.

Code help has been tried with the real servers for Rust, TypeScript, Python, PHP, shell
scripts, HTML, CSS, JSON and YAML. Go, C/C++, C#, Java, Kotlin, Ruby, Swift, Dart and Lua
haven't been tried with theirs yet.

- **An installer** for Windows, with "Open with Raiju" for files and folders. Run
  `installer\build.ps1` to make the setup file. It needs Inno Setup 6.

## Next, most useful first

1. **Chinese, Japanese and Korean**: a font for them, and showing text while it is
   composed.
2. **Choosing between two versions** in Raiju, when a pull finds the same lines changed.

## How the code is organised

| File | Job |
|------|-----|
| `src/main.rs` | Opens the window |
| `src/app.rs` | Open files, saving, and what each command does |
| `src/document.rs` | The text: cursors, editing, undo, saving |
| `src/view.rs` | Shows a document; handles typing and the mouse |
| `src/panels.rs` | Tabs, sidebar, find bar, pop-ups, status bar |
| `src/app/assist.rs` | Definitions, uses, hover and suggestions |
| `src/app/repairs.rs` | Renaming everywhere, tidying on save and quick fixes |
| `src/app/commits.rs` | The Git panel, the list of branches, and the old text of one change |
| `src/app/compare.rs` | Every change in a file, side by side |
| `src/app/agent.rs` | The agent panel, and doing what Claude asks for |
| `src/app/sides.rs` | Two files side by side |
| `src/app/running.rs` | Running and testing the project |
| `src/app/options.rs` | The settings window |
| `src/app/files.rs` | Creating, renaming and deleting files |
| `src/app/terminals.rs` | The terminal panel and its tabs |
| `src/terminal.rs` | Runs one shell and keeps its screen |
| `src/screen.rs` | Draws that screen; handles its keys and mouse |
| `src/code_help.rs` | Keeps language servers up to date, and asks them things |
| `src/server.rs` | Runs one language server and talks to it |
| `src/tools.rs` | The languages, and which server each one uses |
| `src/edits.rs` | Reads the changes a server wants to make |
| `src/complete.rs` | The list of suggestions |
| `src/hover.rs` | Types and documentation for the name under the pointer |
| `src/git.rs` | Asks Git what changed since the last commit, and commits |
| `src/settings.rs` | What you chose in the settings window, and its file |
| `src/recovery.rs` | Copies of unsaved text, in case Raiju crashes |
| `src/wrap.rs` | Where long lines continue on the next row |
| `src/branches.rs` | Git branches, pull and push |
| `src/agent.rs` | Talks to Claude |
| `src/shell.rs` | Runs one command for the agent, and stops all it started |
| `src/keys.rs` | Keeps the key for Claude in Windows' own store |
| `src/commands.rs` | The list of commands and their keys |
| `src/syntax.rs` | Syntax colours |
| `src/workspace.rs` | Listing and searching a folder |
| `src/theme.rs` | Colours and fonts |
| `src/title_bar.rs` | Puts the tabs in the title bar |
| `src/glass.rs` | Draws the glass that panels and pop-ups are made of |
| `src/widgets.rs` | The buttons, switches and other small parts |
| `src/icons.rs` | Small drawings for buttons and lists |
| `src/menus.rs` | Menus for a right-click, and boxes to type in |
| `src/clipboard.rs` | Copying and pasting |
| `installer/` | Makes the setup file for Windows |
| `build.rs` | Puts the icon in `raiju.exe` |
| `examples/terminal/` | The terminal editor from the lessons |

## Lessons (paused)

Lessons 1 to 3 are complete. Run that editor with
`cargo run --example terminal -- src/main.rs`.
Where a lesson says `src/`, look in `examples/terminal/`.
