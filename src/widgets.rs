//! The small parts that the panels are made of: words, buttons, switches and keys.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, Context, Event, FontId, Galley, Id, InputState, Painter, Pos2, Rect,
    Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, text::LayoutJob, vec2,
};

use crate::{
    commands::{self, Command},
    icons::Icon,
    theme::Theme,
};

/// How bold letters are. Windows 10 has no letters in between, and shows all as `NORMAL`.
pub const NORMAL: f32 = 400.0;
pub const MEDIUM: f32 = 500.0;
pub const BOLD: f32 = 600.0;

/// How to write some words: how large, how bold, and in which colour.
#[derive(Clone, Copy)]
pub struct Look(pub f32, pub f32, pub Color32);

/// Words in one line, ready to be drawn. Past `width`, they end in "…".
pub fn lay_out(painter: &Painter, text: &str, look: Look, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    add_words(&mut job, text, look);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

pub fn add_words(job: &mut LayoutJob, text: &str, Look(size, weight, color): Look) {
    let mut format = egui::TextFormat::simple(FontId::proportional(size), color);
    format.coords.push(b"wght", weight);
    job.append(text, 0.0, format);
}

/// Draws words in one line. Returns where they are.
pub fn write(painter: &Painter, at: Pos2, align: Align2, text: &str, look: Look) -> Rect {
    write_in(painter, at, align, text, look, f32::INFINITY)
}

/// The same, but not wider than this.
pub fn write_in(
    painter: &Painter,
    at: Pos2,
    align: Align2,
    text: &str,
    look: Look,
    width: f32,
) -> Rect {
    let words = lay_out(painter, text, look, width);
    let place = align.anchor_size(at, words.size());
    painter.galley(place.min, words, look.2);
    place
}

/// The same words for a label.
pub fn words(text: impl Into<String>, Look(size, weight, color): Look) -> RichText {
    let text = RichText::new(text).size(size).color(color);
    text.variation(b"wght", weight)
}

/// A large title, with the letters closer together.
pub fn title(text: impl Into<String>, theme: &Theme) -> RichText {
    let text = words(text, Look(17.0, BOLD, theme.text));
    text.variation(b"opsz", 22.0)
}

/// The name of a group of things.
pub fn heading(text: impl Into<String>, theme: &Theme) -> RichText {
    words(text, Look(12.0, BOLD, theme.dim))
}

/// What is behind a button: nothing, until the pointer is on it or it is `on`.
pub fn back(ui: &Ui, place: Rect, response: &Response, on: bool, theme: &Theme) {
    let radius = (place.height() * 0.3).round();
    let fill = match (on, response.is_pointer_button_down_on(), response.hovered()) {
        (_, true, _) => theme.border,
        (true, ..) => theme.chosen,
        (_, _, true) => theme.raised,
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(place, radius, fill);
    if on {
        let line = Stroke::new(1.0, theme.line);
        ui.painter()
            .rect_stroke(place, radius, line, StrokeKind::Inside);
    }
    if response.has_focus() {
        let line = Stroke::new(1.0, theme.focus());
        ui.painter()
            .rect_stroke(place, radius, line, StrokeKind::Inside);
    }
}

/// What is behind a button that looks like one all the time.
fn button_back(ui: &Ui, place: Rect, response: &Response) {
    let look = ui.style().interact(response);
    let (fill, line) = (look.weak_bg_fill, look.bg_stroke);
    ui.painter()
        .rect(place, 8.0, fill, line, StrokeKind::Inside);
}

/// How large a button with only a drawing is.
pub const ICON_BUTTON: Vec2 = vec2(28.0, 26.0);

pub fn icon_button(ui: &mut Ui, icon: Icon, hint: &str, on: bool, theme: &Theme) -> Response {
    let (place, response) = ui.allocate_exact_size(ICON_BUTTON, Sense::click());
    icon_button_at(ui, place, response, icon, hint, on, theme)
}

pub fn icon_button_at(
    ui: &Ui,
    place: Rect,
    response: Response,
    icon: Icon,
    hint: &str,
    on: bool,
    theme: &Theme,
) -> Response {
    back(ui, place, &response, on, theme);
    let color = match on || response.hovered() {
        true => theme.text,
        false => theme.dim,
    };
    icon.paint(ui.painter(), place.center(), 16.0, color);
    response.with_hint(hint)
}

/// Words that can be clicked, with a drawing before them. Without words, only the drawing is
/// left.
pub struct Pill<'a> {
    text: &'a str,
    icon: Option<Icon>,
    /// The colour of the drawing, if it isn't the one of the words.
    tint: Option<Color32>,
    color: Color32,
    size: f32,
    on: bool,
    /// As wide as this, and always with a back, as other buttons have.
    wide: Option<f32>,
}

impl<'a> Pill<'a> {
    const ICON: f32 = 14.0;
    const SIDE: f32 = 9.0;

    pub fn new(text: &'a str, theme: &Theme) -> Self {
        Self {
            text,
            icon: None,
            tint: None,
            color: theme.dim,
            size: 12.5,
            on: false,
            wide: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tint(mut self, color: Color32) -> Self {
        self.tint = Some(color);
        self
    }

    pub fn color(mut self, color: Color32) -> Self {
        self.color = color;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn wide(mut self, width: f32) -> Self {
        self.wide = Some(width);
        self
    }

    /// How much space the drawing takes.
    fn before(&self) -> f32 {
        match self.icon {
            None => 0.0,
            Some(_) if self.text.is_empty() => Self::ICON,
            Some(_) => Self::ICON + 6.0,
        }
    }

    pub fn width(&self, painter: &Painter) -> f32 {
        let look = Look(self.size, NORMAL, self.color);
        let words = lay_out(painter, self.text, look, f32::INFINITY);
        words.size().x + self.before() + 2.0 * Self::SIDE
    }

    pub fn show(self, ui: &mut Ui, theme: &Theme) -> Response {
        let painter = ui.painter().clone();
        let high = if self.wide.is_some() { 28.0 } else { 25.0 };
        let width = self.wide.unwrap_or_else(|| self.width(&painter));
        let (place, response) = ui.allocate_exact_size(vec2(width, high), Sense::click());
        match self.wide {
            Some(_) => button_back(ui, place, &response),
            None => back(ui, place, &response, self.on, theme),
        }
        // Grey words get brighter below the pointer. Other colours mean something.
        let bright = response.hovered() || self.on || self.wide.is_some();
        let color = match self.color == theme.dim && bright {
            true => theme.text,
            false => self.color,
        };
        let before = self.before();
        let room = place.width() - before - 2.0 * Self::SIDE + 0.5;
        let look = Look(self.size, NORMAL, color);
        let words = lay_out(&painter, self.text, look, room);
        let left = place.center().x - (before + words.size().x) / 2.0;
        if let Some(icon) = self.icon {
            let centre = pos2(left + Self::ICON / 2.0, place.center().y);
            icon.paint(&painter, centre, Self::ICON, self.tint.unwrap_or(color));
        }
        let at = pos2(left + before, place.center().y - words.size().y / 2.0);
        painter.galley(at, words, color);
        response
    }
}

/// Something that can be on or off, such as an option for a search.
pub fn quiet_button(ui: &mut Ui, text: &str, on: bool, theme: &Theme) -> Response {
    let color = if on { theme.accent } else { theme.dim };
    Pill::new(text, theme).color(color).on(on).show(ui, theme)
}

/// A button that opens a list. It shows what is chosen, and is as wide as there is room.
pub fn dropdown(ui: &mut Ui, icon: Option<Icon>, text: &str, theme: &Theme) -> Response {
    let size = vec2(ui.available_width(), 28.0);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    button_back(ui, place, &response);
    let painter = ui.painter();
    let mut at = place.left_center() + vec2(10.0, 0.0);
    if let Some(icon) = icon {
        icon.paint(painter, at + vec2(7.0, 0.0), 15.0, theme.dim);
        at.x += 21.0;
    }
    let end = place.right_center() - vec2(15.0, 0.0);
    crate::icons::NEXT.paint(painter, end, 13.0, theme.dim);
    let look = Look(13.0, NORMAL, theme.text);
    write_in(
        painter,
        at,
        Align2::LEFT_CENTER,
        text,
        look,
        end.x - at.x - 10.0,
    );
    response
}

/// Hints about what the pointer is on. They go away as soon as something is typed, so that
/// they never cover it. egui's own `on_hover_text` would keep them there.
pub trait WithHint {
    fn with_hint(self, text: impl Into<egui::WidgetText>) -> Self;
}

impl WithHint for Response {
    fn with_hint(self, text: impl Into<egui::WidgetText>) -> Self {
        match typed_last(&self.ctx) {
            true => self,
            false => self.on_hover_text(text),
        }
    }
}

/// Remembers when a key was pressed. This has to come first in a frame.
pub fn notice_keys(ctx: &Context) {
    let typed = |event: &Event| {
        let key = matches!(event, Event::Key { pressed: true, .. });
        key || matches!(event, Event::Text(_) | Event::Paste(_))
    };
    let now = ctx.input(|input| input.events.iter().any(typed).then_some(input.time));
    if let Some(now) = now {
        ctx.data_mut(|data| data.insert_temp(Id::unique("typed"), now));
    }
}

/// Whether a key was pressed after the pointer moved for the last time.
pub fn typed_last(ctx: &Context) -> bool {
    let typed = ctx.data(|data| data.get_temp::<f64>(Id::unique("typed")));
    let moved = |input: &InputState| f64::from(input.pointer.time_since_last_movement());
    typed.is_some_and(|typed| ctx.input(|input| input.time - typed < moved(input)))
}

/// What a button does, and its keys.
pub fn hint(text: &str, command: Command) -> String {
    match commands::keys_text(commands::entry(command)) {
        keys if keys.is_empty() => text.to_string(),
        keys => format!("{text} ({keys})"),
    }
}

/// A thin line from side to side.
pub fn hairline(ui: &mut Ui, theme: &Theme) {
    let size = vec2(ui.available_width(), 1.0);
    let (place, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = Stroke::new(1.0, theme.line);
    ui.painter().hline(place.x_range(), place.center().y, line);
}

/// The one button that does what a window or a panel is about.
pub fn main_button<'a>(name: &str, color: Color32, theme: &Theme) -> egui::Button<'a> {
    let text = match theme.dark {
        true => theme.panel,
        false => Color32::WHITE,
    };
    egui::Button::new(words(name, Look(13.0, BOLD, text)))
        .fill(color)
        .stroke(Stroke::NONE)
}

/// Makes a button as wide as there is room, with the words in the middle.
pub fn wide_button(ui: &mut Ui, button: egui::Button) -> Response {
    let button = button.min_size(vec2(0.0, 30.0));
    ui.vertical_centered_justified(|ui| ui.add(button)).inner
}

/// Goes left or right, for off and on. Returns whether it was clicked.
pub fn switch(ui: &mut Ui, on: &mut bool, theme: &Theme) -> Response {
    let (place, mut response) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let fill = match (*on, response.hovered()) {
        (true, _) => theme.accent,
        (_, true) => theme.faint,
        _ => theme.border,
    };
    let painter = ui.painter();
    painter.rect_filled(place, 10.0, fill);
    if response.has_focus() {
        let line = Stroke::new(1.0, theme.text);
        painter.rect_stroke(place, 10.0, line, StrokeKind::Outside);
    }
    let x = match *on {
        true => place.right() - 10.0,
        false => place.left() + 10.0,
    };
    let knob = match (*on, theme.dark) {
        (true, true) => theme.panel,
        (false, true) => theme.text,
        _ => Color32::WHITE,
    };
    painter.circle_filled(pos2(x, place.center().y), 7.0, knob);
    response
}

/// Words side by side, of which one is chosen. Returns whether that changed.
pub fn choice<T: PartialEq + Clone>(
    ui: &mut Ui,
    chosen: &mut T,
    choices: &[(T, &str)],
    theme: &Theme,
) -> bool {
    const HIGH: f32 = 28.0;
    let painter = ui.painter().clone();
    let look = |color| Look(12.5, NORMAL, color);
    let width = |name: &str| {
        let words = lay_out(&painter, name, look(theme.text), f32::INFINITY);
        (words.size().x + 24.0).max(36.0)
    };
    let widths: Vec<f32> = choices.iter().map(|(_, name)| width(name)).collect();
    let size = vec2(widths.iter().sum::<f32>() + 4.0, HIGH);
    let (whole, response) = ui.allocate_exact_size(size, Sense::hover());
    painter.rect_filled(whole, 9.0, theme.track);
    let line = Stroke::new(1.0, theme.line);
    let mut left = whole.left() + 2.0;
    let before = chosen.clone();
    for ((value, name), width) in choices.iter().zip(widths) {
        let place = Rect::from_min_size(pos2(left, whole.top() + 2.0), vec2(width, HIGH - 4.0));
        left += width;
        let part = ui.interact(place, response.id.with(name), Sense::click());
        if part.clicked() {
            *chosen = value.clone();
        }
        let is_chosen = *chosen == *value;
        if is_chosen {
            painter.rect(place, 7.0, theme.chosen, line, StrokeKind::Inside);
        }
        if part.has_focus() {
            let line = Stroke::new(1.0, theme.focus());
            painter.rect_stroke(place, 7.0, line, StrokeKind::Inside);
        }
        let color = match is_chosen || part.hovered() {
            true => theme.text,
            false => theme.dim,
        };
        let at = place.center();
        write(&painter, at, Align2::CENTER_CENTER, name, look(color));
    }
    *chosen != before
}

/// Draws keys such as Ctrl+P as small caps. They end at `right`. Returns where they begin.
pub fn keycaps(painter: &Painter, right: Pos2, keys: &str, theme: &Theme) -> f32 {
    if keys.is_empty() {
        return right.x;
    }
    // The last key can be a plus itself.
    let (held, key) = match keys.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys)),
    };
    let held = held.split('+').filter(|key| !key.is_empty());
    let mut left = right.x + 3.0;
    for key in held.chain([key]).collect::<Vec<_>>().into_iter().rev() {
        let words = lay_out(painter, key, Look(11.0, MEDIUM, theme.dim), f32::INFINITY);
        let width = (words.size().x + 11.0).max(20.0);
        left -= width + 3.0;
        let cap = Rect::from_min_size(pos2(left, right.y - 9.5), vec2(width, 19.0));
        let line = Stroke::new(1.0, theme.line);
        painter.rect(cap, 5.0, theme.current_line, line, StrokeKind::Inside);
        painter.galley(cap.center() - words.size() / 2.0, words, theme.dim);
    }
    left
}

/// The cross that closes something. `at` is where it can be hit.
pub fn cross(painter: &Painter, at: Rect, hovered: bool, theme: &Theme) {
    if hovered {
        painter.rect_filled(at, 6.0, theme.border);
    }
    let color = if hovered { theme.text } else { theme.dim };
    crate::icons::CROSS.paint(painter, at.center(), 14.0, color);
}

/// The lightning bolt, as points in a 1 by 1 square. The app icon uses it too.
pub const BOLT: [[f32; 2]; 6] = [
    [0.62, 0.0],
    [0.08, 0.56],
    [0.46, 0.56],
    [0.36, 1.0],
    [0.92, 0.40],
    [0.54, 0.40],
];

pub fn bolt(painter: &Painter, rect: Rect, color: Color32) {
    let at = |index: usize| rect.min + rect.size() * Vec2::from(BOLT[index]);
    // Two halves, because only convex shapes can be filled directly.
    for half in [[0, 1, 2, 5], [2, 3, 4, 5]] {
        let points = half.map(at).to_vec();
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    }
    // Each half has soft edges, which would show as a thin line where they meet.
    painter.line_segment([at(2), at(5)], Stroke::new(1.5, color));
}

/// Soft light around a point.
pub fn glow(painter: &Painter, centre: Pos2, far: f32, color: Color32) {
    const RINGS: usize = 8;
    const STEPS: u32 = 48;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(centre, color);
    for ring in 1..=RINGS {
        let part = ring as f32 / RINGS as f32;
        // Falls off quickly at first, and then slowly.
        let left = (1.0 - part) * (1.0 - part);
        for step in 0..STEPS {
            let turn = step as f32 / STEPS as f32 * std::f32::consts::TAU;
            let at = centre + Vec2::angled(turn) * far * part;
            mesh.colored_vertex(at, color.gamma_multiply(left));
        }
    }
    let point = |ring: u32, step: u32| 1 + ring * STEPS + step % STEPS;
    for step in 0..STEPS {
        mesh.add_triangle(0, point(0, step), point(0, step + 1));
        for ring in 1..RINGS as u32 {
            let (a, b) = (point(ring - 1, step), point(ring - 1, step + 1));
            let (c, d) = (point(ring, step), point(ring, step + 1));
            mesh.add_triangle(a, c, d);
            mesh.add_triangle(a, d, b);
        }
    }
    painter.add(mesh);
}

/// A name for something that is drawn once, below a panel's own name.
pub fn part(panel: &str, name: &str) -> Id {
    Id::unique(panel).with(name)
}
