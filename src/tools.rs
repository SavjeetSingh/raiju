//! The programs that understand each language, and where to find them.
//! To support another language, add it to `TOOLS`.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::{Value, json};

pub struct Tool {
    /// Also how it is written in the saved session, so don't change it.
    pub language: &'static str,
    pub program: &'static str,
    pub arguments: &'static [&'static str],
    /// File endings, with the names language servers use for them.
    files: &'static [(&'static str, &'static str)],
    /// Files that sit in a project's main folder.
    markers: &'static [&'static str],
    /// Whether it is no use without one of the markers.
    needs_marker: bool,
    pub install: &'static str,
    /// It says when it has finished reading the project.
    pub reports_progress: bool,
}

pub static TOOLS: &[Tool] = &[
    Tool {
        language: "Rust",
        program: "rust-analyzer",
        arguments: &[],
        files: &[("rs", "rust")],
        markers: &["Cargo.toml"],
        needs_marker: true,
        install: "rustup component add rust-analyzer",
        reports_progress: true,
    },
    Tool {
        language: "TypeScript",
        // Built into TypeScript itself from version 7.
        program: "tsc",
        arguments: &["--lsp", "--stdio"],
        files: &[
            ("ts", "typescript"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("tsx", "typescriptreact"),
            ("js", "javascript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
            ("jsx", "javascriptreact"),
        ],
        markers: &["tsconfig.json", "jsconfig.json", "package.json"],
        needs_marker: false,
        install: "npm install -g typescript@latest",
        reports_progress: false,
    },
    Tool {
        language: "Python",
        program: "pyright-langserver",
        arguments: &["--stdio"],
        files: &[("py", "python"), ("pyi", "python")],
        markers: &[
            "pyproject.toml",
            "pyrightconfig.json",
            "setup.py",
            "requirements.txt",
        ],
        needs_marker: false,
        install: "npm install -g pyright",
        reports_progress: false,
    },
    Tool {
        language: "Go",
        program: "gopls",
        arguments: &[],
        files: &[("go", "go")],
        markers: &["go.work", "go.mod"],
        needs_marker: true,
        install: "go install golang.org/x/tools/gopls@latest",
        reports_progress: false,
    },
    Tool {
        language: "C++",
        program: "clangd",
        // Only tidies projects that say how they want to look.
        arguments: &["--fallback-style=none"],
        files: &[
            ("c", "c"),
            ("h", "cpp"),
            ("cc", "cpp"),
            ("cpp", "cpp"),
            ("cxx", "cpp"),
            ("hpp", "cpp"),
            ("hh", "cpp"),
        ],
        markers: &[
            "compile_commands.json",
            "compile_flags.txt",
            "CMakeLists.txt",
        ],
        needs_marker: false,
        install: "winget install LLVM.LLVM",
        reports_progress: false,
    },
];

impl PartialEq for Tool {
    fn eq(&self, other: &Self) -> bool {
        self.language == other.language
    }
}

impl Tool {
    pub fn for_file(file: &Path) -> Option<&'static Self> {
        TOOLS.iter().find(|tool| tool.file_kind(file).is_some())
    }

    pub fn file_kind(&self, file: &Path) -> Option<&'static str> {
        let ending = file.extension()?.to_str()?.to_lowercase();
        let found = self.files.iter().find(|(name, _)| *name == ending);
        found.map(|(_, kind)| *kind)
    }

    /// The main folder of the project `file` is in. `folder` is the one open in Raiju.
    pub fn project_folder(&self, file: &Path, folder: Option<&Path>) -> Option<PathBuf> {
        let inside = folder.filter(|folder| file.starts_with(folder));
        let mut marked = file
            .ancestors()
            .skip(1)
            .take_while(|parent| inside.is_none_or(|folder| parent.starts_with(folder)))
            .filter(|parent| self.markers.iter().any(|name| parent.join(name).is_file()));
        let found = match inside {
            // A project can hold smaller ones, and is best read as a whole.
            Some(_) => marked.last(),
            None => marked.next(),
        };
        let fallback = || {
            let nearest = inside.or(file.parent());
            nearest.filter(|_| !self.needs_marker)
        };
        found.or_else(fallback).map(Path::to_path_buf)
    }

    pub fn options(&self) -> Value {
        match self.language {
            "Rust" => json!({
                // Its own build folder, so it never makes `cargo run` wait.
                "cargo": { "targetDir": true },
                // Reading everything ahead of time costs memory that isn't needed.
                "cachePriming": { "enable": false },
            }),
            _ => Value::Null,
        }
    }

    pub fn find(&self) -> Option<PathBuf> {
        let mut installed = installed(self.program);
        if self.program != "rust-analyzer" {
            return installed.next();
        }
        // Rustup leaves a stand-in that only prints an error, so check that it really runs.
        installed.chain(inside_vs_code()).find(|program| {
            quiet(program)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    }
}

/// Anthropic's own program for the terminal, where the user signs in with their plan.
pub fn claude_code() -> Option<PathBuf> {
    // A folder without a full path could be inside the project.
    installed("claude").find(|program| program.is_absolute())
}

/// Every place that has this program, the best one first.
fn installed(program: &str) -> impl Iterator<Item = PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    let path = env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = env::split_paths(&path).chain(usual_folders()).collect();
    folders
        .into_iter()
        .flat_map(move |folder| {
            endings
                .iter()
                .map(move |ending| folder.join(format!("{program}{ending}")))
        })
        .filter(|program| program.is_file())
}

/// Where installers put programs. A window that was opened before installing one doesn't
/// have the new `PATH` yet.
fn usual_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(home) = home() {
        for folder in ["go/bin", ".cargo/bin", ".local/bin"] {
            folders.push(home.join(folder));
        }
    }
    for (variable, folder) in [("APPDATA", "npm"), ("ProgramFiles", "LLVM/bin")] {
        if let Some(base) = env::var_os(variable) {
            folders.push(PathBuf::from(base).join(folder));
        }
    }
    folders
}

fn home() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
}

/// The copies of rust-analyzer inside VS Code's Rust extension, newest first.
fn inside_vs_code() -> Vec<PathBuf> {
    let name = format!("rust-analyzer{}", env::consts::EXE_SUFFIX);
    let mut found: Vec<_> = home()
        .and_then(|home| fs::read_dir(home.join(".vscode/extensions")).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.to_string_lossy()
                .starts_with("rust-lang.rust-analyzer-")
        })
        .map(|entry| entry.path().join("server").join(&name))
        .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
        .collect();
    found.sort();
    found.into_iter().rev().map(|(_, path)| path).collect()
}

/// A command that doesn't flash a console window on Windows.
pub fn quiet(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
