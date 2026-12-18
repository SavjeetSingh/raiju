# Raiju

A fast, personal code editor in Rust: a native window, no browser inside.

**Lessons are paused (2026-12-12).** The user asked Claude to write the app, so
editing `src/` is fine. The user is new to Rust: explain changes in plain words.
If lessons resume, the code they use is in `examples/terminal` (lessons say `src/`).

## Rules for the code
- `document.rs` and `syntax.rs` never draw. Every edit goes through `Document`.
- Never lose the user's text: ask before closing unsaved work, and never
  overwrite a file that another program changed.
- Changes to several files are made in full or not at all, and only in open tabs:
  nothing is written until the user saves.
- Saving must never wait for a language server for more than a moment.
- Only visible lines are laid out. Slow work (listing, searching) runs on a
  background thread. Nothing redraws while the app is idle.
- Code help stays off until the user turns it on for a project, because checking a
  Rust project runs its build scripts.
- Add every command to the one table in `commands.rs`.
- While the terminal has the keyboard, keys go to the shell. The few that Raiju keeps
  are in `works_in_terminal` in `commands.rs`.
- Closing a terminal, or Raiju, must stop everything that runs in it.
- Add a language for code help in `tools.rs`.
- The AI agent stays off until the user turns it on for a folder. It never saves a file or
  runs a command without a click, and never reads hidden files or files that Git ignores.
- Deleting a file always asks first and uses the recycle bin.

## Checks
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- `cargo test -- --ignored` also tries the real servers for Rust, TypeScript and Python.
- `src/app/tests.rs` drives the whole app with fake keys and clicks.
- Set `RAIJU_HOME` to a temporary folder when running the app for a test, so the
  user's own session is left alone.
