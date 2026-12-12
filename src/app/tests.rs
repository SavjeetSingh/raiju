//! Drives the whole app with real key presses and clicks, without opening a window.

use eframe::egui::{Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

use super::*;

struct Driver {
    ctx: Context,
    app: App,
    folder: PathBuf,
    clipboard: String,
    /// All text drawn in the last frame.
    drawn: String,
    shapes: Vec<egui::Shape>,
}

const CTRL: Modifiers = Modifiers::COMMAND;
const SIZE: egui::Vec2 = vec2(1000.0, 700.0);

impl Driver {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let folder = std::env::temp_dir().join(format!("raiju-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join(".git")).unwrap();
        for (file, text) in files {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let ctx = Context::default();
        let app = App::new(&ctx, Session::default(), vec![folder.clone()]);
        let mut driver = Self {
            ctx,
            app,
            folder,
            clipboard: String::new(),
            drawn: String::new(),
            shapes: Vec::new(),
        };
        driver.app.recycle = |path| {
            let gone = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
            gone.map_err(|error| error.to_string())
        };
        driver.settle();
        driver
    }

    /// For slow, real programs.
    fn wait(&mut self, what: &str, done: &dyn Fn(&mut Driver) -> bool) {
        let began = std::time::Instant::now();
        while !done(self) {
            let tab = self.app.tab().map(|tab| &tab.document);
            let seen = tab.map(|document| (document.text(), &document.problems));
            let seen = (&self.app.message, seen, &self.drawn);
            assert!(began.elapsed().as_secs() < 60, "{what}: {seen:?}");
            self.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        println!("{what}: {:?}", began.elapsed());
    }

    fn status(&mut self) -> Status {
        let project = self.app.project().unwrap();
        self.app.code_help.status(&project)
    }

    /// The text under each problem in the active file.
    fn underlined(&self) -> Vec<String> {
        let document = &self.app.tab().unwrap().document;
        let problems = document.problems.iter();
        problems.map(|p| document.slice(p.range.clone())).collect()
    }

    /// Puts the cursor inside the last `word` in the active file.
    fn place_cursor(&mut self, word: &str) {
        let text = self.text();
        let at = text[..text.rfind(word).unwrap()].chars().count() + 1;
        let active = self.app.active;
        self.app.tabs[active].document.select(at, at);
    }

    fn point_at(&mut self, word: &str) {
        self.place_cursor(word);
        let document = &self.app.tab().unwrap().document;
        let (line, column) = document.position(document.primary().head);
        let font = egui::FontId::monospace(self.app.size);
        let (letter, row) = self.ctx.fonts_mut(|f| {
            let row = (f.row_height(&font) * 1.3).round();
            (f.glyph_width(&font, '0'), row)
        });
        let x = (6.0 + column as f32 + 0.5) * letter;
        self.step(vec![Event::PointerMoved(pos2(
            x,
            34.0 + (line as f32 + 0.5) * row,
        ))]);
    }

    fn right_click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.step(vec![Event::PointerMoved(at)]);
        self.step(vec![button(true)]);
        self.step(vec![button(false)]);
        self.step(vec![]);
    }

    fn replace_name(&mut self, name: &str) {
        self.step(vec![]);
        self.key(CTRL, Key::A);
        self.type_text(name);
        self.key(Modifiers::NONE, Key::Enter);
        self.step(vec![]);
    }

    fn step(&mut self, mut events: Vec<Event>) {
        let modifiers = events.iter().rev().find_map(|event| match event {
            Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        });
        events.insert(0, Event::ModifiersChanged(modifiers.unwrap_or_default()));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            events,
            focused: true,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| self.app.frame(ui));
        output.textures_delta.clear();
        self.drawn.clear();
        for shape in &output.shapes {
            collect_text(&shape.shape, &mut self.drawn);
        }
        self.shapes = output.shapes.into_iter().map(|one| one.shape).collect();
        for command in output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.clipboard = text;
            }
        }
    }

    /// Runs frames until background work has been picked up.
    fn settle(&mut self) {
        for _ in 0..20 {
            self.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.step(vec![event(true)]);
        self.step(vec![event(false)]);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.step(vec![Event::Text(c.into())]);
        }
    }

    fn click(&mut self, at: Pos2, modifiers: Modifiers) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.step(vec![Event::PointerMoved(at)]);
        self.step(vec![button(true)]);
        self.step(vec![button(false)]);
    }

    fn open(&mut self, file: &str) {
        let path = self.folder.join(file);
        assert!(self.app.open_file(&path), "{:?}", self.app.message);
        self.step(vec![]);
        self.step(vec![]);
    }

    fn text(&self) -> String {
        self.app.tab().unwrap().document.text()
    }

    fn cursor(&self) -> (usize, usize) {
        let document = &self.app.tab().unwrap().document;
        document.position(document.primary().head)
    }

    fn on_disk(&self, file: &str) -> String {
        fs::read_to_string(self.folder.join(file)).unwrap()
    }
}

fn collect_text(shape: &egui::Shape, text: &mut String) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect_text(shape, text)),
        egui::Shape::Text(shape) => {
            text.push_str(shape.galley.text());
            text.push('\n');
        }
        _ => {}
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn type_undo_and_save() {
    let mut d = Driver::new("type", &[("a.rs", "\nend")]);
    d.open("a.rs");
    d.type_text("fn x() {");
    d.key(Modifiers::NONE, Key::Enter);
    d.type_text("y");
    assert_eq!(d.text(), "fn x() {\n    y\n}\nend");
    d.key(CTRL, Key::Z);
    d.key(CTRL, Key::Y);
    assert_eq!(
        d.on_disk("a.rs"),
        "\nend",
        "nothing is written before saving"
    );
    d.key(CTRL, Key::S);
    assert_eq!(d.on_disk("a.rs"), "fn x() {\n    y\n}\nend");
    assert!(!d.app.tab().unwrap().document.is_dirty());
}

#[test]
fn find_a_file_from_the_keyboard() {
    let files = [("src/main.rs", "one"), ("src/other.rs", "two")];
    let mut d = Driver::new("picker", &files);
    d.key(CTRL, Key::P);
    d.step(vec![]);
    d.type_text("oth");
    d.key(Modifiers::NONE, Key::Enter);
    d.step(vec![]);
    assert_eq!(d.text(), "two");
    d.type_text("x");
    assert_eq!(
        d.text(),
        "xtwo",
        "typing goes to the file after the list closes"
    );
}

#[test]
fn commands_and_line_numbers_from_the_same_list() {
    let mut d = Driver::new("commands", &[("a.txt", "a\nb\nc\nd")]);
    d.open("a.txt");
    d.key(CTRL, Key::G);
    d.step(vec![]);
    d.type_text("3");
    assert_eq!(d.app.picker.as_ref().unwrap().query, ":3");
    d.key(Modifiers::NONE, Key::Enter);
    assert_eq!(d.cursor(), (2, 0));
    d.key(CTRL.plus(Modifiers::SHIFT), Key::P);
    d.step(vec![]);
    d.type_text("duplicate");
    d.key(Modifiers::NONE, Key::Enter);
    assert_eq!(d.text(), "a\nb\nc\nc\nd");
}

