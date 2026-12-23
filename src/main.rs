//! Raiju, a fast personal code editor.
//!
//! - `document.rs`  the text, cursors, undo and saving
//! - `syntax.rs`    colours for each language
//! - `workspace.rs` the open folder, file finding and search
//! - `commands.rs`  every command and its keys
//! - `code_help.rs` asks other programs about the code, and shows what they find
//! - `server.rs`    runs one of those programs and talks to it
//! - `tools.rs`     lists them, by language
//! - `edits.rs`     reads the changes they want to make
//! - `complete.rs`  suggestions while typing
//! - `hover.rs`     what to show about the name under the pointer
//! - `terminal.rs`  runs a shell, and `screen.rs` draws it
//! - `settings.rs`  what the user chose, and their own keys
//! - `recovery.rs`  keeps copies of unsaved text, in case of a crash
//! - `git.rs`       marks lines that changed since the last commit, and commits
//! - `branches.rs`  pulls, pushes and switches Git branches
//! - `agent.rs`     talks to Claude; `app/agent.rs` does what it asks for
//! - `shell.rs`     runs one command for it, and `keys.rs` keeps the user's key
//! - `app.rs`       what the commands do
//! - `view.rs`      draws the text and handles typing
//! - `wrap.rs`      splits long lines into rows
//! - `panels.rs`    draws everything around the text
//! - `theme.rs`     colours and fonts
//! - `title_bar.rs` puts the tabs in the title bar
//! - `glass.rs`     draws the glass that panels and pop-ups are made of
//! - `widgets.rs`   the buttons, switches and other small parts
//! - `icons.rs`     small drawings for buttons and lists
//! - `menus.rs`     menus for a right-click, and boxes to type in
//! - `clipboard.rs` copying and pasting

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod app;
mod branches;
mod clipboard;
mod code_help;
mod commands;
mod complete;
mod document;
mod edits;
mod git;
mod glass;
mod hover;
mod icons;
mod keys;
mod menus;
mod panels;
mod recovery;
mod screen;
mod server;
mod settings;
mod shell;
mod syntax;
mod terminal;
mod theme;
mod title_bar;
mod tools;
mod view;
mod widgets;
mod workspace;
mod wrap;

use std::path::PathBuf;

use eframe::egui::{IconData, ViewportBuilder};

use app::{App, Session};

fn main() -> eframe::Result {
    say_it_is_open();
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let session = Session::load();
    let (width, height) = session.window.unwrap_or((1200.0, 780.0));
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Raiju")
            .with_app_id("raiju")
            .with_inner_size([width.max(500.0), height.max(350.0)])
            .with_min_inner_size([500.0, 350.0])
            .with_maximized(session.maximized)
            // Lets the blurred desktop show through, where Windows can do that.
            .with_transparent(true)
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Raiju",
        options,
        Box::new(|creation| {
            let mut app = App::new(&creation.egui_ctx, session, paths);
            app.own_title_bar(title_bar(creation));
            Ok(Box::new(app))
        }),
    )
}

/// The number that Windows knows our window by.
fn title_bar(creation: &eframe::CreationContext) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match creation.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(window) => Some(window.hwnd.get()),
        _ => None,
    }
}

/// Lets the installer see that Raiju is open, so that it asks to close it first. Windows
/// takes this back when Raiju ends.
fn say_it_is_open() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name: Vec<u16> = "RaijuIsOpen\0".encode_utf16().collect();
        // SAFETY: the name ends with a zero, and lives longer than the call.
        unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    }
}

/// Draws the lightning bolt on a dark tile, smoothed by sampling each pixel 16 times.
fn icon() -> IconData {
    const SIZE: usize = 64;
    const SAMPLES: usize = 4;
    let inside = |x: f32, y: f32| {
        let points = widgets::BOLT.map(|[x, y]| [0.2 + x * 0.6, 0.12 + y * 0.76]);
        let mut inside = false;
        for (index, [ax, ay]) in points.into_iter().enumerate() {
            let [bx, by] = points[(index + 1) % points.len()];
            if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
                inside = !inside;
            }
        }
        inside
    };
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for pixel in 0..SIZE * SIZE {
        let hits = (0..SAMPLES * SAMPLES)
            .filter(|sample| {
                let x = (pixel % SIZE) as f32 + (sample % SAMPLES) as f32 / SAMPLES as f32;
                let y = (pixel / SIZE) as f32 + (sample / SAMPLES) as f32 / SAMPLES as f32;
                inside(x / SIZE as f32, y / SIZE as f32)
            })
            .count();
        let part = hits as f32 / (SAMPLES * SAMPLES) as f32;
        let (back, bolt) = (theme::STORM.panel, theme::STORM.accent);
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part) as u8;
        rgba.extend([
            mix(back.r(), bolt.r()),
            mix(back.g(), bolt.g()),
            mix(back.b(), bolt.b()),
            255,
        ]);
    }
    IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
