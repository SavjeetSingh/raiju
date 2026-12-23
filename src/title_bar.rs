//! Makes the title bar part of Raiju, so that the tabs can be in it. It stays a normal window:
//! Windows still moves, resizes and snaps it, and draws its shadow. But Windows asks what is
//! under the pointer, and this answers "a title bar" wherever there is nothing to click.
//!
//! That needs Windows 11. Elsewhere the window keeps the title bar that it had.

use std::cell::{Cell, RefCell};

use eframe::egui::{Color32, Context, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::{panels::BAR, theme::Theme};

/// Each of the three buttons at the right, as wide as in other windows.
const BUTTON: Vec2 = vec2(46.0, BAR);

/// How much space they take together.
pub const BUTTONS: f32 = BUTTON.x * 3.0;

/// Where the window can be made higher, at the very top.
const EDGE: f32 = 4.0;
/// How far the corners reach, where it also gets wider.
const CORNER: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

/// What a place in the window is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// Nothing special: Raiju takes the click.
    Inside,
    /// Moves the window, and makes it larger or smaller after two clicks.
    Bar,
    Top,
    TopLeft,
    TopRight,
    Button(Button),
}

/// The top of the window as it was drawn last.
struct Drawn {
    window: Rect,
    /// How far down the title bar goes.
    bottom: f32,
    /// What can be clicked in it, such as the tabs.
    taken: Vec<Rect>,
    /// How many pixels a point is.
    scale: f32,
}

const NOTHING: Drawn = Drawn {
    window: Rect::ZERO,
    bottom: 0.0,
    taken: Vec::new(),
    scale: 1.0,
};

thread_local! {
    static DRAWN: RefCell<Drawn> = const { RefCell::new(NOTHING) };
    static POINTED: Cell<Option<Button>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Button>> = const { Cell::new(None) };
}

impl Drawn {
    fn part_at(&self, x: f32, y: f32, maximized: bool) -> Part {
        let at = pos2(x, y);
        if y >= self.bottom {
            return Part::Inside;
        }
        if !maximized && y < EDGE {
            return match x {
                _ if x < CORNER => Part::TopLeft,
                _ if x >= self.window.right() - CORNER => Part::TopRight,
                _ => Part::Top,
            };
        }
        let buttons = [Button::Close, Button::Maximize, Button::Minimize];
        let from_right = ((self.window.right() - x) / BUTTON.x).floor();
        if y < BUTTON.y
            && from_right >= 0.0
            && let Some(button) = buttons.get(from_right as usize)
        {
            return Part::Button(*button);
        }
        match self.taken.iter().any(|place| place.contains(at)) {
            true => Part::Inside,
            false => Part::Bar,
        }
    }
}

/// Remembers what was drawn at the top, for when Windows asks. `high` is how high the title
/// bar is.
pub fn remember(ctx: &Context, high: f32) {
    let window = ctx.content_rect();
    let bottom = window.top() + high;
    let strip = window.with_max_y(bottom);
    let taken = ctx.viewport(|viewport| {
        let widgets = viewport.this_pass.widgets.layers();
        let widgets = widgets.flat_map(|(_, widgets)| widgets);
        let clickable = widgets.filter(|it| {
            let wide = it.interact_rect.width() >= window.width() - 1.0;
            // The shade behind a question is as wide as the window. It can still be moved.
            it.enabled && it.sense.interactive() && !wide && it.interact_rect.intersects(strip)
        });
        clickable.map(|it| it.interact_rect).collect()
    });
    let scale = ctx.pixels_per_point();
    DRAWN.replace(Drawn {
        window,
        bottom,
        taken,
        scale,
    });
}