#[test]
fn find_and_replace() {
    let mut d = Driver::new("find", &[("a.txt", "cat dog Cat dog cat")]);
    d.open("a.txt");
    d.key(CTRL, Key::H);
    d.step(vec![]);
    d.type_text("cat");
    d.step(vec![]);
    assert_eq!(d.app.matches.ranges, [0..3, 8..11, 16..19]);
    assert_eq!(d.app.matches.current, Some(0));
    d.key(Modifiers::NONE, Key::Enter);
    d.step(vec![]);
    assert_eq!(d.app.matches.current, Some(1));
    d.app.find.as_mut().unwrap().replacement = "cow".into();
    d.app.replace(false);
    assert_eq!(d.text(), "cat dog cow dog cat");
    d.app.replace(true);
    assert_eq!(d.text(), "cow dog cow dog cow");
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert!(d.app.find.is_none());
    d.key(CTRL, Key::Z);
    assert_eq!(
        d.text(),
        "cat dog cow dog cat",
        "replace all is one undo step"
    );
}

#[test]
fn regex_replacement_uses_groups() {
    let mut d = Driver::new("regex", &[("a.txt", "x=1 y=2")]);
    d.open("a.txt");
    d.key(CTRL, Key::H);
    let find = d.app.find.as_mut().unwrap();
    find.query = r"(\w)=(\d)".into();
    find.replacement = "$2=$1".into();
    find.options.regex = true;
    d.app.replace(true);
    assert_eq!(d.text(), "1=x 2=y");
}

#[test]
fn search_all_files_and_open_a_result() {
    let files = [("a.txt", "x\ny needle"), ("b/c.txt", "needle")];
    let mut d = Driver::new("search", &files);
    d.key(CTRL.plus(Modifiers::SHIFT), Key::F);
    d.step(vec![]);
    d.type_text("needle");
    d.settle();
    let search = d.app.search.search.as_ref().unwrap();
    assert_eq!(search.found.len(), 2);
    let place = (search.found[0].path.clone(), search.found[0].line);
    d.app.open_at(&place.0, place.1, 2, 6);
    assert_eq!(d.cursor(), (1, 8));
}

#[test]
fn go_to_definition_and_back() {
    let files = [
        ("a.rs", "fn go() {}\nfn main() { go(); far() }"),
        ("b.rs", "\npub fn far() {}"),
    ];
    let mut d = Driver::new("definition", &files);
    d.open("a.rs");
    d.app.go_to(1, 13, 0);
    d.key(Modifiers::NONE, Key::F12);
    assert_eq!(d.cursor(), (0, 3));
    d.app.go_to(1, 19, 0);
    d.key(Modifiers::NONE, Key::F12);
    d.settle();
    assert_eq!(d.app.tab().unwrap().title(), "b.rs");
    assert_eq!(d.cursor().0, 1);
    d.key(Modifiers::ALT, Key::ArrowLeft);
    assert_eq!(d.app.tab().unwrap().title(), "a.rs");
    assert_eq!(d.cursor(), (1, 19));
}

#[test]
fn closing_unsaved_work_asks_first() {
    let mut d = Driver::new("close", &[("a.txt", "a"), ("b.txt", "b")]);
    d.open("a.txt");
    d.open("b.txt");
    d.type_text("new ");
    d.key(CTRL, Key::W);
    assert!(d.app.question == Some(Question::CloseTab(1)));
    d.type_text("z");
    assert_eq!(d.text(), "new b", "typing is blocked while asking");
    d.app.answer(Answer::Cancel);
    assert_eq!(d.app.tabs.len(), 2);
    d.key(CTRL, Key::W);
    d.app.answer(Answer::Save);
    assert_eq!(d.on_disk("b.txt"), "new b");
    assert_eq!(d.app.tabs.len(), 1);
    d.key(CTRL.plus(Modifiers::SHIFT), Key::T);
    assert_eq!(d.text(), "new b");
}

