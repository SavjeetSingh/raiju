//! The settings window.

use eframe::egui::{
    Align, Align2, Frame, Id, KeyboardShortcut, Layout, RichText, ScrollArea, Sense, TextEdit, vec2,
};

use super::*;
use crate::{
    document::set_tab_width,
    glass, icons, menus,
    widgets::{self, WithHint, choice, hint, icon_button, main_button, switch},
};

/// The settings window while it is open.
#[derive(Default)]
pub struct Options {
    filter: String,
    /// The command whose new keys are about to be pressed.
    recording: Option<Command>,
    /// What happened to the last keys, and whether that is an error.
    note: Option<(String, bool)>,
    fonts: Vec<&'static str>,
}

impl App {
    /// Puts the settings to use, everywhere.
    pub(super) fn apply_settings(&mut self, ctx: &Context) {
        set_tab_width(self.settings.tab_width);
        commands::customize(&self.settings.keys);
        theme::load_fonts(ctx, self.settings.font.as_deref());
    }

    fn change_settings(&mut self, ctx: &Context, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.apply_settings(ctx);
        self.dress_window();
        if let Err(error) = self.settings.save(self.home.as_deref()) {
            self.fail(format!("Can't save the settings: {error}"));
        }
    }

    pub(super) fn toggle_wrap(&mut self, ctx: &Context) {
        self.change_settings(ctx, |settings| settings.wrap = !settings.wrap);
        self.inform(match self.settings.wrap {
            true => "Long lines continue on the next row",
            false => "Long lines run off the side",
        });
        for tab in &mut self.tabs {
            tab.reveal(Reveal::Nearest);
        }
    }

    pub(super) fn open_options(&mut self) {
        self.options = Some(Options {
            fonts: theme::installed_fonts(),
            ..Options::default()
        });
    }

