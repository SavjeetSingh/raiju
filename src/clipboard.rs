//! Copying and pasting. Windows keeps the text itself. This keeps what Windows can't tell,
//! and has the last look at everything that is copied.

use eframe::egui::{
    Context, Event, FullOutput, OutputCommand, Plugin, text_selection::LabelSelectionState,
};

use crate::document::Document;

/// Added to egui when Raiju starts.
#[derive(Default)]
pub struct Clipboard {
    /// What was copied from a file last, if that was whole lines.
    lines: Option<String>,
    /// Keeps what is copied in this frame here, instead of giving it to Windows.
    looking: bool,
    /// The words that were selected when the menu of the chat came up.
    words: String,
}

impl Plugin for Clipboard {
    fn debug_name(&self) -> &'static str {
        "clipboard"
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        let looking = std::mem::take(&mut self.looking);
        output.platform_output.commands.retain_mut(|command| {
            if let OutputCommand::CopyText(text) = command {
                if looking {
                    self.words = std::mem::take(text);
                } else if cfg!(windows) {
                    *text = windows_lines(text);
                }
            }
            !looking || !matches!(command, OutputCommand::CopyText(_))
        });
    }
}

/// Windows ends a line with two signs. Without the first one, some programs show everything
/// that is pasted there on one line.
fn windows_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Copies what is selected, or the whole line if nothing is.
pub fn copy(ctx: &Context, document: &Document) {
    take(ctx, document.copy(), document.nothing_selected());
}

pub fn cut(ctx: &Context, document: &mut Document) {
    let lines = document.nothing_selected();
    take(ctx, document.cut(), lines);
}

fn take(ctx: &Context, text: String, lines: bool) {
    let kept = lines.then(|| text.clone());
    ctx.with_plugin(|clipboard: &mut Clipboard| clipboard.lines = kept);
    ctx.copy_text(text);
}

/// Whole lines go above the line with the cursor, and don't break it in two.
pub fn paste(ctx: &Context, document: &mut Document, text: &str) {
    let lines = |clipboard: &mut Clipboard| clipboard.lines.as_deref() == Some(text);
    match ctx.with_plugin(lines) {
        Some(true) => document.paste_lines(text),
        _ => document.paste(text),
    }
}

/// Whether words are selected in the chat with the agent. Those don't take the keyboard, but
/// copying is about them, and egui does it. A file or a terminal has to leave it alone then.
pub fn words_selected(ctx: &Context) -> bool {
    let words = ctx.plugin::<LabelSelectionState>();
    words.lock().has_selection()
}

/// Only egui knows which words are selected, and it only tells when they are copied. So this
/// does as if Ctrl+C was pressed. It has to come before the words are drawn.
pub fn look_at_words(ctx: &Context) {
    let selected = words_selected(ctx);
    ctx.with_plugin(|clipboard: &mut Clipboard| {
        clipboard.words.clear();
        clipboard.looking = selected;
    });
    if selected {
        ctx.input_mut(|input| input.events.push(Event::Copy));
    }
}

/// The words that `look_at_words` saw.
pub fn seen_words(ctx: &Context) -> String {
    let words = ctx.with_plugin(|clipboard: &mut Clipboard| clipboard.words.clone());
    words.unwrap_or_default()
}

pub fn unselect_words(ctx: &Context) {
    let words = ctx.plugin::<LabelSelectionState>();
    words.lock().clear_selection();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_as_windows_wants_them() {
        assert_eq!(windows_lines("a\nb\r\n\nc"), "a\r\nb\r\n\r\nc");
        assert_eq!(windows_lines("one"), "one");
    }
}
