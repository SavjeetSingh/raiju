//! Colours and fonts.

use std::{fs, path::PathBuf, sync::Arc};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Visuals,
};

use crate::syntax::Token;

pub struct Theme {
    pub dark: bool,
    /// The solid colour behind everything, for when the window isn't see-through.
    pub panel: Color32,
    /// Over the desktop, so that words stay readable.
    pub calm: Color32,
    /// Below the text of a file. The window shows through it a little.
    pub page: Color32,
    /// Where something is typed, or code is shown.
    pub well: Color32,
    /// Menus and hints.
    pub menu: Color32,
    /// What `glass.rs` is coloured with: red, green, blue and how solid it is.
    pub pane_glass: [f32; 4],
    pub popup_glass: [f32; 4],
    /// These three lie on glass, so they only make it lighter or darker.
    pub raised: Color32,
    pub border: Color32,
    pub current_line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub selection: Color32,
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

/// White that lets most of what is below it through.
const fn light(part: u8) -> Color32 {
    Color32::from_rgba_premultiplied(part, part, part, part)
}

/// Black that lets most of what is below it through.
const fn shade(part: u8) -> Color32 {
    Color32::from_rgba_premultiplied(0, 0, 0, part)
}

/// A colour that lets some of what is below it through.
const fn sheer(hex: u32, part: u8) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    const fn less(color: u8, part: u8) -> u8 {
        (color as u16 * part as u16 / 255) as u8
    }
    Color32::from_rgba_premultiplied(less(r, part), less(g, part), less(b, part), part)
}

/// Smoked glass. Amber is only for the cursor and for what matters most.
pub static STORM: Theme = Theme {
    dark: true,
    panel: rgb(0x17181c),
    calm: sheer(0x0c0d12, 0x58),
    page: sheer(0x0e0f13, 0x94),
    well: shade(0x48),
    menu: sheer(0x2a2b31, 0xf6),
    pane_glass: [0.55, 0.58, 0.68, 0.09],
    popup_glass: [0.13, 0.135, 0.16, 0.44],
    raised: light(0x1c),
    border: light(0x20),
    current_line: light(0x0d),
    text: rgb(0xe6e8ec),
    dim: rgb(0xa3a8b1),
    faint: rgb(0x70757f),
    accent: rgb(0xf0bd62),
    selection: rgb(0x2b4a78),
    found: rgb(0x3d3726),
    found_current: rgb(0x6a5626),
    error: rgb(0xd9737a),
    warning: rgb(0xc99a55),
    added: rgb(0x5f9068),
    changed: rgb(0x5b7fae),
    ansi: [
        rgb(0x2a2d33),
        rgb(0xd9737a),
        rgb(0x93ad84),
        rgb(0xd3ab62),
        rgb(0x84a3d0),
        rgb(0xaa97c6),
        rgb(0x7fb0b0),
        rgb(0xc3c7cd),
        rgb(0x6d727b),
        rgb(0xe8949a),
        rgb(0xadc59f),
        rgb(0xe5c486),
        rgb(0xa6bfe4),
        rgb(0xc4b4dc),
        rgb(0x9ecaca),
        rgb(0xeef0f2),
    ],
    comment: rgb(0x868b96),
    string: rgb(0x9db08a),
    number: rgb(0xcfa27c),
    keyword: rgb(0x8fa9d6),
    kind: rgb(0x8bb5b4),
    function: rgb(0xe4e1d6),
    attribute: rgb(0xb3a27f),
    punctuation: rgb(0x8d929b),
};

