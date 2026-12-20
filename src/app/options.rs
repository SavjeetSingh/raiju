//! The settings window.

use eframe::egui::{Id, KeyboardShortcut, Modal, RichText, ScrollArea, TextEdit, vec2};

use super::*;
use crate::{document::set_tab_width, panels::popup_frame};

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
        let modal = Modal::new(Id::unique("settings"))
            .frame(popup_frame(theme).inner_margin(18))
            .show(&ctx, |ui| {
                ui.set_width(560.0f32.min(room.width() - 60.0));
                ui.label(RichText::new("Settings").size(16.0).strong());
                ui.add_space(10.0);
                let heading = |ui: &mut Ui, text: &str| {
                    ui.label(RichText::new(text).color(theme.dim));
                };
                heading(ui, "Look");
                ui.horizontal_wrapped(|ui| {
                    for (light, name) in [(false, "Dark"), (true, "Light")] {
                        if ui.selectable_label(self.light == light, name).clicked()
                            && self.light != light
                        {
                            run = Some(Command::ToggleTheme);
                        }
                    }
                    ui.separator();
                    if ui.button("Smaller text").clicked() {
                        run = Some(Command::ZoomOut);
                    }
                    ui.label(format!("{}", self.size));
                    if ui.button("Bigger text").clicked() {
                        run = Some(Command::ZoomIn);
                    }
                });
                ui.add_space(6.0);
                heading(ui, "Font");
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut settings.font, None, "Automatic");
                    for name in &options.fonts {
                        ui.selectable_value(&mut settings.font, Some((*name).into()), *name);
                    }
                });
                ui.add_space(6.0);
                heading(ui, "Tab size");
                ui.horizontal_wrapped(|ui| {
                    for width in [2, 4, 8] {
                        ui.selectable_value(&mut settings.tab_width, width, width.to_string());
                    }
                    let hint = "Also how far new files are indented. Other files keep their own.";
                    ui.label(RichText::new(hint).small().color(theme.dim));
                });
                ui.add_space(6.0);
                ui.checkbox(&mut settings.wrap, "Continue long lines on the next row");
                ui.checkbox(
                    &mut self.format_on_save,
                    "Tidy the code on save, when code help is on",
                );
                ui.add_space(8.0);
                heading(ui, "Keyboard shortcuts");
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
                ui.add(
                    TextEdit::singleline(&mut options.filter)
                        .hint_text("Find a command")
                        .margin(vec2(8.0, 5.0))
                        .desired_width(f32::INFINITY),
                );
                let names: Vec<&str> = commands::COMMANDS.iter().map(|entry| entry.name).collect();
                let found = workspace::fuzzy_find(&options.filter, &names, names.len());
                let tallest = (room.height() - 480.0).clamp(80.0, 300.0);
                ScrollArea::vertical()
                    .max_height(tallest)
                    .min_scrolled_height(tallest)
                    .show_rows(ui, 24.0, found.len(), |ui, shown| {
                        for index in &found[shown] {
                            let entry = &commands::COMMANDS[*index];
                            shortcut_row(ui, entry, &mut options, &mut settings, theme);
                        }
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Done").clicked() {
                        close = true;
                    }
                    let changed = !settings.keys.is_empty();
                    let reset = egui::Button::new("Reset all shortcuts");
                    if ui.add_enabled(changed, reset).clicked() {
                        settings.keys.clear();
                        options.note = Some(("All shortcuts are back to normal".into(), false));
                    }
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

fn shortcut_row(
    ui: &mut Ui,
    entry: &'static commands::Entry,
    options: &mut Options,
    settings: &mut Settings,
    theme: &Theme,
) {
    ui.horizontal(|ui| {
        ui.set_height(20.0);
        let waiting = options.recording == Some(entry.command);
        let keys = commands::keys_text(entry);
        let (text, color) = match (waiting, keys.is_empty()) {
            (true, _) => ("Press keys…", theme.accent),
            (false, true) => ("None", theme.faint),
            (false, false) => (keys.as_str(), theme.text),
        };
        let button = egui::Button::new(RichText::new(text).color(color));
        if ui.add_sized(vec2(140.0, 20.0), button).clicked() {
            options.recording = (!waiting).then_some(entry.command);
            options.note = None;
        }
        if settings.keys.contains_key(&format!("{:?}", entry.command))
            && ui.small_button("Reset").clicked()
        {
            settings.keys.remove(&format!("{:?}", entry.command));
            // Another command may have these keys by now.
            for keys in entry.keys {
                if let Some(name) = settings.release(entry.command, keys) {
                    let note = format!("“{name}” had these keys, and lost them");
                    options.note = Some((note, false));
                }
            }
        }
        ui.label(entry.name);
    });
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
