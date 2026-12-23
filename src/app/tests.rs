//! Drives the whole app with real key presses and clicks, without opening a window.

use eframe::egui::{Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};

use super::*;
use crate::panels::{BAR, GAP, tab_cross, tab_id};

mod servers;

struct Driver {
    ctx: Context,
    app: App,
    folder: PathBuf,
    clipboard: String,
    /// What the window system answers in the next frame, as after "Paste" in a menu.
    answers: Vec<Event>,
    /// All text drawn in the last frame.
    drawn: String,
    shapes: Vec<egui::Shape>,
}

const CTRL: Modifiers = Modifiers::COMMAND;
const SIZE: egui::Vec2 = vec2(1000.0, 700.0);
/// Where the first line of a file begins.
const PAGE: f32 = BAR + crate::view::TOP;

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
            answers: Vec::new(),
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
            let row = crate::view::row_height(font.size);
            (f.glyph_width(&font, '0'), row)
        });
        let x = GAP + (6.0 + column as f32 + 0.5) * letter;
        self.step(vec![Event::PointerMoved(pos2(
            x,
            PAGE + (line as f32 + 0.5) * row,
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
        events.splice(0..0, self.answers.drain(..));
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
        let windows = output.viewport_output.into_values();
        for command in windows.flat_map(|window| window.commands) {
            self.answers.extend(match command {
                ViewportCommand::RequestCut => Some(Event::Cut),
                ViewportCommand::RequestCopy => Some(Event::Copy),
                ViewportCommand::RequestPaste => Some(self.pasted()),
                _ => None,
            });
        }
    }

    /// Long enough that the next click isn't taken for a double click.
    fn pause(&mut self) {
        for _ in 0..60 {
            self.step(vec![]);
        }
    }

    /// What the window system makes of Ctrl+V.
    fn pasted(&self) -> Event {
        Event::Paste(self.clipboard.replace("\r\n", "\n"))
    }

    /// Chooses something in the menu that is open.
    fn choose(&mut self, name: &str) {
        let at = self.in_terminal(name);
        self.click(at, Modifiers::NONE);
        self.step(vec![]);
        self.step(vec![]);
    }

    /// The middles of what can be clicked and is this large, in the order of reading. That
    /// finds what has no words, such as a switch.
    fn places(&self, size: egui::Vec2) -> Vec<Pos2> {
        let mut found = self.ctx.viewport(|viewport| {
            let widgets = viewport.prev_pass.widgets.layers();
            let all = widgets.flat_map(|(_, widgets)| widgets.iter());
            let same = all.filter(|it| it.sense.senses_click() && it.rect.size() == size);
            same.map(|it| it.rect.center()).collect::<Vec<Pos2>>()
        });
        found.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());
        found
    }

    /// Runs frames until background work has been picked up.
    fn settle(&mut self) {
        let began = std::time::Instant::now();
        let mut frames = 0;
        // Listing and searching a folder take longer while the computer is busy.
        while frames < 20 || self.is_searching() {
            assert!(began.elapsed().as_secs() < 60, "still searching");
            self.step(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
            frames += 1;
        }
    }

    fn is_searching(&self) -> bool {
        let app = &self.app;
        let listing = app.workspace.as_ref().is_some_and(|it| it.is_listing());
        let searching = app.search.search.as_ref().is_some_and(|it| it.running);
        listing || searching || app.definition.is_some()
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
    let tab = tab_id(d.app.tab().unwrap().id);
    let at = tab_cross(d.ctx.read_response(tab).unwrap().rect).center();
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
    // Every program for Windows understands this end of a line. Some understand no other.
    let line = if cfg!(windows) { "one\r\n" } else { "one\n" };
    assert_eq!(d.clipboard, line, "with nothing selected, copies the line");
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
fn a_copied_line_goes_above_the_line_with_the_cursor() {
    let mut d = Driver::new("clipboard-lines", &[("a.txt", "one\ntwo\n")]);
    d.open("a.txt");
    d.step(vec![Event::Copy]);
    d.key(Modifiers::NONE, Key::ArrowDown);
    d.key(Modifiers::NONE, Key::ArrowRight);
    let pasted = d.pasted();
    d.step(vec![pasted.clone()]);
    assert_eq!(d.text(), "one\none\ntwo\n");
    assert_eq!(d.cursor(), (2, 1), "still after the t of two");
    d.step(vec![Event::Cut]);
    assert_eq!(d.text(), "one\none\n");
    d.key(CTRL, Key::Z);

    // The same words from another program are only words.
    d.key(CTRL.plus(Modifiers::SHIFT), Key::ArrowRight);
    d.step(vec![Event::Copy, pasted]);
    assert_eq!(d.text(), "one\none\ntone\n\n");
}

#[test]
fn a_right_click_in_the_text_brings_up_the_clipboard() {
    let files = [("a.txt", "one two\nthree\n"), ("b.txt", "bee")];
    let mut d = Driver::new("clipboard-menu", &files);
    d.app.sidebar = None;
    d.open("a.txt");
    d.app.tabs[0].document.select(4, 7);
    let two = d.at(0.0, 5.0);
    d.right_click(two);
    for word in [
        "Cut",
        "Copy",
        "Ctrl+C",
        "Paste",
        "Select all",
        "Go to definition",
    ] {
        assert!(
            d.drawn.contains(&format!("{word}\n")),
            "{word}: {}",
            d.drawn
        );
    }
    d.choose("Copy");
    assert_eq!(d.clipboard, "two", "a click on what is selected keeps it");
    assert!(!d.drawn.contains("Go to definition"), "the menu is gone");

    // Anywhere else, the cursor goes there first.
    let three = d.at(1.0, 0.0);
    d.right_click(three);
    assert_eq!(d.cursor(), (1, 0));
    d.choose("Paste");
    assert_eq!(d.text(), "one two\ntwothree\n");
    d.type_text("!");
    assert_eq!(d.text(), "one two\ntwo!three\n", "and typing goes on");

    // The arrow keys are for the menu while it is open, and Escape only closes that.
    d.key(CTRL, Key::F);
    d.app.focus_editor = true;
    d.step(vec![]);
    d.app.tabs[0].document.select(0, 3);
    d.step(vec![]);
    let one = d.app.tabs[0].caret.unwrap().center() - vec2(2.0 * d.cell().0, 0.0);
    d.right_click(one);
    d.key(Modifiers::NONE, Key::ArrowDown);
    assert_eq!(d.app.tab().unwrap().document.primary().range(), 0..3);
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert!(!d.drawn.contains("Go to definition") && d.app.find.is_some());
    d.right_click(one);
    d.key(Modifiers::NONE, Key::ArrowDown);
    d.key(Modifiers::NONE, Key::Enter);
    d.step(vec![]);
    assert_eq!(d.clipboard, "one", "the first row is Cut");
    assert_eq!(d.text(), " two\ntwo!three\n");

    // The palette has the same commands.
    d.run(Command::SelectAll);
    d.run(Command::Copy);
    assert_eq!(d.clipboard.replace('\r', ""), " two\ntwo!three\n");
    d.run(Command::Cut);
    assert_eq!(d.text(), "");
    d.run(Command::Paste);
    d.step(vec![]);
    d.step(vec![]);
    assert_eq!(d.text(), " two\ntwo!three\n");
}

#[test]
fn a_right_click_goes_to_the_other_side() {
    let mut d = Driver::new("clipboard-sides", &[("a.txt", "left"), ("b.txt", "right")]);
    d.app.sidebar = None;
    d.open("a.txt");
    d.open("b.txt");
    d.run(Command::SideBySide);
    d.step(vec![]);
    let (active, other) = (d.app.active, d.app.other_side().unwrap());
    let there = d.app.tabs[other].caret.unwrap().center();
    d.clipboard = "new ".into();
    d.right_click(there);
    assert_eq!((d.app.active, d.app.other_side()), (other, Some(active)));
    d.choose("Paste");
    assert_eq!(d.text(), ["new left", "new right"][other]);
}

#[test]
fn a_right_click_in_a_box_keeps_what_is_selected() {
    let mut d = Driver::new("clipboard-box", &[("a.txt", "some words")]);
    d.open("a.txt");
    d.key(CTRL, Key::F);
    d.step(vec![]);
    d.type_text("words here");
    // Boxes look for the key itself, and not for what it means on this system.
    let ctrl = CTRL.plus(Modifiers::CTRL);
    d.key(ctrl.plus(Modifiers::SHIFT), Key::ArrowLeft);
    let found = |d: &Driver| d.app.find.as_ref().map(|find| find.query.clone());
    let box_at = d.in_terminal("words here");
    d.right_click(box_at);
    d.choose("Copy");
    assert_eq!(d.clipboard, "here", "not where the pointer was");
    d.right_click(box_at);
    d.choose("Cut");
    assert_eq!(found(&d).as_deref(), Some("words "));
    d.right_click(box_at);
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert_eq!(found(&d).as_deref(), Some("words "), "only the menu closed");
    d.pause();
    d.click(box_at, Modifiers::NONE);
    d.pause();
    d.right_click(box_at);
    d.choose("Paste");
    assert_eq!(found(&d).as_deref(), Some("herewords "), "at the pointer");
    assert_eq!(d.text(), "some words");

    // The list stays open while its box shows a menu.
    d.key(CTRL, Key::P);
    d.step(vec![]);
    d.type_text("zz");
    d.key(CTRL, Key::A);
    let box_at = d.in_terminal("zz");
    d.right_click(box_at);
    d.choose("Cut");
    assert_eq!(d.clipboard, "zz");
    assert_eq!(d.app.picker.as_ref().unwrap().query, "");
}

/// The other tests bring their own clipboard, so they can't tell when Raiju was built without
/// the real one. Then copying would only work inside Raiju. This only looks, because the
/// clipboard belongs to the user.
#[test]
fn the_clipboard_is_shared_with_other_programs() {
    use egui_winit::clipboard::Clipboard;
    // SAFETY: without a display there is nothing that has to stay valid.
    let mut clipboard = unsafe { Clipboard::new(None) };
    // The stand-in always has a text, which is empty at first. A real one without text has none.
    let text = clipboard.get();
    assert!(
        text.is_none_or(|text| !text.is_empty()),
        "eframe needs its `clipboard` feature in Cargo.toml"
    );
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
            crate::view::row_height(font.size),
        )
    });
    // The line numbers take 6 letters and a tab takes 4, so this is just after "a".
    let at = |line: f32| {
        pos2(
            GAP + (6.0 + 4.0 + 1.0) * letter + 1.0,
            PAGE + (line + 0.5) * row,
        )
    };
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
        let row = crate::view::row_height(font.size);
        (f.glyph_width(&font, '0'), row)
    });
    let mut point = |line: f32, column: f32| {
        let at = pos2(
            GAP + (6.0 + column + 0.5) * letter,
            PAGE + (line + 0.5) * row,
        );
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
    let error = d.app.naming.as_ref().map(|it| (&it.error, &it.text));
    assert_eq!(path, Some(root.join("lib").join("a.txt")), "{error:?}");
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
    let file = d.in_terminal("a.txt");
    d.right_click(file);
    assert!(
        d.drawn.contains("Rename…") && d.drawn.contains("New file…"),
        "{}",
        d.drawn
    );
    let outlined = |d: &Driver| {
        let color = crate::theme::STORM.focus();
        let mut shapes = d.shapes.iter();
        shapes.any(|shape| {
            matches!(shape, egui::Shape::Rect(it)
                if it.stroke.color == color && it.rect.contains(file))
        })
    };
    assert!(outlined(&d), "it shows which file the menu is about");
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert!(!outlined(&d));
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
        let row = crate::view::row_height(font.size);
        (f.glyph_width(&font, '0'), row)
    });
    let place = pos2(
        GAP + (6.0 + column as f32 + 0.5) * letter,
        PAGE + (line as f32 + 0.5) * row,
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
#[ignore = "slow: starts the real rust-analyzer. Run with: cargo test -- --ignored"]
fn real_rust_analyzer_fills_the_problem_list() {
    let toml = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let files = [
        ("Cargo.toml", toml),
        (
            "src/main.rs",
            "mod other;\n\nfn main() {\n    other::go();\n}\n",
        ),
        (
            "src/other.rs",
            "pub fn go() {\n    let n: u32 = \"text\";\n}\n",
        ),
    ];
    let mut d = Driver::new("real-problems", &files);
    d.open("src/main.rs");
    d.app.toggle_code_help();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::M);
    // The mistake is in a file that isn't open.
    d.wait("a problem", &|d| d.drawn.contains("mismatched types"));
    assert!(d.drawn.contains("other.rs"), "{}", d.drawn);
    let found = d.app.code_help.problems();
    let (path, at) = (found[0].0.to_path_buf(), found[0].1[0].place);
    d.app.open_problem(&path, &at);
    d.step(vec![]);
    assert_eq!(d.cursor(), (1, 17));

    let text = d.text();
    let start = text.find("\"text\"").unwrap();
    let index = d.app.active;
    d.app.tabs[index].document.select(start, start + 6);
    d.type_text("7");
    d.key(CTRL, Key::S);
    d.wait("no mistakes", &|d| !d.drawn.contains("mismatched types"));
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

#[test]
fn unsaved_text_survives_a_crash() {
    let files = [("a.txt", "one\r\ntwo\r\n"), ("b.txt", "b")];
    let mut d = Driver::new("crash", &files);
    let home = d.folder.join(".git/home");
    d.app.recovery = Recovery::new(Some(home.clone()));
    let copies = |home: &Path| {
        let folders = fs::read_dir(home.join("unsaved")).into_iter().flatten();
        // A folder may be cleaned up just after it was listed.
        let files = folders
            .flatten()
            .flat_map(|one| fs::read_dir(one.path()).into_iter().flatten());
        let is_copy = |name: &str| name.ends_with(".json");
        files
            .flatten()
            .filter(|file| is_copy(&file.file_name().to_string_lossy()))
            .count()
    };
    d.open("b.txt");
    d.type_text("saved ");
    d.open("a.txt");
    d.type_text("new ");
    let ctx = d.ctx.clone();
    d.app.run(Command::NewFile, &ctx);
    d.step(vec![]);
    d.type_text("no name");
    d.wait("copied", &|_| copies(&home) == 3);
    d.app.activate(0);
    d.key(CTRL, Key::S);
    d.wait("no longer needed", &|_| copies(&home) == 2);

    let again = |d: &mut Driver| {
        // Dropping the app without closing it is as good as a crash.
        let paths = vec![d.folder.clone()];
        d.app = App::new(&d.ctx, Session::default(), paths);
        d.app.recovery = Recovery::new(Some(home.clone()));
        std::thread::sleep(std::time::Duration::from_millis(200));
        d.app.look_for_leftovers();
        d.step(vec![]);
        d.step(vec![]);
    };
    // While the first still runs, its text is nobody else's business.
    assert!(Recovery::new(Some(home.clone())).find().is_empty());
    again(&mut d);
    assert!(d.drawn.contains("Raiju stopped before"), "{}", d.drawn);
    d.app.answer(Answer::Cancel);
    again(&mut d);
    d.app.answer(Answer::Save);
    d.step(vec![]);
    let texts: Vec<String> = d.app.tabs.iter().map(|tab| tab.document.text()).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts.contains(&"new one\ntwo\n".into()), "{texts:?}");
    assert!(texts.contains(&"no name".into()), "{texts:?}");
    d.settle();
    again(&mut d);
    assert!(
        d.app.question.is_some(),
        "a second crash loses nothing either"
    );
    d.app.answer(Answer::Save);

    // It is saved the way it was, unless another program got there first.
    d.open("a.txt");
    d.key(CTRL, Key::S);
    assert_eq!(d.on_disk("a.txt"), "new one\r\ntwo\r\n");
    d.wait("no longer needed", &|_| copies(&home) == 1);
    d.type_text("x");
    d.wait("copied", &|_| copies(&home) == 2);
    fs::write(d.folder.join("a.txt"), "theirs").unwrap();
    again(&mut d);
    d.app.answer(Answer::Save);
    d.open("a.txt");
    d.key(CTRL, Key::S);
    assert!(matches!(d.app.question, Some(Question::Conflict(_))));
    assert_eq!(d.on_disk("a.txt"), "theirs");
    d.app.question = None;

    d.app.recovery.finish();
    assert_eq!(copies(&home), 0, "nothing stays after closing normally");
    again(&mut d);
    assert!(d.app.question.is_none());
}