    /// Takes the keys for a command, if the window waits for them.
    pub(super) fn record_keys(&mut self, ctx: &Context) {
        let Some(command) = self.options.as_ref().and_then(|it| it.recording) else {
            return;
        };
        let mut pressed = None;
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                match event {
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => pressed = pressed.or(Some((*key, *modifiers))),
                    // The window system turns these keys into something else.
                    Event::Copy => pressed = Some((Key::C, egui::Modifiers::COMMAND)),
                    Event::Cut => pressed = Some((Key::X, egui::Modifiers::COMMAND)),
                    Event::Paste(_) => pressed = Some((Key::V, egui::Modifiers::COMMAND)),
                    Event::Text(_) => {}
                    _ => return true,
                }
                false
            });
        });
        let Some((key, modifiers)) = pressed else {
            return;
        };
        let keys = commands::plain_keys(key, modifiers);
        let note = if key == Key::Escape {
            None
        } else if let Err(reason) = may_use(&keys) {
            Some((reason.to_string(), true))
        } else {
            let mut loser = None;
            self.change_settings(ctx, |settings| loser = settings.assign(command, keys));
            loser.map(|name| (format!("“{name}” had these keys, and lost them"), false))
        };
        if let Some(options) = &mut self.options {
            // After a mistake, the window keeps waiting for better ones.
            let wrong = note.as_ref().is_some_and(|(_, is_error)| *is_error);
            options.recording = options.recording.filter(|_| wrong);
            options.note = note;
        }
    }

    pub fn options_window(&mut self, ui: &mut Ui, theme: &Theme) {
        let Some(mut options) = self.options.take() else {
            return;
        };
        let ctx = ui.ctx().clone();
        let before = self.settings.clone();
        let mut settings = self.settings.clone();
        let mut run = None;
        let mut close = false;
        let room = ctx.content_rect();
        let recording = options.recording.is_some();
        let modal = glass::modal(Id::unique("settings"), &ctx, theme, |ui| {
            ui.set_width(580.0f32.min(room.width() - 60.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.label(widgets::title("Settings", theme));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = icon_button(ui, icons::CROSS, "Close (Esc)", false, theme).clicked();
                });
            });
            ui.add_space(10.0);
            // In a low window, all of it scrolls.
            let most = room.height() - 170.0;
            ScrollArea::vertical()
                .id_salt("settings")
                .max_height(most)
                .min_scrolled_height(most)
                .show(ui, |ui| {
                    let mut light = self.light;
                    option(ui, "Colours", "", theme, |ui| {
                        choice(ui, &mut light, &[(false, "Dark"), (true, "Light")], theme);
                    });
                    if light != self.light {
                        run = Some(Command::ToggleTheme);
                    }
                    let about = "Shows the blurred desktop behind Raiju. Needs Windows 11, with its own \
                                 transparency effects on.";
                    option(ui, "See-through window", about, theme, |ui| {
                        switch(ui, &mut settings.see_through, theme);
                    });
                    option(ui, "Text size", "", theme, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let bigger = hint("Bigger", Command::ZoomIn);
                        if icon_button(ui, icons::PLUS, &bigger, false, theme).clicked() {
                            run = Some(Command::ZoomIn);
                        }
                        let (place, _) = ui.allocate_exact_size(vec2(30.0, 20.0), Sense::hover());
                        let look = widgets::Look(13.0, widgets::NORMAL, theme.text);
                        let size = self.size.to_string();
                        widgets::write(ui.painter(), place.center(), Align2::CENTER_CENTER, &size, look);
                        let smaller = hint("Smaller", Command::ZoomOut);
                        if icon_button(ui, icons::MINUS, &smaller, false, theme).clicked() {
                            run = Some(Command::ZoomOut);
                        }
                    });
                    option(ui, "Font", "", theme, |ui| {
                        ui.set_max_width(210.0);
                        let name = settings.font.as_deref().unwrap_or("Automatic");
                        let button = widgets::dropdown(ui, None, name, theme);
                        menus::list(&button, theme, |ui| {
                            let current = settings.font.clone();
                            if menus::choice(ui, "Automatic", current.is_none(), theme) {
                                settings.font = None;
                            }
                            for name in &options.fonts {
                                let is_current = current.as_deref() == Some(*name);
                                if menus::choice(ui, name, is_current, theme) {
                                    settings.font = Some((*name).into());
                                }
                            }
                        });
                    });
                    let about = "Also how far new files are indented. Other files keep their own.";
                    option(ui, "Tab size", about, theme, |ui| {
                        let sizes = [(2, "2"), (4, "4"), (8, "8")];
                        choice(ui, &mut settings.tab_width, &sizes, theme);
                    });
                    option(ui, "Continue long lines on the next row", "", theme, |ui| {
                        switch(ui, &mut settings.wrap, theme);
                    });
                    let about = "Works when code help is on.";
                    option(ui, "Tidy the code on save", about, theme, |ui| {
                        switch(ui, &mut self.format_on_save, theme);
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.label(widgets::heading("Keyboard shortcuts", theme));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let input = TextEdit::singleline(&mut options.filter)
                                .hint_text("Find a command")
                                .desired_width(210.0);
                            menus::search_box(ui, "options_filter", input, theme);
                        });
                    });
                    let (note, color) = match (&options.note, recording) {
                        (Some((text, true)), _) => (text.as_str(), theme.error),
                        (_, true) => (
                            "Press the new keys, or Esc to keep the old ones",
                            theme.accent,
                        ),
                        (Some((text, false)), _) => (text.as_str(), theme.accent),
                        _ => ("Click on the keys of a command to change them", theme.dim),
                    };
                    ui.label(RichText::new(note).small().color(color));
                    ui.add_space(6.0);
                    let names: Vec<&str> = commands::COMMANDS.iter().map(|entry| entry.name).collect();
                    let found = workspace::fuzzy_find(&options.filter, &names, names.len());
                    let tallest = (room.height() - 556.0).clamp(80.0, 300.0);
                    Frame::new()
                        .fill(theme.well)
                        .corner_radius(10)
                        .inner_margin(4)
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .max_height(tallest)
                                .min_scrolled_height(tallest)
                                .auto_shrink(false)
                                .show_rows(ui, SHORTCUT, found.len(), |ui, shown| {
                                    for index in &found[shown] {
                                        let entry = &commands::COMMANDS[*index];
                                        shortcut_row(ui, entry, &mut options, &mut settings, theme);
                                    }
                                });
                        });
                });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let changed = !settings.keys.is_empty();
                let reset = egui::Button::new("Reset all shortcuts");
                if ui.add_enabled(changed, reset).clicked() {
                    settings.keys.clear();
                    options.note = Some(("All shortcuts are back to normal".into(), false));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= ui.add(main_button("Done", theme.accent, theme)).clicked();
                });
            });
        });
        // While keys are recorded, Escape only ends that.
        close |= modal.should_close() && !recording;
        if settings != before {
            self.change_settings(&ctx, |current| *current = settings);
        }
        if close {
            self.focus_editor = true;
        } else {
            self.options = Some(options);
        }
        if let Some(command) = run {
            self.run(command, &ctx);
        }
    }
}

