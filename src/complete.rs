//! Suggestions while typing: reading them from a server's answer, choosing which fit what
//! has been typed, and putting the chosen one into the text.

use std::{ops::Range, path::PathBuf};

use serde_json::Value;

use crate::{
    code_help::{self, Project, Ticket},
    document::{Document, Place, Units},
};

const MOST_SHOWN: usize = 200;

pub struct Item {
    pub label: String,
    /// Its type, or where it comes from.
    pub detail: String,
    /// One short word, such as "function".
    pub kind: &'static str,
    filter: String,
    sort: String,
    text: String,
    /// For a snippet, the part of `text` to fill in, counted in characters.
    gap: Option<Range<usize>>,
    /// Where the text it replaces starts.
    start: usize,
    /// How many letters after the cursor it also replaces.
    after: usize,
    /// Changes elsewhere, such as a new import.
    extra: Vec<(Place, String)>,
    raw: Value,
}

/// The list on screen.
pub struct Suggestions {
    pub path: PathBuf,
    /// Where the word being typed starts.
    pub start: usize,
    pub items: Vec<Item>,
    /// Indexes into `items`, best first.
    pub shown: Vec<usize>,
    /// Index into `shown`.
    pub chosen: usize,
    /// The server has more to say once more is typed.
    pub incomplete: bool,
    /// The text that `shown` was made for.
    revision: u64,
    pub moved: bool,
    pub project: Project,
    /// The item whose details were asked for last.
    pub resolving: Option<(Ticket, usize)>,
    asked: Vec<usize>,
}

impl Suggestions {
    /// `None` if nothing in the answer fits.
    pub fn new(
        answer: &Value,
        units: Units,
        project: Project,
        document: &Document,
        asked_at: usize,
    ) -> Option<Self> {
        let list = answer.as_array().or_else(|| answer["items"].as_array())?;
        let head = document.primary().head;
        let start = document.word_start(head);
        let items = list
            .iter()
            .filter_map(|raw| Item::read(raw, units, document, start, asked_at))
            .collect();
        let mut suggestions = Self {
            path: document.path.clone()?,
            start,
            items,
            shown: Vec::new(),
            chosen: 0,
            incomplete: answer["isIncomplete"].as_bool().unwrap_or(false),
            revision: 0,
            moved: false,
            project,
            resolving: None,
            asked: Vec::new(),
        };
        suggestions.filter(document);
        (!suggestions.shown.is_empty()).then_some(suggestions)
    }

    /// Whether the cursor is still in the word these are for.
    pub fn still_fit(&self, document: &Document) -> bool {
        let head = document.primary().head;
        document.path.as_ref() == Some(&self.path)
            && document.selections().len() == 1
            && document.primary().is_empty()
            && document.word_start(head) == self.start
    }

    /// Chooses again after more typing. Returns whether that was needed.
    pub fn refresh(&mut self, document: &Document) -> bool {
        let changed = self.revision != document.revision;
        if changed {
            self.filter(document);
        }
        changed
    }

    fn filter(&mut self, document: &Document) {
        let head = document.primary().head;
        let mut fitting: Vec<(u8, &str, &str, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let typed = document.slice(item.start.min(head)..head);
                let rank = rank(&typed, &item.filter)?;
                Some((rank, item.sort.as_str(), item.label.as_str(), index))
            })
            .collect();
        fitting.sort_unstable();
        self.shown = fitting
            .into_iter()
            .take(MOST_SHOWN)
            .map(|(.., index)| index)
            .collect();
        self.chosen = 0;
        self.revision = document.revision;
        self.moved = true;
    }

    pub fn move_by(&mut self, down: bool) {
        let count = self.shown.len().max(1);
        let step = if down { 1 } else { count - 1 };
        self.chosen = (self.chosen + step) % count;
        self.moved = true;
    }

    pub fn chosen_item(&self) -> Option<&Item> {
        self.items.get(*self.shown.get(self.chosen)?)
    }

    /// The chosen item, if its details haven't been asked for yet.
    pub fn needs_details(&mut self) -> Option<(usize, Value)> {
        let index = *self.shown.get(self.chosen)?;
        if self.asked.contains(&index) {
            return None;
        }
        self.asked.push(index);
        Some((index, self.items[index].raw.clone()))
    }

    pub fn add_details(&mut self, index: usize, value: &Value, units: Units) {
        if let Some(item) = self.items.get_mut(index) {
            item.extra = extra_edits(value, units);
            if item.detail.is_empty() {
                item.detail = detail(value);
            }
        }
    }

    /// True if taking the chosen item would change nothing, so Enter should be a new line.
    pub fn already_typed(&self, document: &Document) -> bool {
        self.chosen_item().is_none_or(|item| {
            let head = document.primary().head;
            item.extra.is_empty()
                && item.after == 0
                && document.slice(item.start.min(head)..head) == item.text
        })
    }

    pub fn accept(&self, document: &mut Document) {
        let Some(item) = self.chosen_item() else {
            return;
        };
        let head = document.primary().head;
        let end = (head + item.after).min(document.len());
        let main = item.start.min(head)..end;
        let (text, gap) = match &item.gap {
            Some(gap) => indent(document, main.start, &item.text, gap),
            None => (item.text.clone(), 0..0),
        };
        let length = text.chars().count();
        let mut edits = vec![(main.clone(), text)];
        edits.extend(
            item.extra
                .iter()
                .map(|(place, text)| (document.range_of(place), text.clone()))
                .filter(|(range, _)| !overlap(range, &main)),
        );
        document.complete(edits, end);
        if item.gap.is_some() {
            let start = document.primary().head.saturating_sub(length);
            document.select(start + gap.start, start + gap.end);
        }
    }
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