/// Sizes of a letter and a row, and the place of a letter when the sidebar is closed.
impl Driver {
    fn cell(&mut self) -> (f32, f32) {
        let font = egui::FontId::monospace(self.app.size);
        self.ctx.fonts_mut(|f| {
            let row = crate::view::row_height(font.size);
            (f.glyph_width(&font, '0'), row)
        })
    }

    fn at(&mut self, row: f32, column: f32) -> Pos2 {
        let (letter, height) = self.cell();
        pos2(
            GAP + (6.0 + column) * letter + 1.0,
            PAGE + (row + 0.5) * height,
        )
    }

    fn git(&self, arguments: &[&str]) {
        let output = crate::tools::quiet(Path::new("git"))
            .current_dir(&self.folder)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    fn run(&mut self, command: Command) {
        let ctx = self.ctx.clone();
        self.app.run(command, &ctx);
        self.step(vec![]);
        self.step(vec![]);
    }

    fn commit_everything(&mut self) {
        fs::remove_dir_all(self.folder.join(".git")).unwrap();
        self.git(&["init", "-q", "-b", "main"]);
        self.git(&["add", "."]);
        self.git(&["commit", "-q", "-m", "first"]);
        self.app.check_disk();
    }
}

#[test]
fn wrapped_lines_can_be_read_and_edited() {
    let long = "word ".repeat(60);
    let text = format!("short\n    {long}\nlast");
    let mut d = Driver::new("wrap", &[("a.txt", &text)]);
    d.app.sidebar = None;
    d.open("a.txt");
    d.key(Modifiers::ALT, Key::Z);
    d.step(vec![]);
    assert!(d.app.settings.wrap);
    d.key(CTRL, Key::Home);
    let down = |d: &mut Driver| {
        d.key(Modifiers::NONE, Key::ArrowDown);
        d.cursor()
    };
    assert_eq!(down(&mut d), (1, 0));
    let mut places = vec![];
    loop {
        let (line, column) = down(&mut d);
        if line == 2 {
            break;
        }
        places.push(column);
    }
    assert!(places.len() >= 2, "one step for each row: {places:?}");
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
    d.key(Modifiers::NONE, Key::ArrowUp);
    assert_eq!(
        d.cursor(),
        (1, *places.last().unwrap()),
        "and the same back"
    );

    // Clicking on the second row reaches the text that is there, after its indent.
    let at = d.at(2.0, 4.0);
    d.click(at, Modifiers::NONE);
    assert_eq!(d.cursor(), (1, places[0]));
    d.type_text("X");
    let line = d.text().lines().nth(1).unwrap().to_string();
    assert_eq!(&line[places[0]..places[0] + 5], "Xword");
    let caret = d.app.tab().unwrap().caret.unwrap();
    assert!((caret.center().y - at.y).abs() < 2.0, "{caret:?} {at:?}");
    d.key(CTRL, Key::A);
    d.key(CTRL, Key::End);
    assert_eq!(d.cursor(), (2, 4));
}

#[test]
fn wrapping_huge_files_and_lines_stays_fast() {
    let big = "let value = compute(1, \"two\"); // note\n".repeat(300_000);
    let long = format!("{}\n", "var a=1;".repeat(250_000));
    let mut d = Driver::new("huge-wrap", &[("big.rs", &big), ("long.js", &long)]);
    d.app.settings.wrap = true;
    for file in ["big.rs", "long.js"] {
        d.open(file);
        d.key(CTRL, Key::End);
        d.settle();
        d.key(Modifiers::NONE, Key::ArrowUp);
        d.key(Modifiers::NONE, Key::End);
        let start = std::time::Instant::now();
        d.type_text("abcdefghij");
        d.key(Modifiers::NONE, Key::PageUp);
        let each = start.elapsed() / 12;
        println!("{file}: {each:?} per key");
        assert!(each.as_millis() < 100, "{file}: {each:?} per key");
        assert!(d.text().ends_with("abcdefghij\n"));
    }
}

#[test]
fn folding_hides_blocks_but_never_an_edit() {
    let code = "fn a() {\n    one\n\n    two\n}\nfn b() {\n    three\n}\n";
    let mut d = Driver::new("fold", &[("a.rs", code)]);
    d.app.sidebar = None;
    d.open("a.rs");
    d.app.go_to(1, 2, 0);
    d.key(CTRL.plus(Modifiers::SHIFT), Key::OpenBracket);
    d.step(vec![]);
    assert!(
        !d.drawn.contains("one") && d.drawn.contains("three"),
        "{}",
        d.drawn
    );
    assert_eq!(d.cursor(), (0, 8), "the cursor stays in view");
    d.key(Modifiers::NONE, Key::ArrowDown);
    assert_eq!(d.cursor().0, 4, "hidden lines are skipped");
    let third_row = d.at(2.0, 0.0);
    d.click(third_row, Modifiers::NONE);
    assert_eq!(d.cursor(), (5, 0));
    d.type_text("// ");
    d.step(vec![]);
    assert!(!d.drawn.contains("one"), "editing below changes nothing");

    // Going to a hidden line shows it, and so does changing it.
    d.app.go_to(3, 4, 0);
    d.step(vec![]);
    assert!(d.drawn.contains("two"));
    let arrow = d.at(0.0, -0.5);
    d.click(arrow, Modifiers::NONE);
    d.step(vec![]);
    assert!(!d.drawn.contains("two"));
    let document = &mut d.app.tabs[0].document;
    let at = document.offset(1, 4);
    document.replace_ranges(vec![(at..at + 3, "uno".into())]);
    d.step(vec![]);
    assert!(d.drawn.contains("uno"));

    d.run(Command::FoldAll);
    assert!(!d.drawn.contains("uno") && !d.drawn.contains("three"));
    let dots = d.at(0.0, 9.5);
    d.click(dots, Modifiers::NONE);
    d.step(vec![]);
    assert!(d.drawn.contains("uno"), "clicking the dots opens it");
    d.run(Command::UnfoldAll);
    assert!(d.drawn.contains("three"));
}

#[test]
fn two_files_side_by_side() {
    let files = [("a.txt", "aaa"), ("b.txt", "bbb"), ("c.txt", "ccc")];
    let mut d = Driver::new("sides", &files);
    d.app.sidebar = None;
    d.open("a.txt");
    d.key(CTRL, Key::Backslash);
    assert!(d.app.other_side().is_none(), "that takes two files");
    d.open("b.txt");
    d.key(CTRL, Key::Backslash);
    d.step(vec![]);
    assert!(d.drawn.contains("aaa") && d.drawn.contains("bbb"));
    // b is on the left, a on the right. One click both goes there and puts the cursor.
    let (letter, row) = d.cell();
    let right = pos2(500.0 + 8.0 * letter, PAGE + sides::TITLE + 0.5 * row);
    d.click(right, Modifiers::NONE);
    d.step(vec![]);
    assert_eq!(d.app.tab().unwrap().title(), "a.txt");
    d.type_text("X");
    assert!(d.text().contains('X') && d.text() != "Xaaa", "{}", d.text());
    d.open("c.txt");
    assert!(d.drawn.contains("ccc") && d.drawn.contains("bbb"));
    assert!(!d.drawn.contains("aa\n"));
    d.key(Modifiers::NONE, Key::F6);
    d.step(vec![]);
    d.type_text("Y");
    assert_eq!(d.text(), "Ybbb");

    // Closing a file never shows the other one twice.
    d.key(CTRL, Key::Z);
    d.key(CTRL, Key::W);
    d.step(vec![]);
    let other = d.app.other_side().unwrap();
    assert_ne!(other, d.app.active);
    assert_eq!(d.app.tabs.len(), 2);
    d.app.drop_tab(other);
    d.step(vec![]);
    assert!(d.app.other_side().is_none());
    d.type_text("Z");
    assert!(d.text().contains('Z'), "typing still works");
}

#[test]
fn replacing_in_all_files_is_one_step_and_writes_nothing() {
    let files = [
        ("a.txt", "cat\r\nCat dog\r\n"),
        ("b/c.txt", "a cat"),
        ("d.txt", "dog"),
        ("e.txt", "x"),
    ];
    let mut d = Driver::new("replace-all", &files);
    d.open("e.txt");
    d.type_text("cat ");
    d.key(CTRL.plus(Modifiers::SHIFT), Key::H);
    d.step(vec![]);
    d.type_text("cat");
    d.settle();
    d.app.search.replacement = "cow".into();
    d.app.replace_in_files();
    d.step(vec![]);
    let texts = |d: &Driver| -> Vec<String> {
        let mut all: Vec<String> = d.app.tabs.iter().map(|tab| tab.document.text()).collect();
        all.sort();
        all
    };
    assert_eq!(texts(&d), ["a cow", "cow\ncow dog\n", "cow x"]);
    assert_eq!(d.on_disk("b/c.txt"), "a cat");
    d.app.step_through(false);
    assert_eq!(texts(&d), ["a cat", "cat\nCat dog\n", "cat x"]);
    d.app.step_through(true);
    d.key(CTRL.plus(Modifiers::ALT), Key::S);
    assert_eq!(d.on_disk("a.txt"), "cow\r\ncow dog\r\n");

    // A list of something else, such as the uses of a name, has nothing to replace.
    d.app.search.search = None;
    d.app.replace_in_files();
    assert!(d.app.message.as_ref().unwrap().1);
}

#[test]
fn seeing_and_undoing_one_change() {
    let mut d = Driver::new("change", &[("a.txt", "one\ntwo\nthree\nfour\n")]);
    d.app.sidebar = None;
    d.commit_everything();
    d.open("a.txt");
    d.app.go_to(1, 0, 3);
    d.type_text("2");
    d.app.go_to(3, 0, 0);
    d.key(CTRL.plus(Modifiers::SHIFT), Key::K);
    d.wait("marks", &|d| d.app.tabs[0].changes.marks.len() == 2);
    let mark = d.at(1.0, -1.4);
    d.click(mark, Modifiers::NONE);
    d.step(vec![]);
    d.step(vec![]);
    assert!(d.drawn.contains("In the last commit"), "{}", d.drawn);
    assert!(d.drawn.contains("two\n"));
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert!(!d.drawn.contains("In the last commit"));

    d.key(CTRL, Key::Home);
    d.key(Modifiers::ALT, Key::F3);
    assert_eq!(d.cursor().0, 1);
    d.app.undo_change();
    assert_eq!(d.text(), "one\ntwo\nthree\n");
    d.wait("marks", &|d| d.app.tabs[0].changes.marks.len() == 1);
    d.step(vec![]);
    d.key(Modifiers::ALT, Key::F3);
    d.step(vec![]);
    assert!(d.drawn.contains("Deleted since"), "{}", d.drawn);
    d.run(Command::UndoChange);
    assert_eq!(d.text(), "one\ntwo\nthree\nfour\n");
    d.key(CTRL, Key::Z);
    assert_eq!(d.text(), "one\ntwo\nthree\n");
}

#[test]
fn every_change_side_by_side() {
    let files = [
        ("a.txt", "one\ntwo\nthree\nfour\n"),
        ("gone/b.txt", "old words\n"),
    ];
    let mut d = Driver::new("compare", &files);
    d.commit_everything();
    d.open("a.txt");
    d.app.go_to(1, 0, 3);
    d.type_text("2");
    d.app.go_to(3, 4, 0);
    d.key(Modifiers::NONE, Key::Enter);
    d.type_text("five");
    d.key(CTRL.plus(Modifiers::ALT), Key::D);
    d.wait("compared", &|d| d.drawn.contains("Change 1 of 2"));
    assert!(d.drawn.contains("two\n") && d.drawn.contains("2\n"));
    assert!(d.drawn.contains("Now, not saved yet"), "{}", d.drawn);
    d.key(Modifiers::ALT, Key::F3);
    d.step(vec![]);
    assert!(d.drawn.contains("Change 2 of 2"), "{}", d.drawn);

    // Nothing can be typed or deleted here by accident.
    let before = d.text();
    d.type_text("x");
    d.key(CTRL.plus(Modifiers::SHIFT), Key::K);
    d.key(Modifiers::NONE, Key::Delete);
    d.key(CTRL, Key::Z);
    assert_eq!(d.text(), before);
    assert!(d.app.comparing.is_some());
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    assert!(d.app.comparing.is_none());
    d.type_text("!");
    assert_ne!(d.text(), before, "the file has the keyboard again");

    // Commands for the text go back to it.
    d.run(Command::CompareFile);
    assert!(d.app.comparing.is_some());
    d.key(CTRL, Key::F);
    assert!(d.app.comparing.is_none() && d.app.find.is_some());
    d.key(CTRL, Key::S);

    // A deleted file, along with its folder, from the list.
    fs::remove_dir_all(d.folder.join("gone")).unwrap();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::G);
    d.wait("deleted", &|d| d.drawn.contains("deleted"));
    let at = d.in_terminal("b.txt");
    d.click(at, Modifiers::NONE);
    d.wait("old text", &|d| d.drawn.contains("old words"));
    assert!(d.drawn.contains("Deleted\n"), "{}", d.drawn);
    assert_eq!(d.app.tabs.len(), 1);
    d.key(CTRL, Key::W);
    assert!(d.app.comparing.is_none());
    assert_eq!(d.app.tabs.len(), 1, "only the comparison closed");
    assert!(!d.folder.join("gone").exists());

