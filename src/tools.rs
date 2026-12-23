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
    /// Files that sit in a project's main folder. `*.sln` is any name with that ending.
    markers: &'static [&'static str],
    /// Whether it is no use without one of the markers.
    needs_marker: bool,
    /// The command that installs it, or a web address if there is none.
    pub install: &'static str,
    /// What has to be installed before that, if anything.
    pub needs: &'static str,
    /// It says when it has finished reading the project.
    pub reports_progress: bool,
    /// Whether it may tidy files on save. Not if it would push a style of its own on
    /// projects that never chose one.
    pub tidies: bool,
    /// It has no suggestions at all for an editor that can't read snippets.
    pub wants_snippets: bool,
}

/// What most servers have in common.
const USUAL: Tool = Tool {
    language: "",
    program: "",
    arguments: &["--stdio"],
    files: &[],
    markers: &[],
    needs_marker: false,
    install: "",
    needs: "",
    reports_progress: false,
    tidies: false,
    wants_snippets: false,
};

/// The servers for HTML, CSS and JSON are installed together.
const WEB: Tool = Tool {
    install: "npm install -g vscode-langservers-extracted",
    needs: "Node.js",
    wants_snippets: true,
    ..USUAL
};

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
        tidies: true,
        ..USUAL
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
        install: "npm install -g typescript@latest",
        needs: "Node.js",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Python",
        program: "pyright-langserver",
        files: &[("py", "python"), ("pyi", "python")],
        markers: &[
            "pyproject.toml",
            "pyrightconfig.json",
            "setup.py",
            "requirements.txt",
        ],
        install: "npm install -g pyright",
        needs: "Node.js",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Go",
        program: "gopls",
        arguments: &[],
        files: &[("go", "go")],
        markers: &["go.work", "go.mod"],
        needs_marker: true,
        install: "go install golang.org/x/tools/gopls@latest",
        needs: "Go",
        tidies: true,
        ..USUAL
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
        install: "winget install LLVM.LLVM",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "C#",
        program: "csharp-ls",
        arguments: &["server", "--stdio"],
        files: &[("cs", "csharp")],
        markers: &["*.sln", "*.slnx", "*.csproj"],
        needs_marker: true,
        install: "dotnet tool install --global csharp-ls",
        needs: "the .NET SDK, version 11 or later",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Java",
        program: "jdtls",
        arguments: &[],
        files: &[("java", "java")],
        markers: &[
            "pom.xml",
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
        ],
        install: "scoop install jdtls",
        needs: "Java 21 or later, Python, and Scoop (https://scoop.sh)",
        ..USUAL
    },
    Tool {
        language: "Kotlin",
        program: "intellij-server",
        files: &[("kt", "kotlin"), ("kts", "kotlin")],
        markers: &[
            "settings.gradle",
            "settings.gradle.kts",
            "build.gradle",
            "build.gradle.kts",
            "pom.xml",
        ],
        needs_marker: true,
        install: "https://github.com/Kotlin/kotlin-lsp/releases",
        needs: "its `bin` folder added to PATH",
        ..USUAL
    },
    Tool {
        language: "PHP",
        program: "intelephense",
        files: &[("php", "php"), ("phtml", "php")],
        markers: &["composer.json"],
        install: "npm install -g intelephense",
        needs: "Node.js",
        ..USUAL
    },
    Tool {
        language: "Ruby",
        program: "ruby-lsp",
        arguments: &[],
        files: &[("rb", "ruby"), ("rake", "ruby")],
        markers: &["Gemfile", "*.gemspec"],
        install: "gem install ruby-lsp",
        needs: "Ruby",
        // Only with the tidying program that the project itself lists.
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Swift",
        program: "sourcekit-lsp",
        arguments: &[],
        files: &[("swift", "swift")],
        markers: &["Package.swift"],
        needs_marker: true,
        install: "winget install Swift.Toolchain",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Dart",
        program: "dart",
        arguments: &["language-server", "--protocol=lsp"],
        files: &[("dart", "dart")],
        markers: &["pubspec.yaml"],
        install: "winget install Google.DartSDK",
        tidies: true,
        ..USUAL
    },
    Tool {
        language: "Lua",
        program: "lua-language-server",
        arguments: &[],
        files: &[("lua", "lua")],
        markers: &[".luarc.json", ".luarc.jsonc"],
        install: "winget install LuaLS.lua-language-server",
        ..USUAL
    },
    Tool {
        language: "Shell",
        program: "bash-language-server",
        arguments: &["start"],
        files: &[("sh", "shellscript"), ("bash", "shellscript")],
        install: "npm install -g bash-language-server",
        needs: "Node.js",
        ..USUAL
    },
    Tool {
        language: "HTML",
        program: "vscode-html-language-server",
        files: &[("html", "html"), ("htm", "html")],
        ..WEB
    },
    Tool {
        language: "CSS",
        program: "vscode-css-language-server",
        files: &[("css", "css"), ("scss", "scss"), ("less", "less")],
        ..WEB
    },
    Tool {
        language: "JSON",
        program: "vscode-json-language-server",
        files: &[("json", "json"), ("jsonc", "jsonc")],
        ..WEB
    },
    Tool {
        language: "YAML",
        program: "yaml-language-server",
        files: &[("yaml", "yaml"), ("yml", "yaml")],
        install: "npm install -g yaml-language-server",
        needs: "Node.js",
        ..USUAL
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
        let kind = found.map(|(_, kind)| *kind)?;
        Some(match kind {
            "json" if may_have_comments(file) => "jsonc",
            _ => kind,
        })
    }

    /// Why it can't start, and what to do about it.
    pub fn missing(&self) -> String {
        let Self { program, needs, .. } = self;
        let how = match self.install_command() {
            Some(command) => format!(
                "To add it, run:\n{command}\nor choose “Install code help for this language” \
                 in the list of commands."
            ),
            None => format!("Get it at {}", self.install),
        };
        match *needs {
            "" => format!("{program} isn't installed. {how}"),
            _ => format!("{program} isn't installed. {how}\nIt needs {needs}."),
        }
    }

    /// What to try if it is installed, but stops right away.
    pub fn silent(&self) -> String {
        let Self { program, needs, .. } = self;
        let update = format!("{program} didn't start. To update it: {}", self.install);
        match *needs {
            "" => update,
            _ => format!("{update}\nIt needs {needs}."),
        }
    }

    pub fn install_command(&self) -> Option<&'static str> {
        (!self.install.starts_with("https://")).then_some(self.install)
    }

    /// The main folder of the project `file` is in. `folder` is the one open in Raiju.
    pub fn project_folder(&self, file: &Path, folder: Option<&Path>) -> Option<PathBuf> {
        let inside = folder.filter(|folder| file.starts_with(folder));
        let mut marked = file
            .ancestors()
            .skip(1)
            .take_while(|parent| inside.is_none_or(|folder| parent.starts_with(folder)))
            .filter(|parent| self.markers.iter().any(|name| has_file(parent, name)));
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

    /// Settings to send once it has started.
    pub fn settings(&self) -> Value {
        // What may be written in well-known files. The server fetches these lists itself.
        let known = |files: &[&str], name: &str| json!({ "fileMatch": files, "url": format!("https://www.schemastore.org/{name}.json") });
        match self.language {
            "JSON" => json!({ "json": {
                "validate": { "enable": true },
                "schemas": [
                    known(&["package.json"], "package"),
                    known(&["tsconfig.json", "tsconfig.*.json"], "tsconfig"),
                    known(&["jsconfig.json"], "jsconfig"),
                    known(&["composer.json"], "composer"),
                ],
            }}),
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

/// Settings files that are allowed comments, although they are called `.json`.
fn may_have_comments(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let folder = file.parent().and_then(Path::file_name);
    name.starts_with("tsconfig")
        || name.starts_with("jsconfig")
        || folder.is_some_and(|folder| folder == ".vscode")
}

/// Whether a folder has this file. `*.sln` is any name with that ending.
fn has_file(folder: &Path, name: &str) -> bool {
    let Some(ending) = name.strip_prefix('*') else {
        return folder.join(name).is_file();
    };
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(ending))
        .any(|entry| entry.path().is_file())
}

/// Anthropic's own program for the terminal, where the user signs in with their plan.
pub fn claude_code() -> Option<PathBuf> {
    // A folder without a full path could be inside the project.
    installed("claude").find(|program| program.is_absolute())
}

/// Every place that has this program, the best one first.
fn installed(program: &str) -> impl Iterator<Item = PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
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
        for folder in [
            "go/bin",
            ".cargo/bin",
            ".local/bin",
            ".dotnet/tools",
            "scoop/shims",
        ] {
            folders.push(home.join(folder));
        }
    }
    for (variable, folder) in [("APPDATA", "npm"), ("ProgramFiles", "LLVM/bin")] {
        if let Some(base) = env::var_os(variable) {
            folders.push(PathBuf::from(base).join(folder));
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let winget = PathBuf::from(local).join("Microsoft/WinGet");
        folders.push(winget.join("Links"));
        // Programs that need the files beside them stay in a folder of their own.
        let packages = fs::read_dir(winget.join("Packages"));
        for package in packages.into_iter().flatten().flatten() {
            folders.push(package.path().join("bin"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_is_described_in_full() {
        for (index, tool) in TOOLS.iter().enumerate() {
            let name = tool.language;
            assert!(!name.is_empty() && !tool.program.is_empty() && !tool.install.is_empty());
            assert!(!tool.files.is_empty(), "{name}");
            assert!(!tool.needs_marker || !tool.markers.is_empty(), "{name}");
            for (ending, _) in tool.files {
                let file = PathBuf::from(format!("a.{ending}"));
                let first = Tool::for_file(&file).unwrap();
                assert_eq!(first.language, name, "two languages want .{ending}");
                let colours = crate::syntax::language_for(Some(&file)).name;
                assert!(colours != "Plain text", ".{ending}");
            }
            assert!(TOOLS[..index].iter().all(|other| other.language != name));
        }
    }

    #[test]
    fn settings_files_may_have_comments() {
        let kind = |file: &str| {
            Tool::for_file(Path::new(file))
                .unwrap()
                .file_kind(Path::new(file))
        };
        assert_eq!(kind("package.json"), Some("json"));
        assert_eq!(kind("tsconfig.build.json"), Some("jsonc"));
        assert_eq!(kind(".vscode/settings.json"), Some("jsonc"));
    }

    #[test]
    fn says_how_to_install_what_is_missing() {
        let missing = |file: &str| Tool::for_file(Path::new(file)).unwrap().missing();
        let php = missing("a.php");
        assert!(php.contains("npm install -g intelephense") && php.contains("Node.js"));
        assert!(missing("a.kt").contains("Get it at https://"));
    }
}
