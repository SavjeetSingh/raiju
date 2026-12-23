use super::*;

/// Builds a document from text where `|` marks cursors.
fn with_cursors(marked: &str) -> Document {
    let mut carets = Vec::new();
    let mut text = String::new();
    let mut count = 0;
    for c in marked.chars() {
        if c == '|' {
            carets.push(Selection::caret(count));
        } else {
            text.push(c);
            count += 1;
        }
    }
    let mut document = Document::from_text(&text);
    document.set_selections(carets);
    document
}

fn marked(document: &Document) -> String {
    let mut chars: Vec<char> = document.text().chars().collect();
    let mut heads: Vec<usize> = document.selections().iter().map(|s| s.head).collect();
    heads.sort_unstable();
    for head in heads.into_iter().rev() {
        chars.insert(head, '|');
    }
    chars.into_iter().collect()
}

#[test]
fn typing_happens_at_every_cursor() {
    let mut d = with_cursors("a|\nb|\nc|");
    d.type_char('x');
    d.type_char('y');
    assert_eq!(marked(&d), "axy|\nbxy|\ncxy|");
}

#[test]
fn undo_steps_back_one_word_and_redo_returns() {
    let mut d = with_cursors("|");
    for c in "one two".chars() {
        d.type_char(c);
    }
    d.undo();
    assert_eq!(d.text(), "one ");
    d.undo();
    assert_eq!(d.text(), "");
    d.redo();
    d.redo();
    assert_eq!(marked(&d), "one two|");
}

#[test]
fn brackets_close_skip_and_delete_together() {
    let mut d = with_cursors("f|");
    d.type_char('(');
    assert_eq!(marked(&d), "f(|)");
    d.type_char(')');
    assert_eq!(marked(&d), "f()|");
    let mut d = with_cursors("f(|)");
    d.backspace();
    assert_eq!(marked(&d), "f|");
    let mut d = with_cursors("word|");
    d.type_char('"');
    assert_eq!(d.text(), "word\"", "no closing quote straight after a word");
}

#[test]
fn typing_a_bracket_surrounds_selections() {
    let mut d = Document::from_text("ab cd");
    d.set_selections(vec![Selection::new(0, 2), Selection::new(5, 3)]);
    d.type_char('(');
    assert_eq!(d.text(), "(ab) (cd)");
    assert_eq!(d.selections()[0].range(), 1..3);
    assert_eq!(d.primary(), Selection::new(8, 6));
}

#[test]
fn enter_keeps_indentation_and_opens_blocks() {
    let mut d = with_cursors("    fn x() {|}");
    d.new_line();
    assert_eq!(marked(&d), "    fn x() {\n        |\n    }");
    let mut d = with_cursors("    let a;|");
    d.new_line();
    assert_eq!(marked(&d), "    let a;\n    |");
}

#[test]
fn cursor_moves_over_whole_emoji_and_accents() {
    let mut d = with_cursors("|👨‍👩‍👧e\u{301}x");
    d.move_by(Motion::Right, false);
    assert_eq!(d.primary().head, 5);
    d.move_by(Motion::Right, false);
    assert_eq!(d.primary().head, 7);
    d.backspace();
    assert_eq!(d.text(), "👨‍👩‍👧x");
}

#[test]
fn up_and_down_remember_the_column() {
    let mut d = with_cursors("long line|\nab\nlong line");
    d.move_by(Motion::Down(1), false);
    assert_eq!(d.position(d.primary().head), (1, 2));
    d.move_by(Motion::Down(1), false);
    assert_eq!(d.position(d.primary().head), (2, 9));
}

#[test]
fn line_commands() {
    let mut d = with_cursors("a\nb|\nlonger");
    d.move_lines(true);
    assert_eq!(marked(&d), "a\nlonger\nb|");
    d.move_lines(true);
    assert_eq!(marked(&d), "a\nlonger\nb|", "already at the bottom");
    d.move_lines(false);
    assert_eq!(marked(&d), "a\nb|\nlonger");
    d.move_lines(false);
    assert_eq!(marked(&d), "b|\na\nlonger");
    d.duplicate_lines();
    assert_eq!(marked(&d), "b\nb|\na\nlonger");
    d.delete_lines();
    assert_eq!(d.text(), "b\na\nlonger");
    let mut last = with_cursors("a\nb|");
    last.delete_lines();
    assert_eq!(last.text(), "a");
}

#[test]
fn comments_toggle_both_ways() {
    let mut d = Document::from_text("    a\n\n  b");
    d.select_all();
    d.toggle_comment("//");
    assert_eq!(d.text(), "  //   a\n\n  // b");
    d.toggle_comment("//");
    assert_eq!(d.text(), "    a\n\n  b");
}

#[test]
fn indent_and_outdent_lines() {
    let mut d = Document::from_text("a\n\nb");
    d.select_all();
    d.indent();
    assert_eq!(d.text(), "    a\n\n    b");
    d.outdent();
    assert_eq!(d.text(), "a\n\nb");
    let mut d = with_cursors("ab|");
    d.indent();
    assert_eq!(marked(&d), "ab  |");
}

#[test]
fn next_occurrence_adds_cursors_and_wraps() {
    let mut d = with_cursors("foo bar |foo baz foo");
    for _ in 0..5 {
        d.select_next_occurrence();
    }
    assert_eq!(d.selections().len(), 3);
    d.type_char('x');
    assert_eq!(d.text(), "x bar x baz x");
}

