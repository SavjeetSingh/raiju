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
        };
        driver.settle();
        driver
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
        },
        error,
        message: message.into(),
        from_save: false,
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