#[test]
fn tapping_the_cross_closes_a_tab_though_the_finger_is_gone() {
    let mut d = Driver::new("tap", &[("a.txt", "a")]);
    d.app.sidebar = None;
    d.open("a.txt");
    d.type_text("new ");
    let title = d.app.tab().unwrap().title();
    let font = egui::FontId::proportional(13.0);
    let width = d
        .ctx
        .fonts_mut(|f| f.layout_no_wrap(title, font, egui::Color32::WHITE).size().x);
    let at = pos2(width + 48.0 - 17.0, 17.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    d.step(vec![Event::PointerMoved(at)]);
    d.step(vec![button(true)]);
    d.step(vec![button(false), Event::PointerGone]);
    assert!(d.app.question == Some(Question::CloseTab(0)));
}

#[test]
fn copy_cut_and_paste() {
    let mut d = Driver::new("clipboard", &[("a.txt", "one\ntwo\n")]);
    d.open("a.txt");
    d.step(vec![Event::Copy]);
    assert_eq!(
        d.clipboard, "one\n",
        "with nothing selected, copies the line"
    );
    d.key(CTRL.plus(Modifiers::SHIFT), Key::ArrowRight);
    d.step(vec![Event::Cut]);
    assert_eq!(
        (d.clipboard.as_str(), d.text().as_str()),
        ("one", "\ntwo\n")
    );
    d.key(CTRL, Key::End);
    d.step(vec![Event::Paste("x\r\ny".into())]);
    assert_eq!(d.text(), "\ntwo\nx\ny");
}

#[test]
fn never_overwrites_changes_from_another_program() {
    let mut d = Driver::new("conflict", &[("a.txt", "a")]);
    d.open("a.txt");
    d.type_text("mine ");
    fs::write(d.folder.join("a.txt"), "theirs!").unwrap();
    d.key(CTRL, Key::S);
    assert!(d.app.question == Some(Question::Conflict(0)));
    assert_eq!(d.on_disk("a.txt"), "theirs!");
    d.app.answer(Answer::Discard);
    assert_eq!(d.text(), "theirs!");
}

#[test]
fn clicking_places_cursors_even_after_tabs() {
    let mut d = Driver::new("click", &[("a.txt", "\tab\n\tab\n")]);
    d.app.sidebar = None;
    d.open("a.txt");
    let font = egui::FontId::monospace(d.app.size);
    let (letter, row) = d.ctx.fonts_mut(|f| {
        (
            f.glyph_width(&font, '0'),
            (f.row_height(&font) * 1.3).round(),
        )
    });
    // The line numbers take 6 letters and a tab takes 4, so this is just after "a".
    let at = |line: f32| pos2((6.0 + 4.0 + 1.0) * letter + 1.0, 34.0 + (line + 0.5) * row);
    d.click(at(0.0), Modifiers::NONE);
    assert_eq!(d.cursor(), (0, 2));
    d.click(at(1.0), Modifiers::ALT);
    d.type_text("-");
    assert_eq!(d.text(), "\ta-b\n\ta-b\n");
}

#[test]
fn text_boxes_keep_their_own_editing_keys() {
    let mut d = Driver::new("focus", &[("a.txt", "hello")]);
    d.open("a.txt");
    d.type_text("x");
    d.key(CTRL, Key::F);
    d.step(vec![]);
    d.type_text("zz");
    d.key(CTRL, Key::Z);
    d.key(CTRL, Key::D);
    assert_eq!(
        d.text(),
        "xhello",
        "undo in the search box leaves the file alone"
    );
}

#[test]
fn huge_files_and_long_lines_stay_fast() {
    let big = "let value = compute(1, \"two\"); // note\n".repeat(300_000);
    let long = format!("{}\n", "var a=1;".repeat(250_000));
    let mut d = Driver::new("huge", &[("big.rs", &big), ("long.js", &long)]);
    for (file, last_line) in [("big.rs", 300_000), ("long.js", 1)] {
        d.open(file);
        d.key(CTRL, Key::End);
        d.settle();
        assert_eq!(d.cursor().0, last_line);
        d.key(Modifiers::NONE, Key::ArrowUp);
        d.key(Modifiers::NONE, Key::End);
        let start = std::time::Instant::now();
        d.type_text("abcdefghij");
        let each = start.elapsed() / 10;
        println!("{file}: {each:?} per key");
        assert!(each.as_millis() < 100, "{file}: {each:?} per key");
        assert!(d.text().ends_with("abcdefghij\n"));
    }
}

#[test]
fn problems_are_drawn_and_explained() {
    use crate::document::{Place, Problem};
    let mut d = Driver::new("problems", &[("a.rs", "one two\n  three\n\nlast")]);
    d.app.sidebar = None;
    d.open("a.rs");
    let problem = |line, column, end_line, end_column, error, message: &str| Problem {
        range: 0..0,
        place: Place {
            line,
            column,
            end_line,
            end_column,
            units: Default::default(),
        },
        error,
        message: message.into(),
        from_save: false,
        raw: Default::default(),
    };
    let problems = [
        problem(0, 4, 2, 0, false, "over three lines"),
        problem(3, 4, 3, 4, true, "missing at the very end"),
        problem(90, 0, 99, 9, true, "past the end"),
    ];
    // Without a server, the app clears problems after each frame.
    let show = |d: &mut Driver, events| {
        d.app.tabs[0].document.show_problems(&problems);
        d.step(events);
        d.drawn.clone()
    };
    let drawn = show(&mut d, vec![]);
    assert!(drawn.contains("a.rs") && !drawn.contains("over three"));
    d.app.go_to(1, 3, 0);
    let drawn = show(&mut d, vec![]);
    assert!(drawn.contains("over three lines"), "in the status bar");
    d.app.go_to(0, 0, 0);

    let font = egui::FontId::monospace(d.app.size);
    let (letter, row) = d.ctx.fonts_mut(|f| {
        let row = (f.row_height(&font) * 1.3).round();
        (f.glyph_width(&font, '0'), row)
    });
    let mut point = |line: f32, column: f32| {
        let at = pos2((6.0 + column + 0.5) * letter, 34.0 + (line + 0.5) * row);
        show(&mut d, vec![Event::PointerMoved(at)]);
        // The pointer has to rest for a moment first.
        (0..90).for_each(|_| drop(show(&mut d, vec![])));
        show(&mut d, vec![])
    };
    assert!(!point(0.0, 1.0).contains("over three"));
    assert!(point(0.0, 5.0).contains("over three"));
    assert!(!point(1.0, 0.0).contains("over three"), "skips the indent");
    assert!(point(1.0, 3.0).contains("over three"));
    assert!(point(3.0, 4.0).contains("missing at the very end"));
}

#[test]
fn creating_files_and_folders() {
    let mut d = Driver::new("create", &[("a.txt", "keep me")]);
    let root = d.folder.clone();
    d.app.ask_name(What::File(root.clone()));
    d.replace_name("a.txt");
    let error = d.app.naming.as_ref().unwrap().error.clone();
    assert_eq!(error.unwrap(), "Something with that name already exists");
    assert_eq!(d.on_disk("a.txt"), "keep me");
    d.replace_name("../outside.txt");
    assert!(d.app.naming.as_ref().unwrap().error.is_some());
    d.replace_name("one/two/b.rs");
    assert!(d.app.naming.is_none());
    d.type_text("hi");
    assert_eq!(d.text(), "hi", "the new file is open and ready for typing");
    assert!(d.app.tree.expanded.contains(&root.join("one")));
    assert!(d.drawn.contains("two"), "the list shows it: {}", d.drawn);

    d.app.ask_name(What::Folder(root.join("one")));
    d.replace_name("new");
    assert!(root.join("one/new").is_dir());
    d.app.ask_name(What::Folder(root));
    d.step(vec![]);
    d.key(Modifiers::NONE, Key::Escape);
    assert!(d.app.naming.is_none());
}

#[test]
fn renaming_keeps_open_files_with_their_unsaved_text() {
    let files = [("src/a.txt", "a"), ("src/b.txt", "b"), ("c.txt", "c")];
    let mut d = Driver::new("rename-name", &files);
    let root = d.folder.clone();
    d.open("c.txt");
    d.open("src/a.txt");
    d.type_text("x");
    d.app.tree.expanded.insert(root.join("src"));
    d.app.ask_name(What::Rename(root.join("src")));
    d.replace_name("lib");
    let path = d.app.tab().unwrap().document.path.clone();
    assert_eq!(path, Some(root.join("lib").join("a.txt")));
    assert!(d.app.tree.expanded.contains(&root.join("lib")));
    assert_eq!(d.text(), "xa");

    let ctx = d.ctx.clone();
    d.app.run(Command::RenameFile, &ctx);
    d.replace_name("b.txt");
    assert!(
        d.app.naming.as_ref().unwrap().error.is_some(),
        "b.txt is taken"
    );
    d.replace_name("A.rs");
    assert_eq!(d.app.tab().unwrap().highlighter.language.name, "Rust");
    d.key(CTRL, Key::S);
    assert!(d.app.question.is_none(), "{:?}", d.app.question);
    assert_eq!(d.on_disk("lib/A.rs"), "xa");
    assert!(!root.join("lib/a.txt").exists() && !root.join("src").exists());
    assert_eq!(d.on_disk("lib/b.txt"), "b");
}

#[test]
fn deleting_asks_first_and_keeps_unsaved_text() {
    let files = [("old/a.txt", "a"), ("old/b.txt", "b"), ("c.txt", "c")];
    let mut d = Driver::new("delete", &files);
    let old = d.folder.join("old");
    d.open("c.txt");
    d.open("old/a.txt");
    d.open("old/b.txt");
    d.type_text("x");
    d.app.ask_delete(old.clone());
    d.step(vec![]);
    d.step(vec![]);
    d.key(Modifiers::NONE, Key::Enter);
    assert!(d.app.question.is_none() && old.exists(), "Enter cancels");
    d.app.ask_delete(old.clone());
    d.app.answer(Answer::Save);
    d.step(vec![]);
    assert!(!old.exists());
    let titles: Vec<String> = d.app.tabs.iter().map(|tab| tab.title()).collect();
    assert_eq!(titles, ["c.txt", "b.txt"], "unsaved text stays open");
}

#[test]
fn the_file_list_has_a_menu() {
    let mut d = Driver::new("menu", &[("a.txt", "a")]);
    d.right_click(pos2(60.0, 50.0));
    assert!(
        d.drawn.contains("Rename…") && d.drawn.contains("New file…"),
        "{}",
        d.drawn
    );
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    d.right_click(pos2(60.0, 500.0));
    assert!(d.drawn.contains("New folder…"), "{}", d.drawn);
    assert!(
        !d.drawn.contains("Rename…"),
        "there is nothing to rename here"
    );
}

/// Tries every kind of question through the app, with the real rust-analyzer.
#[test]
#[ignore = "slow: starts the real rust-analyzer. Run with: cargo test -- --ignored"]
fn real_rust_analyzer_answers_questions() {
    let toml = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let main = "mod shapes;\n\nfn main() {\n    let s = shapes::Square { side: 4 };\n    \n}\n";
    let shapes = "/// A shape with *four* sides.\npub struct Square {\n    pub side: u32,\n}\n\nimpl Square {\n    pub fn area(&self) -> u32 {\n        self.side * self.side\n    }\n}\n\nfn area() {}\n";
    let mut d = Driver::new(
        "real",
        &[
            ("Cargo.toml", toml),
            ("src/main.rs", main),
            ("src/shapes.rs", shapes),
        ],
    );
    d.app.sidebar = None;
    d.open("src/main.rs");
    d.app.toggle_code_help();
    d.wait("ready", &|d| {
        let project = d.app.project().unwrap();
        matches!(d.app.code_help.status(&project), Status::Ready { .. })
    });

    // Suggestions after a dot, narrowed by typing, taken with Enter.
    d.app.go_to(4, 4, 0);
    d.type_text("let a = s.");
    d.wait("suggestions after a dot", &|d| d.app.suggestions.is_some());
    d.type_text("ar");
    d.settle();
    let list = d.app.suggestions.as_ref().unwrap();
    let chosen = list.chosen_item().unwrap();
    println!("  {} | {} | {}", chosen.label, chosen.detail, chosen.kind);
    assert!(chosen.label.starts_with("area") && chosen.kind == "method");
    assert!(d.drawn.contains("area"));
    d.key(Modifiers::NONE, Key::Enter);
    assert!(d.text().contains("let a = s.area"), "{}", d.text());
    assert!(d.app.suggestions.is_none());
    d.type_text("();");

    // One that needs an import.
    d.key(Modifiers::NONE, Key::Enter);
    d.type_text("let m = HashMa");
    d.wait("a suggestion with an import", &|d| {
        let chosen = d
            .app
            .suggestions
            .as_ref()
            .and_then(|list| list.chosen_item());
        chosen.is_some_and(|item| item.label.starts_with("HashMap"))
    });
    d.settle();
    d.key(Modifiers::NONE, Key::Tab);
    let text = d.text();
    assert!(text.contains("use std::collections::HashMap;"), "{text}");
    assert!(text.contains("let m = HashMap"), "{text}");
    println!("{text}");
    d.type_text("::<u8, u8>::new();");
    d.key(Modifiers::NONE, Key::Escape);

    // F12 must choose the method, not the free function with the same name.
    let call = d.text().find("area()").unwrap() + 1;
    d.app.tabs[0].document.select(call, call);
    d.key(Modifiers::NONE, Key::F12);
    d.wait("definition", &|d| d.app.active == 1);
    assert_eq!(d.cursor(), (6, 11));

    // Every use, across files.
    d.key(Modifiers::SHIFT, Key::F12);
    d.wait("uses", &|d| {
        d.app
            .search
            .search
            .as_ref()
            .is_some_and(|search| !search.running)
    });
    let found = &d.app.search.search.as_ref().unwrap().found;
    let lines: Vec<&str> = found.iter().map(|found| found.preview.as_str()).collect();
    assert_eq!(lines, ["let a = s.area();", "pub fn area(&self) -> u32 {"]);

    // Into the standard library, and onwards from there.
    d.app.activate(0);
    d.app.sidebar = None;
    let name = d.text().rfind("HashMap").unwrap() + 2;
    d.app.tabs[0].document.select(name, name);
    d.key(Modifiers::NONE, Key::F12);
    d.wait("library definition", &|d| d.app.tabs.len() == 3);
    assert!(d.app.tab().unwrap().title().contains("map.rs"));
    let project = d.app.project().unwrap();
    assert!(d.app.code_help.status(&project) != Status::Off);
    d.key(Modifiers::ALT, Key::ArrowLeft);

    // Resting the pointer on a name.
    d.step(vec![]);
    let at = d.text().find("shapes::Square").unwrap() + 10;
    let (line, column) = d.app.tabs[0].document.position(at);
    d.app.tabs[0].document.select(0, 0);
    let font = egui::FontId::monospace(d.app.size);
    let (letter, row) = d.ctx.fonts_mut(|f| {
        let row = (f.row_height(&font) * 1.3).round();
        (f.glyph_width(&font, '0'), row)
    });
    let place = pos2(
        (6.0 + column as f32 + 0.5) * letter,
        34.0 + (line as f32 + 0.5) * row,
    );
    d.step(vec![Event::PointerMoved(place)]);
    d.wait("hover", &|d| d.drawn.contains("four"));
    assert!(d.drawn.contains("struct Square"), "{}", d.drawn);
}

/// One language through the whole app, with its real server.
struct Language {
    name: &'static str,
    main: &'static str,
    shapes: &'static str,
    /// An unfinished line, the start of a method name, and how to finish it.
    typing: [&'static str; 3],
    /// Typed on its own line, and what to expect at the top of the file.
    import: (&'static str, &'static str),
    /// A name from the language's own library.
    library: &'static str,
}

fn try_language(language: &Language, main: &str, shapes: &str, extra: &[(&str, &str)]) {
    let mut files = vec![(main, language.main), (shapes, language.shapes)];
    files.extend(extra);
    let mut d = Driver::new(language.name, &files);
    d.app.sidebar = None;
    d.open(main);
    d.app.toggle_code_help();
    d.wait("ready", &|d| matches!(d.status(), Status::Ready { .. }));

    // The mistake comes after emoji, which these servers count differently.
    d.wait("mistake found", &|d| d.underlined() == ["WRONG"]);
    let at = d.text().find("WRONG").unwrap();
    let at = d.text()[..at].chars().count();
    d.app.tabs[0].document.select(at, at + 5);
    d.type_text("1");
    d.wait("mistake cleared", &|d| d.underlined().is_empty());

    let last = d.app.tabs[0].document.line_count() - 1;
    d.app.go_to(last, 0, 0);
    let [start, method, end] = language.typing;
    d.type_text(start);
    d.wait("suggestions after a dot", &|d| d.app.suggestions.is_some());
    d.type_text(method);
    d.settle();
    let list = d.app.suggestions.as_ref().expect("suggestions");
    let chosen = list.chosen_item().unwrap();
    println!("  {} | {} | {}", chosen.label, chosen.detail, chosen.kind);
    assert_eq!(chosen.label, "area");
    d.key(Modifiers::NONE, Key::Enter);
    d.type_text(end);
    assert!(
        d.text().ends_with(&format!("{start}area{end}")),
        "{}",
        d.text()
    );

    let (word, line) = language.import;
    d.key(Modifiers::NONE, Key::Escape);
    d.key(Modifiers::NONE, Key::Enter);
    d.type_text(word);
    d.wait("a suggestion with an import", &|d| {
        let chosen = d.app.suggestions.as_ref().and_then(|l| l.chosen_item());
        chosen.is_some_and(|item| item.label.starts_with(word))
    });
    // The import line is fetched separately, just after.
    for _ in 0..10 {
        d.settle();
    }
    d.key(Modifiers::NONE, Key::Tab);
    assert!(d.text().contains(line), "{}", d.text());
    d.key(Modifiers::NONE, Key::Escape);

    d.point_at("Square");
    d.wait("hover", &|d| d.drawn.contains("equal sides"));

    d.place_cursor("area");
    d.key(Modifiers::NONE, Key::F12);
    d.wait("definition", &|d| d.app.active == 1);
    let text = d.text();
    let line = text.lines().nth(d.cursor().0).unwrap();
    assert!(line.contains("area"), "{line}");
    d.key(Modifiers::SHIFT, Key::F12);
    d.wait("uses", &|d| {
        let search = d.app.search.search.as_ref();
        search.is_some_and(|search| !search.running && search.found.len() == 2)
    });

    d.app.activate(0);
    d.app.sidebar = None;
    d.place_cursor(language.library);
    d.key(Modifiers::NONE, Key::F12);
    d.wait("library definition", &|d| {
        d.app.tabs.len() > 2 || d.app.search.query == language.library
    });
    println!("  {}", d.app.tab().unwrap().title());
}

#[test]
#[ignore = "slow: needs TypeScript 7. Run with: cargo test -- --ignored"]
fn real_typescript_answers_questions() {
    let language = Language {
        name: "typescript",
        main: "import { Square } from \"./shapes\";\n\nconst s = new Square(4);\nconst \
               crab = \"\u{1f980}\u{1f980}\"; const n: number = WRONG;\nconsole.log(crab, n, \
               parseInt(\"1\"));\n",
        shapes: "/** A shape with equal sides. */\nexport class Square {\n  constructor(public \
                 side: number) {}\n  area(): number {\n    return this.side * this.side;\n  \
                 }\n}\n\nexport function measureEverything() {}\n",
        typing: ["const a = s.", "ar", "();"],
        import: (
            "measureEv",
            "import { measureEverything, Square } from \"./shapes\";",
        ),
        library: "parseInt",
    };
    let config = "{ \"compilerOptions\": { \"strict\": true } }";
    let extra = [("tsconfig.json", config)];
    try_language(&language, "main.ts", "shapes.ts", &extra);
}

#[test]
#[ignore = "slow: needs Pyright. Run with: cargo test -- --ignored"]
fn real_python_answers_questions() {
    let language = Language {
        name: "python",
        main: "from shapes import Square\n\ns = Square(4)\ncrab = \"\u{1f980}\u{1f980}\"; n = \
               WRONG\nprint(crab, n, sorted([1]))\n",
        shapes: "class Square:\n    \"\"\"A shape with equal sides.\"\"\"\n\n    def \
                 __init__(self, side: int):\n        self.side = side\n\n    def area(self) -> \
                 int:\n        return self.side * self.side\n\n\ndef measure_everything():\n    \
                 pass\n",
        typing: ["a = s.", "ar", "()"],
        import: ("measure_ev", "measure_everything"),
        library: "sorted",
    };
    try_language(&language, "main.py", "shapes.py", &[]);
}

// ---- The terminal, with a real shell ----

#[cfg(windows)]
impl Driver {
    fn open_terminal(&mut self) {
        let shell = std::path::Path::new("C:\\Windows\\System32\\cmd.exe");
        self.app.terminals.program = crate::terminal::Program::new("cmd", shell, &[]);
        self.key(CTRL, Key::Backtick);
        self.wait("prompt", &|d| d.drawn.contains('>'));
    }

    fn enter(&mut self, command: &str) {
        self.type_text(command);
        self.key(Modifiers::NONE, Key::Enter);
    }

    fn terminal_focused(&self) -> bool {
        self.ctx.memory(|memory| memory.has_focus(terminal_id()))
    }

    /// The middle of the first letter of `word`, where it was drawn last. Text that is
    /// only that word comes first.
    fn in_terminal(&self, word: &str) -> Pos2 {
        fn find(shape: &egui::Shape, word: &str, exact: bool) -> Option<Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| find(shape, word, exact))
                }
                egui::Shape::Text(text) => {
                    let shown = text.galley.text();
                    let at = shown.find(word).filter(|_| !exact || shown == word)?;
                    let cursor = egui::text::CCursor::new(at);
                    let place = text.galley.pos_from_cursor(cursor);
                    Some(text.pos + place.center().to_vec2() + vec2(3.0, 0.0))
                }
                _ => None,
            }
        }
        let places = |exact| {
            let shapes = self.shapes.iter();
            shapes
                .filter_map(|shape| find(shape, word, exact))
                .next_back()
        };
        places(true).or_else(|| places(false)).unwrap()
    }
}

