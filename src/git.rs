//! Marks the lines that changed since the last commit. Git itself is asked for the
//! committed version, and the comparing is done here, on background threads.

use std::{
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

use crate::{document::Document, tools::quiet, workspace::Wake};

/// After this long, the comparison settles for a rougher answer.
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Added,
    Changed,
    /// Lines are missing just above the one where the range starts.
    Deleted,
}

/// Lines that differ. One of the two ranges can be empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub change: Change,
    /// Lines in the text as it is now.
    pub new: Range<usize>,
    /// Lines in the last commit.
    pub old: Range<usize>,
}

/// Lines of the last commit, and the lines of the text now that belong beside them.
#[derive(Debug, PartialEq)]
pub struct Stretch {
    /// The first row, when both versions are side by side.
    pub top: usize,
    /// As many as the longer side needs.
    pub rows: usize,
    pub old: Range<usize>,
    pub new: Range<usize>,
    /// `None` where both are the same.
    pub change: Option<Change>,
}

impl Stretch {
    /// The old and the new line in a row. One of them can be missing.
    pub fn lines(&self, row: usize) -> [Option<usize>; 2] {
        let within = row.saturating_sub(self.top);
        [&self.old, &self.new].map(|lines| {
            let line = lines.start + within;
            lines.contains(&line).then_some(line)
        })
    }
}

/// Lines up both versions, given how many lines they have. When there is no old version,
/// everything is new.
pub fn side_by_side(marks: &[Hunk], old_count: usize, new_count: usize) -> Vec<Stretch> {
    let mut stretches = Vec::new();
    let (mut top, mut old_at, mut new_at) = (0, 0, 0);
    let mut add = |old: Range<usize>, new: Range<usize>, change| {
        let rows = old.len().max(new.len());
        if rows > 0 {
            stretches.push(Stretch {
                top,
                rows,
                old,
                new,
                change,
            });
        }
        top += rows;
    };
    if old_count == 0 {
        add(0..0, 0..new_count, Some(Change::Added));
        return stretches;
    }
    for hunk in marks {
        // While a new comparison is made, the marks can be for a longer text.
        let old = hunk.old.start.min(old_count)..hunk.old.end.min(old_count);
        let new = hunk.new.start.min(new_count)..hunk.new.end.min(new_count);
        add(old_at..old.start, new_at..new.start, None);
        (old_at, new_at) = (old.end, new.end);
        add(old, new, Some(hunk.change));
    }
    add(old_at..old_count, new_at..new_count, None);
    stretches
}

/// What is known about one open file.
#[derive(Default)]
pub struct Changes {
    pub marks: Vec<Hunk>,
    path: Option<PathBuf>,
    /// The file as it was last committed. `None` if it never was.
    committed: Option<Arc<String>>,
    loading: Option<Receiver<Option<String>>>,
    comparing: Option<(u64, Receiver<Vec<Hunk>>)>,
    /// Which version of the text `marks` is for.
    done: Option<u64>,
    fresh: bool,
}

impl Changes {
    /// Asks Git again, because there may have been a commit.
    pub fn refresh(&mut self) {
        self.fresh = false;
    }

    /// The change at a line, if the marks are for this version of the text.
    pub fn at_line(&self, document: &Document, line: usize) -> Option<&Hunk> {
        let at = |hunk: &&Hunk| match hunk.new.is_empty() {
            // Missing lines sit between two others, so either one will do.
            true => line == hunk.new.start || line + 1 == hunk.new.start,
            false => hunk.new.contains(&line),
        };
        let marks = || self.marks.iter().filter(|_| self.is_current(document));
        let exact = marks().find(|hunk| hunk.new.contains(&line));
        exact.or_else(|| marks().find(at))
    }

    /// Whether the marks are for this version of the text, and Git has answered.
    pub fn is_ready(&self, document: &Document) -> bool {
        match self.committed {
            Some(_) => self.is_current(document),
            None => self.fresh && self.loading.is_none(),
        }
    }

    /// The file as it was last committed, if it ever was.
    pub fn committed(&self) -> Option<&Arc<String>> {
        self.committed.as_ref()
    }

    fn is_current(&self, document: &Document) -> bool {
        self.done == Some(document.revision)
    }

