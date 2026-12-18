//! Copies of text that isn't saved yet, so that a crash or a power cut doesn't lose it.
//! Each running Raiju writes to a folder of its own and keeps a file in it locked. A
//! folder that isn't locked belongs to one that stopped without saying goodbye.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use ropey::Rope;
use serde::{Deserialize, Serialize};

use crate::{
    document::{Document, Format},
    view::Tab,
    workspace::Wake,
};

/// Copy the text once typing pauses for this long,
const PAUSE: Duration = Duration::from_secs(1);
/// and at least this often while it doesn't pause.
const LONGEST: Duration = Duration::from_secs(5);
const LOCK: &str = "lock";

/// One copy, as it is written to disk.
#[derive(Serialize, Deserialize)]
pub struct Copy {
    pub path: Option<PathBuf>,
    pub text: String,
    pub format: Format,
}

impl Copy {
    /// Whether it differs from the file. It may have been saved just before the end.
    fn is_news(&self) -> bool {
        let on_disk = self.path.as_deref().and_then(|at| Document::open(at).ok());
        on_disk.is_none_or(|document| document.text() != self.text)
    }

    /// The text as a document with unsaved changes. If the file can still be read, undo
    /// goes back to what is in it.
    pub fn into_document(self) -> Document {
        let on_disk = self.path.as_deref().and_then(|at| Document::open(at).ok());
        let mut document = on_disk.unwrap_or_else(|| Document::from_text(""));
        document.path = self.path;
        document.bring_back(&self.text, self.format);
        document
    }
}

/// What a Raiju that stopped left behind.
pub struct Leftover {
    folder: PathBuf,
    /// Holding this keeps other Raijus from offering the same text.
    lock: File,
    pub copies: Vec<Copy>,
}

enum Job {
    Write {
        tab: u64,
        path: Option<PathBuf>,
        text: Rope,
        format: Format,
    },
    /// The text was saved or thrown away.
    Remove(u64),
    /// Everything in a leftover now has a newer copy here.
    Forget(Leftover),
}

/// What is known about the unsaved text in one tab.
struct Known {
    /// The newest version, and when it was first seen.
    seen: (u64, Instant),
    /// When the oldest change without a copy was seen.
    waiting: Option<Instant>,
    written: Option<(u64, Option<PathBuf>)>,
}

#[derive(Default)]
pub struct Recovery {
    /// Holds a folder for each running Raiju. Without it, nothing is copied.
    home: Option<PathBuf>,
    tabs: HashMap<u64, Known>,
    worker: Option<(Sender<Job>, JoinHandle<()>)>,
    failed: Arc<AtomicBool>,
    warned: bool,
}

impl Recovery {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            home: home.map(|home| home.join("unsaved")),
            ..Self::default()
        }
    }

    /// Runs every frame. Returns how soon to run again, if something still has to be copied.
    pub fn update(&mut self, tabs: &[Tab], wake: &Wake) -> Option<Duration> {
        self.home.as_ref()?;
        let now = Instant::now();
        let mut again: Option<Duration> = None;
        let mut unsaved = HashSet::new();
        for tab in tabs.iter().filter(|tab| tab.document.is_dirty()) {
            unsaved.insert(tab.id);
            let document = &tab.document;
            let known = self.tabs.entry(tab.id).or_insert_with(|| Known {
                seen: (document.revision, now),
                waiting: None,
                written: None,
            });
            let has_copy = known.written.as_ref().is_some_and(|(revision, path)| {
                *revision == document.revision && *path == document.path
            });
            if has_copy {
                continue;
            }
            if known.seen.0 != document.revision {
                known.seen = (document.revision, now);
            }
            let first = *known.waiting.get_or_insert(now);
            let due = (known.seen.1 + PAUSE).min(first + LONGEST);
            if now < due {
                let wait = due - now;
                again = Some(again.map_or(wait, |other| other.min(wait)));
                continue;
            }
            known.waiting = None;
            known.written = Some((document.revision, document.path.clone()));
            self.send(write(tab), wake);
        }
        let gone: Vec<u64> = self
            .tabs
            .extract_if(|id, _| !unsaved.contains(id))
            .filter(|(_, known)| known.written.is_some())
            .map(|(id, _)| id)
            .collect();
        for id in gone {
            self.send(Job::Remove(id), wake);
        }
        again
    }

    /// Whether copying just failed for the first time.
    pub fn newly_failed(&mut self) -> bool {
        let failed = self.failed.load(Ordering::Relaxed) && !self.warned;
        self.warned |= failed;
        failed
    }

    fn send(&mut self, job: Job, wake: &Wake) {
        let Some(home) = &self.home else { return };
        let (jobs, _) = self.worker.get_or_insert_with(|| {
            let (jobs, work) = mpsc::channel();
            let folder = home.join(own_name());
            let (failed, wake) = (self.failed.clone(), wake.clone());
            (
                jobs,
                thread::spawn(move || run(&folder, &work, &failed, &wake)),
            )
        });
        let _ = jobs.send(job);
    }

    /// Text left behind by Raijus that no longer run.
    pub fn find(&self) -> Vec<Leftover> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        let folders = fs::read_dir(home).into_iter().flatten().flatten();
        folders
            .filter_map(|entry| Leftover::read(&entry.path()))
            .collect()
    }

    /// Copies brought-back text right away, and only then removes the old copies.
    pub fn adopt(&mut self, leftovers: Vec<Leftover>, tabs: &[Tab], wake: &Wake) {
        for tab in tabs.iter().filter(|tab| tab.document.is_dirty()) {
            let document = &tab.document;
            let known = Known {
                seen: (document.revision, Instant::now()),
                waiting: None,
                written: Some((document.revision, document.path.clone())),
            };
            self.tabs.insert(tab.id, known);
            self.send(write(tab), wake);
        }
        for leftover in leftovers {
            self.send(Job::Forget(leftover), wake);
        }
    }

    /// Raiju closes in the normal way, so everything is saved or was thrown away.
    pub fn finish(&mut self) {
        let Some((jobs, worker)) = self.worker.take() else {
            return;
        };
        for (id, _) in self.tabs.drain() {
            let _ = jobs.send(Job::Remove(id));
        }
        drop(jobs);
        let _ = worker.join();
    }
}

