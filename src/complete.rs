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
        let mut edits = vec![(main.clone(), item.text.clone())];
        edits.extend(
            item.extra
                .iter()
                .map(|(place, text)| (document.range_of(place), text.clone()))
                .filter(|(range, _)| !overlap(range, &main)),
        );
        document.complete(edits, end);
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
        let description = raw["labelDetails"]["description"].as_str();
        Some(Self {
            label: label.to_string(),
            detail: description.map_or_else(|| detail(raw), one_line),
            kind: kind(raw["kind"].as_u64().unwrap_or(0)),
            filter: text("filterText").unwrap_or(label).to_string(),
            sort: text("sortText").unwrap_or(label).to_string(),
            text: new_text.unwrap_or(label).replace("\r\n", "\n"),
            start,
            after,
            extra: extra_edits(raw, units),
            raw: raw.clone(),
        })
    }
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
