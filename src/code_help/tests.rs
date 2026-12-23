use std::{fs, sync::Arc, thread::sleep};

use super::*;
use crate::server::tests::Fake;

struct Files {
    root: PathBuf,
}

impl Files {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("raiju-help-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (file, text) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self { root }
    }

    fn rust(&self) -> Project {
        Project {
            tool: &TOOLS[0],
            folder: self.root.clone(),
        }
    }

    fn tab(&self, file: &str) -> Tab {
        Tab::new(Document::open(&self.root.join(file)).unwrap())
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn quiet_wake() -> Wake {
    Arc::new(|| {})
}

/// Code help talking to a pretend server.
fn pretend(project: &Files) -> (CodeHelp, Fake) {
    let (server, fake) = Fake::new();
    let mut help = CodeHelp::new(Vec::new(), quiet_wake());
    help.turn_on(project.rust());
    help.running.push(Running::new(project.rust(), server));
    (help, fake)
}

fn say(fake: &Fake, method: &str, params: Value) {
    let method = method.to_string();
    fake.say.send(Incoming::Notice { method, params }).unwrap();
}

fn report(fake: &Fake, path: &Path, problems: &[(u64, [u64; 4], &str, &str)]) {
    let list: Vec<Value> = problems
        .iter()
        .map(|(severity, at, source, message)| {
            json!({
                "range": {
                    "start": { "line": at[0], "character": at[1] },
                    "end": { "line": at[2], "character": at[3] },
                },
                "severity": severity, "source": source, "message": message,
            })
        })
        .collect();
    let params = json!({ "uri": to_uri(path), "diagnostics": list });
    say(fake, "textDocument/publishDiagnostics", params);
}

fn underlined(tab: &Tab) -> Vec<String> {
    let problems = &tab.document.problems;
    problems
        .iter()
        .map(|problem| tab.document.slice(problem.range.clone()))
        .collect()
}

const TOML: (&str, &str) = ("Cargo.toml", "");

#[test]
fn finds_the_project_of_a_file() {
    let project = Files::new(
        "find",
        &[
            TOML,
            ("src/main.rs", ""),
            ("part/Cargo.toml", ""),
            ("part/src/lib.rs", ""),
            ("notes.txt", ""),
        ],
    );
    let root = project.root.as_path();
    let mut help = CodeHelp::new(Vec::new(), quiet_wake());
    let part = root.join("part/src/lib.rs");
    assert!(help.project(Some(&part), Some(root)) == Some(project.rust()));
    help.files_changed();
    let alone = help.project(Some(&part), None).unwrap();
    assert_eq!(alone.folder, root.join("part"), "without a folder open");
    let notes = root.join("notes.txt");
    assert!(help.project(Some(&notes), Some(root)).is_none());
    assert!(help.project(None, Some(root)).is_none());

    // Python needs no special file. Go does.
    let python = help.project(Some(&root.join("a.py")), Some(root)).unwrap();
    assert_eq!((python.tool.language, &*python.folder), ("Python", root));
    assert!(help.project(Some(&root.join("a.go")), Some(root)).is_none());

    // C# projects are named after themselves. The outermost one is read as a whole.
    let code = root.join("app/Program.cs");
    assert!(help.project(Some(&code), Some(root)).is_none());
    fs::create_dir_all(root.join("app")).unwrap();
    fs::write(root.join("app/Shop.csproj"), "").unwrap();
    help.files_changed();
    let app = help.project(Some(&code), Some(root)).unwrap();
    assert_eq!((app.tool.language, &app.folder), ("C#", &root.join("app")));
    fs::write(root.join("Shop.sln"), "").unwrap();
    help.files_changed();
    assert_eq!(help.project(Some(&code), Some(root)).unwrap().folder, root);

    // A library file uses the server it was reached from, and otherwise none.
    let library = root.join("node_modules/x/index.d.ts");
    assert!(help.project(Some(&library), Some(root)).is_none());
    let from = help.project(Some(&root.join("a.ts")), Some(root)).unwrap();
    help.visit(&library, &from);
    assert!(help.project(Some(&library), Some(root)) == Some(from));
}

#[test]
fn choices_are_saved_and_older_sessions_still_load() {
    let old: Vec<SavedProject> = serde_json::from_str(r#"["C:/one"]"#).unwrap();
    let mut help = CodeHelp::new(old, quiet_wake());
    assert_eq!(help.allowed[0].tool.language, "Rust");
    help.turn_on(Project {
        tool: &TOOLS[2],
        folder: "C:/two".into(),
    });
    let saved = serde_json::to_string(&help.to_save()).unwrap();
    assert_eq!(saved, r#"[["Rust","C:/one"],["Python","C:/two"]]"#);
    let again = CodeHelp::new(serde_json::from_str(&saved).unwrap(), quiet_wake());
    assert!(again.allowed == help.allowed);
    let unknown = serde_json::from_str(r#"[["Klingon","C:/x"]]"#).unwrap();
    assert!(CodeHelp::new(unknown, quiet_wake()).allowed.is_empty());
}

#[test]
fn stays_off_until_allowed() {
    let project = Files::new("off", &[TOML, ("a.rs", "x")]);
    let mut help = CodeHelp::new(Vec::new(), quiet_wake());
    let mut tabs = vec![project.tab("a.rs")];
    help.update(&mut tabs, Some(&project.root));
    assert!(help.running.is_empty());
    assert_eq!(help.status(&project.rust()), Status::Off);
}

#[test]
fn sends_text_after_a_pause_and_closes_files() {
    let project = Files::new("send", &[TOML, ("a.rs", "one"), ("b.rs", "two")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs"), project.tab("b.rs")];
    let methods = |sent: &[Value]| -> Vec<String> {
        sent.iter()
            .map(|m| m["method"].as_str().unwrap().replace("textDocument/", ""))
            .collect()
    };

    assert_eq!(help.update(&mut tabs, folder), None);
    let sent = fake.heard();
    assert_eq!(methods(&sent), ["didOpen", "didOpen"]);
    assert_eq!(sent[0]["params"]["textDocument"]["text"], "one");

    tabs[0].document.type_char('x');
    assert!(
        help.update(&mut tabs, folder).is_some(),
        "asks to run again"
    );
    tabs[0].document.type_char('y');
    help.update(&mut tabs, folder);
    assert!(fake.heard().is_empty(), "waits while typing");
    sleep(PAUSE);
    assert_eq!(help.update(&mut tabs, folder), None);
    let sent = fake.heard();
    assert_eq!(methods(&sent), ["didChange"]);
    assert_eq!(sent[0]["params"]["contentChanges"][0]["text"], "xyone");
    assert_eq!(sent[0]["params"]["textDocument"]["version"], 2);
    help.update(&mut tabs, folder);
    assert!(fake.heard().is_empty(), "nothing to say twice");

    help.saved(&project.root.join("a.rs"));
    tabs.pop();
    help.update(&mut tabs, folder);
    assert_eq!(methods(&fake.heard()), ["didSave", "didClose"]);
    help.update(&mut [], folder);
    assert!(help.running.is_empty(), "stops with no Rust files open");
}

#[test]
fn problems_follow_the_text() {
    let text = "fn a() {\n    é⚡ bad;\n}\n";
    let project = Files::new("follow", &[TOML, ("a.rs", text)]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs")];
    let path = project.root.join("a.rs");
    help.update(&mut tabs, folder);
    let bad = (1, [1, 7, 1, 10], "rustc", "no such thing");
    report(&fake, &path, &[bad, (4, [0, 0, 0, 2], "", "a hint")]);
    help.update(&mut tabs, folder);
    assert_eq!(underlined(&tabs[0]), ["bad"], "and hints are left out");

    // New lines above, and typing right before and after it.
    tabs[0].document.go_to(0, 0);
    tabs[0].document.paste("// one\n// two\n");
    assert_eq!(underlined(&tabs[0]), ["bad"]);
    let range = tabs[0].document.problems[0].range.clone();
    tabs[0].document.select(range.end, range.end);
    tabs[0].document.paste(" + 1");
    tabs[0].document.select(range.start, range.start);
    tabs[0].document.paste("1 + ");
    assert_eq!(underlined(&tabs[0]), ["bad"]);

    // A report that repeats the old place must not move it back.
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    sleep(PAUSE);
    report(&fake, &path, &[bad]);
    help.update(&mut tabs, folder);
    assert_eq!(underlined(&tabs[0]), ["bad"]);

    while tabs[0].document.is_dirty() {
        tabs[0].document.undo();
    }
    assert_eq!(underlined(&tabs[0]), ["bad"]);
    tabs[0].document.select_all();
    tabs[0].document.backspace();
    let range = &tabs[0].document.problems[0].range;
    assert!(range.end <= 1, "{range:?}");

    report(&fake, &path, &[]);
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    assert!(tabs[0].document.problems.is_empty());
}

#[test]
fn problems_return_after_reloading() {
    let project = Files::new("reload", &[TOML, ("a.rs", "bad")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs")];
    help.update(&mut tabs, folder);
    let path = project.root.join("a.rs");
    report(&fake, &path, &[(1, [0, 0, 0, 3], "", "wrong")]);
    help.update(&mut tabs, folder);
    tabs[0].document.reload().unwrap();
    assert!(tabs[0].document.problems.is_empty());
    help.update(&mut tabs, folder);
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    assert_eq!(underlined(&tabs[0]), ["bad"]);
}

#[test]
fn next_problem_visits_errors_in_every_file() {
    let project = Files::new("next", &[TOML, ("a.rs", "one two"), ("b.rs", "x")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let (a, b) = (project.root.join("a.rs"), project.root.join("b.rs"));
    let mut tabs = vec![project.tab("a.rs")];
    help.update(&mut tabs, folder);
    say(
        &fake,
        "experimental/serverStatus",
        json!({ "quiescent": true }),
    );
    report(
        &fake,
        &a,
        &[(1, [0, 4, 0, 7], "", "e"), (2, [0, 0, 0, 3], "", "w")],
    );
    report(&fake, &b, &[(1, [0, 0, 0, 1], "", "e")]);
    help.update(&mut tabs, folder);
    let status = Status::Ready {
        errors: 2,
        warnings: 1,
    };
    assert_eq!(help.status(&project.rust()), status);

    let next = |help: &CodeHelp, tabs: &[Tab]| {
        let (path, place) = help.next_problem(&project.rust(), &tabs[0].document)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some((name, place.column))
    };
    assert_eq!(next(&help, &tabs), Some(("a.rs".into(), 4)), "error first");
    tabs[0].document.go_to(0, 4);
    assert_eq!(next(&help, &tabs), Some(("b.rs".into(), 0)), "other files");
    report(&fake, &b, &[]);
    help.update(&mut tabs, folder);
    assert_eq!(next(&help, &tabs), Some(("a.rs".into(), 4)), "back around");
    report(&fake, &a, &[(2, [0, 0, 0, 3], "", "w")]);
    help.update(&mut tabs, folder);
    assert_eq!(next(&help, &tabs), Some(("a.rs".into(), 0)), "warnings");
}

#[test]
fn one_mistake_found_twice_counts_once() {
    let project = Files::new("twice", &[TOML, ("a.rs", "one two")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs")];
    let path = project.root.join("a.rs");
    report(
        &fake,
        &path,
        &[
            (1, [0, 0, 0, 3], "rustc", "mismatched types"),
            (1, [0, 0, 0, 3], "rust-analyzer", "expected u32"),
            (1, [0, 4, 0, 7], "rustc", "something else"),
        ],
    );
    help.update(&mut tabs, folder);
    let messages = tabs[0].document.problems.iter().map(|p| &p.message);
    let messages: Vec<&String> = messages.collect();
    assert_eq!(messages, ["expected u32", "something else"]);
}

#[test]
fn a_stopped_server_says_why_and_clears_up() {
    let project = Files::new("stop", &[TOML, ("a.rs", "bad")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs")];
    help.update(&mut tabs, folder);
    let path = project.root.join("a.rs");
    report(&fake, &path, &[(1, [0, 0, 0, 3], "", "wrong")]);
    help.update(&mut tabs, folder);
    for reason in ["the reason", "a consequence"] {
        fake.say.send(Incoming::Stopped(reason.into())).unwrap();
    }
    help.update(&mut tabs, folder);
    let failed = Status::Failed("the reason".into());
    assert_eq!(help.status(&project.rust()), failed);
    assert!(tabs[0].document.problems.is_empty());
    assert_eq!(help.running.len(), 1, "doesn't restart by itself");

    help.turn_off(&project.rust());
    help.update(&mut tabs, folder);
    assert!(help.running.is_empty());
}

#[test]
fn questions_go_out_with_the_newest_text_and_answers_come_back() {
    let project = Files::new("ask", &[TOML, ("a.rs", "\u{1f980} name")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs")];
    help.update(&mut tabs, folder);
    let rust = project.rust();
    let asked = help.ask(&rust, &tabs[0].document, 2, Question::Definition);
    assert!(asked.is_none(), "it isn't ready yet");

    let ready = Incoming::Ready {
        units: Units::Utf16,
        triggers: vec![".".into(), " ".into()],
        wants_asking: false,
        formats: false,
    };
    fake.say.send(ready).unwrap();
    say(
        &fake,
        "experimental/serverStatus",
        json!({ "quiescent": true }),
    );
    help.update(&mut tabs, folder);
    assert!(help.is_trigger(&rust, '.') && !help.is_trigger(&rust, ' '));
    fake.heard();

    tabs[0].document.type_char('x');
    let ticket = help.ask(&rust, &tabs[0].document, 3, Question::Definition);
    let heard = fake.heard();
    assert_eq!(
        heard[0]["params"]["contentChanges"][0]["text"],
        "x\u{1f980} name"
    );
    assert_eq!(heard[1]["method"], "textDocument/definition");
    assert_eq!(heard[1]["params"]["position"]["character"], 4, "in UTF-16");

    let range = json!({
        "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 8 },
    });
    let place = json!({ "uri": to_uri(&project.root.join("a.rs")), "range": range });
    let id = heard[1]["id"].as_u64().unwrap();
    let value = Some(json!([place, place]));
    fake.say
        .send(Incoming::Answer {
            id,
            value,
            error: None,
        })
        .unwrap();
    help.update(&mut tabs, folder);
    let answers = help.take_answers();
    assert_eq!(Some(answers[0].ticket), ticket);
    let found = places(&answers[0]);
    assert_eq!(found.len(), 1, "the same place twice counts once");
    let range = tabs[0].document.range_of(&found[0].1);
    assert_eq!(tabs[0].document.slice(range), "name");
}

#[test]
fn some_servers_report_problems_only_when_asked() {
    let project = Files::new("pull", &[TOML, ("a.rs", "one"), ("b.rs", "two")]);
    let (mut help, fake) = pretend(&project);
    let folder = Some(project.root.as_path());
    let mut tabs = vec![project.tab("a.rs"), project.tab("b.rs")];
    let ready = Incoming::Ready {
        units: Units::Utf16,
        triggers: Vec::new(),
        wants_asking: true,
        formats: false,
    };
    fake.say.send(ready).unwrap();
    let asked = |fake: &Fake| -> Vec<(u64, String)> {
        let heard = fake.heard();
        heard
            .iter()
            .filter(|message| message["method"] == "textDocument/diagnostic")
            .map(|message| {
                let uri = message["params"]["textDocument"]["uri"].as_str().unwrap();
                let name = uri.rsplit('/').next().unwrap();
                (message["id"].as_u64().unwrap(), name.to_string())
            })
            .collect()
    };
    let answer = |id: u64, list: Value| {
        let value = Some(json!({ "kind": "full", "items": list }));
        fake.say
            .send(Incoming::Answer {
                id,
                value,
                error: None,
            })
            .unwrap();
    };
    let wrong = json!([{ "message": "no", "range": {
        "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 },
    }}]);
    // Opening the second file can change what is wrong in the first.
    for _ in 0..3 {
        help.update(&mut tabs, folder);
        for (id, name) in asked(&fake) {
            let list = if name == "a.rs" {
                wrong.clone()
            } else {
                json!([])
            };
            answer(id, list);
        }
    }
    help.update(&mut tabs, folder);
    assert_eq!(underlined(&tabs[0]), ["one"]);
    assert_eq!(asked(&fake), [], "nothing changed, so it doesn't ask again");
    help.files_changed();
    help.update(&mut tabs, folder);
    let again = asked(&fake);
    assert_eq!(again.len(), 2, "other files may have changed");
    answer(again[0].0, wrong);
    answer(again[1].0, json!([]));
    help.update(&mut tabs, folder);

    // A change in one file checks both again. An answer about older text is ignored.
    tabs[1].document.type_char('x');
    help.update(&mut tabs, folder);
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    help.update(&mut tabs, folder);
    let again = asked(&fake);
    assert_eq!(again.len(), 2, "{again:?}");
    let first = again.iter().find(|(_, name)| name == "a.rs").unwrap().0;
    tabs[0].document.type_char('y');
    help.update(&mut tabs, folder);
    sleep(PAUSE);
    help.update(&mut tabs, folder);
    answer(first, json!([]));
    help.update(&mut tabs, folder);
    assert_eq!(underlined(&tabs[0]), ["one"]);
    assert_eq!(asked(&fake).len(), 1);

    tabs.remove(0);
    help.update(&mut tabs, folder);
    assert!(
        help.running[0]
            .reports
            .keys()
            .all(|name| !name.ends_with("a.rs"))
    );
}

/// Uses the real rust-analyzer, so it only runs where that is installed.
#[test]
#[ignore = "slow: starts the real rust-analyzer. Run with: cargo test -- --ignored"]
fn real_rust_analyzer_finds_and_clears_errors() {
    let toml = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let main = "fn main() {\n    let number: u32 = 5;\n    println!(\"{number}\");\n}\n";
    let project = Files::new("real", &[("Cargo.toml", toml), ("src/main.rs", main)]);
    let folder = Some(project.root.as_path());
    let mut help = CodeHelp::new(Vec::new(), quiet_wake());
    help.turn_on(project.rust());
    let mut tabs = vec![project.tab("src/main.rs")];
    let started = Instant::now();
    let wait = |what: &str,
                help: &mut CodeHelp,
                tabs: &mut [Tab],
                done: &dyn Fn(&CodeHelp, &Tab) -> bool| {
        let asked = Instant::now();
        loop {
            help.update(tabs, folder);
            if done(help, &tabs[0]) {
                println!("{what}: {:?}", asked.elapsed());
                return;
            }
            let status = help.status(&project.rust());
            assert!(
                asked.elapsed() < Duration::from_secs(90),
                "{what}: {status:?} {:?}",
                tabs[0].document.problems
            );
            sleep(Duration::from_millis(20));
        }
    };
    let clean = Status::Ready {
        errors: 0,
        warnings: 0,
    };
    let is_clean = |help: &CodeHelp, _: &Tab| help.status(&project.rust()) == clean;
    wait("ready", &mut help, &mut tabs, &is_clean);

    // Broken while typing, without saving.
    let at = tabs[0].document.offset(1, 22);
    tabs[0].document.select(at, at + 1);
    tabs[0].document.paste("\"⚡\" + ");
    wait("error while typing", &mut help, &mut tabs, &|_, tab| {
        tab.document.problems.iter().any(|problem| problem.error)
    });
    println!(
        "  {:?}: {:?}",
        underlined(&tabs[0]),
        tabs[0].document.problems
    );
    tabs[0].document.undo();
    wait("fixed while typing", &mut help, &mut tabs, &is_clean);

    // A mistake that only the full check after saving finds.
    let path = project.root.join("src/main.rs");
    let end = tabs[0].document.offset(2, 0);
    tabs[0].document.select(end, end);
    tabs[0]
        .document
        .paste("    let s = String::new(); drop(s); println!(\"é {s}\");\n");
    tabs[0].document.save_as(&path).unwrap();
    help.saved(&path);
    wait("error after saving", &mut help, &mut tabs, &|_, tab| {
        tab.document
            .problems
            .iter()
            .any(|problem| problem.from_save && problem.error)
    });
    println!(
        "  {:?}: {:?}",
        underlined(&tabs[0]),
        tabs[0].document.problems
    );
    println!("total {:?}", started.elapsed());
}
