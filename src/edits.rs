//! Reads the changes that a language server wants to make. A list that can't be read in
//! full is refused, because half a change breaks code.

use std::path::PathBuf;

use serde_json::Value;

use crate::{
    code_help::place,
    document::{Place, Units},
    server::from_uri,
};

/// New text for places in one file. The places describe the text before any change.
pub type Edits = Vec<(Place, String)>;

#[derive(Debug, PartialEq)]
pub struct FileEdits {
    pub path: PathBuf,
    pub edits: Edits,
}

pub fn read_list(list: &Value, units: Units) -> Option<Edits> {
    list.as_array()?
        .iter()
        .map(|edit| {
            let text = edit["newText"].as_str()?.replace("\r\n", "\n");
            Some((place(&edit["range"], units)?, text))
        })
        .collect()
}

/// Changes to any number of files, or why Raiju can't make them.
pub fn read_files(change: &Value, units: Units) -> Result<Vec<FileEdits>, String> {
    let file = |address: &Value, list: &Value| {
        let path = address.as_str().and_then(from_uri);
        path.zip(read_list(list, units))
            .map(|(path, edits)| FileEdits { path, edits })
            .ok_or_else(|| "The answer had a change that Raiju can't read".to_string())
    };
    // Servers can write it in two ways. The first one is newer.
    let mut files = if let Some(list) = change["documentChanges"].as_array() {
        list.iter()
            .map(|one| match one["kind"].as_str() {
                Some(kind) => Err(format!(
                    "This would {kind} a file, which Raiju can't do yet"
                )),
                None => file(&one["textDocument"]["uri"], &one["edits"]),
            })
            .collect::<Result<Vec<_>, _>>()?
    } else if let Some(map) = change["changes"].as_object() {
        map.iter()
            .map(|(address, list)| file(&Value::from(address.as_str()), list))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    files.retain(|file| !file.edits.is_empty());
    files.sort_by(|a, b| a.path.cmp(&b.path));
    // The second part would describe the text after the first.
    if files.windows(2).any(|pair| pair[0].path == pair[1].path) {
        return Err("The answer changes one file twice".into());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn edit(line: u64, text: &str) -> Value {
        json!({ "newText": text, "range": {
            "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 2 },
        }})
    }

    #[test]
    fn both_ways_of_writing_changes_are_read() {
        let old = json!({ "changes": { "file:///C:/a.rs": [edit(1, "x\r\ny")] } });
        let new = json!({ "documentChanges": [{
            "textDocument": { "uri": "file:///C:/a.rs", "version": 3 },
            "edits": [edit(1, "x\r\ny")],
        }]});
        let files = read_files(&old, Units::Characters).unwrap();
        assert_eq!(files[0].edits[0].1, "x\ny");
        assert_eq!(files[0].edits[0].0.line, 1);
        assert_eq!(Ok(files), read_files(&new, Units::Characters));
        assert_eq!(read_files(&Value::Null, Units::Characters), Ok(Vec::new()));
    }

    #[test]
    fn changes_that_cannot_be_read_in_full_are_refused() {
        let broken =
            json!({ "changes": { "file:///C:/a.rs": [edit(1, "x"), { "newText": "y" }] } });
        assert!(read_files(&broken, Units::Characters).is_err());
        let address = json!({ "changes": { "untitled:1": [edit(1, "x")] } });
        assert!(read_files(&address, Units::Characters).is_err());
        let moves =
            json!({ "documentChanges": [{ "kind": "rename", "oldUri": "", "newUri": "" }] });
        let reason = read_files(&moves, Units::Characters).unwrap_err();
        assert!(reason.contains("rename a file"), "{reason}");
        let part = json!({ "textDocument": { "uri": "file:///C:/a.rs" }, "edits": [edit(1, "x")] });
        let twice = json!({ "documentChanges": [part, part] });
        assert!(read_files(&twice, Units::Characters).is_err());
    }
}
