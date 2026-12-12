//! Every command, its name, and its keys. The command palette, the shortcuts and the
//! welcome screen all read this one table.

use eframe::egui::{Key, KeyboardShortcut, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    NewFile,
    OpenFile,
    OpenFolder,
    Save,
    SaveAs,
    SaveAll,
    RenameFile,
    DeleteFile,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    Quit,
    FindFile,
    ShowCommands,
    GoToLine,
    GoToSymbol,
    GoToDefinition,
    GoBack,
    FindUses,
    Suggest,
    RenameEverywhere,
    QuickFix,
    NextProblem,
    ToggleCodeHelp,
    ToggleFormat,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    SearchFiles,
    ShowFiles,
    ToggleSidebar,
    ToggleTerminal,
    NewTerminal,
    CloseTerminal,
    ToggleTheme,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Undo,
    Redo,
    SelectAll,
    SelectLine,
    NextOccurrence,
    AllOccurrences,
    CursorAbove,
    CursorBelow,
    MoveLinesUp,
    MoveLinesDown,
    DuplicateLines,
    DeleteLines,
    ToggleComment,
    Indent,
    Outdent,
}

pub struct Entry {
    pub command: Command,
    pub name: &'static str,
    pub keys: &'static [KeyboardShortcut],
    /// Only runs from the keyboard while the text has focus, so that keys
    /// such as Ctrl+Z still work inside a search box.
    pub in_text: bool,
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const CTRL_SHIFT: Modifiers = CTRL.plus(SHIFT);
const CTRL_ALT: Modifiers = CTRL.plus(ALT);

const fn on(modifiers: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(modifiers, key)
}

const fn anywhere(
    command: Command,
    name: &'static str,
    keys: &'static [KeyboardShortcut],
) -> Entry {
    Entry {
        command,
        name,
        keys,
        in_text: false,
    }
}

const fn in_text(command: Command, name: &'static str, keys: &'static [KeyboardShortcut]) -> Entry {
    Entry {
        command,
        name,
        keys,
        in_text: true,
    }
}

#[rustfmt::skip]
pub static COMMANDS: &[Entry] = &[
    anywhere(Command::FindFile, "Go to file", &[on(CTRL, Key::P)]),
    anywhere(Command::ShowCommands, "Show all commands", &[on(CTRL_SHIFT, Key::P), on(NONE, Key::F1)]),
    anywhere(Command::SearchFiles, "Search in all files", &[on(CTRL_SHIFT, Key::F)]),
    anywhere(Command::GoToSymbol, "Go to symbol in this file", &[on(CTRL_SHIFT, Key::O)]),
    anywhere(Command::GoToLine, "Go to line", &[on(CTRL, Key::G)]),
    in_text(Command::GoToDefinition, "Go to definition", &[on(NONE, Key::F12)]),
    in_text(Command::FindUses, "Find all uses", &[on(SHIFT, Key::F12)]),
    in_text(Command::Suggest, "Show suggestions", &[on(CTRL, Key::Space)]),
    in_text(Command::RenameEverywhere, "Rename this name everywhere…", &[on(NONE, Key::F2)]),
    in_text(Command::QuickFix, "Fix this problem…", &[on(CTRL, Key::Period)]),
    anywhere(Command::GoBack, "Go back to the last place", &[on(ALT, Key::ArrowLeft)]),
    anywhere(Command::NextProblem, "Go to next error or warning", &[on(NONE, Key::F8)]),
    anywhere(Command::ToggleCodeHelp, "Turn code help on or off", &[]),
    anywhere(Command::ToggleFormat, "Turn tidying on save on or off", &[]),
    anywhere(Command::NewFile, "New file", &[on(CTRL, Key::N)]),
    anywhere(Command::OpenFile, "Open file…", &[on(CTRL, Key::O)]),
    anywhere(Command::OpenFolder, "Open folder…", &[on(CTRL_ALT, Key::O)]),
    anywhere(Command::Save, "Save", &[on(CTRL, Key::S)]),
    anywhere(Command::SaveAs, "Save as…", &[on(CTRL_SHIFT, Key::S)]),
    anywhere(Command::SaveAll, "Save all", &[on(CTRL_ALT, Key::S)]),
    anywhere(Command::RenameFile, "Rename this file…", &[]),
    anywhere(Command::DeleteFile, "Delete this file…", &[]),
    anywhere(Command::CloseTab, "Close tab", &[on(CTRL, Key::W)]),
    anywhere(Command::ReopenTab, "Reopen closed tab", &[on(CTRL_SHIFT, Key::T)]),
    anywhere(Command::NextTab, "Next tab", &[on(CTRL, Key::Tab)]),
    anywhere(Command::PreviousTab, "Previous tab", &[on(CTRL_SHIFT, Key::Tab)]),
    anywhere(Command::Find, "Find in this file", &[on(CTRL, Key::F)]),
    anywhere(Command::Replace, "Find and replace", &[on(CTRL, Key::H)]),
    anywhere(Command::FindNext, "Find next", &[on(NONE, Key::F3)]),
    anywhere(Command::FindPrevious, "Find previous", &[on(SHIFT, Key::F3)]),
    anywhere(Command::ShowFiles, "Show files in the sidebar", &[on(CTRL_SHIFT, Key::E)]),
    anywhere(Command::ToggleSidebar, "Show or hide the sidebar", &[on(CTRL, Key::B)]),
    anywhere(Command::ToggleTerminal, "Show or hide the terminal", &[on(CTRL, Key::Backtick)]),
    anywhere(Command::NewTerminal, "New terminal", &[on(CTRL_SHIFT, Key::Backtick)]),
    anywhere(Command::CloseTerminal, "Close terminal", &[]),
    anywhere(Command::ToggleTheme, "Switch theme (dark or light)", &[]),
    anywhere(Command::ZoomIn, "Bigger text", &[on(CTRL, Key::Equals), on(CTRL_SHIFT, Key::Equals), on(CTRL, Key::Plus), on(CTRL_SHIFT, Key::Plus)]),
    anywhere(Command::ZoomOut, "Smaller text", &[on(CTRL, Key::Minus)]),
    anywhere(Command::ZoomReset, "Normal text size", &[on(CTRL, Key::Num0)]),
    in_text(Command::Undo, "Undo", &[on(CTRL, Key::Z)]),
    in_text(Command::Redo, "Redo", &[on(CTRL, Key::Y), on(CTRL_SHIFT, Key::Z)]),
    in_text(Command::SelectAll, "Select all", &[on(CTRL, Key::A)]),
    in_text(Command::SelectLine, "Select line", &[on(CTRL, Key::L)]),
    in_text(Command::NextOccurrence, "Add next match to selection", &[on(CTRL, Key::D)]),
    in_text(Command::AllOccurrences, "Select every match", &[on(CTRL_SHIFT, Key::L)]),
    in_text(Command::CursorAbove, "Add cursor above", &[on(CTRL_ALT, Key::ArrowUp)]),
    in_text(Command::CursorBelow, "Add cursor below", &[on(CTRL_ALT, Key::ArrowDown)]),
    in_text(Command::MoveLinesUp, "Move lines up", &[on(ALT, Key::ArrowUp)]),
    in_text(Command::MoveLinesDown, "Move lines down", &[on(ALT, Key::ArrowDown)]),
    in_text(Command::DuplicateLines, "Duplicate lines", &[on(ALT.plus(SHIFT), Key::ArrowDown), on(CTRL_SHIFT, Key::D)]),
    in_text(Command::DeleteLines, "Delete lines", &[on(CTRL_SHIFT, Key::K)]),
    in_text(Command::ToggleComment, "Comment or uncomment", &[on(CTRL, Key::Slash)]),
    in_text(Command::Indent, "Indent lines", &[on(CTRL, Key::CloseBracket)]),
    in_text(Command::Outdent, "Outdent lines", &[on(CTRL, Key::OpenBracket)]),
    anywhere(Command::Quit, "Quit", &[on(CTRL, Key::Q)]),
];

/// The command for a key press. Modifiers must match exactly, so Ctrl+P is not Ctrl+Shift+P.
pub fn for_key(key: Key, modifiers: Modifiers) -> Option<&'static Entry> {
    COMMANDS.iter().find(|entry| {
        entry.keys.iter().any(|keys| {
            keys.logical_key == key
                && keys.modifiers.command == modifiers.command
                && keys.modifiers.shift == modifiers.shift
                && keys.modifiers.alt == modifiers.alt
        })
    })
}

