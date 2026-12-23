//! Every command, its name, and its keys. The command palette, the shortcuts and the
//! welcome screen all read this one table.

use std::{cell::RefCell, collections::BTreeMap};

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
    Run,
    Test,
    Settings,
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
    InstallCodeHelp,
    ToggleFormat,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    SearchFiles,
    ReplaceInFiles,
    ShowFiles,
    ToggleAgent,
    NewChat,
    ShowGit,
    Pull,
    Push,
    SwitchBranch,
    ShowProblems,
    NextChange,
    CompareFile,
    ShowChange,
    UndoChange,
    SideBySide,
    OtherSide,
    ToggleWrap,
    ToggleFold,
    FoldAll,
    UnfoldAll,
    ToggleSidebar,
    ToggleTerminal,
    NewTerminal,
    OpenClaudeCode,
    CloseTerminal,
    ToggleTheme,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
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
    anywhere(Command::ReplaceInFiles, "Replace in all files", &[on(CTRL_SHIFT, Key::H)]),
    anywhere(Command::GoToSymbol, "Go to symbol in this file", &[on(CTRL_SHIFT, Key::O)]),
    anywhere(Command::GoToLine, "Go to line", &[on(CTRL, Key::G)]),
    in_text(Command::GoToDefinition, "Go to definition", &[on(NONE, Key::F12)]),
    in_text(Command::FindUses, "Find all uses", &[on(SHIFT, Key::F12)]),
    in_text(Command::Suggest, "Show suggestions", &[on(CTRL, Key::Space)]),
    in_text(Command::RenameEverywhere, "Rename this name everywhere…", &[on(NONE, Key::F2)]),
    in_text(Command::QuickFix, "Fix this problem…", &[on(CTRL, Key::Period)]),
    anywhere(Command::GoBack, "Go back to the last place", &[on(ALT, Key::ArrowLeft)]),
    anywhere(Command::NextProblem, "Go to next error or warning", &[on(NONE, Key::F8)]),
    anywhere(Command::ShowProblems, "List every problem", &[on(CTRL_SHIFT, Key::M)]),
    anywhere(Command::ToggleCodeHelp, "Turn code help on or off", &[]),
    anywhere(Command::InstallCodeHelp, "Install code help for this language", &[]),
    anywhere(Command::ToggleFormat, "Turn tidying on save on or off", &[]),
    anywhere(Command::Run, "Run the project", &[on(NONE, Key::F5)]),
    anywhere(Command::Test, "Test the project", &[on(SHIFT, Key::F5)]),
    anywhere(Command::ToggleAgent, "Show or hide the AI agent", &[on(CTRL_SHIFT, Key::A)]),
    anywhere(Command::NewChat, "Start a new chat with the AI agent", &[]),
    anywhere(Command::ShowGit, "Show Git changes in the sidebar", &[on(CTRL_SHIFT, Key::G)]),
    anywhere(Command::Pull, "Pull: get new commits from online", &[]),
    anywhere(Command::Push, "Push: put your commits online", &[]),
    anywhere(Command::SwitchBranch, "Switch to another Git branch, or make one", &[]),
    anywhere(Command::NextChange, "Go to next Git change in this file", &[on(ALT, Key::F3)]),
    anywhere(Command::CompareFile, "Show every Git change in this file, side by side", &[on(CTRL_ALT, Key::D)]),
    anywhere(Command::ShowChange, "Show what this line was in the last commit", &[]),
    anywhere(Command::UndoChange, "Put back this change from the last commit", &[]),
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
    anywhere(Command::OpenClaudeCode, "Open Claude Code", &[]),
    anywhere(Command::CloseTerminal, "Close terminal", &[]),
    anywhere(Command::SideBySide, "Show two files side by side, or one", &[on(CTRL, Key::Backslash)]),
    anywhere(Command::OtherSide, "Go to the file on the other side", &[on(NONE, Key::F6)]),
    anywhere(Command::ToggleWrap, "Wrap long lines, or stop wrapping them", &[on(ALT, Key::Z)]),
    in_text(Command::ToggleFold, "Fold or unfold this block", &[on(CTRL_SHIFT, Key::OpenBracket), on(CTRL_SHIFT, Key::OpenCurlyBracket)]),
    anywhere(Command::FoldAll, "Fold every block", &[]),
    anywhere(Command::UnfoldAll, "Unfold every block", &[]),
    anywhere(Command::Settings, "Settings", &[on(CTRL, Key::Comma)]),
    anywhere(Command::ToggleTheme, "Switch theme (dark or light)", &[]),
    anywhere(Command::ZoomIn, "Bigger text", &[on(CTRL, Key::Equals), on(CTRL_SHIFT, Key::Equals), on(CTRL, Key::Plus), on(CTRL_SHIFT, Key::Plus)]),
    anywhere(Command::ZoomOut, "Smaller text", &[on(CTRL, Key::Minus)]),
    anywhere(Command::ZoomReset, "Normal text size", &[on(CTRL, Key::Num0)]),
    in_text(Command::Undo, "Undo", &[on(CTRL, Key::Z)]),
    in_text(Command::Redo, "Redo", &[on(CTRL, Key::Y), on(CTRL_SHIFT, Key::Z)]),
    // These three keys always work. They reach Raiju as a request, and not as keys.
    in_text(Command::Cut, "Cut", &[on(CTRL, Key::X)]),
    in_text(Command::Copy, "Copy", &[on(CTRL, Key::C)]),
    in_text(Command::Paste, "Paste", &[on(CTRL, Key::V)]),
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