#[cfg(windows)]
#[test]
fn run_commands_in_the_terminal() {
    let mut d = Driver::new("terminal", &[("a.txt", "one")]);
    d.open("a.txt");
    d.open_terminal();
    assert!(d.terminal_focused());
    d.enter("echo hi-%OS%");
    d.wait("output", &|d| d.drawn.contains("hi-Windows_NT"));
    assert_eq!(d.text(), "one", "typing went to the terminal only");

    // Files that a command makes or changes show up by themselves.
    d.enter("echo new> made.txt & echo two> a.txt");
    d.wait("new file", &|d| {
        let files = &d.app.workspace.as_ref().unwrap().files;
        files.iter().any(|file| file.ends_with("made.txt")) && d.text().starts_with("two")
    });

    // Copy a word, and then Ctrl+C means "stop" again.
    let at = d.in_terminal("hi-Windows_NT");
    d.click(at, Modifiers::NONE);
    d.click(at, Modifiers::NONE);
    d.step(vec![Event::Copy]);
    assert_eq!(d.clipboard, "hi-Windows_NT");
    d.enter("ping -t 127.0.0.1");
    d.wait("ping", &|d| d.drawn.contains("TTL="));
    d.step(vec![Event::Copy]);
    d.wait("stopped", &|d| d.drawn.contains("Control-C"));
    d.step(vec![Event::Paste("echo pas%OS%ted\n".into())]);
    d.wait("pasted", &|d| d.drawn.contains("pasWindows_NTted"));

    d.key(CTRL, Key::Backtick);
    d.step(vec![]);
    assert!(!d.app.terminals.open);
    d.type_text("x");
    assert!(d.text().contains('x'), "typing goes to the file again");
    d.key(CTRL, Key::Backtick);
    d.step(vec![]);
    assert_eq!(d.app.terminals.list.len(), 1, "it was only hidden");
    d.enter("exit");
    d.wait("closed", &|d| d.app.terminals.list.is_empty());
    assert!(!d.app.terminals.open);
}