    /// What the last commit has in this place.
    pub fn old_lines(&self, hunk: &Hunk) -> Vec<&str> {
        let committed = self.committed.as_deref().map_or("", String::as_str);
        lines(committed)
            .skip(hunk.old.start)
            .take(hunk.old.len())
            .collect()
    }

    /// Puts back what the last commit has, for one change. Undo takes that back.
    pub fn put_back(&self, document: &mut Document, hunk: &Hunk) {
        if self.is_current(document) {
            document.replace_lines(hunk.new.clone(), &self.old_lines(hunk));
        }
    }

    /// Takes in finished work and starts what is needed next. Never waits.
    pub fn update(&mut self, document: &Document, wake: &Wake) {
        if self.path != document.path {
            *self = Self {
                path: document.path.clone(),
                ..Self::default()
            };
        }
        let Some(path) = &self.path else { return };

        if let Some(committed) = finished(&mut self.loading) {
            let committed = committed.flatten();
            if committed.as_deref() != self.committed.as_ref().map(|text| text.as_str()) {
                self.committed = committed.map(Arc::new);
                self.comparing = None;
                self.done = None;
            }
        }
        if !self.fresh && self.loading.is_none() {
            self.fresh = true;
            let path = path.clone();
            self.loading = Some(in_background(wake, move || committed(&path)));
        }

        let Some(committed) = &self.committed else {
            self.marks.clear();
            return;
        };
        if let Some((revision, receiver)) = self.comparing.take() {
            let mut receiver = Some(receiver);
            match finished(&mut receiver) {
                Some(marks) => {
                    self.marks = marks.unwrap_or_default();
                    self.done = Some(revision);
                }
                None => self.comparing = receiver.map(|receiver| (revision, receiver)),
            }
        }
        if self.comparing.is_none() && self.done != Some(document.revision) {
            let (old, new) = (committed.clone(), document.snapshot());
            let work = move || compare(&old, &new.to_string());
            self.comparing = Some((document.revision, in_background(wake, work)));
        }
    }
}

pub fn in_background<T: Send + 'static>(
    wake: &Wake,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    let wake = wake.clone();
    thread::spawn(move || {
        let _ = sender.send(work());
        wake();
    });
    receiver
}

/// `None` while it is still working, and `Some(None)` if it broke.
pub fn finished<T>(work: &mut Option<Receiver<T>>) -> Option<Option<T>> {
    let result = match work.as_ref()?.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => None,
    };
    *work = None;
    Some(result)
}

/// Reads the last committed version of a file.
fn committed(path: &Path) -> Option<String> {
    // The folder may have been deleted along with the file.
    let folder = path.ancestors().skip(1).find(|folder| folder.is_dir())?;
    let name = path.strip_prefix(folder).ok()?.to_str()?.replace('\\', "/");
    let output = quiet(Path::new("git"))
        .current_dir(folder)
        .args(["cat-file", "blob", &format!("HEAD:./{name}")])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn compare(old: &str, new: &str) -> Vec<Hunk> {
    let old: Vec<&str> = lines(old).collect();
    let new: Vec<&str> = lines(new).collect();
    let deadline = Some(Instant::now() + PATIENCE);
    capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline)
        .into_iter()
        .filter_map(|step| {
            let change = match step {
                DiffOp::Equal { .. } => return None,
                DiffOp::Insert { .. } => Change::Added,
                DiffOp::Replace { .. } => Change::Changed,
                DiffOp::Delete { .. } => Change::Deleted,
            };
            Some(Hunk {
                change,
                new: step.new_range(),
                old: step.old_range(),
            })
        })
        .collect()
}

// ---- The whole project ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Git doesn't know it yet.
    New,
    Changed,
    Deleted,
    /// Two versions that still have to be brought together.
    Conflict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFile {
    /// From the open folder, with `/` between folders.
    pub name: String,
    pub kind: Kind,
    /// Git has to be told about it before it can be committed.
    untracked: bool,
}

pub struct Status {
    pub branch: String,
    /// Whether the branch has a copy online.
    pub online: bool,
    /// Commits that aren't online yet, and ones that are only there, as far as is known.
    pub ahead: usize,
    pub behind: usize,
    pub files: Vec<ChangedFile>,
}