/// Whether a key still belongs to Raiju while the terminal has the keyboard. Shells and
/// the programs in them use Ctrl with a letter, and the F keys, for themselves.
pub fn works_in_terminal(entry: &Entry, modifiers: Modifiers) -> bool {
    use Command::{NextTab, PreviousTab, ShowCommands, ToggleTerminal, ZoomIn, ZoomOut, ZoomReset};
    let special = matches!(
        entry.command,
        NextTab | PreviousTab | ShowCommands | ToggleTerminal | ZoomIn | ZoomOut | ZoomReset
    );
    special || (modifiers.command && modifiers.shift)
}

pub fn keys_text(entry: &Entry) -> String {
    let Some(keys) = entry.keys.first() else {
        return String::new();
    };
    let mut text = String::new();
    for (held, name) in [
        (keys.modifiers.command, "Ctrl+"),
        (keys.modifiers.alt, "Alt+"),
        (keys.modifiers.shift, "Shift+"),
    ] {
        if held {
            text += name;
        }
    }
    text + match keys.logical_key {
        Key::ArrowUp => "Up",
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        other => other.symbol_or_name(),
    }
}

pub fn entry(command: Command) -> &'static Entry {
    COMMANDS
        .iter()
        .find(|entry| entry.command == command)
        .unwrap_or(&COMMANDS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_commands_share_a_key() {
        let mut seen = Vec::new();
        for entry in COMMANDS {
            for keys in entry.keys {
                assert!(!seen.contains(keys), "{} reuses {keys:?}", entry.name);
                seen.push(*keys);
            }
        }
    }
}