#[cfg(windows)]
#[test]
fn several_terminals() {
    let mut d = Driver::new("several", &[]);
    d.open_terminal();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::Backtick);
    d.wait("second", &|d| {
        d.drawn.contains("cmd 2") && d.drawn.contains('>')
    });
    d.enter("echo in-%OS%");
    d.wait("output", &|d| d.drawn.contains("in-Windows_NT"));
    let first = d.in_terminal("cmd");
    d.click(first, Modifiers::NONE);
    d.step(vec![]);
    d.step(vec![]);
    assert_eq!(d.app.terminals.active, 0);
    assert!(
        !d.drawn.contains("in-Windows_NT"),
        "each has its own screen"
    );
    assert!(d.terminal_focused());

    // Commands leave the keyboard here, unless they go somewhere in the code.
    let light = d.app.light;
    d.key(Modifiers::NONE, Key::F1);
    d.step(vec![]);
    d.type_text("switch theme");
    d.key(Modifiers::NONE, Key::Enter);
    d.step(vec![]);
    d.step(vec![]);
    assert_ne!(d.app.light, light);
    assert!(d.terminal_focused());
    d.key(CTRL, Key::Equals);
    d.step(vec![]);
    assert!(d.terminal_focused());

    d.enter("for /L %i in (1,1,60) do @echo row%i");
    d.wait("rows", &|d| d.drawn.contains("row60"));
    assert!(!d.drawn.contains("row9\n"));
    let at = d.in_terminal("row60");
    let wheel = |lines| Event::MouseWheel {
        source: egui::MouseWheelSource::Wheel,
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    };
    d.step(vec![Event::PointerMoved(at)]);
    d.step(vec![wheel(200.0)]);
    d.settle();
    assert!(d.drawn.contains("row1\n"), "scrolled to the top");
    d.type_text(" ");
    d.settle();
    assert!(d.drawn.contains("row60"), "typing goes back to the end");
    d.enter("exit 3");
    d.wait("closed", &|d| d.app.terminals.list.len() == 1);
    assert!(d.app.terminals.open);
}