/// How high the row of a command is.
const SHORTCUT: f32 = 30.0;

/// A row with the name of a setting, and what changes it at the right.
fn option(ui: &mut Ui, name: &str, about: &str, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let size = vec2(
        ui.available_width(),
        if about.is_empty() { 38.0 } else { 46.0 },
    );
    let (place, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = egui::Stroke::new(1.0, theme.line);
    ui.painter().hline(place.x_range(), place.top() + 0.5, line);
    let builder = egui::UiBuilder::new()
        .max_rect(place)
        .layout(Layout::right_to_left(Align::Center));
    let left = ui.scope_builder(builder, |ui| {
        add(ui);
        ui.min_rect().left()
    });
    let look = widgets::Look(13.0, widgets::NORMAL, theme.text);
    let up = if about.is_empty() { 0.0 } else { 8.5 };
    let at = place.left_center();
    let above = at - vec2(0.0, up);
    widgets::write(ui.painter(), above, Align2::LEFT_CENTER, name, look);
    let look = widgets::Look(11.5, widgets::NORMAL, theme.dim);
    let below = at + vec2(0.0, up);
    let room = left.inner - at.x - 16.0;
    widgets::write_in(ui.painter(), below, Align2::LEFT_CENTER, about, look, room);
}

fn shortcut_row(
    ui: &mut Ui,
    entry: &'static commands::Entry,
    options: &mut Options,
    settings: &mut Settings,
    theme: &Theme,
) {
    let size = vec2(ui.available_width(), SHORTCUT);
    let (row, response) = ui.allocate_exact_size(size, Sense::click());
    let waiting = options.recording == Some(entry.command);
    if waiting || response.hovered() {
        ui.painter().rect_filled(row, 7.0, theme.current_line);
    }
    let own = settings.keys.contains_key(&format!("{:?}", entry.command));
    let mut left = row.right() - 10.0;
    if own {
        let place =
            egui::Rect::from_center_size(row.right_center() - vec2(34.0, 0.0), vec2(52.0, 22.0));
        if ui.put(place, egui::Button::new("Reset").small()).clicked() {
            settings.keys.remove(&format!("{:?}", entry.command));
            // Another command may have these keys by now.
            for keys in entry.keys {
                if let Some(name) = settings.release(entry.command, keys) {
                    let note = format!("“{name}” had these keys, and lost them");
                    options.note = Some((note, false));
                }
            }
        }
        left = place.left() - 10.0;
    }
    let painter = ui.painter();
    let keys = commands::keys_text(entry);
    let end = egui::pos2(left, row.center().y);
    let quiet = |color| widgets::Look(12.0, widgets::NORMAL, color);
    if waiting {
        let look = quiet(theme.accent);
        widgets::write(painter, end, Align2::RIGHT_CENTER, "Press keys…", look);
    } else if keys.is_empty() {
        let look = quiet(theme.faint);
        widgets::write(painter, end, Align2::RIGHT_CENTER, "None", look);
    } else {
        widgets::keycaps(painter, end, &keys, theme);
    }
    let look = widgets::Look(13.0, widgets::NORMAL, theme.text);
    let at = row.left_center() + vec2(10.0, 0.0);
    widgets::write(painter, at, Align2::LEFT_CENTER, entry.name, look);
    if response.with_hint("Click to change the keys").clicked() {
        options.recording = (!waiting).then_some(entry.command);
        options.note = None;
    }
}

/// Keys that typing needs can't be used for a command.
fn may_use(keys: &KeyboardShortcut) -> Result<(), &'static str> {
    let held = keys.modifiers;
    let name = keys.logical_key.name();
    let function = name.len() > 1 && name.starts_with('F') && name[1..].parse::<u8>().is_ok();
    if !function && !held.command && !held.alt {
        return Err("Hold Ctrl or Alt as well, or use a key such as F7");
    }
    let clipboard = matches!(keys.logical_key, Key::C | Key::X | Key::V);
    if clipboard && held.command && !held.alt && !held.shift {
        return Err("Those keys are for copying, cutting and pasting");
    }
    Ok(())
}