thread_local! {
    /// Keys the user chose, by the name of the command in the code.
    static CUSTOM: RefCell<BTreeMap<String, Vec<KeyboardShortcut>>> = const { RefCell::new(BTreeMap::new()) };
}

/// Uses other keys for some commands, as they are written in the settings.
pub fn customize(keys: &BTreeMap<String, Vec<String>>) {
    let read = |keys: &Vec<String>| keys.iter().filter_map(|text| read_keys(text)).collect();
    let keys = keys.iter().map(|(name, keys)| (name.clone(), read(keys)));
    CUSTOM.set(keys.collect());
}

/// The keys for a command now.
pub fn keys(entry: &Entry) -> Vec<KeyboardShortcut> {
    CUSTOM.with_borrow(|custom| match custom.is_empty() {
        true => entry.keys.to_vec(),
        false => custom
            .get(&format!("{:?}", entry.command))
            .cloned()
            .unwrap_or_else(|| entry.keys.to_vec()),
    })
}

/// The command for a key press. Modifiers must match exactly, so Ctrl+P is not Ctrl+Shift+P.
pub fn for_key(key: Key, modifiers: Modifiers) -> Option<&'static Entry> {
    COMMANDS.iter().find(|entry| {
        keys(entry)
            .iter()
            .any(|keys| same_keys(keys, &KeyboardShortcut::new(modifiers, key)))
    })
}

pub fn same_keys(a: &KeyboardShortcut, b: &KeyboardShortcut) -> bool {
    a.logical_key == b.logical_key
        && a.modifiers.command == b.modifiers.command
        && a.modifiers.shift == b.modifiers.shift
        && a.modifiers.alt == b.modifiers.alt
}

/// Keys as the table writes them, without what only tells systems apart.
pub fn plain_keys(key: Key, modifiers: Modifiers) -> KeyboardShortcut {
    let mut held = NONE;
    for (is_held, modifier) in [
        (modifiers.command, CTRL),
        (modifiers.shift, SHIFT),
        (modifiers.alt, ALT),
    ] {
        if is_held {
            held = held.plus(modifier);
        }
    }
    on(held, key)
}

fn held_text(modifiers: Modifiers) -> String {
    let mut text = String::new();
    for (held, name) in [
        (modifiers.command, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
    ] {
        if held {
            text += name;
        }
    }
    text
}

/// Keys for the settings file, such as `Ctrl+Shift+P`.
pub fn write_keys(keys: &KeyboardShortcut) -> String {
    held_text(keys.modifiers) + keys.logical_key.name()
}

pub fn read_keys(text: &str) -> Option<KeyboardShortcut> {
    let mut held = NONE;
    let mut rest = text;
    while let Some((first, next)) = rest.split_once('+').filter(|(_, next)| !next.is_empty()) {
        held = held.plus(match first {
            "Ctrl" => CTRL,
            "Alt" => ALT,
            "Shift" => SHIFT,
            _ => return None,
        });
        rest = next;
    }
    Some(on(held, Key::from_name(rest)?))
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
    let keys = keys(entry);
    let Some(keys) = keys.first() else {
        return String::new();
    };
    held_text(keys.modifiers)
        + match keys.logical_key {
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