#[cfg(windows)]
#[test]
fn a_shell_that_fails_to_start_says_so() {
    let mut d = Driver::new("restart", &[]);
    let shell = std::path::Path::new("C:\\Windows\\System32\\cmd.exe");
    let script = "/c if exist ok (cmd) else (exit 3)";
    let words: Vec<&str> = script.split(' ').collect();
    d.app.terminals.program = crate::terminal::Program::new("cmd", shell, &words);
    d.key(CTRL, Key::Backtick);
    d.wait("ended", &|d| d.drawn.contains("Ended with code 3"));
    fs::write(d.folder.join("ok"), "").unwrap();
    d.key(Modifiers::NONE, Key::Enter);
    d.wait("again", &|d| {
        !d.drawn.contains("Ended with") && d.drawn.contains('>')
    });
}

#[cfg(windows)]
#[test]
fn ctrl_click_in_the_terminal_opens_the_file() {
    let mut d = Driver::new("link", &[("src/a.txt", "one\ntwo\nthree")]);
    d.open_terminal();
    d.enter("echo error at src/a.txt:3:2");
    d.wait("output", &|d| d.drawn.matches("src/a.txt:3:2").count() > 1);
    let at = d.in_terminal("src/a.txt:3:2");
    d.click(at, CTRL);
    d.step(vec![]);
    assert_eq!((d.text().as_str(), d.cursor()), ("one\ntwo\nthree", (2, 1)));
    d.step(vec![]);
    assert!(!d.terminal_focused(), "the file has the keyboard");
}

#[cfg(windows)]
#[test]
fn closing_a_terminal_stops_what_it_runs() {
    let pings = || {
        let script = "(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\").CommandLine";
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains("127.0.0.77")
    };
    let mut d = Driver::new("stop", &[]);
    d.open_terminal();
    d.enter("ping -t 127.0.0.77");
    d.wait("ping", &|d| d.drawn.contains("TTL="));
    assert!(pings());
    d.app.close_terminal(0);
    let began = std::time::Instant::now();
    while pings() {
        assert!(began.elapsed().as_secs() < 20, "still running");
    }
}

// ---- Rename, tidying and quick fixes ----

use serde_json::{Value, json};

use crate::server::{Incoming, tests::Fake, to_uri};

/// One edit: the line, the columns it covers, and the new text.
type Change<'a> = (u64, [u64; 2], &'a str);

impl Driver {
    /// Turns on code help with a pretend server, after opening a Rust file.
    fn pretend(&mut self) -> Fake {
        let project = self.app.project().unwrap();
        let (server, fake) = Fake::new();
        self.app.code_help.pretend(project, server);
        let ready = Incoming::Ready {
            units: Default::default(),
            triggers: Vec::new(),
            wants_asking: false,
            formats: true,
        };
        fake.say.send(ready).unwrap();
        let (method, params) = ("experimental/serverStatus", json!({ "quiescent": true }));
        let notice = Incoming::Notice {
            method: method.into(),
            params,
        };
        fake.say.send(notice).unwrap();
        self.step(vec![]);
        fake.heard();
        fake
    }

    /// The question with this name that the server heard. It has to be there.
    fn heard(&mut self, fake: &Fake, method: &str) -> Value {
        self.step(vec![]);
        let heard = fake.heard();
        let found = heard
            .iter()
            .rev()
            .find(|message| message["method"] == method);
        found.unwrap_or_else(|| panic!("{heard:?}")).clone()
    }

    fn reply(&mut self, fake: &Fake, question: &Value, value: Value) {
        let answer = Incoming::Answer {
            id: question["id"].as_u64().unwrap(),
            value: Some(value),
            error: None,
        };
        fake.say.send(answer).unwrap();
        self.step(vec![]);
        self.step(vec![]);
    }

    fn file_changes(&self, files: &[(&str, &[Change])]) -> Value {
        let files = files
            .iter()
            .map(|(file, changes)| (to_uri(&self.folder.join(file)), changes_to_json(changes)));
        json!({ "changes": files.collect::<serde_json::Map<_, _>>() })
    }

    fn text_of(&self, file: &str) -> String {
        let index = self.app.tab_of(&self.folder.join(file)).expect(file);
        self.app.tabs[index].document.text()
    }
}

fn changes_to_json(changes: &[Change]) -> Value {
    let one = |(line, [start, end], text): &Change| {
        json!({ "newText": text, "range": {
            "start": { "line": line, "character": start },
            "end": { "line": line, "character": end },
        }})
    };
    changes.iter().map(one).collect()
}

const RENAME: &str = "textDocument/rename";
const FORMAT: &str = "textDocument/formatting";

#[test]
fn rename_changes_every_file_as_one_step() {
    let files = [
        ("Cargo.toml", ""),
        ("a.rs", "old(); old();"),
        ("b.rs", "fn old() {}"),
    ];
    let mut d = Driver::new("rename-symbol", &files);
    d.open("a.rs");
    let fake = d.pretend();
    d.key(Modifiers::NONE, Key::F2);
    d.step(vec![]);
    assert!(d.drawn.contains("Rename old everywhere"));
    d.replace_name("2new");
    assert!(d.drawn.contains("A name can only have"), "{}", d.drawn);
    d.replace_name("new");
    let question = d.heard(&fake, RENAME);
    assert_eq!(question["params"]["newName"], "new");
    assert!(d.drawn.contains("Finding every use"));
    let here: &[Change] = &[(0, [0, 3], "new"), (0, [7, 10], "new")];
    let answer = d.file_changes(&[("a.rs", here), ("b.rs", &[(0, [3, 6], "new")])]);
    d.reply(&fake, &question, answer);
    assert!(d.app.naming.is_none());
    assert_eq!(
        (d.text_of("a.rs"), d.app.active),
        ("new(); new();".into(), 0)
    );
    assert_eq!(d.text_of("b.rs"), "fn new() {}");
    assert!(d.drawn.contains("in 3 places, in 2 files"), "{}", d.drawn);
    assert_eq!(d.on_disk("b.rs"), "fn old() {}", "only saving writes");

    d.key(CTRL, Key::Z);
    assert_eq!(d.text_of("a.rs"), "old(); old();");
    assert_eq!(d.text_of("b.rs"), "fn old() {}");
    d.key(CTRL, Key::Y);
    assert_eq!(d.text_of("b.rs"), "fn new() {}");
    d.app.format_on_save = false;
    d.key(CTRL.plus(Modifiers::ALT), Key::S);
    assert_eq!(d.on_disk("a.rs"), "new(); new();");
    assert_eq!(d.on_disk("b.rs"), "fn new() {}");

    // Undo leaves alone what was edited since.
    d.app.tabs[1].document.select(0, 0);
    d.app.tabs[1].document.type_char('x');
    d.key(CTRL, Key::Z);
    assert_eq!(d.text_of("a.rs"), "old(); old();");
    assert_eq!(d.text_of("b.rs"), "xfn new() {}");
}