fn write(tab: &Tab) -> Job {
    Job::Write {
        tab: tab.id,
        path: tab.document.path.clone(),
        text: tab.document.snapshot(),
        format: tab.document.format(),
    }
}

/// Different each time, as Windows uses process numbers again.
fn own_name() -> String {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let time = time.unwrap_or_default().as_nanos();
    format!("{}-{time}", std::process::id())
}

fn run(folder: &Path, work: &Receiver<Job>, failed: &AtomicBool, wake: &Wake) {
    let mut lock = None;
    let mut left = HashSet::new();
    let mut lost = false;
    for job in work {
        let done = match job {
            Job::Write {
                tab,
                path,
                text,
                format,
            } => {
                left.insert(tab);
                let copy = Copy {
                    path,
                    text: text.to_string(),
                    format,
                };
                let done = write_copy(folder, &mut lock, tab, &copy);
                lost |= done.is_err();
                done
            }
            Job::Remove(tab) => {
                left.remove(&tab);
                match fs::remove_file(file_for(folder, tab)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                }
            }
            // The old copies stay if the new ones couldn't be written.
            Job::Forget(leftover) if !lost => {
                leftover.remove();
                Ok(())
            }
            Job::Forget(_) => Ok(()),
        };
        if done.is_err() {
            failed.store(true, Ordering::Relaxed);
            wake();
        }
    }
    drop(lock);
    if left.is_empty() {
        let _ = fs::remove_file(folder.join(LOCK));
        let _ = fs::remove_dir(folder);
    }
}

fn file_for(folder: &Path, tab: u64) -> PathBuf {
    folder.join(format!("{tab}.json"))
}

fn write_copy(folder: &Path, lock: &mut Option<File>, tab: u64, copy: &Copy) -> io::Result<()> {
    if lock.is_none() {
        fs::create_dir_all(folder)?;
        let file = File::create(folder.join(LOCK))?;
        file.try_lock()?;
        *lock = Some(file);
    }
    // Written in full before it replaces the last copy.
    let temporary = folder.join(format!("{tab}.new"));
    let mut file = File::create(&temporary)?;
    file.write_all(&serde_json::to_vec(copy)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, file_for(folder, tab))
}

impl Leftover {
    /// `None` if its Raiju still runs, or there is nothing in it.
    fn read(folder: &Path) -> Option<Self> {
        let lock = File::options()
            .read(true)
            .write(true)
            .open(folder.join(LOCK))
            .ok()?;
        lock.try_lock().ok()?;
        let mut files: Vec<PathBuf> = fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ending| ending == "json"))
            .collect();
        files.sort();
        let read = |path: &PathBuf| serde_json::from_slice(&fs::read(path).ok()?).ok();
        let copies: Vec<Copy> = files.iter().filter_map(read).collect();
        let unreadable = copies.len() < files.len();
        let leftover = Self {
            folder: folder.to_path_buf(),
            lock,
            copies: copies.into_iter().filter(Copy::is_news).collect(),
        };
        if !leftover.copies.is_empty() {
            return Some(leftover);
        }
        // A Raiju that only just started may not have written anything yet.
        let age = leftover.lock.metadata().and_then(|file| file.modified());
        let old = age.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LONGEST * 12));
        if old && !unreadable {
            leftover.remove();
        }
        None
    }

    /// Only called once the text is safe somewhere else, or isn't wanted.
    pub fn remove(self) {
        drop(self.lock);
        let _ = fs::remove_dir_all(&self.folder);
    }
}