/// Runs Git in a folder, and gives its output or its complaint.
pub fn run(folder: &Path, arguments: &[&str], input: &str) -> Result<String, String> {
    let mut child = quiet(Path::new("git"))
        .current_dir(folder)
        // File names are names here, never patterns. The other setting could start a
        // program that the project chose.
        .args(["--literal-pathspecs", "-c", "core.fsmonitor=false"])
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Some of its complaints are recognized by their words.
        .env("LANGUAGE", "en")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Git isn't installed, or can't be found".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child.wait_with_output().map_err(|it| it.to_string())?;
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(out);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let reason = [error.trim(), out.trim()]
        .into_iter()
        .find(|it| !it.is_empty());
    Err(reason.unwrap_or("Git failed without a reason").to_string())
}

/// The files in `folder` that differ from the last commit. A folder that is new as a whole
/// is one entry, so that the output of a build doesn't fill the list.
pub fn status(folder: &Path) -> Result<Status, String> {
    let prefix = run(folder, &["rev-parse", "--show-prefix"], "").map_err(|error| {
        match error.contains("not a git repository") {
            true => "This folder isn't in a Git repository".to_string(),
            false => error,
        }
    })?;
    let prefix = prefix.trim_end_matches(['\r', '\n']);
    let ask = |new_files: &str| {
        let arguments = [
            "--no-optional-locks",
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--no-renames",
            new_files,
            "--",
            ".",
        ];
        run(folder, &arguments, "")
    };
    let text = ask("--untracked-files=normal")?;
    // When `folder` itself is new, the only entry would be that folder.
    let names = text
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("?? "));
    let mut folders = names.filter(|name| name.ends_with('/'));
    if folders.any(|name| prefix.starts_with(name)) {
        return Ok(read_status(&ask("--untracked-files=all")?, prefix));
    }
    Ok(read_status(&text, prefix))
}

