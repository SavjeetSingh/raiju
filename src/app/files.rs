//! Creating, renaming and deleting files and folders.

use std::{io, path::Component};

use super::{repairs::Texts, *};
use crate::{code_help::Ticket, workspace::path_key};

/// A name being typed, for something new or something that exists.
pub struct Naming {
    pub what: What,
    pub text: String,
    pub error: Option<String>,
    /// Not shown yet, so the text still has to be selected.
    pub fresh: bool,
    /// A server is working out the changes.
    pub waiting: Option<(Ticket, Texts)>,
}

#[derive(Clone)]
pub enum What {
    /// Both hold the folder it goes in.
    File(PathBuf),
    Folder(PathBuf),
    /// The path it has now.
    Rename(PathBuf),
    /// A name in the code, and where it is in the active file.
    Symbol {
        word: String,
        at: usize,
    },
}

/// Windows refuses while something reads in the folder, such as Raiju's own list of files.
/// That is over in a moment.
fn rename_patiently(old: &Path, new: &Path) -> std::io::Result<()> {
    // "Access denied" and "used by another process".
    let is_busy =
        |error: &std::io::Error| cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32));
    for _ in 0..20 {
        match fs::rename(old, new) {
            Err(error) if is_busy(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            result => return result,
        }
    }
    fs::rename(old, new)
}

impl App {
    pub fn ask_name(&mut self, what: What) {
        let text = match &what {
            What::Rename(path) => name_of(path),
            What::Symbol { word, .. } => word.clone(),
            _ => String::new(),
        };
        self.picker = None;
        self.naming = Some(Naming {
            what,
            text,
            error: None,
            fresh: true,
            waiting: None,
        });
    }

    pub fn close_naming(&mut self) {
        self.naming = None;
        self.focus_editor = true;
    }

    /// Does what the name was asked for. On failure the box stays, with the reason.
    pub fn accept_name(&mut self) {
        let Some(naming) = &self.naming else { return };
        let (what, text) = (naming.what.clone(), naming.text.trim().to_string());
        if let What::Symbol { word, at } = &what {
            if naming.waiting.is_some() {
                return;
            }
            if text == *word {
                return self.close_naming();
            }
            let asked = self.rename_everywhere(*at, &text);
            if let (Err(error), Some(naming)) = (asked, &mut self.naming) {
                naming.error = Some(error);
            }
            return;
        }
        let done = check_name(&text).and_then(|name| match &what {
            What::File(folder) => self.create_file(&folder.join(name)),
            What::Folder(folder) => self.create_folder(&folder.join(name)),
            What::Rename(_) if name.components().count() > 1 => {
                Err("A name can't contain a slash".into())
            }
            What::Rename(path) => self.rename(path, &path.with_file_name(name)),
            What::Symbol { .. } => Ok(()),
        });
        match done {
            Ok(()) => self.close_naming(),
            Err(error) => {
                if let Some(naming) = &mut self.naming {
                    naming.error = Some(error);
                }
            }
        }
    }

    fn create_file(&mut self, path: &Path) -> Result<(), String> {
        let folder = path.parent().unwrap_or(path);
        let made = refuse_existing(path)
            .and_then(|()| fs::create_dir_all(folder))
            // This never replaces a file, even one made a moment ago.
            .and_then(|()| fs::File::create_new(path));
        made.map_err(|error| reason("create", path, &error))?;
        self.show_in_tree(folder);
        self.refresh_files();
        self.open_file(path);
        Ok(())
    }

    fn create_folder(&mut self, path: &Path) -> Result<(), String> {
        refuse_existing(path)
            .and_then(|()| fs::create_dir_all(path))
            .map_err(|error| reason("create", path, &error))?;
        self.show_in_tree(path);
        self.refresh_files();
        Ok(())
    }

    /// Opens the folders that lead to `folder` in the file list.
    fn show_in_tree(&mut self, folder: &Path) {
        let Some(root) = self.workspace.as_ref().map(|space| space.root.clone()) else {
            return;
        };
        let inside = folder
            .ancestors()
            .take_while(|parent| parent.starts_with(&root) && **parent != *root);
        self.tree.expanded.extend(inside.map(Path::to_path_buf));
    }

    fn rename(&mut self, old: &Path, new: &Path) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        // Only upper and lower case changed, so what exists is the file itself.
        let same_file = path_key(old) == path_key(new);
        let free = if same_file {
            Ok(())
        } else {
            refuse_existing(new)
        };
        free.and_then(|()| rename_patiently(old, new))
            .map_err(|error| reason("rename", old, &error))?;