#[test]
fn rename_changes_nothing_if_anything_does_not_fit() {
    let files = [
        ("Cargo.toml", ""),
        ("a.rs", "old();"),
        ("b.rs", "fn old() {}"),
        ("node_modules/c.rs", "old"),
    ];
    let mut d = Driver::new("refuse", &files);
    d.open("a.rs");
    let fake = d.pretend();
    let first: &[Change] = &[(0, [0, 3], "new")];
    let outside = d.folder.with_file_name("elsewhere.rs");
    let mut answers = vec![
        (
            "another word there",
            d.file_changes(&[("a.rs", first), ("b.rs", &[(0, [0, 2], "new")])]),
        ),
        (
            "past the end",
            d.file_changes(&[("a.rs", first), ("b.rs", &[(9, [0, 3], "new")])]),
        ),
        (
            "two in one place",
            d.file_changes(&[("a.rs", &[(0, [0, 3], "new"), (0, [1, 3], "x")])]),
        ),
        (
            "a missing file",
            d.file_changes(&[("a.rs", first), ("gone.rs", first)]),
        ),
        (
            "a library",
            d.file_changes(&[("a.rs", first), ("node_modules/c.rs", first)]),
        ),
        ("nothing", Value::Null),
    ];
    let mut other = d.file_changes(&[("a.rs", first)]);
    other["changes"][to_uri(&outside)] = changes_to_json(first);
    answers.push(("outside the project", other));
    d.key(Modifiers::NONE, Key::F2);
    for (what, answer) in answers {
        d.replace_name("new");
        let question = d.heard(&fake, RENAME);
        d.reply(&fake, &question, answer);
        let error = d.app.naming.as_ref().expect(what).error.clone();
        println!("{what}: {}", error.expect(what));
        assert_eq!((d.text(), d.app.tabs.len()), ("old();".into(), 1), "{what}");
        assert!(!d.app.tabs[0].document.is_dirty());
    }

    // An open file changed while the server was thinking.
    d.replace_name("new");
    let question = d.heard(&fake, RENAME);
    d.app.tabs[0].document.type_char('x');
    let answer = d.file_changes(&[("a.rs", first)]);
    d.reply(&fake, &question, answer.clone());
    assert_eq!(d.text(), "xold();");

    // Closing the box means no.
    d.key(CTRL, Key::Z);
    d.app.tabs[0].document.undo();
    d.replace_name("new");
    let question = d.heard(&fake, RENAME);
    d.app.close_naming();
    d.reply(&fake, &question, answer);
    assert_eq!(d.text(), "old();");
}

#[test]
fn saving_tidies_first_but_never_waits_forever() {
    let mut d = Driver::new("tidy", &[("Cargo.toml", ""), ("a.rs", "a  b")]);
    d.open("a.rs");
    let fake = d.pretend();
    d.type_text("x");
    d.key(CTRL, Key::S);
    let question = d.heard(&fake, FORMAT);
    assert_eq!(question["params"]["options"]["insertSpaces"], true);
    assert!(d.app.tabs[0].document.is_dirty(), "still waiting");
    d.reply(&fake, &question, changes_to_json(&[(0, [3, 4], "")]));
    assert_eq!(d.on_disk("a.rs"), "xa b");
    assert!(!d.app.tabs[0].document.is_dirty());
    assert_eq!(d.cursor(), (0, 1));

    // Nothing to tidy leaves nothing to undo.
    let last = d.app.tabs[0].document.last_change();
    d.key(CTRL, Key::S);
    let question = d.heard(&fake, FORMAT);
    d.reply(&fake, &question, changes_to_json(&[(0, [0, 4], "xa b")]));
    assert_eq!(d.app.tabs[0].document.last_change(), last);

    // More was typed before the answer came.
    d.key(CTRL, Key::S);
    let question = d.heard(&fake, FORMAT);
    d.type_text("y");
    d.reply(&fake, &question, changes_to_json(&[(0, [0, 4], "gone")]));
    assert_eq!(d.on_disk("a.rs"), "xya b");

    d.type_text("z");
    d.key(CTRL, Key::S);
    d.wait("saved without an answer", &|d| {
        d.on_disk("a.rs") == "xyza b"
    });
    assert!(!d.app.tabs[0].document.is_dirty());

    d.app.format_on_save = false;
    d.type_text("!");
    d.key(CTRL, Key::S);
    assert_eq!(d.on_disk("a.rs"), "xyz!a b", "at once when turned off");
}

#[test]
fn quick_fixes_are_listed_and_applied() {
    let mut d = Driver::new("fixes", &[("Cargo.toml", ""), ("a.rs", "let x = WRONG;")]);
    d.open("a.rs");
    let fake = d.pretend();
    let range = json!({
        "start": { "line": 0, "character": 8 }, "end": { "line": 0, "character": 13 },
    });
    let problem = json!({ "range": range, "severity": 1, "message": "no", "code": 2304 });
    let uri = to_uri(&d.folder.join("a.rs"));
    let notice = Incoming::Notice {
        method: "textDocument/publishDiagnostics".into(),
        params: json!({ "uri": uri, "diagnostics": [problem] }),
    };
    fake.say.send(notice).unwrap();
    d.step(vec![]);

    // The cursor only has to be on the same line.
    d.key(CTRL, Key::Period);
    let question = d.heard(&fake, "textDocument/codeAction");
    assert_eq!(question["params"]["range"], range);
    assert_eq!(
        question["params"]["context"]["diagnostics"][0]["code"],
        2304
    );
    let edit = d.file_changes(&[("a.rs", &[(0, [8, 13], "1")])]);
    let list = json!([
        { "title": "Runs something", "command": "x" },
        { "title": "Second", "data": 7 },
        { "title": "First", "isPreferred": true, "edit": edit },
    ]);
    d.reply(&fake, &question, list.clone());
    assert!(d.app.shown_fixes().is_some());
    // A new pop-up is measured for one frame before it shows.
    d.step(vec![]);
    assert!(d.drawn.contains("First\nSecond"), "{}", d.drawn);
    assert!(!d.drawn.contains("Runs something"));
    d.key(Modifiers::NONE, Key::Enter);
    assert_eq!(d.text(), "let x = 1;");
    d.key(CTRL, Key::Z);
    assert_eq!(d.text(), "let x = WRONG;");

    // One whose changes come later.
    d.key(CTRL, Key::Period);
    let question = d.heard(&fake, "textDocument/codeAction");
    d.reply(&fake, &question, list.clone());
    d.key(Modifiers::NONE, Key::ArrowDown);
    d.key(Modifiers::NONE, Key::Enter);
    let question = d.heard(&fake, "codeAction/resolve");
    assert_eq!(question["params"]["data"], 7);
    let edit = d.file_changes(&[("a.rs", &[(0, [8, 13], "2")])]);
    d.reply(&fake, &question, json!({ "title": "Second", "edit": edit }));
    assert_eq!(d.text(), "let x = 2;");

    // Typing makes the list go away.
    d.key(CTRL, Key::Period);
    let question = d.heard(&fake, "textDocument/codeAction");
    d.reply(&fake, &question, list);
    assert!(d.app.shown_fixes().is_some());
    d.type_text("y");
    d.step(vec![]);
    assert!(d.app.fixes.is_none());
    d.key(CTRL, Key::Period);
    let question = d.heard(&fake, "textDocument/codeAction");
    d.reply(&fake, &question, json!([]));
    assert!(d.drawn.contains("No quick fix found here"));
}