/// Draws the three buttons in the corner. Windows tells which one the pointer is on.
pub fn buttons(ui: &Ui, theme: &Theme) {
    let ctx = ui.ctx();
    let (focused, maximized) = ctx.input(|input| {
        let maximized = input.viewport().maximized.unwrap_or(false);
        (input.focused, maximized)
    });
    let scale = ctx.pixels_per_point();
    // As thin as the lines in the buttons of other windows, and as sharp.
    let thin = scale.round().max(1.0) / scale;
    let sharp = |at: f32| (at * scale).round() / scale;
    let corner = ctx.content_rect().right_top();
    let painter = ui.painter();
    for (index, button) in [Button::Close, Button::Maximize, Button::Minimize]
        .into_iter()
        .enumerate()
    {
        let right = corner.x - index as f32 * BUTTON.x;
        let place = Rect::from_min_size(pos2(right - BUTTON.x, corner.y), BUTTON);
        let pointed = POINTED.get() == Some(button);
        let pressed = pointed && PRESSED.get() == Some(button);
        let close = button == Button::Close;
        let fill = match (pointed, close) {
            (false, _) => Color32::TRANSPARENT,
            (_, true) => Color32::from_rgb(0xc4, 0x2b, 0x1c),
            (_, false) => theme.raised,
        };
        painter.rect_filled(
            place,
            0.0,
            fill.gamma_multiply(if pressed { 0.8 } else { 1.0 }),
        );
        let color = match (pointed && close, focused || pointed) {
            (true, _) => Color32::WHITE,
            (_, true) => theme.text,
            (_, false) => theme.faint,
        };
        let line = Stroke::new(thin, color);
        let centre = place.center();
        let left = sharp(centre.x - 5.0);
        let top = sharp(centre.y - 5.0);
        let size = sharp(10.0);
        let square = Rect::from_min_size(pos2(left, top), vec2(size, size));
        match button {
            Button::Minimize => {
                let middle = Rect::from_center_size(square.center(), vec2(size, thin));
                let sharp = middle.translate(vec2(0.0, sharp(middle.top()) - middle.top()));
                painter.rect_filled(sharp, 0.0, color);
            }
            Button::Maximize if maximized => {
                let front = square.with_max_x(square.right() - 2.0);
                let front = front.with_min_y(square.top() + 2.0);
                painter.rect_stroke(front, 1.5, line, StrokeKind::Inside);
                let back = square.translate(vec2(-thin / 2.0, thin / 2.0));
                let points = [
                    pos2(back.left() + 2.5, back.top()),
                    pos2(back.right() - 1.5, back.top()),
                    pos2(back.right(), back.top() + 1.5),
                    pos2(back.right(), back.bottom() - 2.5),
                ];
                painter.line(points.to_vec(), line);
            }
            Button::Maximize => {
                painter.rect_stroke(square, 1.5, line, StrokeKind::Inside);
            }
            Button::Close => {
                painter.line_segment([square.left_top(), square.right_bottom()], line);
                painter.line_segment([square.right_top(), square.left_bottom()], line);
            }
        }
    }
}

/// Takes the title bar away, and answers for Windows from then on. Returns whether that
/// worked. `window` is the number that Windows knows it by.
#[cfg(windows)]
pub fn merge(window: isize) -> bool {
    windows::merge(window as _)
}

#[cfg(not(windows))]
pub fn merge(_: isize) -> bool {
    false
}