        let update = |path: &mut PathBuf| {
            if let Some(rest) = inside(path, old) {
                *path = if rest.as_os_str().is_empty() {
                    new.to_path_buf()
                } else {
                    new.join(rest)
                };
                return true;
            }
            false
        };
        for tab in &mut self.tabs {
            if tab.document.path.as_mut().is_some_and(update) {
                tab.renamed();
            }
        }
        for path in &mut self.closed {
            update(path);
        }
        for (path, ..) in &mut self.visited {
            update(path);
        }
        let expanded = std::mem::take(&mut self.tree.expanded);
        self.tree.expanded = expanded
            .into_iter()
            .map(|mut path| {
                update(&mut path);
                path
            })
            .collect();
        self.refresh_files();
        Ok(())
    }

    pub fn ask_delete(&mut self, path: PathBuf) {
        self.question = Some(Question::Delete(path));
    }

    /// Moves something to the recycle bin. Text that was never saved stays open.
    pub(super) fn delete(&mut self, path: &Path) {
        if let Err(error) = (self.recycle)(path) {
            self.fail(format!("Can't delete {}: {error}", name_of(path)));
            self.refresh_files();
            return;
        }
        for index in (0..self.tabs.len()).rev() {
            let document = &self.tabs[index].document;
            let gone = document
                .path
                .as_deref()
                .is_some_and(|open| inside(open, path).is_some());
            if gone && !document.is_dirty() {
                self.drop_tab(index);
            }
        }
        self.closed.retain(|closed| inside(closed, path).is_none());
        self.refresh_files();
        self.inform(format!("Moved {} to the recycle bin", name_of(path)));
    }

    /// The active file, if it is on disk.
    pub(super) fn saved_file(&mut self) -> Option<PathBuf> {
        let path = self.tab().and_then(|tab| tab.document.path.clone());
        let path = path.filter(|path| path.exists());
        if path.is_none() {
            self.inform("Open a saved file first");
        }
        path
    }
}

pub fn recycle(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|error| error.to_string())
}

pub fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// What follows `folder` in `path`, if it is that folder or something in it.
pub fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    for wanted in folder.components() {
        let part = parts.next()?;
        if path_key(part.as_ref()) != path_key(wanted.as_ref()) {
            return None;
        }
    }
    Some(parts.as_path().to_path_buf())
}

fn refuse_existing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => Ok(()),
    }
}

fn reason(action: &str, path: &Path, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::AlreadyExists {
        return "Something with that name already exists".into();
    }
    format!("Can't {action} {}: {error}", name_of(path))
}

/// Allows `folder/name`, but nothing that leads out of the folder it is for, and
/// nothing Windows gives another meaning.
fn check_name(text: &str) -> Result<PathBuf, String> {
    if text.is_empty() {
        return Err("Type a name".into());
    }
    if text.ends_with(['/', '\\']) {
        return Err("Type a name after the slash".into());
    }
    let path = Path::new(text);
    let normal = |part: Component| matches!(part, Component::Normal(_));
    if !path.components().all(normal) {
        return Err("Type a name inside this folder".into());
    }
    if cfg!(windows) {
        let forbidden = |c: char| "<>:\"|?*".contains(c) || c.is_control();
        if let Some(c) = text.chars().find(|c| forbidden(*c)) {
            return Err(format!("Names can't contain {c}"));
        }
        let parts = path.components().map(|part| name_of(part.as_ref()));
        for part in parts {
            if part.ends_with(['.', ' ']) {
                return Err("Names can't end with a dot or a space".into());
            }
            let stem = part.split('.').next().unwrap_or_default().to_uppercase();
            let numbered = |name: &str| {
                let rest = stem.strip_prefix(name);
                rest.is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
            };
            if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
                || numbered("COM")
                || numbered("LPT")
            {
                return Err(format!("Windows keeps the name {stem} for itself"));
            }
        }
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_names_are_allowed() {
        for name in ["a.rs", ".gitignore", "src/new file.rs", "com.txt", "ünï.md"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in ["", "..", "../a", "a/../../b", "/a", "a/", "."] {
            assert!(check_name(name).is_err(), "{name}");
        }
        if cfg!(windows) {
            for name in ["C:a", "a.txt:hidden", "a?", "nul", "con.txt", "COM1", "a."] {
                assert!(check_name(name).is_err(), "{name}");
            }
        }
    }

    #[test]
    fn finds_what_is_inside_a_folder() {
        let rest = |path: &str, folder: &str| inside(Path::new(path), Path::new(folder));
        assert_eq!(rest("a/b/c", "a/b"), Some("c".into()));
        assert_eq!(rest("a/b", "a/b"), Some("".into()));
        assert_eq!(rest("a/bc", "a/b"), None);
        assert_eq!(rest("a", "a/b"), None);
    }
}