    // A changed file, from the same list.
    d.app.repository_changed();
    d.wait("changed", &|d| d.drawn.contains("changed\n"));
    let at = d.in_terminal("changed");
    d.click(at, Modifiers::NONE);
    d.step(vec![]);
    assert!(d.app.comparing.is_some(), "a click shows its changes");
}

#[test]
fn committing_from_the_sidebar() {
    let mut d = Driver::new("commit", &[("a.txt", "a"), ("b.txt", "b")]);
    d.commit_everything();
    d.git(&["config", "user.name", "t"]);
    d.git(&["config", "user.email", "t@t"]);
    d.git(&["config", "commit.gpgsign", "false"]);
    d.open("a.txt");
    d.type_text("new ");
    d.key(CTRL, Key::S);
    fs::write(d.folder.join("c.txt"), "c").unwrap();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::G);
    d.wait("changes", &|d| d.drawn.contains("Commit 2 files"));
    assert!(d.drawn.contains("On main") && d.drawn.contains("c.txt"));
    d.app.commit();
    assert!(
        d.app.commits.error.is_none(),
        "without a message, nothing happens"
    );
    d.app.commits.message = "second".into();

    d.type_text("more ");
    d.app.commit();
    let error = d.app.commits.error.clone().unwrap();
    assert!(error.contains("a.txt has unsaved changes"), "{error}");
    d.key(CTRL, Key::S);
    d.wait("saved", &|d| !d.app.tabs[0].document.is_dirty());
    d.app.commit();
    // Git can see the commit a moment before Raiju knows that it is done.
    d.wait("committed", &|d| {
        d.app.commits.is_free() && d.drawn.contains("Nothing changed")
    });
    assert!(d.app.commits.message.is_empty());
    let status = crate::git::status(&d.folder).unwrap();
    assert!(status.files.is_empty());
}