#[cfg(windows)]
mod windows {
    use std::ptr::null_mut;

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DwmSetWindowAttribute},
            Gdi::{RDW_INTERNALPAINT, RedrawWindow, ScreenToClient},
        },
        UI::{
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi},
            Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
            Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage},
            WindowsAndMessaging::{
                CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetClientRect, GetWindowPlacement,
                GetWindowRect, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP,
                HTTOPLEFT, HTTOPRIGHT, IsWindowVisible, IsZoomed, PostMessageW, SC_CLOSE,
                SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SW_HIDE,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SetWindowLongPtrW, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT,
                WM_DPICHANGED, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
                WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SYSCOMMAND, WNDPROC,
                WS_OVERLAPPEDWINDOW,
            },
        },
    };

    use super::{Button, Cell, DRAWN, POINTED, PRESSED, Part};

    thread_local! {
        /// What answered before. It still does, for everything else.
        static BEFORE: Cell<WNDPROC> = const { Cell::new(None) };
    }

    pub fn merge(window: HWND) -> bool {
        // SAFETY: the window belongs to this thread, and all calls only look at values that
        // live longer than the call.
        unsafe {
            // Only Windows 11 knows about round corners.
            let corners = DWMWCP_DEFAULT;
            let what = DWMWA_WINDOW_CORNER_PREFERENCE as u32;
            if DwmSetWindowAttribute(window, what, (&raw const corners).cast(), 4) < 0 {
                return false;
            }
            let inside = height_inside(window);
            let before = SetWindowLongPtrW(window, GWLP_WNDPROC, answer as *const () as isize);
            if before == 0 {
                return false;
            }
            // A number from Windows that stands for a function of this kind.
            BEFORE.set(std::mem::transmute::<isize, WNDPROC>(before));
            // The space of the title bar goes to what is inside. Give it back, or the window
            // would be higher each time it opens.
            match IsZoomed(window) {
                0 => set_height_inside(window, inside),
                _ => lower_small_size(window),
            }
        }
        true
    }

    /// The same for a window that is as large as the screen, for when it gets small again.
    unsafe fn lower_small_size(window: HWND) {
        let mut place = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let mut edges = RECT::default();
        unsafe {
            let dpi = GetDpiForWindow(window);
            let known = GetWindowPlacement(window, &mut place) != 0
                && AdjustWindowRectExForDpi(&mut edges, WS_OVERLAPPEDWINDOW, 0, 0, dpi) != 0;
            if known {
                // The top edge is above what is inside, so this number is less than zero.
                place.rcNormalPosition.bottom += edges.top;
                if IsWindowVisible(window) == 0 {
                    place.showCmd = SW_HIDE as u32;
                }
                SetWindowPlacement(window, &place);
            }
            let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let flags = keep | SWP_FRAMECHANGED;
            SetWindowPos(window, null_mut(), 0, 0, 0, 0, flags);
        }
    }

    unsafe fn height_inside(window: HWND) -> i32 {
        let mut inside = RECT::default();
        unsafe { GetClientRect(window, &mut inside) };
        inside.bottom
    }

    /// Makes the window as high as it has to be for that. This also asks it for its new edges.
    unsafe fn set_height_inside(window: HWND, wanted: i32) {
        let keep = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        unsafe {
            for flags in [keep | SWP_FRAMECHANGED, keep] {
                let mut whole = RECT::default();
                GetWindowRect(window, &mut whole);
                let (wide, high) = (whole.right - whole.left, whole.bottom - whole.top);
                let more = match flags == keep {
                    true => wanted - height_inside(window),
                    false => 0,
                };
                SetWindowPos(window, null_mut(), 0, 0, wide, high + more, flags);
            }
        }
    }

    unsafe extern "system" fn answer(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: this passes on what Windows sent, or reads it as its documentation says.
        unsafe {
            let usual = || match BEFORE.get() {
                Some(before) => CallWindowProcW(Some(before), window, message, wparam, lparam),
                None => DefWindowProcW(window, message, wparam, lparam),
            };
            match message {
                // How much of the window is inside. Everything, except for the edges at the
                // sides and the bottom.
                WM_NCCALCSIZE => {
                    let inside = lparam as *mut RECT;
                    let top = (*inside).top;
                    let result = usual();
                    (*inside).top = top;
                    if IsZoomed(window) != 0 {
                        // Then the edges stick out of the screen.
                        let dpi = GetDpiForWindow(window);
                        (*inside).top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                        // A task bar that hides needs a line to come back from.
                        let mut bar = APPBARDATA {
                            cbSize: size_of::<APPBARDATA>() as u32,
                            ..Default::default()
                        };
                        if SHAppBarMessage(ABM_GETSTATE, &mut bar) & ABS_AUTOHIDE as usize != 0 {
                            (*inside).bottom -= 2;
                        }
                    }
                    result
                }
                WM_NCHITTEST => match usual() {
                    inside if inside == HTCLIENT as isize => {
                        // Two numbers of 16 bits, which can be negative.
                        let mut at = POINT {
                            x: i32::from(lparam as i16),
                            y: i32::from((lparam >> 16) as i16),
                        };
                        ScreenToClient(window, &mut at);
                        let maximized = IsZoomed(window) != 0;
                        let part = DRAWN.with_borrow(|drawn| {
                            let point = |pixel: i32| (pixel as f32 + 0.5) / drawn.scale;
                            drawn.part_at(point(at.x), point(at.y), maximized)
                        });
                        code(part) as isize
                    }
                    edge => edge,
                },
                WM_NCMOUSEMOVE => {
                    let pointed = button(wparam);
                    if pointed.is_some() {
                        // Windows only tells once that the pointer left, and only if asked.
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: window,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut track);
                    }
                    point_at(window, pointed);
                    usual()
                }
                WM_NCMOUSELEAVE => {
                    point_at(window, None);
                    usual()
                }
                // Windows would draw its own buttons here, as they were long ago.
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button(wparam).is_some() => {
                    PRESSED.set(button(wparam));
                    redraw(window);
                    0
                }
                WM_NCLBUTTONUP if button(wparam).is_some() => {
                    let released = button(wparam);
                    let pressed = PRESSED.take();
                    redraw(window);
                    if let Some(button) = released.filter(|_| pressed == released) {
                        let command = match button {
                            Button::Minimize => SC_MINIMIZE,
                            Button::Maximize if IsZoomed(window) != 0 => SC_RESTORE,
                            Button::Maximize => SC_MAXIMIZE,
                            Button::Close => SC_CLOSE,
                        };
                        PostMessageW(window, WM_SYSCOMMAND, command as usize, 0);
                    }
                    0
                }
                // On a screen with another scale. What answers next makes room for a title
                // bar, which isn't there.
                WM_DPICHANGED => {
                    let old = DRAWN.with_borrow(|drawn| drawn.scale * 96.0);
                    let new = f32::from(wparam as u16);
                    let wanted = height_inside(window) as f32 * new / old;
                    let result = usual();
                    set_height_inside(window, wanted.round() as i32);
                    result
                }
                _ => usual(),
            }
        }
    }

    unsafe fn point_at(window: HWND, button: Option<Button>) {
        if POINTED.replace(button) != button {
            PRESSED.set(None);
            unsafe { redraw(window) };
        }
    }

    unsafe fn redraw(window: HWND) {
        unsafe { RedrawWindow(window, std::ptr::null(), null_mut(), RDW_INTERNALPAINT) };
    }

    fn code(part: Part) -> u32 {
        match part {
            Part::Inside => HTCLIENT,
            Part::Bar => HTCAPTION,
            Part::Top => HTTOP,
            Part::TopLeft => HTTOPLEFT,
            Part::TopRight => HTTOPRIGHT,
            Part::Button(Button::Minimize) => HTMINBUTTON,
            // Windows shows its choice of layouts there.
            Part::Button(Button::Maximize) => HTMAXBUTTON,
            Part::Button(Button::Close) => HTCLOSE,
        }
    }

    fn button(code: WPARAM) -> Option<Button> {
        let all = [Button::Minimize, Button::Maximize, Button::Close];
        let mut all = all.into_iter();
        all.find(|button| self::code(Part::Button(*button)) as usize == code)
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use super::*;

    #[test]
    fn free_space_moves_the_window_and_tabs_can_be_clicked() {
        let drawn = Drawn {
            window: Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 700.0)),
            bottom: BAR,
            taken: vec![Rect::from_min_max(pos2(250.0, 0.0), pos2(350.0, BAR))],
            scale: 1.0,
        };
        let at = |x, y| drawn.part_at(x, y, false);
        assert_eq!(at(300.0, 20.0), Part::Inside, "a tab");
        assert_eq!(at(300.0, 100.0), Part::Inside, "the text");
        assert_eq!(at(400.0, 20.0), Part::Bar);
        assert_eq!(at(999.5, 10.0), Part::Button(Button::Close));
        assert_eq!(at(930.0, 10.0), Part::Button(Button::Maximize));
        assert_eq!(at(870.0, 10.0), Part::Button(Button::Minimize));
        assert_eq!(at(930.0, BAR + 1.0), Part::Inside, "below the buttons");
        assert_eq!(at(300.0, 1.0), Part::Top);
        assert_eq!(at(3.0, 1.0), Part::TopLeft);
        assert_eq!(at(998.0, 1.0), Part::TopRight);
        // On a full screen the pointer can be thrown at the top.
        assert_eq!(drawn.part_at(300.0, 0.5, true), Part::Inside);
        assert_eq!(drawn.part_at(999.5, 0.5, true), Part::Button(Button::Close));
    }

    #[test]
    fn the_close_button_gets_red_below_the_pointer() {
        let red = |pointed| {
            POINTED.set(pointed);
            let mut output = Context::default().run_ui(Default::default(), |ui| {
                buttons(ui, &crate::theme::STORM);
            });
            output.textures_delta.clear();
            let mut shapes = output.shapes.iter().map(|it| &it.shape);
            let color = Color32::from_rgb(0xc4, 0x2b, 0x1c);
            shapes.any(|it| matches!(it, egui::Shape::Rect(it) if it.fill == color))
        };
        assert!(!red(None));
        assert!(!red(Some(Button::Maximize)));
        assert!(red(Some(Button::Close)));
        POINTED.set(None);
    }
}
