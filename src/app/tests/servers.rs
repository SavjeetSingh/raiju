//! The languages for the web and for settings files, each with its real server.

use super::*;

struct Try {
    /// The file to open, and its text. `WRONG` in it is a mistake, unless there is none.
    file: (&'static str, &'static str),
    others: &'static [(&'static str, &'static str)],
    /// What to replace the mistake with.
    right: Option<&'static str>,
    /// Typed where `|` is in the text.
    typed: &'static str,
    /// The suggestion to take, and what the text then has in it.
    label: &'static str,
    result: &'static str,
    /// A name to point at, and what that shows.
    hover: Option<(&'static str, &'static str)>,
}

fn try_server(it: &Try) {
    let (name, text) = it.file;
    let clean = text.replace('|', "");
    let mut files = vec![(name, clean.as_str())];
    files.extend(it.others);
    let mut d = Driver::new(&format!("server-{name}"), &files);
    d.app.sidebar = None;
    d.open(name);
    d.app.toggle_code_help();
    d.wait("ready", &|d| {
        let status = d.status();
        assert!(!matches!(status, Status::Failed(_)), "{status:?}");
        matches!(status, Status::Ready { .. })
    });
    let mut at = text.find('|').unwrap();
    if let Some(right) = it.right {
        d.wait("mistake found", &|d| !d.underlined().is_empty());
        println!("  {:?}", d.app.tabs[0].document.problems);
        let wrong = d.text().find("WRONG").unwrap();
        d.app.tabs[0].document.select(wrong, wrong + 5);
        d.type_text(right);
        d.wait("mistake cleared", &|d| d.underlined().is_empty());
        if at > wrong {
            at = at + right.len() - 5;
        }
    }
    if let Some((word, shown)) = it.hover {
        d.point_at(word);
        d.wait("hover", &|d| d.drawn.contains(shown));
    }
    d.app.tabs[0].document.select(at, at);
    d.type_text(it.typed);
    d.wait("suggestion", &|d| {
        let list = d.app.suggestions.as_ref();
        list.and_then(|list| list.chosen_item())
            .is_some_and(|item| item.label == it.label)
    });
    d.settle();
    d.key(Modifiers::NONE, Key::Enter);
    assert!(d.text().contains(it.result), "{}", d.text());
}

#[test]
#[ignore = "slow: needs vscode-langservers-extracted. Run with: cargo test -- --ignored"]
fn real_css_server() {
    try_server(&Try {
        file: (
            "a.css",
            "a {\n  top: 0;\n  |\n}\nb {\n  color: red;\n  WRONG\n}\n",
        ),
        others: &[],
        right: Some("top: 0;"),
        typed: "backg",
        label: "background-color",
        result: "  background-color: ;\n}",
        hover: Some(("color", "color of an element")),
    });
}

#[test]
#[ignore = "slow: needs vscode-langservers-extracted. Run with: cargo test -- --ignored"]
fn real_html_server() {
    try_server(&Try {
        file: (
            "a.html",
            "<!DOCTYPE html>\n<body>\n  |\n  <section></section>\n</body>\n",
        ),
        others: &[],
        right: None,
        typed: "<butt",
        label: "button",
        result: "  <button\n",
        hover: Some(("section", "generic section")),
    });
}

/// Knows what goes in `package.json`, from the list that the server fetches.
#[test]
#[ignore = "slow: needs vscode-langservers-extracted. Run with: cargo test -- --ignored"]
fn real_json_server() {
    try_server(&Try {
        file: (
            "package.json",
            "{\n  \"name\": \"demo\",\n  \"private\": WRONG|\n}\n",
        ),
        others: &[],
        right: Some("true"),
        typed: ", \"homep",
        label: "homepage",
        result: "\"homepage\": ",
        hover: None,
    });
}

#[test]
#[ignore = "slow: needs yaml-language-server. Run with: cargo test -- --ignored"]
fn real_yaml_server() {
    try_server(&Try {
        file: (
            ".github/workflows/a.yml",
            "on: push\njobs:\n  one:\n    runs-on: ubuntu-latest\n    steps:\n      - run: \
             ls\n        WRONG: bash\n|\n",
        ),
        others: &[],
        right: Some("shell"),
        typed: "nam",
        label: "name",
        result: "\nname: ",
        hover: None,
    });
}

#[test]
#[ignore = "slow: needs intelephense. Run with: cargo test -- --ignored"]
fn real_php_server() {
    try_server(&Try {
        file: (
            "main.php",
            "<?php\n$s = new Square(4);\n|\necho $s->area();\necho WRONG;\n",
        ),
        others: &[(
            "shapes.php",
            "<?php\n/** A shape with equal sides. */\nclass Square {\n  public function \
             __construct(public int $side) {}\n  public function area(): int { return \
             $this->side; }\n}\n",
        )],
        right: Some("1"),
        typed: "$s->ar",
        label: "area",
        result: "$s->area",
        hover: Some(("Square", "equal sides")),
    });
}

#[test]
#[ignore = "slow: needs bash-language-server. Run with: cargo test -- --ignored"]
fn real_shell_server() {
    try_server(&Try {
        file: (
            "a.sh",
            "greet_everyone() {\n  echo hi\n}\n|\ngreet_everyone\n",
        ),
        others: &[],
        right: None,
        typed: "greet_e",
        label: "greet_everyone",
        result: "}\ngreet_everyone\n",
        hover: Some(("greet_everyone", "greet_everyone")),
    });
}
