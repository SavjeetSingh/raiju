//! Menus for a right-click, and the boxes to type in and words to select that have one.

use eframe::egui::{
    Button, CornerRadius, Frame, Id, Label, Margin, Popup, Rect, Response, RichText, Sense,
    SetOpenCommand, Stroke, TextEdit, Ui, ViewportCommand, pos2, text::CCursorRange, vec2,
};

use crate::{
    clipboard,
    commands::{self, Command},
    glass, icons,
    theme::Theme,
    widgets::WithHint,
};

/// Shows a menu after a right-click on something.
pub fn menu(on: &Response, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    show(on, on.secondary_clicked(), theme, add);
}

fn show(on: &Response, clicked: bool, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let mut popup = Popup::context_menu(on).frame(Frame::NONE);
    if clicked {
        popup = popup.open_memory(SetOpenCommand::Bool(true));
    }
    fill(popup, theme, add);
}

/// Shows a list below a button after a click on it.
pub fn list(below: &Response, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let popup = Popup::menu(below).frame(Frame::NONE);
    fill(popup, theme, |ui| {
        // As wide as the button, with what is around the list.
        ui.set_min_width(below.rect.width() - 12.0);
        add(ui);
    });
}

fn fill(popup: Popup, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    popup.show(|ui| {
        let glass = glass::popup(theme).inner_margin(5).radius(12.0);
        glass.show(ui, |ui| {
            ui.set_min_width(190.0);
            ui.spacing_mut().button_padding = vec2(10.0, 4.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            let widgets = &mut ui.visuals_mut().widgets;
            for style in [&mut widgets.hovered, &mut widgets.active] {
                style.weak_bg_fill = theme.border;
                style.corner_radius = CornerRadius::same(8);
            }
            add(ui);
        });
    });
}

/// A row in a menu, with its keys on the right. Choosing it closes the menu.
pub fn row(ui: &mut Ui, name: &str, keys: &str, theme: &Theme) -> bool {
    row_if(ui, true, name, keys, theme)
}

/// A row that is grey unless it can be used.
pub fn row_if(ui: &mut Ui, ready: bool, name: &str, keys: &str, theme: &Theme) -> bool {
    let keys = RichText::new(keys).size(12.0).color(theme.dim);
    let button = Button::new(name).shortcut_text(keys);
    let chosen = ui.add_enabled(ready, button).clicked();
    if chosen {
        ui.close();
    }
    chosen
}

/// A row in a list of choices, with a tick if it is the current one.
pub fn choice(ui: &mut Ui, name: &str, current: bool, theme: &Theme) -> bool {
    let button = ui.button(name);
    if current {
        let at = button.rect.right_center() - vec2(16.0, 0.0);
        icons::CHECK.paint(ui.painter(), at, 14.0, theme.text);
    }
    if button.clicked() {
        ui.close();
    }
    button.clicked()
}

/// The menu for the text of a file. Returns what was chosen.
pub fn for_text(on: &Response, theme: &Theme) -> Option<Command> {
    let clipboard = [
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::SelectAll,
    ];
    let names = [
        Command::GoToDefinition,
        Command::FindUses,
        Command::RenameEverywhere,
        Command::QuickFix,
    ];
    let mut chosen = None;
    menu(on, theme, |ui| {
        for (index, command) in clipboard.into_iter().chain(names).enumerate() {
            if index == clipboard.len() {
                ui.separator();
            }
            let entry = commands::entry(command);
            if row(ui, entry.name, &commands::keys_text(entry), theme) {
                chosen = Some(command);
            }
        }
    });
    chosen
}

/// A menu that only copies something.
pub fn copies(on: &Response, name: &str, text: &str, theme: &Theme) {
    menu(on, theme, |ui| {
        if row(ui, name, "", theme) {
            ui.ctx().copy_text(text.to_string());
        }
    });
}

/// How a box to type in looks. `left` is the space before the text.
fn frame(ui: &Ui, name: &str, left: i8, theme: &Theme) -> Frame {
    let line = match ui.memory(|memory| memory.has_focus(Id::unique(name))) {
        true => theme.focus(),
        false => theme.line,
    };
    let around = Margin {
        left,
        ..Margin::symmetric(9, 5)
    };
    Frame::new()
        .fill(theme.well)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(8)
        .inner_margin(around)
}

/// A box to type in. The name tells it apart from the others, also in the next frame.
pub fn text_box(ui: &mut Ui, name: &str, edit: TextEdit, theme: &Theme) -> Response {
    let frame = frame(ui, name, 9, theme);
    bare_box(ui, name, edit.frame(frame), theme)
}

/// A box to type in what to look for.
pub fn search_box(ui: &mut Ui, name: &str, edit: TextEdit, theme: &Theme) -> Response {
    let frame = frame(ui, name, 29, theme);
    let response = bare_box(ui, name, edit.frame(frame), theme);
    let place = pos2(response.rect.left() + 16.0, response.rect.center().y);
    icons::SEARCH.paint(ui.painter(), place, 14.0, theme.dim);
    response
}

/// The same with a frame that the caller chooses.
pub fn bare_box(ui: &mut Ui, name: &str, edit: TextEdit, theme: &Theme) -> Response {
    let id = Id::unique(name);
    let state = TextEdit::load_state(ui.ctx(), id);
    let range = state.and_then(|state| state.cursor.char_range());
    let selected = range.is_some_and(|range| !range.is_empty());
    // Without the keyboard, the box doesn't show what is selected in it.
    let shown = selected && ui.memory(|memory| memory.has_focus(id));
    let (response, clicked) = keeping_selection(ui, shown, |ui| ui.add(edit.id(id)));
    let remembered = id.with("selected");
    if clicked {
        ui.data_mut(|data| data.insert_temp(remembered, range.unwrap_or_default()));
    }
    show(&response, clicked, theme, |ui| {
        // The click on the menu takes the keyboard from the box, which then forgets this.
        let range: CCursorRange = ui
            .data(|data| data.get_temp(remembered))
            .unwrap_or_default();
        for (name, keys, ready, wanted) in [
            (
                "Cut",
                "Ctrl+X",
                !range.is_empty(),
                ViewportCommand::RequestCut,
            ),
            (
                "Copy",
                "Ctrl+C",
                !range.is_empty(),
                ViewportCommand::RequestCopy,
            ),
            ("Paste", "Ctrl+V", true, ViewportCommand::RequestPaste),
        ] {
            if row_if(ui, ready, name, keys, theme) {
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), id);
                ask_for(ui, &response, wanted);
            }
        }
    });
    response
}

