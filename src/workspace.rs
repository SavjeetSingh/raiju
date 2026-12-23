//! The open folder: its file list, fuzzy file finding, and search across files.
//! Slow work happens on background threads so typing never waits for the disk.

use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};

use ignore::{WalkBuilder, WalkState};
use regex::{Regex, RegexBuilder};

use crate::document::{Document, Place};

const MOST_FILES: usize = 200_000;
pub const MOST_RESULTS: usize = 2_000;
const LARGEST_SEARCHED_FILE: u64 = 10_000_000;

/// Called from background threads when there is something new to show.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Workspace {
    pub root: PathBuf,
    /// Paths relative to `root`, with `/` between folders.
    pub files: Vec<String>,
    listing: Option<Receiver<Vec<String>>>,
}

impl Workspace {
    pub fn open(root: PathBuf, wake: Wake) -> Self {
        let mut workspace = Self {
            root,
            files: Vec::new(),
            listing: None,
        };
        workspace.refresh(wake);
        workspace
    }

    #[cfg(test)]
    pub fn is_listing(&self) -> bool {
        self.listing.is_some()
    }

    pub fn refresh(&mut self, wake: Wake) {
        let (sender, receiver) = mpsc::channel();
        let root = self.root.clone();
        thread::spawn(move || {
            let _ = sender.send(list_files(&root));
            wake();
        });
        self.listing = Some(receiver);
    }

    /// Picks up a finished listing, if there is one.
    pub fn update(&mut self) {
        if let Some(files) = self.listing.as_ref().and_then(|list| list.try_recv().ok()) {
            self.files = files;
            self.listing = None;
        }
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

/// For telling whether two paths are the same file. Windows ignores upper and
/// lower case, and accepts either slash.
pub fn path_key(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        path.to_lowercase().replace('/', "\\")
    } else {
        path.into_owned()
    }
}

/// Everything except hidden files and files ignored by Git.
fn walker(root: &Path) -> WalkBuilder {
    let mut builder = WalkBuilder::new(root);
    builder
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git");
    builder
}

fn list_files(root: &Path) -> Vec<String> {
    let mut files: Vec<String> = walker(root)
        .build()
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let relative = entry.path().strip_prefix(root).ok()?;
            Some(relative.to_string_lossy().replace('\\', "/"))
        })
        .take(MOST_FILES)
        .collect();
    files.sort_unstable();
    files
}

/// Folder contents for the sidebar, folders first.
pub fn read_folder(folder: &Path) -> Vec<(PathBuf, bool)> {
    let mut entries: Vec<(PathBuf, bool)> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name() != ".git")
        .map(|entry| (entry.path(), entry.path().is_dir()))
        .collect();
    entries.sort_by_cached_key(|(path, is_folder)| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        (!is_folder, name.to_lowercase())
    });
    entries
}

/// The best matches for `query`, best first, as indexes into `items`.
pub fn fuzzy_find<S: AsRef<str>>(query: &str, items: &[S], limit: usize) -> Vec<usize> {
    let query: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            if c == '\\' {
                '/'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    if query.is_empty() {
        return (0..items.len().min(limit)).collect();
    }
    let mut scored: Vec<(Reverse<i32>, usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let item = item.as_ref();
            fuzzy_score(&query, item).map(|score| (Reverse(score), item.len(), index))
        })
        .collect();
    scored.sort_unstable();
    scored.truncate(limit);
    scored.into_iter().map(|(_, _, index)| index).collect()
}

/// Higher is better. Letters must appear in order. Runs of letters, starts of words,
/// and matches in the file name rather than its folders are worth more.
fn fuzzy_score(query: &[char], item: &str) -> Option<i32> {
    let name_start = item.rfind('/').map_or(0, |slash| slash + 1);
    let in_name = score_from(query, item, name_start).map(|score| score + 100);
    in_name.or_else(|| score_from(query, item, 0))
}

fn score_from(query: &[char], item: &str, from: usize) -> Option<i32> {
    let mut score = 0;
    let mut wanted = query.iter();
    let mut next = wanted.next();
    let mut previous = '/';
    let mut run = 0;
    for c in item[from..].chars() {
        let Some(want) = next else { break };
        if c.to_ascii_lowercase() == *want {
            run += 1;
            let word_start =
                !previous.is_alphanumeric() || (c.is_uppercase() && previous.is_lowercase());
            score += run * 4 + if word_start { 12 } else { 0 };
            next = wanted.next();
        } else {
            run = 0;
            score -= 1;
        }
        previous = c;
    }
    next.is_none().then_some(score)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

pub fn build_pattern(query: &str, options: SearchOptions) -> Result<Regex, String> {
    let mut pattern = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    if options.word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.case)
        .multi_line(true)
        .build()
        .map_err(|_| "That pattern isn't valid yet".into())
}

#[derive(Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// Both counted from 0, in characters.
    pub line: usize,
    pub column: usize,
    pub length: usize,
    pub preview: String,
    /// Where it starts in the preview.
    pub in_preview: usize,
}

/// A search running in the background. Dropping it stops the search.
pub struct Search {
    results: Receiver<Vec<Found>>,
    cancelled: Arc<AtomicBool>,
    pub found: Vec<Found>,
    pub running: bool,
}