#[test]
fn changing_settings_and_shortcuts() {
    let mut d = Driver::new("settings", &[("a.txt", "a\tb")]);
    d.open("a.txt");
    d.key(CTRL, Key::Comma);
    d.step(vec![]);
    d.step(vec![]);
    assert!(d.drawn.contains("Keyboard shortcuts"), "{}", d.drawn);
    d.type_text("x");
    assert_eq!(d.text(), "a\tb", "the text is out of reach meanwhile");
    d.key(Modifiers::NONE, Key::Escape);
    d.step(vec![]);
    d.type_text("x");
    assert_eq!(d.text(), "xa\tb");

    let keys = egui::KeyboardShortcut::new(CTRL, Key::J);
    d.app.settings.assign(Command::Save, keys);
    let ctx = d.ctx.clone();
    d.app.apply_settings(&ctx);
    d.key(CTRL, Key::S);
    assert_eq!(d.on_disk("a.txt"), "a\tb");
    d.key(CTRL, Key::J);
    assert_eq!(d.on_disk("a.txt"), "xa\tb");
}

#[test]
fn settings_change_with_clicks() {
    let mut d = Driver::new("options", &[("a.txt", "a")]);
    d.open("a.txt");
    d.run(Command::Settings);
    d.step(vec![]);
    let switches = d.places(vec2(36.0, 20.0));
    assert_eq!(switches.len(), 3);
    let see_through = d.app.settings.see_through;
    d.click(switches[0], Modifiers::NONE);
    d.click(switches[1], Modifiers::NONE);
    assert!(d.app.settings.see_through != see_through && d.app.settings.wrap);
    let tidy = d.app.format_on_save;
    d.click(switches[2], Modifiers::NONE);
    assert!(d.app.format_on_save != tidy);

    d.choose("8");
    assert_eq!(d.app.settings.tab_width, 8);
    d.choose("4");
    assert_eq!(d.app.settings.tab_width, 4);
    d.choose("Light");
    assert!(d.app.light);
    d.choose("Dark");
    assert!(!d.app.light);

    d.choose("Automatic");
    d.choose("JetBrains Mono");
    assert_eq!(d.app.settings.font.as_deref(), Some("JetBrains Mono"));
    assert!(d.app.options.is_some(), "only the list closes");
    let size = d.app.size;
    let (minus, plus) = {
        let buttons = d.places(crate::widgets::ICON_BUTTON);
        let small = buttons.iter().filter(|at| at.y > switches[0].y);
        let small: Vec<Pos2> = small.copied().collect();
        (small[0], small[1])
    };
    d.click(plus, Modifiers::NONE);
    assert_eq!(d.app.size, size + 1.0);
    d.click(minus, Modifiers::NONE);
    assert_eq!(d.app.size, size);
    d.choose("Done");
    assert!(d.app.options.is_none());
}

#[test]
fn the_sidebar_and_the_list_of_files_change_with_clicks() {
    let mut d = Driver::new("switch", &[("a.txt", "a")]);
    d.open("a.txt");
    for (name, side) in [
        ("Git", Sidebar::Git),
        ("Search", Sidebar::Search),
        ("Problems", Sidebar::Problems),
        ("Files", Sidebar::Files),
    ] {
        let part = crate::widgets::part("sidebar", name);
        let place = d.ctx.read_response(part).unwrap().rect;
        d.click(place.center(), Modifiers::NONE);
        d.step(vec![]);
        assert!(d.app.sidebar == Some(side) && d.drawn.contains(name));
    }
    let header = d.places(crate::widgets::ICON_BUTTON);
    assert_eq!(header.len(), 2, "a new file, and away with the sidebar");
    d.click(header[0], Modifiers::NONE);
    d.step(vec![]);
    assert!(d.app.naming.is_some());
    d.key(Modifiers::NONE, Key::Escape);
    d.click(header[1], Modifiers::NONE);
    d.step(vec![]);
    assert!(d.app.sidebar.is_none());
    let show = d.places(crate::widgets::ICON_BUTTON);
    d.click(show[0], Modifiers::NONE);
    assert!(d.app.sidebar.is_some());

    d.run(Command::FindFile);
    d.step(vec![]);
    d.choose(">  Commands");
    assert_eq!(d.app.picker.as_ref().unwrap().query, ">");
    d.type_text("undo");
    d.choose("@  Names");
    assert_eq!(d.app.picker.as_ref().unwrap().query, "@undo");
    d.choose("Files");
    assert_eq!(d.app.picker.as_ref().unwrap().query, "undo");
}

#[test]
fn a_hint_goes_away_while_typing() {
    let mut d = Driver::new("hints", &[("a.txt", "a")]);
    d.open("a.txt");
    let hint = "Claude, in a panel";
    let button = d.in_terminal("Agent");
    let rest = |d: &mut Driver| (0..60).for_each(|_| d.step(vec![]));
    d.step(vec![Event::PointerMoved(button)]);
    rest(&mut d);
    assert!(d.drawn.contains(hint), "{}", d.drawn);
    d.type_text("x");
    assert!(d.text() == "xa" && !d.drawn.contains(hint));
    rest(&mut d);
    assert!(!d.drawn.contains(hint), "the pointer still rests there");
    d.step(vec![Event::PointerMoved(button + vec2(2.0, 0.0))]);
    rest(&mut d);
    assert!(d.drawn.contains(hint));
}

