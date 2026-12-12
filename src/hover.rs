//! What to show when the pointer rests on a name: its type and its documentation.

use std::{ops::Range, path::PathBuf, sync::LazyLock, time::Instant};

use regex::Regex;
use serde_json::Value;

use crate::code_help::Ticket;

/// Documentation can be pages long. This is enough to see what something is.
const MOST_LINES: usize = 24;

#[derive(Debug, PartialEq)]
pub enum Piece {
    Code(String),
    Words(String),
}

/// The name under the pointer, and what is known about it.
pub struct Hover {
    pub path: PathBuf,
    pub revision: u64,
    pub word: Range<usize>,
    pub since: Instant,
    pub ticket: Option<Ticket>,
    pub pieces: Vec<Piece>,
}

/// Reads a hover answer. Servers may send one text or several, as Markdown or plain.
pub fn read(answer: &Value) -> Vec<Piece> {
    let contents = &answer["contents"];
    let text = |value: &Value| -> Option<String> {
        if let Some(text) = value.as_str() {
            return Some(text.to_string());
        }
        let text = value["value"].as_str()?;
        Some(match value["language"].as_str() {
            Some(_) => format!("```\n{text}\n```"),
            None => text.to_string(),
        })
    };
    let all: Vec<String> = match contents.as_array() {
        Some(list) => list.iter().filter_map(text).collect(),
        None => text(contents).into_iter().collect(),
    };
    split(&all.join("\n\n"))
}

/// Separates code from words, and drops the marks that only make sense to Markdown.
fn split(markdown: &str) -> Vec<Piece> {
    static LINK: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").ok());
    let mut pieces = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut in_code = false;
    let mut left = MOST_LINES;
    let finish = |lines: &mut Vec<String>, code: bool, pieces: &mut Vec<Piece>| {
        let text = lines.join("\n").trim_matches('\n').trim_end().to_string();
        lines.clear();
        if !text.trim().is_empty() {
            pieces.push(if code {
                Piece::Code(text)
            } else {
                Piece::Words(text)
            });
        }
    };
    for line in markdown.lines() {
        if line.trim_start().starts_with("```") {
            finish(&mut lines, in_code, &mut pieces);
            in_code = !in_code;
            continue;
        }
        if left == 0 {
            lines.push("…".into());
            break;
        }
        if in_code {
            lines.push(line.to_string());
            left -= 1;
            continue;
        }
        let line = line.trim();
        if line.len() >= 3 && line.chars().all(|c| "-*_".contains(c)) {
            finish(&mut lines, false, &mut pieces);
            continue;
        }
        let line = match &*LINK {
            Some(link) => link.replace_all(line, "$1"),
            None => line.into(),
        };
        let line = line.trim_start_matches('#').trim_start();
        let line = line
            .replace("**", "")
            .replace('`', "")
            .replace("&nbsp;", " ");
        // Keep one empty line between paragraphs, never more.
        if line.is_empty() && lines.last().is_none_or(String::is_empty) {
            continue;
        }
        lines.push(line);
        left -= 1;
    }
    finish(&mut lines, in_code, &mut pieces);
    pieces
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_every_shape_of_answer() {
        let code = |text: &str| Piece::Code(text.into());
        let words = |text: &str| Piece::Words(text.into());
        let markdown =
            "```rust\nlet x: i32\n```\n\n---\n\n# Title\n\n\nSee [`Vec`](https://x.y) **now**.";
        let answer = json!({ "contents": { "kind": "markdown", "value": markdown } });
        let expected = [code("let x: i32"), words("Title\n\nSee Vec now.")];
        assert_eq!(read(&answer), expected);
        let answer = json!({ "contents": ["hi", { "language": "ts", "value": "let x" }] });
        assert_eq!(read(&answer), [words("hi"), code("let x")]);
        assert_eq!(read(&Value::Null), []);
        assert_eq!(read(&json!({ "contents": "" })), []);
    }

    #[test]
    fn long_documentation_is_cut() {
        let answer = json!({ "contents": "line\n".repeat(500) });
        let pieces = read(&answer);
        let [Piece::Words(text)] = pieces.as_slice() else {
            panic!("expected words");
        };
        assert_eq!(text.lines().count(), MOST_LINES + 1);
        assert!(text.ends_with('…'));
    }
}