impl Search {
    pub fn start(root: &Path, pattern: Regex, wake: Wake) -> Self {
        let (sender, results) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let walk = walker(root)
            .max_filesize(Some(LARGEST_SEARCHED_FILE))
            .build_parallel();
        let total = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            walk.run(|| {
                let (sender, stop) = (sender.clone(), stop.clone());
                let (total, pattern, wake) = (total.clone(), pattern.clone(), wake.clone());
                Box::new(move |entry| {
                    let full = total.load(Ordering::Relaxed) >= MOST_RESULTS;
                    if full || stop.load(Ordering::Relaxed) {
                        return WalkState::Quit;
                    }
                    let Ok(entry) = entry else {
                        return WalkState::Continue;
                    };
                    if entry.file_type().is_some_and(|kind| kind.is_file()) {
                        let found = search_file(entry.path(), &pattern);
                        if !found.is_empty() {
                            total.fetch_add(found.len(), Ordering::Relaxed);
                            let _ = sender.send(found);
                            wake();
                        }
                    }
                    WalkState::Continue
                })
            });
            drop(sender);
            wake();
        });
        Self {
            results,
            cancelled,
            found: Vec::new(),
            running: true,
        }
    }

    /// Lists places found some other way, reading each file for a preview. A file can
    /// come with its text, for when that isn't saved yet.
    pub fn listing(files: Vec<(PathBuf, Option<String>, Vec<Place>)>, wake: Wake) -> Self {
        let (sender, results) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        thread::spawn(move || {
            for (path, text, places) in files {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let Some(text) = text.or_else(|| fs::read_to_string(&path).ok()) else {
                    continue;
                };
                let document = Document::from_text(&text);
                let found = places.iter().map(|place| {
                    let range = document.range_of(place);
                    let (line, column) = document.position(range.start);
                    let (preview, in_preview) = preview(&document.line(line).to_string(), column);
                    Found {
                        path: path.clone(),
                        line,
                        column,
                        length: range.len(),
                        preview,
                        in_preview,
                    }
                });
                let _ = sender.send(found.collect());
                wake();
            }
            drop(sender);
            wake();
        });
        Self {
            results,
            cancelled,
            found: Vec::new(),
            running: true,
        }
    }

    /// Collects results that have arrived since the last call.
    pub fn update(&mut self) {
        let before = self.found.len();
        loop {
            match self.results.try_recv() {
                Ok(batch) => self.found.extend(batch),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    break;
                }
            }
        }
        if self.found.len() != before {
            self.found
                .sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
            self.found.truncate(MOST_RESULTS);
        }
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Starts near the match, so long lines still show it. Also returns where the match is.
fn preview(line: &str, column: usize) -> (String, usize) {
    let skip = match column.saturating_sub(40) {
        0 => line.chars().take_while(|c| c.is_whitespace()).count(),
        skip => skip,
    };
    let shown = line.chars().skip(skip).take(200).collect();
    (shown, column.saturating_sub(skip))
}

fn search_file(path: &Path, pattern: &Regex) -> Vec<Found> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return Vec::new();
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut found = Vec::new();
    let (mut line, mut line_start, mut counted) = (0, 0, 0);
    for hit in pattern.find_iter(text).filter(|hit| !hit.is_empty()) {
        for (offset, _) in text[counted..hit.start()].match_indices('\n') {
            line += 1;
            line_start = counted + offset + 1;
        }
        counted = hit.start();
        let whole = text[line_start..].lines().next().unwrap_or_default();
        let column = text[line_start..hit.start()].chars().count();
        let (preview, in_preview) = preview(whole, column);
        found.push(Found {
            path: path.to_path_buf(),
            line,
            column,
            length: hit.as_str().chars().count(),
            preview,
            in_preview,
        });
        if found.len() >= MOST_RESULTS {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn fuzzy_prefers_file_names_and_word_starts() {
        let files = [
            "src/main/other.rs",
            "src/domain.rs",
            "src/main.rs",
            "notes.md",
        ];
        assert_eq!(fuzzy_find("main", &files, 10), [2, 1, 0]);
        assert_eq!(fuzzy_find("src main", &files, 1), [2]);
        assert!(fuzzy_find("zzz", &files, 10).is_empty());
        assert_eq!(fuzzy_find("", &files, 2), [0, 1]);
    }

    #[test]
    fn searches_files_and_skips_ignored_ones() {
        let root = std::env::temp_dir().join(format!("raiju-search-{}", std::process::id()));
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join(".gitignore"), "target\n").unwrap();
        fs::write(root.join("a.txt"), "one\r\n  é Needle needle\r\n").unwrap();
        fs::write(root.join("target/b.txt"), "needle").unwrap();
        fs::write(root.join("c.bin"), b"needle\0").unwrap();
        assert_eq!(list_files(&root), ["a.txt", "c.bin"]);

        let pattern = build_pattern("needle", SearchOptions::default()).unwrap();
        let mut search = Search::start(&root, pattern, Arc::new(|| {}));
        while search.running {
            search.update();
            thread::sleep(Duration::from_millis(5));
        }
        let places: Vec<_> = search.found.iter().map(|f| (f.line, f.column)).collect();
        assert_eq!(places, [(1, 4), (1, 11)]);
        assert_eq!(search.found[0].preview, "é Needle needle");
        assert_eq!(search.found[0].in_preview, 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn search_options() {
        let find = |query, options| build_pattern(query, options).unwrap();
        let exact = SearchOptions {
            case: true,
            word: true,
            regex: false,
        };
        assert!(!find("a.b", exact).is_match("axb"));
        assert!(!find("cat", exact).is_match("Cat concat"));
        assert!(find("cat", SearchOptions::default()).is_match("CONCAT"));
        let regex = SearchOptions {
            regex: true,
            ..Default::default()
        };
        assert!(build_pattern("(", regex).is_err());
    }
}