/// The same restraint on white paper.
pub static DAYLIGHT: Theme = Theme {
    dark: false,
    panel: rgb(0xf0f1f4),
    calm: sheer(0xffffff, 0x98),
    page: sheer(0xffffff, 0xcc),
    well: sheer(0xffffff, 0xa0),
    menu: sheer(0xfbfbfd, 0xf8),
    pane_glass: [1.0, 1.0, 1.0, 0.42],
    popup_glass: [0.98, 0.98, 1.0, 0.54],
    raised: shade(0x14),
    border: shade(0x1c),
    current_line: shade(0x0a),
    text: rgb(0x24262b),
    dim: rgb(0x63676f),
    faint: rgb(0xa8abb2),
    accent: rgb(0x8f6212),
    selection: rgb(0xcfdef2),
    found: rgb(0xf6ebc8),
    found_current: rgb(0xecd07c),
    error: rgb(0xb3363f),
    warning: rgb(0x9a6a12),
    added: rgb(0x5d9a68),
    changed: rgb(0x5d86bd),
    // "White" is dark here, because programs use it for text.
    ansi: [
        rgb(0x24262b),
        rgb(0xb3363f),
        rgb(0x4a6b35),
        rgb(0x8f6212),
        rgb(0x2f5ba0),
        rgb(0x6d4c9c),
        rgb(0x246a6c),
        rgb(0x555960),
        rgb(0x7d8189),
        rgb(0x97262f),
        rgb(0x3b5829),
        rgb(0x745008),
        rgb(0x234a88),
        rgb(0x583b82),
        rgb(0x1a5658),
        rgb(0x24262b),
    ],
    comment: rgb(0x747880),
    string: rgb(0x4a6b35),
    number: rgb(0x97541f),
    keyword: rgb(0x2f5ba0),
    kind: rgb(0x246a6c),
    function: rgb(0x16181c),
    attribute: rgb(0x776033),
    punctuation: rgb(0x63676f),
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
        visuals.window_fill = self.menu;
        visuals.window_stroke = Stroke::new(1.0, self.border);
        visuals.extreme_bg_color = self.well;
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if self.dark { 100 } else { 36 }),
        };
        visuals.menu_corner_radius = CornerRadius::same(12);
        visuals.override_text_color = Some(self.text);
        visuals.hyperlink_color = self.accent;
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Stroke::new(1.0, self.dim);
        // Letters are drawn as thin as the font wants. By default they are made bolder.
        visuals.text_options.color_transfer_function = if self.dark {
            egui::epaint::FontColorTransferFunction::Gamma(0.9)
        } else {
            egui::epaint::FontColorTransferFunction::Gamma(0.75)
        };
        let radius = CornerRadius::same(8);
        let widgets = &mut visuals.widgets;
        for (style, fill, border) in [
            (&mut widgets.noninteractive, self.panel, self.border),
            (&mut widgets.inactive, self.raised, self.border),
            (&mut widgets.hovered, self.border, self.faint),
            (&mut widgets.active, self.border, self.faint),
            (&mut widgets.open, self.raised, self.border),
        ] {
            style.bg_fill = fill;
            style.weak_bg_fill = fill;
            style.bg_stroke = Stroke::new(1.0, border);
            style.fg_stroke = Stroke::new(1.0, self.text);
            style.corner_radius = radius;
            style.expansion = 0.0;
        }
        // Tick boxes look sunken.
        widgets.inactive.bg_fill = self.well;
        ctx.set_theme(if self.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        // Windows draws the title bar, and has to be told.
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if self.dark {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        }));
        ctx.all_styles_mut(|style| {
            style.visuals = visuals.clone();
            style.animation_time = 0.0;
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
            style.spacing.button_padding = egui::vec2(11.0, 4.0);
            style.interaction.selectable_labels = false;
            for (name, size) in [
                (TextStyle::Body, 13.0),
                (TextStyle::Button, 13.0),
                (TextStyle::Small, 11.5),
                (TextStyle::Heading, 20.0),
            ] {
                style.text_styles.insert(name, FontId::proportional(size));
            }
        });
    }
}

/// Part of Raiju, so that code looks the same on every computer. This version never joins
/// signs such as -> into one.
const OWN_FONT: &str = "JetBrainsMonoNL-Regular.ttf";
static OWN_FONT_DATA: &[u8] = include_bytes!("../assets/fonts/JetBrainsMonoNL-Regular.ttf");

/// Fonts for code that Raiju can use when they are installed, best first. In all of them,
/// every letter is equally wide.
const CODE_FONTS: &[(&str, &str)] = &[
    ("JetBrains Mono", OWN_FONT),
    ("Cascadia Mono", "CascadiaMono.ttf"),
    ("Cascadia Code", "CascadiaCode.ttf"),
    ("Consolas", "consola.ttf"),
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

fn font_data(name: &str) -> Option<FontData> {
    if name == OWN_FONT {
        return Some(FontData::from_static(OWN_FONT_DATA));
    }
    Some(FontData::from_owned(fs::read(font_file(name)?).ok()?))
}

/// Puts the blurred desktop behind the window and its title bar, if `see_through`. Returns
/// whether that worked: Windows 10 and early versions of 11 can't. Then the title bar gets
/// the solid colour of the window, or on Windows 10 stays as it is.
#[cfg(windows)]
pub fn dress_window(window: isize, theme: &Theme, see_through: bool) -> bool {
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT,
            DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
            DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
        },
        UI::Controls::MARGINS,
    };
    // SAFETY: the call only reads the four bytes of the value. A window that is gone gives
    // an error, which doesn't matter.
    let set = |what: i32, value: u32| unsafe {
        DwmSetWindowAttribute(window as _, what as u32, (&raw const value).cast(), 4) >= 0
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, theme.dark.into());
    let kind = if see_through {
        DWMSBT_TRANSIENTWINDOW
    } else {
        DWMSBT_NONE
    };
    let glass = set(DWMWA_SYSTEMBACKDROP_TYPE, kind as u32) && see_through;
    let size = if glass { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: size,
        cxRightWidth: size,
        cyTopHeight: size,
        cyBottomHeight: size,
    };
    // SAFETY: the call only reads the margins.
    unsafe { DwmExtendFrameIntoClientArea(window as _, &margins) };
    let plain = |color: Color32| u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
    let caption = if glass {
        DWMWA_COLOR_DEFAULT
    } else {
        plain(theme.panel)
    };
    set(DWMWA_CAPTION_COLOR, caption);
    set(DWMWA_TEXT_COLOR, plain(theme.dim));
    glass
}

#[cfg(not(windows))]
pub fn dress_window(_: isize, _: &Theme, _: bool) -> bool {
    false
}

pub fn installed_fonts() -> Vec<&'static str> {
    let installed = |(_, file): &&(&str, &str)| *file == OWN_FONT || font_file(file).is_some();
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
        (
            FontFamily::Proportional,
            vec!["SegUIVar.ttf", "segoeui.ttf"],
        ),
    ];
    for (family, names) in wanted {
        let found = names
            .into_iter()
            .find_map(|name| Some((name, font_data(name)?)));
        if let Some((name, data)) = found {
            fonts.font_data.insert(name.into(), Arc::new(data));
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