/// Renames `area` from its use, with the file that defines it closed. Then puts it back.
fn try_rename(d: &mut Driver, shapes: &str) {
    let before = d.text();
    d.place_cursor("area");
    d.key(Modifiers::NONE, Key::F2);
    d.step(vec![]);
    d.replace_name("surface");
    // Pyright says no until it has listed the project's files, just after starting.
    d.wait("renamed", &|d| {
        let error = d.app.naming.as_ref().and_then(|it| it.error.clone());
        if let Some(error) = error {
            assert!(error.contains("still being read"), "{error}");
            d.key(Modifiers::NONE, Key::Enter);
        }
        d.app.naming.is_none()
    });
    println!("  {:?}", d.app.message);
    assert!(
        d.text().contains("surface") && !d.text().contains("area"),
        "{}",
        d.text()
    );
    assert!(
        d.text_of(shapes).contains("surface"),
        "{}",
        d.text_of(shapes)
    );
    d.key(CTRL, Key::Z);
    assert_eq!(d.text(), before);
    assert_eq!(d.text_of(shapes), d.on_disk(shapes));
}

fn try_fix(d: &mut Driver, word: &str, title: &str) {
    d.place_cursor(word);
    // Servers can need a moment before they know about a mistake.
    let began = std::time::Instant::now();
    while d.app.shown_fixes().is_none() {
        assert!(began.elapsed().as_secs() < 60, "{:?}", d.app.message);
        d.key(CTRL, Key::Period);
        d.settle();
    }
    let fixes = d.app.fixes.as_mut().unwrap();
    let titles: Vec<&str> = fixes.items.iter().map(|fix| fix.title.as_str()).collect();
    println!("  fixes: {titles:?}");
    fixes.chosen = titles.iter().position(|one| one.contains(title)).unwrap();
    d.key(Modifiers::NONE, Key::Enter);
    d.wait("fixed", &|d| d.app.fixes.is_none());
}

#[test]
#[ignore = "slow: starts the real rust-analyzer. Run with: cargo test -- --ignored"]
fn real_rust_analyzer_repairs_code() {
    let toml = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let main = "mod shapes;\n\nfn main() {\n    let s = shapes::Square { side: 4 };\n    \
                println!(\"{}\",   s.area());\n    let m = HashMap::<u8, u8>::new();\n}\n";
    let shapes = "pub struct Square {\n    pub side: u32,\n}\n\nimpl Square {\n    pub fn area(&self) \
                  -> u32 {\n        self.side * self.side\n    }\n}\n";
    let files = [
        ("Cargo.toml", toml),
        ("src/main.rs", main),
        ("src/shapes.rs", shapes),
    ];
    let mut d = Driver::new("repairs", &files);
    d.open("src/main.rs");
    d.app.toggle_code_help();
    d.wait("ready", &|d| matches!(d.status(), Status::Ready { .. }));
    try_rename(&mut d, "src/shapes.rs");
    try_fix(&mut d, "HashMap", "std::collections::HashMap");
    assert!(
        d.text().contains("use std::collections::HashMap;"),
        "{}",
        d.text()
    );
    d.key(CTRL, Key::S);
    d.wait("saved", &|d| !d.app.tabs[0].document.is_dirty());
    let saved = d.on_disk("src/main.rs");
    assert!(saved.contains("println!(\"{}\", s.area());"), "{saved}");

    // Code that doesn't make sense yet is saved as it is.
    d.app.go_to(0, 0, 0);
    d.type_text("fn  broken( ");
    d.key(CTRL, Key::S);
    d.wait("saved", &|d| !d.app.tabs[0].document.is_dirty());
    let saved = d.on_disk("src/main.rs");
    assert!(saved.starts_with("fn  broken( use"), "{saved}");
}

#[test]
#[ignore = "slow: needs TypeScript 7. Run with: cargo test -- --ignored"]
fn real_typescript_repairs_code() {
    let main = "import { Square } from \"./shapes\";\n\nconst s = new Square(4);\nconsole.log(  \
                s.area());\nmeasureEverything();\n";
    let shapes = "export class Square {\n  constructor(public side: number) {}\n  area(): number {\n    \
                  return this.side * this.side;\n  }\n}\n\nexport function measureEverything() {}\n";
    let files = [
        ("tsconfig.json", "{}"),
        ("main.ts", main),
        ("shapes.ts", shapes),
    ];
    let mut d = Driver::new("repairs-ts", &files);
    d.open("main.ts");
    d.app.toggle_code_help();
    d.wait("ready", &|d| matches!(d.status(), Status::Ready { .. }));
    try_rename(&mut d, "shapes.ts");
    d.wait("mistake", &|d| d.underlined() == ["measureEverything"]);
    try_fix(&mut d, "measureEverything", "import");
    assert!(
        d.text().contains("import { measureEverything, Square }"),
        "{}",
        d.text()
    );
    d.key(CTRL, Key::S);
    d.wait("saved", &|d| !d.app.tabs[0].document.is_dirty());
    let saved = d.on_disk("main.ts");
    assert!(saved.contains("console.log(s.area());"), "{saved}");
}

#[test]
#[ignore = "slow: needs Pyright. Run with: cargo test -- --ignored"]
fn real_python_renames() {
    let main = "from shapes import Square\n\nprint(Square(4).area())\n";
    let shapes = "class Square:\n    def __init__(self, side: int):\n        self.side = side\n\n    \
                  def area(self) -> int:\n        return self.side * self.side\n";
    let files = [("main.py", main), ("shapes.py", shapes)];
    let mut d = Driver::new("repairs-py", &files);
    d.open("main.py");
    d.app.toggle_code_help();
    d.wait("ready", &|d| matches!(d.status(), Status::Ready { .. }));
    try_rename(&mut d, "shapes.py");
    d.type_text(" ");
    d.key(CTRL, Key::S);
    assert!(
        !d.app.tabs[0].document.is_dirty(),
        "it can't tidy, so nothing waits"
    );
}
