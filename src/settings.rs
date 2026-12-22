//! What the user chose in the settings window. It is written to `settings.json` right away.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use eframe::egui::KeyboardShortcut;
use serde::{Deserialize, Serialize};

use crate::commands::{self, Command};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` is the best one on this computer.
    pub font: Option<String>,
    pub tab_width: usize,
    pub wrap: bool,
    /// Lets the blurred desktop show through the window.
    pub see_through: bool,
    /// Commands whose keys were changed. An empty list means none at all.
    pub keys: BTreeMap<String, Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: None,
            tab_width: 4,
            wrap: false,
            see_through: true,
            keys: BTreeMap::new(),
        }
    }
}

fn file_in(home: &Path) -> PathBuf {
    home.join("settings.json")
}

impl Settings {
    /// A file that can't be read is kept beside the new one, as it may be a typing mistake.
    /// The second value says so.
    pub fn load(home: Option<&Path>) -> (Self, Option<String>) {
        let Some(path) = home.map(file_in) else {
            return (Self::default(), None);
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return (Self::default(), None);
        };
        match serde_json::from_str(&text) {
            Ok(settings) => (settings, None),
            Err(error) => {
                let _ = fs::rename(&path, path.with_extension("broken.json"));
                let note = "The settings can't be read, so the usual ones are used";
                (Self::default(), Some(format!("{note}: {error}")))
            }
        }
    }

    pub fn save(&self, home: Option<&Path>) -> io::Result<()> {
        let Some(home) = home else { return Ok(()) };
        fs::create_dir_all(home)?;
        let temporary = home.join("settings.new");
        fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        fs::rename(temporary, file_in(home))
    }

    /// Gives a command new keys. Returns the command that had them before.
    pub fn assign(&mut self, command: Command, keys: KeyboardShortcut) -> Option<&'static str> {
        let loser = self.release(command, &keys);
        self.set(command, &[keys]);
        loser
    }

    /// Takes keys away from every command but one. Returns the one that had them.
    pub fn release(&mut self, command: Command, keys: &KeyboardShortcut) -> Option<&'static str> {
        let mut loser = None;
        for entry in commands::COMMANDS.iter().filter(|e| e.command != command) {
            let mut left = commands::keys(entry);
            let before = left.len();
            left.retain(|other| !commands::same_keys(other, keys));
            if left.len() < before {
                loser = Some(entry.name);
                self.set(entry.command, &left);
            }
        }
        loser
    }

    pub fn set(&mut self, command: Command, keys: &[KeyboardShortcut]) {
        let keys = keys.iter().map(commands::write_keys).collect();
        self.keys.insert(format!("{command:?}"), keys);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Key, Modifiers};

    use super::*;

    #[test]
    fn keys_are_written_and_read_again() {
        for entry in commands::COMMANDS {
            for keys in entry.keys {
                let text = commands::write_keys(keys);
                assert_eq!(commands::read_keys(&text), Some(*keys), "{text}");
            }
        }
        assert_eq!(commands::read_keys("Ctrl+Nonsense"), None);
    }

    #[test]
    fn keys_belong_to_one_command() {
        let mut settings = Settings::default();
        let keys = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
        let loser = settings.assign(Command::Save, keys);
        assert_eq!(loser, Some("Go to file"));
        commands::customize(&settings.keys);
        let found = commands::for_key(Key::P, Modifiers::COMMAND).unwrap();
        assert!(found.command == Command::Save);
        assert!(commands::for_key(Key::S, Modifiers::COMMAND).is_none());
        assert_eq!(commands::keys_text(commands::entry(Command::FindFile)), "");
        commands::customize(&BTreeMap::new());
        let found = commands::for_key(Key::P, Modifiers::COMMAND).unwrap();
        assert!(found.command == Command::FindFile);
    }

    #[test]
    fn a_broken_file_is_kept() {
        let home = std::env::temp_dir().join(format!("raiju-settings-{}", std::process::id()));
        let settings = Settings {
            wrap: true,
            ..Settings::default()
        };
        settings.save(Some(&home)).unwrap();
        assert_eq!(Settings::load(Some(&home)), (settings, None));
        fs::write(file_in(&home), "{ oops").unwrap();
        let (settings, note) = Settings::load(Some(&home));
        assert!(settings == Settings::default() && note.is_some());
        let kept = fs::read_to_string(home.join("settings.broken.json"));
        assert_eq!(kept.unwrap(), "{ oops");
        fs::remove_dir_all(home).unwrap();
    }
}