/// A box for something secret, which can be pasted but not copied.
pub fn secret_box(ui: &mut Ui, name: &str, edit: TextEdit, theme: &Theme) -> Response {
    let frame = frame(ui, name, 9, theme);
    let response = ui.add(edit.id(Id::unique(name)).password(true).frame(frame));
    menu(&response, theme, |ui| {
        if row(ui, "Paste", "Ctrl+V", theme) {
            ask_for(ui, &response, ViewportCommand::RequestPaste);
        }
    });
    response
}

/// The clipboard answers in the next frame, to whatever has the keyboard then.
fn ask_for(ui: &Ui, response: &Response, wanted: ViewportCommand) {
    response.request_focus();
    ui.ctx().send_viewport_cmd(wanted);
}

/// Has to come before the first of the `words` that are drawn together.
pub fn look_for_words(ui: &Ui) {
    if ui.input(|input| input.pointer.secondary_pressed()) {
        clipboard::look_at_words(ui.ctx());
    }
}

/// Words that can be selected. The menu copies those, or else all of `whole`.
pub fn words(ui: &mut Ui, text: RichText, whole: (&str, &str), theme: &Theme) -> Response {
    let label = Label::new(text).wrap().selectable(true);
    let (response, clicked) = keeping_selection(ui, true, |ui| ui.add(label));
    let several = response.double_clicked() || response.triple_clicked();
    if response.clicked() && !several && !ui.input(|input| input.modifiers.shift) {
        // A click selects nothing, but egui still remembers its place.
        clipboard::unselect_words(ui.ctx());
    }
    show(&response, clicked, theme, |ui| {
        let selected = clipboard::seen_words(ui.ctx());
        if !selected.is_empty() && row(ui, "Copy", "Ctrl+C", theme) {
            ui.ctx().copy_text(selected);
        }
        let (name, whole) = whole;
        if row(ui, name, "", theme) {
            ui.ctx().copy_text(whole.to_string());
        }
    });
    response
}

/// How long the tick stays after copying, in seconds.
const COPIED: f64 = 1.4;

/// A button in the corner of something, while the pointer is there. It copies `text`.
pub fn copy_button(ui: &mut Ui, on: &Response, text: &str, theme: &Theme) {
    let id = on.id.with("copy");
    let now = ui.input(|input| input.time);
    let since = ui.data(|data| data.get_temp::<f64>(id)).map(|at| now - at);
    let copied = since.is_some_and(|since| since < COPIED);
    if !copied && !ui.rect_contains_pointer(on.rect) {
        return;
    }
    let corner = on.rect.right_top() + vec2(-17.0, 16.0);
    let place = Rect::from_center_size(corner, vec2(24.0, 22.0));
    let button = ui.interact(place, id, Sense::click());
    let (icon, color) = match (copied, button.hovered()) {
        (true, _) => (icons::CHECK, theme.accent),
        (_, true) => (icons::COPY, theme.text),
        _ => (icons::COPY, theme.dim),
    };
    ui.painter().rect_filled(place, 7.0, theme.menu);
    icon.paint(ui.painter(), place.center(), 14.0, color);
    if copied {
        let left = COPIED - since.unwrap_or(0.0);
        ui.ctx().request_repaint_after_secs(left as f32);
    }
    if button.with_hint("Copy").clicked() {
        ui.ctx().copy_text(text.to_string());
        ui.data_mut(|data| data.insert_temp(id, now));
    }
}

/// For egui, every button of the mouse starts a new selection. The right one is for the menu,
/// so while something is selected, it is kept from what `add` draws. Also returns whether that
/// button was just clicked there.
fn keeping_selection(
    ui: &mut Ui,
    selected: bool,
    add: impl FnOnce(&mut Ui) -> Response,
) -> (Response, bool) {
    let (held, clicked) = ui.input(|input| {
        let pointer = &input.pointer;
        let held = pointer.secondary_down() || pointer.secondary_released();
        (held, pointer.secondary_clicked())
    });
    let hidden =
        (selected && held).then(|| ui.input_mut(|input| std::mem::take(&mut input.pointer)));
    let response = add(ui);
    if let Some(pointer) = hidden {
        ui.input_mut(|input| input.pointer = pointer);
    }
    let clicked = clicked && response.contains_pointer();
    (response, clicked)
}
