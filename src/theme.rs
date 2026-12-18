//! Colours and fonts.

use std::{fs, path::PathBuf, sync::Arc};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Visuals,
};

use crate::syntax::Token;

pub struct Theme {
    pub dark: bool,
    pub editor: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub selection: Color32,
    pub current_line: Color32,
    pub found: Color32,
    pub found_current: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub added: Color32,
    pub changed: Color32,
    /// The 16 colours that programs in the terminal ask for by name: black, red, green,
    /// yellow, blue, magenta, cyan and white, and then a brighter version of each.
    pub ansi: [Color32; 16],
    comment: Color32,
    string: Color32,
    number: Color32,
    keyword: Color32,
    kind: Color32,
    function: Color32,
    attribute: Color32,
    punctuation: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Night sky with one lightning-yellow accent.
pub static STORM: Theme = Theme {
    dark: true,
    editor: rgb(0x10141c),
    panel: rgb(0x0b0e14),
    raised: rgb(0x1a202c),
    border: rgb(0x1f2633),
    text: rgb(0xd5dae5),
    dim: rgb(0x8a94a8),
    faint: rgb(0x4a5468),
    accent: rgb(0xffd166),
    selection: rgb(0x2a3f5f),
    current_line: rgb(0x161b26),
    found: rgb(0x4a4020),
    found_current: rgb(0x8a6d1c),
    error: rgb(0xff7b86),
    warning: rgb(0xe0a94a),
    added: rgb(0x5fa868),
    changed: rgb(0x4f86d9),
    ansi: [
        rgb(0x2a3242),
        rgb(0xff7b86),
        rgb(0x9fd49a),
        rgb(0xffd166),
        rgb(0x82b4ff),
        rgb(0xc3a1f5),
        rgb(0x7fd4d0),
        rgb(0xc5ccd9),
        rgb(0x66728a),
        rgb(0xff9aa3),
        rgb(0xb9e6b4),
        rgb(0xffe08f),
        rgb(0xa9ccff),
        rgb(0xd8c0fb),
        rgb(0xa3e8e4),
        rgb(0xf2f5fa),
    ],
    comment: rgb(0x6b778d),
    string: rgb(0x9fd49a),
    number: rgb(0xf2a97e),
    keyword: rgb(0xc3a1f5),
    kind: rgb(0x7fd4d0),
    function: rgb(0x82b4ff),
    attribute: rgb(0xe8b86b),
    punctuation: rgb(0x9aa5ba),
};

pub static DAYLIGHT: Theme = Theme {
    dark: false,
    editor: rgb(0xfdfdfb),
    panel: rgb(0xf1f1ed),
    raised: rgb(0xffffff),
    border: rgb(0xdcdcd5),
    text: rgb(0x262b36),
    dim: rgb(0x5d6575),
    faint: rgb(0xa3a9b5),
    accent: rgb(0x9a6700),
    selection: rgb(0xc4dbfb),
    current_line: rgb(0xf4f4ef),
    found: rgb(0xfdeeb5),
    found_current: rgb(0xfbcf4f),
    error: rgb(0xc2303f),
    warning: rgb(0xb07400),
    added: rgb(0x4ca25a),
    changed: rgb(0x3f7fd6),
    // "White" is dark here, because programs use it for text.
    ansi: [
        rgb(0x262b36),
        rgb(0xc2303f),
        rgb(0x2b7a3d),
        rgb(0x9a6700),
        rgb(0x1f5fc4),
        rgb(0x7a3fc4),
        rgb(0x0f7373),
        rgb(0x535b6b),
        rgb(0x7d8594),
        rgb(0xa81f2e),
        rgb(0x1f6630),
        rgb(0x7f5500),
        rgb(0x174da3),
        rgb(0x642fa6),
        rgb(0x0a5c5c),
        rgb(0x262b36),
    ],
    comment: rgb(0x6f7785),
    string: rgb(0x2b7a3d),
    number: rgb(0xb3511d),
    keyword: rgb(0x7a3fc4),
    kind: rgb(0x0f7373),
    function: rgb(0x1f5fc4),
    attribute: rgb(0x8f6200),
    punctuation: rgb(0x535b6b),
};

impl Theme {
    pub fn token(&self, token: Token) -> Color32 {
        match token {
            Token::Plain => self.text,
            Token::Comment => self.comment,
            Token::Text => self.string,
            Token::Number | Token::Constant => self.number,
            Token::Keyword => self.keyword,
            Token::Type => self.kind,
            Token::Function => self.function,
            Token::Attribute => self.attribute,
            Token::Punctuation => self.punctuation,
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.panel;
        visuals.window_fill = self.raised;
        visuals.window_stroke = Stroke::new(1.0, self.border);
        visuals.extreme_bg_color = self.editor;
        visuals.override_text_color = Some(self.text);
        visuals.hyperlink_color = self.accent;
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Stroke::new(1.0, self.accent);
        let radius = CornerRadius::same(5);
        let widgets = &mut visuals.widgets;
        for (style, fill, border) in [
            (&mut widgets.noninteractive, self.panel, self.border),
            (&mut widgets.inactive, self.raised, self.border),
            (&mut widgets.hovered, self.selection, self.faint),
            (&mut widgets.active, self.selection, self.accent),
            (&mut widgets.open, self.raised, self.border),
        ] {
            style.bg_fill = fill;
            style.weak_bg_fill = fill;
            style.bg_stroke = Stroke::new(1.0, border);
            style.fg_stroke = Stroke::new(1.0, self.text);
            style.corner_radius = radius;
            style.expansion = 0.0;
        }
        ctx.set_theme(if self.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        ctx.all_styles_mut(|style| {
            style.visuals = visuals.clone();
            style.animation_time = 0.0;
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
            style.spacing.button_padding = egui::vec2(9.0, 4.0);
            style.interaction.selectable_labels = false;
            for (name, size) in [
                (TextStyle::Body, 13.0),
                (TextStyle::Button, 13.0),
                (TextStyle::Small, 11.5),
                (TextStyle::Heading, 22.0),
            ] {
                style.text_styles.insert(name, FontId::proportional(size));
            }
        });
    }
}

/// Fonts for code that Raiju can use when they are installed, best first. In all of them,
/// every letter is equally wide.
const CODE_FONTS: &[(&str, &str)] = &[
    ("Cascadia Mono", "CascadiaMono.ttf"),
    ("Cascadia Code", "CascadiaCode.ttf"),
    ("Consolas", "consola.ttf"),
    ("JetBrains Mono", "JetBrainsMono-Regular.ttf"),
    ("Fira Code", "FiraCode-Regular.ttf"),
    ("Fira Mono", "FiraMono-Regular.ttf"),
    ("Source Code Pro", "SourceCodePro-Regular.ttf"),
    ("IBM Plex Mono", "IBMPlexMono-Regular.ttf"),
    ("Hack", "Hack-Regular.ttf"),
    ("Lucida Console", "lucon.ttf"),
    ("Courier New", "cour.ttf"),
];

/// Where Windows keeps fonts: for everyone, and for this user.
fn font_folders() -> Vec<PathBuf> {
    let windows = std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into());
    let mut folders = vec![PathBuf::from(windows).join("Fonts")];
    if let Some(own) = std::env::var_os("LOCALAPPDATA") {
        folders.push(PathBuf::from(own).join("Microsoft\\Windows\\Fonts"));
    }
    folders
}

fn font_file(name: &str) -> Option<PathBuf> {
    let files = font_folders().into_iter().map(|folder| folder.join(name));
    files.into_iter().find(|file| file.is_file())
}

pub fn installed_fonts() -> Vec<&'static str> {
    let installed = |(_, file): &&(&str, &str)| font_file(file).is_some();
    let fonts = CODE_FONTS.iter().filter(installed);
    fonts.map(|(name, _)| *name).collect()
}

/// Prefers the fonts already on the computer, with egui's own as the fallback. `code` is
/// the font that the user chose, if any.
pub fn load_fonts(ctx: &egui::Context, code: Option<&str>) {
    let mut fonts = FontDefinitions::default();
    let chosen = CODE_FONTS.iter().filter(|(name, _)| Some(*name) == code);
    let code: Vec<&str> = chosen.chain(CODE_FONTS).map(|(_, file)| *file).collect();
    let wanted = [
        (FontFamily::Monospace, code),
        (FontFamily::Proportional, vec!["segoeui.ttf"]),
    ];
    for (family, names) in wanted {
        let found = names
            .into_iter()
            .find_map(|name| Some((name, fs::read(font_file(name)?).ok()?)));
        if let Some((name, data)) = found {
            fonts
                .font_data
                .insert(name.into(), Arc::new(FontData::from_owned(data)));
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    }
    // Signs that the others lack, such as the crosses and ticks that tools print.
    if let Some(Ok(data)) = font_file("seguisym.ttf").map(fs::read) {
        let data = Arc::new(FontData::from_owned(data));
        fonts.font_data.insert("signs".into(), data);
        for family in fonts.families.values_mut() {
            family.push("signs".into());
        }
    }
    ctx.set_fonts(fonts);
}