impl Item {
    fn read(
        raw: &Value,
        units: Units,
        document: &Document,
        word: usize,
        asked_at: usize,
    ) -> Option<Self> {
        let label = raw["label"].as_str()?.trim();
        let text = |name: &str| raw[name].as_str();
        let edit = &raw["textEdit"];
        let range = [&edit["range"], &edit["replace"]]
            .into_iter()
            .find_map(|range| code_help::place(range, units));
        // Only text on the cursor's line has been typed since asking, and only after these
        // places, so the start is still right. The end moves along with the cursor.
        let (start, after) = match range {
            Some(place) => (
                document.offset_in(place.line, place.column, units),
                document
                    .offset_in(place.end_line, place.end_column, units)
                    .saturating_sub(asked_at),
            ),
            None => (word, 0),
        };
        let new_text = edit["newText"].as_str().or(text("insertText"));
        let new_text = new_text.unwrap_or(label).replace("\r\n", "\n");
        let (new_text, gap) = match raw["insertTextFormat"].as_u64() {
            Some(2) => {
                let (text, gap) = read_snippet(&new_text);
                (text, Some(gap))
            }
            _ => (new_text, None),
        };
        let description = raw["labelDetails"]["description"].as_str();
        Some(Self {
            label: label.to_string(),
            detail: description.map_or_else(|| detail(raw), one_line),
            kind: kind(raw["kind"].as_u64().unwrap_or(0)),
            filter: text("filterText").unwrap_or(label).to_string(),
            sort: text("sortText").unwrap_or(label).to_string(),
            text: new_text,
            gap,
            start,
            after,
            extra: extra_edits(raw, units),
            raw: raw.clone(),
        })
    }
}

/// Reads a snippet such as `color: ${1:red};$0`. Returns its plain text, and the first part
/// to fill in, counted in characters.
fn read_snippet(snippet: &str) -> (String, Range<usize>) {
    let letters: Vec<char> = snippet.chars().collect();
    let mut text = Vec::new();
    let mut gaps = Vec::new();
    snippet_part(&letters, &mut 0, false, &mut text, &mut gaps);
    // Gap 0 is where the cursor ends up after all others.
    gaps.sort_by_key(|(number, gap): &(u32, Range<usize>)| {
        (*number == 0, *number, gap.start, gap.end)
    });
    let end = text.len()..text.len();
    let gap = gaps.into_iter().next().map_or(end, |(_, gap)| gap);
    (text.into_iter().collect(), gap)
}

