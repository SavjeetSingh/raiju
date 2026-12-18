//! Running and testing the project in the terminal.

use super::*;

/// The commands for a project, and the folder they run in.
#[derive(Clone, Debug, PartialEq)]
pub struct Runner {
    pub run: Option<String>,
    pub test: Option<String>,
    pub folder: PathBuf,
}

impl Runner {
    /// Looks at the folder of the active file, then at the ones around it, up to the open
    /// folder.
    pub fn find(file: Option<&Path>, root: Option<&Path>) -> Option<Self> {
        let root = root.filter(|root| file.is_none_or(|file| file.starts_with(root)));
        if let Some(python) = file.and_then(|file| Self::python(file, root)) {
            return Some(python);
        }
        let inside = |folder: &&Path| root.is_none_or(|root| folder.starts_with(root));
        match file {
            Some(file) => file
                .ancestors()
                .skip(1)
                .take_while(inside)
                .find_map(Self::in_folder),
            None => Self::in_folder(root?),
        }
    }

    fn in_folder(folder: &Path) -> Option<Self> {
        let has = |name: &str| folder.join(name).is_file();
        let both = |run: &str, test: &str| {
            Some(Self {
                run: Some(run.into()),
                test: Some(test.into()),
                folder: folder.to_path_buf(),
            })
        };
        if has("Cargo.toml") {
            return both("cargo run", "cargo test");
        }
        if has("go.mod") {
            return both("go run .", "go test ./...");
        }
        let text = fs::read_to_string(folder.join("package.json")).ok()?;
        let package: serde_json::Value = serde_json::from_str(&text).ok()?;
        let script = |name: &str| package["scripts"][name].is_string();
        let run = ["start", "dev"].into_iter().find(|name| script(name));
        let runner = Self {
            run: run.map(|name| format!("npm run {name}")),
            test: script("test").then(|| "npm test".into()),
            folder: folder.to_path_buf(),
        };
        (runner.run.is_some() || runner.test.is_some()).then_some(runner)
    }

    /// Python runs one file, so that is the active one.
    fn python(file: &Path, root: Option<&Path>) -> Option<Self> {
        if file.extension()? != "py" {
            return None;
        }
        let folder = root.or(file.parent())?;
        let name = file.strip_prefix(folder).ok()?.to_str()?;
        // The shell gives other characters a meaning, even some kinds of quotes.
        let is_safe = |c: char| c.is_alphanumeric() || " ._-/\\()[]+@".contains(c);
        name.chars().all(is_safe).then(|| Self {
            run: Some(format!("python '.{}{name}'", std::path::MAIN_SEPARATOR)),
            test: Some("python -m pytest".into()),
            folder: folder.to_path_buf(),
        })
    }
}

impl App {
    /// How to run the active file's project. Looked up once, as this is asked every frame.
    pub fn runner(&mut self) -> Option<&Runner> {
        let file = self.tab().and_then(|tab| tab.document.path.clone());
        if self.runner.as_ref().is_none_or(|(known, _)| *known != file) {
            let root = self.workspace.as_ref().map(|space| space.root.as_path());
            let found = Runner::find(file.as_deref(), root);
            self.runner = Some((file, found));
        }
        self.runner.as_ref()?.1.as_ref()
    }

    pub(super) fn ask_run(&mut self, test: bool) {
        let command = |runner: &Runner| match test {
            true => runner.test.clone(),
            false => runner.run.clone(),
        };
        if self.runner().and_then(command).is_none() {
            let what = if test { "test" } else { "run" };
            return self.inform(format!("Raiju doesn't know how to {what} this project"));
        }
        if self.unsaved().is_empty() {
            self.run_project(test);
        } else {
            self.question = Some(Question::Run(test));
        }
    }

    /// Files with changes that a command wouldn't see.
    pub fn unsaved(&self) -> Vec<usize> {
        let unsaved = |index: &usize| {
            let document = &self.tabs[*index].document;
            document.is_dirty() && document.path.is_some()
        };
        (0..self.tabs.len()).filter(unsaved).collect()
    }

    pub(super) fn run_project(&mut self, test: bool) {
        let Some(runner) = self.runner().cloned() else {
            return;
        };
        let command = if test { runner.test } else { runner.run };
        if let Some(command) = command {
            self.run_in_terminal(command, runner.folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_command_for_each_kind_of_project() {
        let root = std::env::temp_dir().join(format!("raiju-run-{}", std::process::id()));
        for (file, text) in [
            ("rust/Cargo.toml", ""),
            ("rust/src/main.rs", ""),
            ("web/package.json", r#"{"scripts": {"dev": "vite"}}"#),
            ("web/a.ts", ""),
            ("go/go.mod", ""),
            ("my tools/it's.py", ""),
            ("my tools/a.py", ""),
            ("notes.txt", ""),
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let find = |file: &str| Runner::find(Some(&root.join(file)), Some(&root));
        let rust = find("rust/src/main.rs").unwrap();
        assert_eq!(rust.run.unwrap(), "cargo run");
        assert_eq!(rust.folder, root.join("rust"));
        let web = find("web/a.ts").unwrap();
        assert_eq!((web.run, web.test), (Some("npm run dev".into()), None));
        assert_eq!(find("go/x.go").unwrap().test.unwrap(), "go test ./...");
        let name = Path::new(".").join("my tools").join("a.py");
        let python = find(Path::new("my tools").join("a.py").to_str().unwrap());
        let run = python.unwrap().run.unwrap();
        assert_eq!(run, format!("python '{}'", name.display()));
        assert_eq!(find("my tools/it's.py"), None, "a quote could end the name");
        assert_eq!(find("notes.txt"), None);
        assert_eq!(Runner::find(None, Some(&root)), None);
        fs::remove_dir_all(root).unwrap();
    }
}