fn read_status(text: &str, prefix: &str) -> Status {
    let mut branch = String::new();
    let (mut online, mut ahead, mut behind) = (false, 0, 0);
    let mut files = Vec::new();
    for entry in text.split('\0') {
        if let Some(name) = entry.strip_prefix("## ") {
            let name = name.strip_prefix("No commits yet on ").unwrap_or(name);
            let (name, there) = name.split_once("...").unwrap_or((name, ""));
            online = !there.is_empty() && !there.ends_with("[gone]");
            let counts = there.split_once(" [").map_or("", |(_, counts)| counts);
            for part in counts.trim_end_matches(']').split(", ") {
                let number = |name| part.strip_prefix(name)?.parse().ok();
                ahead = number("ahead ").unwrap_or(ahead);
                behind = number("behind ").unwrap_or(behind);
            }
            branch = match name {
                "HEAD (no branch)" => "no branch".into(),
                name => name.into(),
            };
            continue;
        }
        let (Some(state), Some(name)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        let kind = match state {
            "??" => Kind::New,
            "DD" | "AA" => Kind::Conflict,
            state if state.contains('U') => Kind::Conflict,
            state if state.ends_with('D') || state == "D " => Kind::Deleted,
            state if state.starts_with('A') => Kind::New,
            _ => Kind::Changed,
        };
        files.push(ChangedFile {
            name: name.strip_prefix(prefix).unwrap_or(name).into(),
            kind,
            untracked: state == "??",
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.dedup_by(|a, b| a.name == b.name);
    Status {
        branch,
        online,
        ahead,
        behind,
        files,
    }
}

/// Commits these files as they are on disk. Others stay as they are, also when they were
/// staged somewhere else.
pub fn commit(folder: &Path, files: &[ChangedFile], message: &str) -> Result<(), String> {
    let list = |files: &mut dyn Iterator<Item = &ChangedFile>| -> String {
        files.map(|file| format!("{}\0", file.name)).collect()
    };
    let from_input = ["--pathspec-from-file=-", "--pathspec-file-nul"];
    let new = list(&mut files.iter().filter(|file| file.untracked));
    if !new.is_empty() {
        run(folder, &["add", from_input[0], from_input[1]], &new)?;
    }
    let message = format!("--message={message}");
    let arguments = [
        "commit",
        "--quiet",
        "--only",
        &message,
        from_input[0],
        from_input[1],
    ];
    let done = run(folder, &arguments, &list(&mut files.iter()));
    if done.is_err() && !new.is_empty() {
        // Leave things as they were.
        let forget = [
            "rm",
            "-r",
            "--cached",
            "--quiet",
            from_input[0],
            from_input[1],
        ];
        let _ = run(folder, &forget, &new);
    }
    done.map(|_| ())
}

/// How lines end doesn't matter, as Git may change that when it checks files out.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn both_versions_line_up() {
        let (old, new) = ("a\nb\nc\nd", "a\nB\nB2\nc\nd\ne");
        let marks = compare(old, new);
        let rows = |stretches: Vec<Stretch>| -> Vec<[Option<usize>; 2]> {
            let lines = |it: &Stretch| -> Vec<_> {
                (it.top..it.top + it.rows)
                    .map(|row| it.lines(row))
                    .collect()
            };
            stretches.iter().flat_map(lines).collect()
        };
        assert_eq!(
            rows(side_by_side(&marks, 4, 6)),
            [
                [Some(0), Some(0)],
                [Some(1), Some(1)],
                [None, Some(2)],
                [Some(2), Some(3)],
                [Some(3), Some(4)],
                [None, Some(5)],
            ]
        );
        assert_eq!(
            rows(side_by_side(&[], 0, 2)),
            [[None, Some(0)], [None, Some(1)]],
            "a new file has nothing on the other side"
        );
        // Marks for a text that has become shorter.
        assert!(rows(side_by_side(&marks, 4, 1)).len() >= 4);
    }

    fn marks(hunks: &[Hunk]) -> Vec<(Range<usize>, Change)> {
        let mark = |hunk: &Hunk| (hunk.new.clone(), hunk.change);
        hunks.iter().map(mark).collect()
    }

    #[test]
    fn reads_how_far_the_online_copy_is() {
        let read = |text| {
            let it = read_status(text, "");
            (it.branch, it.online, it.ahead, it.behind)
        };
        let main = || "main".to_string();
        assert_eq!(read("## main"), (main(), false, 0, 0));
        assert_eq!(read("## main...origin/main"), (main(), true, 0, 0));
        let both = read("## main...origin/main [ahead 2, behind 13]");
        assert_eq!(both, (main(), true, 2, 13));
        assert_eq!(read("## main...o/main [behind 1]"), (main(), true, 0, 1));
        assert_eq!(read("## main...o/main [gone]"), (main(), false, 0, 0));
    }

    #[test]
    fn putting_back_every_change_gives_the_old_text() {
        let old = "a\nb\nc\nd\ne";
        for new in [
            "a\nB\nc\nd\ne",
            "new\na\nb\nc\nd\ne\nnew",
            "b\nc",
            "",
            "a\nb\nc\nd\ne\n",
            "x\ny\nz",
            "a\nX\nY\nc\ne",
        ] {
            let mut document = Document::from_text(new);
            let mut steps = 0;
            loop {
                let changes = Changes {
                    marks: compare(old, &document.text()),
                    committed: Some(Arc::new(old.into())),
                    done: Some(document.revision),
                    ..Changes::default()
                };
                let Some(hunk) = changes.marks.first() else {
                    break;
                };
                changes.put_back(&mut document, hunk);
                steps += 1;
                assert!(steps < 10, "{new:?} became {:?}", document.text());
            }
            assert_eq!(document.text(), old, "from {new:?}");
            (0..steps).for_each(|_| document.undo());
            assert_eq!(document.text(), new);
        }
    }

    #[test]
    fn tells_added_changed_and_deleted_apart() {
        let old = "\u{feff}a\r\nb\r\nc\r\nd\r\n";
        assert_eq!(marks(&compare(old, "a\nb\nc\nd\n")), []);
        assert_eq!(
            marks(&compare(old, "a\nnew\nb\nc\nd\n")),
            [(1..2, Change::Added)]
        );
        assert_eq!(
            marks(&compare(old, "a\nB\nc\nd\n")),
            [(1..2, Change::Changed)]
        );
        assert_eq!(marks(&compare(old, "a\nd\n")), [(1..1, Change::Deleted)]);
        assert_eq!(marks(&compare("a\nb", "a")), [(1..1, Change::Deleted)]);
    }

    #[test]
    fn commits_only_the_chosen_files() {
        let folder = std::env::temp_dir().join(format!("raiju-commit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let inner = folder.join("in side");
        fs::create_dir_all(&inner).unwrap();
        assert!(status(&inner).is_err_and(|it| it.contains("isn't in a Git repository")));
        let git = |arguments: &[&str]| run(&folder, arguments, "").unwrap();
        git(&["init", "-q", "-b", "main"]);
        for (name, value) in [
            ("user.name", "t"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git(&["config", name, value]);
        }
        let write = |name: &str, text: &str| fs::write(inner.join(name), text).unwrap();
        write("ä [1].txt", "one");
        write("b.txt", "b");
        write("gone.txt", "gone");
        fs::write(folder.join("outside.txt"), "").unwrap();
        let names = |status: &Status| -> Vec<(String, Kind)> {
            let files = status.files.iter();
            files.map(|it| (it.name.clone(), it.kind)).collect()
        };
        let first = status(&inner).unwrap();
        assert_eq!(first.branch, "main");
        assert_eq!(
            names(&first),
            [
                ("b.txt".into(), Kind::New),
                ("gone.txt".into(), Kind::New),
                ("ä [1].txt".into(), Kind::New),
            ]
        );
        commit(&inner, &first.files, "-first\n\n#1 more").unwrap();
        assert_eq!(git(&["log", "--format=%B"]).trim(), "-first\n\n#1 more");

        write("ä [1].txt", "two");
        write("b.txt", "staged");
        git(&["add", "in side/b.txt"]);
        fs::remove_file(inner.join("gone.txt")).unwrap();
        write("new.txt", "new");
        let second = status(&inner).unwrap();
        let chosen = |name: &str| !name.starts_with('b');
        let files = second.files.iter().filter(|it| chosen(&it.name));
        let files: Vec<ChangedFile> = files.cloned().collect();
        assert_eq!(files.len(), 3);

        // A commit that fails leaves everything as it was.
        let hook = folder.join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, "#!/bin/sh\necho not today >&2\nexit 1\n").unwrap();
        if cfg!(windows) {
            let error = commit(&inner, &files, "second").unwrap_err();
            assert!(error.contains("not today"), "{error}");
            assert_eq!(names(&status(&inner).unwrap()), names(&second));
        }
        fs::remove_file(hook).unwrap();
        commit(&inner, &files, "second").unwrap();
        assert_eq!(
            names(&status(&inner).unwrap()),
            [("b.txt".into(), Kind::Changed)]
        );
        assert_eq!(
            git(&["diff", "--cached", "--name-only"]).trim(),
            "in side/b.txt"
        );
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_rewritten_big_file_is_not_slow() {
        let old: String = (0..200_000).map(|n| format!("old {n}\n")).collect();
        let new: String = (0..200_000).map(|n| format!("new {}\n", n * 7)).collect();
        let began = Instant::now();
        assert!(!compare(&old, &new).is_empty());
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn follows_typing_saving_and_commits() {
        let folder = std::env::temp_dir().join(format!("raiju-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("in side")).unwrap();
        let git = |arguments: &[&str]| {
            let output = quiet(Path::new("git"))
                .current_dir(&folder)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        let path = folder.join("in side/ä [1].txt");
        fs::write(&path, "one\ntwo\n").unwrap();
        let wake: Wake = Arc::new(|| {});
        let settle = |changes: &mut Changes, document: &Document| {
            let began = Instant::now();
            loop {
                changes.update(document, &wake);
                let compared =
                    changes.committed.is_none() || changes.done == Some(document.revision);
                if changes.loading.is_none() && compared {
                    return;
                }
                assert!(began.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(2));
            }
        };

        let mut document = Document::open(&path).unwrap();
        let mut changes = Changes::default();
        settle(&mut changes, &document);
        assert_eq!(marks(&changes.marks), [], "not in a repository");

        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        document.type_char('x');
        changes.refresh();
        settle(&mut changes, &document);
        assert_eq!(marks(&changes.marks), [(0..1, Change::Changed)]);

        document.save_as(&path).unwrap();
        settle(&mut changes, &document);
        assert_eq!(changes.marks.len(), 1, "saving is not committing");
        git(&["commit", "-q", "-a", "-m", "second"]);
        changes.refresh();
        settle(&mut changes, &document);
        assert_eq!(marks(&changes.marks), []);
        document.undo();
        settle(&mut changes, &document);
        assert_eq!(marks(&changes.marks), [(0..1, Change::Changed)]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