/// Reads up to the end, or to the `}` that closes a gap when `inside` one.
fn snippet_part(
    letters: &[char],
    at: &mut usize,
    inside: bool,
    text: &mut Vec<char>,
    gaps: &mut Vec<(u32, Range<usize>)>,
) {
    let name = |at: &mut usize| {
        let start = *at;
        while letters
            .get(*at)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
        {
            *at += 1;
        }
        letters[start..*at].iter().collect::<String>()
    };
    while let Some(&c) = letters.get(*at) {
        *at += 1;
        let next = letters.get(*at).copied();
        match (c, next) {
            ('\\', Some(escaped)) if "$}\\".contains(escaped) => {
                text.push(escaped);
                *at += 1;
            }
            ('}', _) if inside => return,
            ('$', Some('{')) => {
                *at += 1;
                let number = name(at).parse();
                let start = text.len();
                match letters.get(*at) {
                    Some(':') => {
                        *at += 1;
                        snippet_part(letters, at, true, text, gaps);
                    }
                    // A choice, such as `${1|left,right|}`. The first one is filled in.
                    Some('|') => {
                        let rest = &letters[*at + 1..];
                        let first = rest.iter().take_while(|c| !",|".contains(**c));
                        text.extend(first);
                        let close = letters[*at..].iter().position(|c| *c == '}');
                        *at = close.map_or(letters.len(), |close| *at + close + 1);
                    }
                    _ => {
                        let close = letters[*at..].iter().position(|c| *c == '}');
                        *at = close.map_or(letters.len(), |close| *at + close + 1);
                    }
                }
                if let Ok(number) = number {
                    gaps.push((number, start..text.len()));
                }
            }
            ('$', Some(first)) if first.is_ascii_alphanumeric() || first == '_' => {
                // Names stand for things like the date, which Raiju leaves out.
                if let Ok(number) = name(at).parse() {
                    gaps.push((number, text.len()..text.len()));
                }
            }
            _ => text.push(c),
        }
    }
}

/// Lines up the later lines of a snippet with the line it goes on, and uses the file's own
/// kind of indentation.
fn indent(
    document: &Document,
    at: usize,
    text: &str,
    gap: &Range<usize>,
) -> (String, Range<usize>) {
    let line = document.line(document.position(at).0).to_string();
    let before: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let step = document.indent_width().map(|width| " ".repeat(width));
    let fit = |part: String| {
        let part = part.replace('\n', &format!("\n{before}"));
        match &step {
            Some(step) => part.replace('\t', step),
            None => part,
        }
    };
    let part =
        |range: Range<usize>| fit(text.chars().skip(range.start).take(range.len()).collect());
    let start = part(0..gap.start);
    let middle = part(gap.clone());
    let end = part(gap.end..text.chars().count());
    let from = start.chars().count();
    let to = from + middle.chars().count();
    (start + &middle + &end, from..to)
}

fn detail(raw: &Value) -> String {
    raw["detail"].as_str().map(one_line).unwrap_or_default()
}

fn one_line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

fn extra_edits(raw: &Value, units: Units) -> Vec<(Place, String)> {
    let edits = raw["additionalTextEdits"].as_array();
    edits
        .into_iter()
        .flatten()
        .filter_map(|edit| {
            let place = code_help::place(&edit["range"], units)?;
            Some((place, edit["newText"].as_str()?.replace("\r\n", "\n")))
        })
        .collect()
}

/// How well a name fits what was typed. Lower is better, and `None` is not at all.
fn rank(typed: &str, name: &str) -> Option<u8> {
    if name.starts_with(typed) {
        return Some(0);
    }
    let (typed, name) = (typed.to_lowercase(), name.to_lowercase());
    if name.starts_with(&typed) {
        return Some(1);
    }
    if name.contains(&typed) {
        return Some(2);
    }
    // Letters in order, such as `hmap` for `HashMap`. The first one has to match.
    let mut rest = name.chars();
    let same_start = typed.chars().next() == name.chars().next();
    (same_start && typed.chars().all(|c| rest.any(|other| other == c))).then_some(3)
}