#[test]
fn whole_lines_are_pasted_above() {
    let mut d = Document::from_text("one\ntwo\nthree");
    let line = d.copy();
    assert_eq!(line, "one\n");
    d.select(6, 6);
    d.paste_lines(&line);
    assert_eq!(d.text(), "one\none\ntwo\nthree");
    assert_eq!(d.position(d.primary().head), (2, 2), "still inside two");
    d.undo();
    assert_eq!(d.text(), "one\ntwo\nthree");

    // Something that is selected makes way, as with any other text.
    d.select(4, 7);
    d.paste_lines(&line);
    assert_eq!(d.text(), "one\none\n\nthree");
    d.undo();

    // Each cursor gets its own line back.
    d.set_selections(vec![Selection::caret(1), Selection::caret(5)]);
    let lines = d.copy();
    assert_eq!(lines, "one\ntwo\n");
    d.paste_lines(&lines);
    assert_eq!(d.text(), "one\none\ntwo\ntwo\nthree");
}

#[test]
fn copy_and_paste_with_several_cursors() {
    let mut d = Document::from_text("one two");
    d.set_selections(vec![Selection::new(0, 3), Selection::new(4, 7)]);
    let copied = d.copy();
    d.paste(&copied);
    assert_eq!(d.text(), "one two");
    let mut d = with_cursors("a|b\nc");
    assert_eq!(d.cut(), "ab\n");
    assert_eq!(d.text(), "c");
}

#[test]
fn brackets_find_their_partner() {
    let mut d = with_cursors("|(a(b)c)");
    assert_eq!(d.matching_bracket(), Some((0, 6)));
    d.select(7, 7);
    assert_eq!(d.matching_bracket(), Some((6, 0)));
}

#[test]
fn saving_keeps_the_file_format_and_tracks_unsaved_changes() {
    let folder = std::env::temp_dir().join(format!("raiju-test-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("file.txt");
    for original in ["\u{feff}a\r\nb\r\n", "a\nb", "mixed\r\nendings\nhere", ""] {
        fs::write(&path, original).unwrap();
        let mut d = Document::open(&path).unwrap();
        d.save_as(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    fs::write(&path, "a\r\nb").unwrap();
    let mut d = Document::open(&path).unwrap();
    assert!(!d.is_dirty());
    d.type_char('x');
    d.new_line();
    assert!(d.is_dirty());
    d.save_as(&path).unwrap();
    assert!(!d.is_dirty() && !d.changed_on_disk());
    assert_eq!(fs::read_to_string(&path).unwrap(), "x\r\na\r\nb");
    d.undo();
    assert!(d.is_dirty());
    d.redo();
    assert!(!d.is_dirty(), "redoing back to the saved text is clean");
    fs::write(&path, "changed elsewhere").unwrap();
    assert!(d.changed_on_disk());
    d.reload().unwrap();
    assert_eq!(d.text(), "changed elsewhere");
    let files = fs::read_dir(&folder).unwrap().count();
    assert_eq!(files, 1, "no temporary files left behind");
    fs::write(&path, [0xff, 0xfe, 0x41]).unwrap();
    assert!(Document::open(&path).is_err(), "refuses, not damages");
    fs::remove_dir_all(&folder).unwrap();
}

/// Thousands of random edits, checked against undo and redo.
#[test]
fn random_editing_always_undoes_exactly() {
    for seed in 1..100u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit.max(1) as u64) as usize
        };
        let original = "fn main() {\n    let é = \"日本\";\n\tx👍\n}\n\nend";
        let mut d = Document::from_text(original);
        for _ in 0..200 {
            let len = d.len() + 1;
            let action = random(22);
            match action {
                0 => d.select(random(len), random(len)),
                1 => d.add_selection(Selection::new(random(len), random(len))),
                2 => d.backspace(),
                3 => d.delete_forward(),
                4 => d.new_line(),
                5 => d.paste("a\nb"),
                6 => d.move_lines(random(2) == 0),
                7 => d.duplicate_lines(),
                8 => d.delete_lines(),
                9 => d.indent(),
                10 => d.outdent(),
                11 => d.toggle_comment("//"),
                12 => d.delete_word(random(2) == 0),
                13 => d.select_next_occurrence(),
                14 => d.add_cursor_vertically(random(2) == 0),
                15 => d.move_by(Motion::WordLeft, random(2) == 0),
                16 => d.move_by(Motion::Down(1), random(2) == 0),
                17 => d.undo(),
                18 => d.redo(),
                n => d.type_char(['(', 'z', ' '][n - 19]),
            }
            let sorted = d.sorted_selections();
            assert!(sorted.iter().all(|s| s.end() <= d.len()));
            assert!(
                sorted.windows(2).all(|w| w[0].end() <= w[1].start()),
                "seed {seed}, action {action}: {sorted:?}"
            );
        }
        while !d.redo.is_empty() {
            d.redo();
        }
        let last = d.text();
        while !d.undo.is_empty() {
            d.undo();
        }
        assert_eq!(d.text(), original, "seed {seed}");
        assert!(!d.is_dirty());
        while !d.redo.is_empty() {
            d.redo();
        }
        assert_eq!(d.text(), last, "seed {seed}");
    }
}