#[test]
fn the_active_tab_stays_in_view() {
    let names: Vec<String> = (0..5).map(|n| format!("a_long_name_{n}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "a")).collect();
    let mut d = Driver::new("tabs", &files);
    d.app.sidebar = None;
    names.iter().for_each(|name| d.open(name));
    let place = |d: &mut Driver| {
        // The tabs glide there.
        (0..40).for_each(|_| d.step(vec![]));
        let tab = tab_id(d.app.tab().unwrap().id);
        d.ctx.read_response(tab).unwrap().rect
    };
    let before = place(&mut d);
    assert!(before.right() < SIZE.x, "{before}");
    d.app.sidebar = Some(Sidebar::Files);
    let after = place(&mut d);
    assert!(after.left() > 250.0 && after.right() < SIZE.x, "{after}");
}

#[cfg(windows)]
#[test]
fn running_the_project_asks_about_unsaved_files() {
    let files = [
        (
            "package.json",
            r#"{"scripts": {"start": "x", "test": "y"}}"#,
        ),
        ("a.js", "1"),
    ];
    let mut d = Driver::new("run", &files);
    let shell = std::path::Path::new("C:\\Windows\\System32\\cmd.exe");
    d.app.terminals.program =
        crate::terminal::Program::new("cmd", shell, &["/k", "doskey npm=echo ran $*"]);
    d.open("a.js");
    assert!(d.drawn.contains("Run") && d.drawn.contains("Test"));
    d.type_text("2");
    d.key(Modifiers::NONE, Key::F5);
    assert_eq!(d.app.question, Some(Question::Run(false)));
    d.app.answer(Answer::Save);
    assert_eq!(d.on_disk("a.js"), "21");
    d.wait("run", &|d| d.drawn.contains("npm run start"));
    assert!(!d.terminal_focused(), "the keyboard stays with the code");
    d.key(Modifiers::SHIFT, Key::F5);
    d.wait("test", &|d| d.drawn.contains("npm test"));
    assert_eq!(d.app.terminals.list.len(), 1, "it uses the same terminal");
    d.app.terminals.list[0].type_text("mine");
    d.key(Modifiers::NONE, Key::F5);
    d.wait("run again", &|d| d.app.terminals.list.len() == 2);
}

#[test]
fn every_problem_is_listed() {
    let mut d = Driver::new("problem-list", &[("a.rs", "x")]);
    d.open("a.rs");
    d.key(CTRL.plus(Modifiers::SHIFT), Key::M);
    d.step(vec![]);
    assert!(d.drawn.contains("Open a file in a project") || d.drawn.contains("Code help is off"));
}

#[test]
fn the_problem_list_goes_to_a_problem() {
    let files = [
        ("Cargo.toml", ""),
        ("a.rs", "one\ntwo\nthree"),
        ("b.rs", "first\nsecond"),
    ];
    let mut d = Driver::new("problem-jump", &files);
    d.open("a.rs");
    let fake = d.pretend();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::M);
    let say = |d: &mut Driver, file: &str, line: u64, level: u64, messages: &[&str]| {
        let one = |message: &&str| {
            json!({ "severity": level, "message": message, "range": {
                "start": { "line": line, "character": 1 }, "end": { "line": line, "character": 3 },
            }})
        };
        let list: Vec<Value> = messages.iter().map(one).collect();
        let uri = to_uri(&d.folder.join(file));
        let notice = Incoming::Notice {
            method: "textDocument/publishDiagnostics".into(),
            params: json!({ "uri": uri, "diagnostics": list }),
        };
        fake.say.send(notice).unwrap();
        d.step(vec![]);
        d.step(vec![]);
    };
    say(&mut d, "a.rs", 2, 2, &["is never used"]);
    say(&mut d, "b.rs", 1, 1, &["does not exist"]);
    assert!(d.drawn.contains("is never used"), "{}", d.drawn);
    assert!(d.drawn.contains("does not exist"), "also in a closed file");

    let place = |d: &Driver, file: &str| {
        let path = workspace::path_key(&d.folder.join(file));
        let problems = d.app.code_help.problems();
        let mut found = problems
            .iter()
            .filter(|it| workspace::path_key(it.0) == path);
        let (path, problems) = found.next().unwrap();
        (path.to_path_buf(), problems[0].place)
    };
    let (path, at) = place(&d, "b.rs");
    d.app.open_problem(&path, &at);
    d.step(vec![]);
    assert_eq!((d.text().as_str(), d.cursor()), ("first\nsecond", (1, 1)));

    // Lines added above since then don't lead it astray.
    d.open("a.rs");
    d.app.tabs[d.app.active].document.select(0, 0);
    d.key(Modifiers::NONE, Key::Enter);
    let (path, at) = place(&d, "a.rs");
    d.app.open_problem(&path, &at);
    d.step(vec![]);
    assert_eq!(d.cursor(), (3, 1));

    say(&mut d, "a.rs", 0, 1, &[]);
    say(&mut d, "b.rs", 0, 1, &[]);
    // The text typed above is sent after a short pause, and old marks stay until then.
    d.wait("cleared", &|d| !d.drawn.contains("is never used"));
    assert!(d.drawn.contains("No problems"), "{}", d.drawn);
}

#[test]
fn a_new_folder_is_one_row_to_commit() {
    let mut d = Driver::new("commit-folder", &[("a.txt", "a")]);
    d.commit_everything();
    d.git(&["config", "user.name", "t"]);
    d.git(&["config", "user.email", "t@t"]);
    d.git(&["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(d.folder.join("new/deep")).unwrap();
    std::fs::write(d.folder.join("new/one.txt"), "1").unwrap();
    std::fs::write(d.folder.join("new/deep/two.txt"), "2").unwrap();
    d.key(CTRL.plus(Modifiers::SHIFT), Key::G);
    d.wait("the folder", &|d| d.drawn.contains("new/"));
    assert!(
        !d.drawn.contains("one.txt") && d.drawn.contains("Commit 1 item"),
        "{}",
        d.drawn
    );

    // A file inside it that isn't saved holds the commit back.
    d.open("new/one.txt");
    d.type_text("x");
    d.app.commits.message = "second".into();
    d.app.commit();
    assert!(d.app.commits.error.clone().unwrap().contains("one.txt"));
    d.key(CTRL, Key::S);
    d.app.commit();
    d.wait("committed", &|d| d.drawn.contains("Nothing changed"));

    // When the open folder itself is new, its files are listed.
    let inner = d.folder.join("fresh");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(inner.join("three.txt"), "3").unwrap();
    let names = |folder: &Path| -> Vec<String> {
        let files = crate::git::status(folder).unwrap().files;
        files.into_iter().map(|file| file.name).collect()
    };
    assert_eq!(names(&inner), ["three.txt"]);
    assert_eq!(names(&d.folder), ["fresh/"]);
}

// ---- Branches, pull and push ----

impl Driver {
    /// A project with a copy online, which is a folder here, and a second person's clone.
    fn online(name: &str, files: &[(&str, &str)]) -> (Self, PathBuf) {
        let mut d = Self::new(name, files);
        d.commit_everything();
        let who = [
            ("user.name", "t"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ];
        for (key, value) in who {
            d.git(&["config", key, value]);
        }
        let around = d.folder.with_file_name(format!(
            "{}-online",
            d.folder.file_name().unwrap().to_str().unwrap()
        ));
        let _ = fs::remove_dir_all(&around);
        fs::create_dir_all(&around).unwrap();
        let store = around.join("store.git");
        d.git(&[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            store.to_str().unwrap(),
        ]);
        d.git(&["remote", "add", "origin", store.to_str().unwrap()]);
        d.key(CTRL.plus(Modifiers::SHIFT), Key::G);
        d.wait("the panel", &|d| d.drawn.contains("On main"));
        (d, around)
    }

    fn git_is_done(&mut self) {
        self.wait("Git", &|d| d.app.commits.is_free());
        self.step(vec![]);
    }

    fn said(&self) -> String {
        let message = self.app.message.as_ref().map(|it| it.0.clone());
        let error = self.app.commits.error.clone();
        error.or(message).unwrap_or_default()
    }
}

fn git_in(folder: &Path, arguments: &[&str]) -> String {
    let output = crate::tools::quiet(Path::new("git"))
        .current_dir(folder)
        .args(["-c", "user.name=u", "-c", "user.email=u@u"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn pull_and_push() {
    let files = [("a.txt", "one\ntwo\nthree\n"), ("b.txt", "b\n")];
    let (mut d, around) = Driver::online("pull-push", &files);
    let (store, other) = (around.join("store.git"), around.join("other"));
    d.open("a.txt");

    d.app.pull();
    d.git_is_done();
    assert!(d.said().contains("main isn't online yet"), "{}", d.said());
    d.run(Command::Push);
    d.git_is_done();
    assert_eq!(d.said(), "main is online now");
    let here = git_in(&d.folder, &["rev-parse", "HEAD"]);
    assert_eq!(git_in(&store, &["rev-parse", "main"]), here);
    d.app.push();
    d.git_is_done();
    assert_eq!(d.said(), "Nothing new to push");

    // Someone else adds a commit, and the open file follows.
    git_in(&around, &["clone", "-q", "store.git", "other"]);
    let theirs = |name: &str, text: &str| {
        fs::write(other.join(name), text).unwrap();
        git_in(&other, &["add", "."]);
        git_in(&other, &["commit", "-q", "-m", "theirs"]);
        git_in(&other, &["push", "-q"]);
    };
    theirs("a.txt", "ONE\ntwo\nthree\n");
    d.type_text("x");
    d.app.pull();
    assert!(
        d.said().contains("a.txt has unsaved changes"),
        "{}",
        d.said()
    );
    d.key(CTRL, Key::Z);
    d.app.pull();
    d.git_is_done();
    assert_eq!(d.said(), "Pulled 1 commit");
    assert_eq!(d.text(), "ONE\ntwo\nthree\n");

    // Both have new commits, in different files.
    theirs("c.txt", "c");
    fs::write(d.folder.join("b.txt"), "B\n").unwrap();
    d.git(&["commit", "-q", "-a", "-m", "mine"]);
    d.app.push();
    d.git_is_done();
    assert!(d.said().contains("Pull first"), "{}", d.said());
    d.app.pull();
    d.git_is_done();
    assert_eq!(d.said(), "Pulled 1 commit");
    assert_eq!(
        (d.on_disk("b.txt"), d.on_disk("c.txt")),
        ("B\n".into(), "c".into())
    );
    d.wait("two to push", &|d| d.drawn.contains("Push 2"));
    d.app.push();
    d.git_is_done();
    assert_eq!(d.said(), "Pushed 2 commits");

    // The same line, so nothing happens at all.
    git_in(&other, &["pull", "-q"]);
    theirs("a.txt", "theirs\ntwo\nthree\n");
    fs::write(d.folder.join("a.txt"), "mine\ntwo\nthree\n").unwrap();
    d.git(&["commit", "-q", "-a", "-m", "mine too"]);
    fs::write(d.folder.join("b.txt"), "not committed").unwrap();
    let before = git_in(&d.folder, &["rev-parse", "HEAD"]);
    d.app.pull();
    d.git_is_done();
    assert!(
        d.said().contains("in a.txt. Nothing was pulled"),
        "{}",
        d.said()
    );
    assert_eq!(git_in(&d.folder, &["rev-parse", "HEAD"]), before);
    assert_eq!(git_in(&d.folder, &["status", "--porcelain"]), "M b.txt");
    assert_eq!(d.on_disk("a.txt"), "mine\ntwo\nthree\n");
    assert_eq!(d.on_disk("b.txt"), "not committed");
    fs::remove_dir_all(around).unwrap();
}

#[test]
fn switching_branches() {
    let files = [("a.txt", "one"), (".gitignore", "secret.txt")];
    let (mut d, around) = Driver::online("branches", &files);
    d.open("a.txt");
    d.run(Command::SwitchBranch);
    d.wait("branches", &|d| d.drawn.contains("you are here"));
    d.type_text("my idea");
    d.step(vec![]);
    assert!(
        d.drawn.contains("Make a new branch: my-idea"),
        "{}",
        d.drawn
    );
    d.key(Modifiers::NONE, Key::Enter);
    d.git_is_done();
    assert_eq!(d.said(), "Now on the new branch my-idea");
    d.wait("the panel", &|d| d.drawn.contains("On my-idea"));

    // Typing the sign is as good as the command.
    d.run(Command::FindFile);
    d.type_text("#");
    d.wait("branches", &|d| d.drawn.contains("you are here"));
    d.app.close_picker();

    d.app.create_branch("no..good".into());
    d.git_is_done();
    assert!(d.said().contains("can't be called"), "{}", d.said());

    d.app.tabs[0].document.select(0, 3);
    d.type_text("two");
    d.key(CTRL, Key::S);
    d.git(&["commit", "-q", "-a", "-m", "idea"]);
    d.app.push();
    d.git_is_done();
    let switch = |d: &mut Driver, name: &str, remote: Option<&str>| {
        d.app.switch_branch(Branch {
            name: name.into(),
            remote: remote.map(Into::into),
            current: false,
        });
        d.git_is_done();
    };
    switch(&mut d, "main", None);
    assert_eq!(
        (d.said().as_str(), d.text().as_str()),
        ("Now on main", "one")
    );

    // Unsaved text, files that aren't committed and ignored ones are never written over.
    d.type_text("x");
    switch(&mut d, "my-idea", None);
    assert!(d.said().contains("Save it first"), "{}", d.said());
    d.key(CTRL, Key::S);
    switch(&mut d, "my-idea", None);
    assert!(d.said().contains("overwrite a.txt"), "{}", d.said());
    assert_eq!(d.on_disk("a.txt"), d.text());
    d.git(&["checkout", "-q", "a.txt"]);
    d.git(&["switch", "-q", "my-idea"]);
    fs::write(d.folder.join("secret.txt"), "theirs").unwrap();
    d.git(&["add", "-f", "secret.txt"]);
    d.git(&["commit", "-q", "-m", "secret"]);
    d.git(&["switch", "-q", "main"]);
    fs::write(d.folder.join("secret.txt"), "mine").unwrap();
    switch(&mut d, "my-idea", None);
    assert!(d.said().contains("secret.txt"), "{}", d.said());
    assert_eq!(d.on_disk("secret.txt"), "mine");
    fs::remove_file(d.folder.join("secret.txt")).unwrap();

    // A branch that is only online.
    d.git(&["branch", "-q", "-D", "my-idea"]);
    d.run(Command::SwitchBranch);
    d.wait("branches", &|d| d.drawn.contains("only on origin"));
    d.app.close_picker();
    switch(&mut d, "my-idea", Some("origin"));
    assert_eq!(d.said(), "Now on my-idea");
    assert_eq!(d.on_disk("a.txt"), "two");
    d.wait("online", &|d| d.drawn.contains("On my-idea"));
    d.app.pull();
    d.git_is_done();
    assert_eq!(d.said(), "Nothing new to pull");
    fs::remove_dir_all(around).unwrap();
}

/// Stands in for Claude. It gives the replies in order, and keeps what it was sent.
struct FakeClaude {
    address: String,
    asked: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

/// One part of a reply: text, or a request for a tool.
enum Part<'a> {
    Says(&'a str),
    Wants(&'a str, Value),
}

use Part::{Says, Wants};

/// A whole reply, as it is sent in pieces. `refused` makes it a refusal.
fn reply(parts: &[Part], stop: &str) -> String {
    let mut events = vec![json!({ "type": "message_start", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": [], "stop_reason": null, "stop_sequence": null,
        "usage": { "input_tokens": 1000, "output_tokens": 1 },
    }})];
    for (index, part) in parts.iter().enumerate() {
        let (start, delta) = match part {
            Says(text) => (
                json!({ "type": "text", "text": "" }),
                json!({ "type": "text_delta", "text": text }),
            ),
            Wants(name, input) => (
                json!({ "type": "tool_use", "id": format!("call_{name}_{index}"),
                        "name": name, "input": {} }),
                json!({ "type": "input_json_delta", "partial_json": input.to_string() }),
            ),
        };
        events.push(json!({ "type": "content_block_start", "index": index,
                            "content_block": start }));
        events.push(json!({ "type": "content_block_delta", "index": index, "delta": delta }));
        events.push(json!({ "type": "content_block_stop", "index": index }));
    }
    events.push(json!({ "type": "message_delta",
        "delta": { "stop_reason": stop, "stop_sequence": null },
        "usage": { "output_tokens": 100 } }));
    events.push(json!({ "type": "message_stop" }));
    let line = |event: &Value| {
        let name = event["type"].as_str().unwrap();
        format!("event: {name}\ndata: {event}\n\n")
    };
    let body: String = events.iter().map(line).collect();
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}")
}

fn refused_key() -> String {
    let body = json!({ "type": "error", "error": {
        "type": "authentication_error", "message": "invalid x-api-key" } });
    let body = body.to_string();
    let length = body.len();
    format!(
        "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\n\
         content-length: {length}\r\nconnection: close\r\n\r\n{body}"
    )
}

impl FakeClaude {
    /// After the last reply, it never finishes answering.
    fn start(replies: Vec<String>) -> Self {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let keep = asked.clone();
        std::thread::spawn(move || {
            let mut replies = replies.into_iter();
            let mut waiting = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim().to_lowercase();
                    if let Some(number) = line.strip_prefix("content-length:") {
                        length = number.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                keep.lock()
                    .unwrap()
                    .push(serde_json::from_slice(&body).unwrap());
                match replies.next() {
                    Some(reply) => {
                        stream.write_all(reply.as_bytes()).unwrap();
                        // Hanging up at once can lose what is still on its way.
                        stream.shutdown(std::net::Shutdown::Write).unwrap();
                        std::thread::spawn(move || {
                            let _ = reader.read_to_end(&mut Vec::new());
                        });
                    }
                    None => waiting.push(stream),
                }
            }
        });
        Self { address, asked }
    }

    fn requests(&self) -> Vec<Value> {
        self.asked.lock().unwrap().clone()
    }

    /// What the last tools gave back: the text, and whether it is an error.
    fn results(&self) -> Vec<(String, bool)> {
        let requests = self.requests();
        let messages = requests.last().unwrap()["messages"].as_array().unwrap();
        let content = messages.last().unwrap()["content"].as_array().unwrap();
        let results = content.iter().filter(|it| it["type"] == "tool_result");
        let read = |it: &Value| {
            let text = match &it["content"] {
                Value::String(text) => text.clone(),
                parts => parts[0]["text"].as_str().unwrap().to_string(),
            };
            (text, it["is_error"] == true)
        };
        results.map(read).collect()
    }
}

impl Driver {
    fn ask_claude(&mut self, words: &str, replies: Vec<String>) -> FakeClaude {
        let claude = FakeClaude::start(replies);
        self.app.agent.server = Some(claude.address.clone());
        self.app.new_chat();
        self.app.allow_agent();
        self.app.agent.words = words.into();
        self.app.ask_agent();
        claude
    }

    fn claude_is_done(&mut self) {
        self.wait("agent", &|d| !d.app.agent.busy);
        for said in &self.app.agent.said {
            if let agent::Said::Trouble(text) = said {
                println!("trouble: {text}");
            }
        }
        self.step(vec![]);
    }
}

#[test]
fn the_agent_is_off_until_it_is_turned_on() {
    let mut d = Driver::new("agent-off", &[("a.txt", "one")]);
    let claude = FakeClaude::start(vec![reply(&[Says("Hello **you**")], "end_turn")]);
    d.app.agent.server = Some(claude.address.clone());
    d.open("a.txt");
    d.key(CTRL.plus(Modifiers::SHIFT), Key::A);
    d.step(vec![]);
    assert!(d.drawn.contains("Turn on for this folder"));
    d.app.agent.words = "hi".into();
    d.app.ask_agent();
    d.settle();
    assert!(claude.requests().is_empty() && !d.app.agent.busy);

    let at = d.in_terminal("Turn on for this folder");
    d.click(at, Modifiers::NONE);
    d.step(vec![]);
    assert_eq!(d.app.agent.allowed, [d.folder.clone()]);
    d.app.agent.words.clear();
    d.step(vec![]);
    d.type_text("What is this?");
    assert_eq!(d.text(), "one", "typing goes to the agent only");
    d.key(Modifiers::NONE, Key::Enter);
    d.claude_is_done();
    assert!(d.drawn.contains("What is this?") && d.drawn.contains("Hello **you**"));
    assert!(d.drawn.contains("about $0.01"), "{}", d.drawn);
    let request = &claude.requests()[0];
    assert_eq!(request["model"], "claude-opus-5-5");
    let sent = request["messages"][0]["content"].to_string();
    assert!(
        sent.contains("a.txt is open, and the cursor is on line 1"),
        "{sent}"
    );
    assert!(d.app.agent.words.is_empty());
}

#[test]
fn words_in_the_chat_can_be_copied() {
    let mut d = Driver::new("agent-copy", &[("a.txt", "one\ntwo\n")]);
    d.open("a.txt");
    let answer = "Some useful words\n```\nlet a = 1;\n```\nDone";
    let _claude = d.ask_claude("Hello", vec![reply(&[Says(answer)], "end_turn")]);
    d.app.toggle_agent();
    d.app.toggle_agent();
    d.claude_is_done();
    d.app.focus_editor = true;
    d.step(vec![]);
    let select = |d: &mut Driver, word: &str| {
        let at = d.in_terminal(word) + vec2(12.0, 0.0);
        d.pause();
        d.click(at, Modifiers::NONE);
        d.click(at, Modifiers::NONE);
        d.step(vec![]);
        at
    };

    // The file keeps the keyboard, but it isn't the one that is copied.
    let at = select(&mut d, "useful");
    d.step(vec![Event::Copy]);
    assert_eq!(d.clipboard, "useful");
    d.clipboard.clear();
    d.step(vec![Event::Cut]);
    assert_eq!(
        (d.clipboard.as_str(), d.text().as_str()),
        ("useful", "one\ntwo\n")
    );

    // The menu has the words that are selected, and also everything.
    d.clipboard.clear();
    d.right_click(at);
    assert!(d.drawn.contains("Copy the whole answer"), "{}", d.drawn);
    d.choose("Copy");
    assert_eq!(d.clipboard, "useful");
    d.right_click(at);
    assert!(!d.drawn.contains("Copy\n"), "nothing is selected any more");
    d.choose("Copy the whole answer");
    assert_eq!(d.clipboard.replace('\r', ""), answer);

    // Code has a button for it.
    let code = d.in_terminal("let a = 1;");
    d.step(vec![Event::PointerMoved(code)]);
    d.step(vec![]);
    let button = d.ctx.viewport(|viewport| {
        let widgets = viewport.prev_pass.widgets.layers();
        let all = widgets.flat_map(|(_, widgets)| widgets.iter());
        let small = all.filter(|it| it.rect.size() == vec2(24.0, 22.0));
        small.map(|it| it.rect.center()).next().unwrap()
    });
    d.click(button, Modifiers::NONE);
    assert_eq!(d.clipboard, "let a = 1;");

    // Whatever was used last is what gets copied.
    select(&mut d, "useful");
    d.type_text("x");
    d.step(vec![Event::Copy]);
    assert_eq!(d.clipboard.trim_end(), "xone");
    select(&mut d, "useful");
    let two = d.app.tab().unwrap().caret.unwrap().center();
    d.click(two, Modifiers::NONE);
    d.step(vec![Event::Copy]);
    assert_eq!(d.clipboard.trim_end(), "xone");
}

#[test]
fn the_agent_edits_open_tabs_and_it_can_be_undone() {
    let files = [
        ("a.txt", "one\r\ntwo\r\n"),
        ("b.txt", "bee"),
        ("d.txt", "dee"),
    ];
    let mut d = Driver::new("agent-edit", &files);
    d.open("a.txt");
    d.type_text("my ");
    let edit = |path: &str, old: &str, new: &str| {
        let input = json!({ "path": path, "old_text": old, "new_text": new });
        Wants("edit_file", input)
    };
    let first = [
        Says("Let me look."),
        Wants("read_file", json!({ "path": "a.txt" })),
        Wants("search", json!({ "pattern": "^(my|bee)" })),
        Wants("list_files", json!({})),
        edit("a.txt", "two\n", "2\nthree\n"),
        edit("b.txt", "bee", "buzz"),
        edit("d.txt", "dee", "done"),
        edit("b.txt", "missing", "x"),
        edit("b.txt", "z", "x"),
        Wants("read_file", json!({ "file": "a.txt" })),
        Wants("create_file", json!({ "path": "new/c.txt", "text": "sea" })),
        Wants("create_file", json!({ "path": "../c.txt", "text": "sea" })),
        Wants("create_file", json!({ "path": "b.txt", "text": "sea" })),
    ];
    let replies = vec![
        reply(&first, "tool_use"),
        reply(&[Says("All done.")], "end_turn"),
    ];
    let claude = d.ask_claude("Change it", replies);
    d.claude_is_done();
    let results = claude.results();
    assert_eq!(results[0].0, "1\tmy one\n2\ttwo\n3\t\n");
    assert_eq!(results[1].0, "a.txt:1: my one\nb.txt:1: bee");
    assert!(results[2].0.contains("a.txt\nb.txt"), "{}", results[2].0);
    let failed: Vec<bool> = results.iter().map(|it| it.1).collect();
    let (good, bad) = (false, true);
    assert_eq!(
        failed,
        [
            good, good, good, good, good, good, bad, bad, bad, good, bad, bad
        ]
    );

    assert_eq!((d.app.active, d.text().as_str()), (0, "my one\n2\nthree\n"));
    assert_eq!(d.cursor(), (0, 3), "the user's cursor stays");
    assert_eq!(d.app.tabs[1].document.text(), "buzz");
    assert_eq!(d.on_disk("b.txt"), "bee", "nothing is written");
    assert!(!d.folder.join("new").exists());
    assert!(d.drawn.contains("All done.") && d.drawn.contains("Changed 4 files"));

    // A file that the user went on with is left alone.
    d.app.tabs[2].document.select(0, 0);
    d.app.tabs[2]
        .document
        .replace_ranges(vec![(0..0, "mine ".into())]);
    let at = d.in_terminal("Undo its changes");
    d.click(at, Modifiers::NONE);
    assert_eq!(d.text(), "my one\ntwo\n");
    assert_eq!(d.app.tabs[1].document.text(), "bee");
    assert_eq!(d.app.tabs[2].document.text(), "mine done");
    assert_eq!(d.app.tabs.len(), 3, "the new file is gone");

    // New files make their folder when they are saved.
    let make = [Wants(
        "create_file",
        json!({ "path": "new/c.txt", "text": "sea" }),
    )];
    let replies = vec![
        reply(&make, "tool_use"),
        reply(&[Says("Made.")], "end_turn"),
    ];
    d.ask_claude("Make it", replies);
    d.claude_is_done();
    let ctx = d.ctx.clone();
    d.app.run(Command::SaveAll, &ctx);
    d.wait("saved", &|d| d.app.unsaved().is_empty());
    assert_eq!(d.on_disk("new/c.txt"), "sea");
    assert_eq!(d.on_disk("a.txt"), "my one\r\ntwo\r\n");
}

#[test]
fn typing_between_two_of_its_edits_is_never_undone() {
    let mut d = Driver::new("agent-mixed", &[("a.txt", "one two")]);
    d.open("a.txt");
    let edit = |old: &str, new: &str| {
        let input = json!({ "path": "a.txt", "old_text": old, "new_text": new });
        reply(&[Wants("edit_file", input)], "tool_use")
    };
    let ask = reply(
        &[Wants(
            "run_command",
            json!({ "command": "echo", "reason": "r" }),
        )],
        "tool_use",
    );
    let done = reply(&[Says("Done")], "end_turn");
    let claude = d.ask_claude("go", vec![edit("one", "1"), ask, edit("two", "2"), done]);
    d.wait("question", &|d| d.drawn.contains("Claude wants to run"));
    d.app.tabs[0]
        .document
        .replace_ranges(vec![(0..0, "mine ".into())]);
    d.app.answer_agent(false);
    d.claude_is_done();
    assert_eq!(claude.requests().len(), 4);
    assert!(d.text().contains("mine") && d.text().contains('2'));
    let text = d.text();
    d.app.undo_agent();
    assert_eq!(d.text(), text);
}

#[test]
fn the_agent_never_reads_hidden_or_ignored_files() {
    let files = [
        (".gitignore", "secret.txt"),
        ("secret.txt", "password"),
        (".env", "password"),
        ("a.txt", "a"),
    ];
    let mut d = Driver::new("agent-secret", &files);
    let outside = d.folder.with_extension("outside");
    fs::write(&outside, "password").unwrap();
    d.open("secret.txt");
    d.type_text("x");
    let mut wants = Vec::new();
    let outside_name = outside.to_string_lossy().to_string();
    let up = format!("../{}", outside.file_name().unwrap().to_string_lossy());
    for path in ["secret.txt", ".env", ".git/config", &outside_name, &up] {
        wants.push(Wants("read_file", json!({ "path": path })));
    }
    wants.push(Wants("search", json!({ "pattern": "password" })));
    wants.push(Wants("list_files", json!({})));
    let replies = vec![reply(&wants, "tool_use"), reply(&[Says("No.")], "end_turn")];
    let claude = d.ask_claude("Read my secrets", replies);
    d.claude_is_done();
    fs::remove_file(outside).unwrap();
    let results = claude.results();
    assert!(results[..5].iter().all(|it| it.1), "{results:?}");
    assert_eq!(results[5].0, "No matches");
    assert_eq!(results[6].0, "a.txt");
    let sent = claude.requests()[0]["messages"].to_string();
    assert!(!sent.contains("secret.txt"), "{sent}");
}

#[cfg(windows)]
#[test]
fn the_agent_runs_a_command_only_after_a_yes() {
    let mut d = Driver::new("agent-command", &[("a.txt", "one")]);
    d.open("a.txt");
    d.type_text("my ");
    let run = |command: &str| {
        let input = json!({ "command": command, "reason": "To see it" });
        reply(&[Wants("run_command", input)], "tool_use")
    };
    let see = "Get-Content a.txt; Set-Content b.txt made; cmd /c exit 3";
    let done = || reply(&[Says("Done")], "end_turn");
    let claude = d.ask_claude("go", vec![run(see), run("Remove-Item a.txt"), done()]);
    d.wait("question", &|d| d.drawn.contains("Claude wants to run"));
    d.settle();
    assert!(d.drawn.contains(see) && d.drawn.contains("To see it"));
    assert!(!d.folder.join("b.txt").exists(), "it waits");
    assert_eq!(d.on_disk("a.txt"), "one");
    let at = d.in_terminal("Save all and run");
    d.click(at, Modifiers::NONE);
    assert_eq!(d.on_disk("a.txt"), "one", "there is time to read it first");
    let read_it = std::time::Duration::from_millis(800);
    std::thread::sleep(read_it);
    d.click(at, Modifiers::NONE);
    d.wait("second", &|d| d.drawn.contains("Remove-Item"));
    let (text, failed) = claude.results().remove(0);
    assert!(text.contains("ended with code 3") && !failed, "{text}");
    assert!(text.contains("my one"), "it was saved first: {text}");
    assert!(d.folder.join("b.txt").exists());
    std::thread::sleep(read_it);
    d.step(vec![]);
    let at = d.in_terminal("Don't run");
    d.click(at, Modifiers::NONE);
    d.claude_is_done();
    assert!(d.folder.join("a.txt").exists());
    let (text, failed) = claude.results().remove(0);
    assert!(failed && text.contains("didn't agree"));

    // Stopping also stops the command, and the chat can go on.
    let slow = "Start-Sleep 3; Set-Content late.txt x";
    let claude = d.ask_claude("go", vec![run(slow), done()]);
    d.wait("question", &|d| d.drawn.contains("Claude wants to run"));
    d.app.answer_agent(true);
    d.settle();
    d.app.stop_agent();
    d.claude_is_done();
    assert!(d.drawn.contains("Stopped"));
    std::thread::sleep(std::time::Duration::from_millis(3500));
    assert!(!d.folder.join("late.txt").exists());
    d.app.agent.words = "go on".into();
    d.app.ask_agent();
    d.claude_is_done();
    let request = claude.requests().pop().unwrap();
    let sent = request["messages"].to_string();
    assert!(sent.contains("The user stopped this") && sent.contains("go on"));
}

#[test]
fn the_agent_explains_what_goes_wrong() {
    let mut d = Driver::new("agent-trouble", &[("a.txt", "one")]);
    let hello = reply(&[Says("Hello")], "end_turn");
    let claude = d.ask_claude("hi", vec![refused_key(), hello]);
    d.claude_is_done();
    assert!(d.drawn.contains("The key wasn't accepted"), "{}", d.drawn);
    d.app.use_agent_key("another".into());
    d.claude_is_done();
    assert!(d.drawn.contains("Hello"));
    let first = claude.requests()[0]["messages"].clone();
    assert_eq!(claude.requests()[1]["messages"], first);

    // Nothing is done with a request that was declined or cut off.
    let edit = || {
        let input = json!({ "path": "a.txt", "old_text": "one", "new_text": "x" });
        [Wants("edit_file", input)]
    };
    let cut = reply(&edit(), "max_tokens");
    d.ask_claude("hi", vec![reply(&edit(), "refusal"), cut]);
    d.claude_is_done();
    assert!(d.drawn.contains("Claude declined"), "{}", d.drawn);
    d.app.agent.words = "again".into();
    d.app.ask_agent();
    d.claude_is_done();
    assert!(d.drawn.contains("was cut off"), "{}", d.drawn);
    assert!(d.app.tabs.iter().all(|tab| !tab.document.is_dirty()));

    // It can be stopped while nothing comes.
    let claude = d.ask_claude("hi", vec![]);
    d.wait("asked", &|_| !claude.requests().is_empty());
    d.app.stop_agent();
    d.claude_is_done();
    assert!(d.drawn.contains("Stopped"));
}

#[cfg(windows)]
#[test]
fn claude_code_opens_in_the_terminal() {
    let mut d = Driver::new("claude-code", &[("a.txt", "one")]);
    d.open("a.txt");
    d.app.terminals.find_claude = || None;
    d.run(Command::OpenClaudeCode);
    assert!(d.said().contains("isn't installed"), "{}", d.said());
    assert!(!d.app.terminals.open);

    d.open_terminal();
    d.app.terminals.find_claude = || Some("C:\\Windows\\System32\\cmd.exe".into());
    d.run(Command::OpenClaudeCode);
    d.wait("started", &|d| d.app.terminals.list.len() == 2);
    assert!(d.drawn.contains("Claude Code") && !d.drawn.contains("Claude Code 2"));
    assert!(d.terminal_focused());
    // It can change files without Enter being pressed.
    d.wait("prompt", &|d| d.drawn.contains('>'));
    d.settle();
    fs::write(d.folder.join("a.txt"), "two").unwrap();
    d.type_text("x");
    d.wait("changed", &|d| d.text() == "two");

    // It is started once for a folder, and says when it can't see everything.
    d.app.terminals.open = false;
    d.app.tabs[0]
        .document
        .replace_ranges(vec![(0..0, "my ".into())]);
    d.run(Command::OpenClaudeCode);
    d.step(vec![]);
    assert!(d.app.terminals.open && d.app.terminals.list.len() == 2);
    assert!(d.said().contains("only sees saved files"), "{}", d.said());
}

#[test]
fn looking_at_one_file_keeps_the_last_project() {
    let mut d = Driver::new("visit", &[("a.txt", "a"), ("b.txt", "b")]);
    d.open("a.txt");
    let last = || {
        let files = vec![(PathBuf::from("mine.rs"), 3)];
        Session {
            folder: Some("mine".into()),
            files,
            ..Session::default()
        }
    };
    let saved = d.app.session_to_save(last());
    assert_eq!(saved.folder, Some(d.folder.clone()));

    // As when a file is opened with Raiju from somewhere else.
    let file = d.folder.join("b.txt");
    d.app = App::new(&d.ctx, Session::default(), vec![file]);
    d.step(vec![]);
    assert_eq!(d.text(), "b");
    d.app.size = 20.0;
    let saved = d.app.session_to_save(last());
    assert_eq!(saved.folder, Some("mine".into()));
    assert_eq!(saved.files, [("mine.rs".into(), 3)]);
    assert_eq!(saved.size, 20.0, "other choices are kept");

    // Choosing a folder there makes it the project.
    d.app.open_folder(d.folder.clone());
    let saved = d.app.session_to_save(last());
    assert_eq!(saved.folder, Some(d.folder.clone()));
}
