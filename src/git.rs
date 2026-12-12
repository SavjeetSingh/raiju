//! Marks the lines that changed since the last commit. Git itself is asked for the
//! committed version, and the comparing is done here, on background threads.

use std::{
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

pub type Marks = Vec<(Range<usize>, Change)>;

/// What is known about one open file.
#[derive(Default)]
pub struct Changes {
    pub marks: Marks,
    path: Option<PathBuf>,
    /// The file as it was last committed. `None` if it never was.
    committed: Option<Arc<String>>,
    loading: Option<Receiver<Option<String>>>,
    comparing: Option<(u64, Receiver<Marks>)>,
    /// Which version of the text `marks` is for.
    done: Option<u64>,
    fresh: bool,
}

impl Changes {
    /// Asks Git again, because there may have been a commit.
    pub fn refresh(&mut self) {
        self.fresh = false;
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

fn in_background<T: Send + 'static>(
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
fn finished<T>(work: &mut Option<Receiver<T>>) -> Option<Option<T>> {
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
    let name = path.file_name()?.to_str()?;
    let output = quiet(Path::new("git"))
        .current_dir(path.parent()?)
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

fn compare(old: &str, new: &str) -> Marks {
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
            Some((step.new_range(), change))
        })
        .collect()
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
    fn tells_added_changed_and_deleted_apart() {
        let old = "\u{feff}a\r\nb\r\nc\r\nd\r\n";
        assert_eq!(compare(old, "a\nb\nc\nd\n"), []);
        assert_eq!(compare(old, "a\nnew\nb\nc\nd\n"), [(1..2, Change::Added)]);
        assert_eq!(compare(old, "a\nB\nc\nd\n"), [(1..2, Change::Changed)]);
        assert_eq!(compare(old, "a\nd\n"), [(1..1, Change::Deleted)]);
        assert_eq!(compare("a\nb", "a"), [(1..1, Change::Deleted)]);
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
        assert_eq!(changes.marks, [], "not in a repository");

        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        document.type_char('x');
        changes.refresh();
        settle(&mut changes, &document);
        assert_eq!(changes.marks, [(0..1, Change::Changed)]);

        document.save_as(&path).unwrap();
        settle(&mut changes, &document);
        assert_eq!(changes.marks.len(), 1, "saving is not committing");
        git(&["commit", "-q", "-a", "-m", "second"]);
        changes.refresh();
        settle(&mut changes, &document);
        assert_eq!(changes.marks, []);
        document.undo();
        settle(&mut changes, &document);
        assert_eq!(changes.marks, [(0..1, Change::Changed)]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