/// The numbers are fixed by the language server protocol.
fn kind(number: u64) -> &'static str {
    match number {
        2 => "method",
        3 => "function",
        4 => "constructor",
        5 | 10 => "field",
        6 => "variable",
        7 => "class",
        8 => "trait",
        9 => "module",
        13 => "enum",
        14 => "keyword",
        15 => "snippet",
        17 => "file",
        19 => "folder",
        20 => "variant",
        21 => "constant",
        22 => "struct",
        25 => "type",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::tools::TOOLS;

    fn suggest(text: &str, at: usize, answer: &Value) -> (Document, Option<Suggestions>) {
        let mut document = Document::from_text(text);
        document.path = Some("a.rs".into());
        document.select(at, at);
        let project = Project {
            tool: &TOOLS[0],
            folder: PathBuf::new(),
        };
        let units = Units::Utf16;
        let found = Suggestions::new(answer, units, project, &document, at);
        (document, found)
    }

    fn labels(suggestions: &Suggestions) -> Vec<&str> {
        let label = |index: &usize| suggestions.items[*index].label.as_str();
        suggestions.shown.iter().map(label).collect()
    }

    #[test]
    fn best_matches_come_first() {
        let names = ["unhash", "other", "HashMap", "hash", "h_a_s", "hasty"];
        let items: Vec<Value> = names.iter().map(|name| json!({ "label": name })).collect();
        let (mut document, found) = suggest("has", 3, &json!({ "items": items }));
        let mut found = found.unwrap();
        let expected = ["hash", "hasty", "HashMap", "unhash", "h_a_s"];
        assert_eq!(labels(&found), expected);
        found.move_by(false);
        assert_eq!(found.chosen, 4, "goes round");
        document.type_char('h');
        assert!(found.still_fit(&document));
        found.refresh(&document);
        assert_eq!(labels(&found), ["hash", "HashMap", "unhash"]);
        assert_eq!(found.chosen, 0);
        document.type_char(' ');
        assert!(!found.still_fit(&document));
    }

    #[test]
    fn accepting_replaces_the_word_and_adds_the_import() {
        let item = json!({
            "label": "HashMap",
            "textEdit": {
                // After an emoji, columns in UTF-16 are one ahead.
                "range": { "start": { "line": 1, "character": 3 },
                           "end": { "line": 1, "character": 6 } },
                "newText": "HashMap",
            },
            "additionalTextEdits": [{
                "range": { "start": { "line": 0, "character": 0 },
                           "end": { "line": 0, "character": 0 } },
                "newText": "use HashMap;\n",
            }],
        });
        let text = "\n⚡ has;\n";
        let emoji = text.replace('⚡', "🦀");
        let (mut document, found) = suggest(&emoji, 6, &json!([item]));
        document.type_char('h');
        let mut found = found.unwrap();
        found.refresh(&document);
        assert!(!found.already_typed(&document));
        found.accept(&mut document);
        assert_eq!(document.text(), "use HashMap;\n\n🦀 HashMap;\n");
        let head = document.primary().head;
        assert_eq!(document.slice(head..head + 1), ";");
        document.undo();
        assert_eq!(document.text(), "\n🦀 hash;\n", "one step");
    }

    #[test]
    fn snippets_become_plain_text_with_a_gap() {
        for (snippet, text, gap) in [
            ("color: $0;", "color: ;", 7..7),
            ("color: ${1:red};$0", "color: red;", 7..10),
            ("${2:b} ${1:a}", "b a", 2..3),
            ("${1:a ${2:é} c} d", "a é c d", 0..5),
            ("align: ${1|left,right|}", "align: left", 7..11),
            (r"\$a \} $TM_NAME|", "$a } |", 6..6),
            ("plain", "plain", 5..5),
            ("cost $ 5 }", "cost $ 5 }", 10..10),
            ("${1:cut", "cut", 0..3),
            ("${", "", 0..0),
            ("${1|a", "a", 0..1),
        ] {
            assert_eq!(read_snippet(snippet), (text.to_string(), gap), "{snippet}");
        }
    }

    #[test]
    fn accepting_a_snippet_selects_its_gap() {
        let item = json!({
            "label": "scripts", "insertTextFormat": 2,
            "insertText": "scripts {\n\t${1:name}\n}",
        });
        let text = "a\n    b\n    scr";
        let (mut document, found) = suggest(text, text.len(), &json!([item]));
        found.unwrap().accept(&mut document);
        let expected = "a\n    b\n    scripts {\n        name\n    }";
        assert_eq!(document.text(), expected);
        assert_eq!(document.slice(document.primary().range()), "name");
        document.type_char('x');
        assert!(document.text().contains("        x\n"));
        document.undo();
        document.undo();
        assert_eq!(document.text(), text);
    }

    #[test]
    fn nothing_useful_means_no_list() {
        assert!(suggest("has", 3, &Value::Null).1.is_none());
        assert!(suggest("has", 3, &json!([])).1.is_none());
        let wrong = json!([{ "label": "zebra" }, { "nonsense": 1 }]);
        assert!(suggest("has", 3, &wrong).1.is_none());
        let same = json!([{ "label": "has" }]);
        let (document, found) = suggest("has", 3, &same);
        assert!(found.unwrap().already_typed(&document));
    }
}
