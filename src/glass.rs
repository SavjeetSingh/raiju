//! Panels and pop-ups that look like glass. A small program on the graphics card draws them:
//! it blurs what is behind a pop-up, bends it near the edge as a lens would, and lets light
//! catch the rim. It only runs when the window is drawn, so it costs nothing while idle.

use std::{cell::RefCell, sync::Arc};

use eframe::{
    egui::{
        self, Color32, Frame, Id, InnerResponse, Margin, Modal, ModalResponse, PaintCallback,
        PaintCallbackInfo, Rect, Shape, Ui,
    },
    egui_glow::{CallbackFn, Painter, ShaderVersion},
    glow::{self, HasContext as _},
};

use crate::theme::Theme;

/// How far the shadow reaches, in points.
const SHADOW: f32 = 44.0;

pub struct Glass {
    /// Red, green, blue and how much of it covers what is behind, from 0 to 1.
    tint: [f32; 4],
    radius: f32,
    margin: Margin,
    shadow: f32,
    /// How bright the rim is.
    rim: f32,
    /// Shows a blurred version of what is behind. Panels don't need it: they lie on the
    /// window itself, which Windows has already blurred.
    lens: bool,
}

/// Lies on the window, as the sidebar does.
pub fn panel(theme: &Theme) -> Glass {
    Glass {
        tint: theme.pane_glass,
        radius: 12.0,
        margin: Margin::ZERO,
        shadow: 0.0,
        rim: if theme.dark { 0.20 } else { 0.80 },
        lens: false,
    }
}

/// Floats over everything else.
pub fn popup(theme: &Theme) -> Glass {
    Glass {
        tint: theme.popup_glass,
        radius: 16.0,
        margin: Margin::same(10),
        shadow: if theme.dark { 0.55 } else { 0.20 },
        rim: if theme.dark { 0.34 } else { 0.90 },
        lens: true,
    }
}

/// A question or a window in the middle, which has to be dealt with first.
pub fn modal<R>(
    id: Id,
    ctx: &egui::Context,
    theme: &Theme,
    add: impl FnOnce(&mut Ui) -> R,
) -> ModalResponse<InnerResponse<R>> {
    let glass = Glass {
        radius: 22.0,
        ..popup(theme).inner_margin(22)
    };
    Modal::new(id)
        .frame(Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if theme.dark { 48 } else { 24 }))
        .show(ctx, |ui| glass.show(ui, add))
}

impl Glass {
    pub fn inner_margin(mut self, margin: impl Into<Margin>) -> Self {
        self.margin = margin.into();
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        // The shadow falls outside the panel. The glass goes below what is on it, but its
        // size is only known afterwards, so this keeps a place for it.
        let painter = ui.painter().with_clip_rect(ui.ctx().content_rect());
        let place = painter.add(Shape::Noop);
        let shown = Frame::new().inner_margin(self.margin).show(ui, add);
        if ui.is_visible() && !ui.is_sizing_pass() {
            painter.set(place, self.shape(shown.response.rect));
        }
        shown
    }

    fn shape(self, rect: Rect) -> Shape {
        let draw = move |info: PaintCallbackInfo, painter: &Painter| {
            LENS.with_borrow_mut(|lens| {
                let gl = painter.gl();
                let lens = lens.get_or_insert_with(|| Lens::new(gl));
                // SAFETY: eframe calls this on its own thread, with its context in use.
                unsafe { self.draw(gl, lens.as_ref(), rect, &info) }
            });
        };
        Shape::Callback(PaintCallback {
            rect: rect.expand(SHADOW),
            callback: Arc::new(CallbackFn::new(draw)),
        })
    }

    /// egui puts its own settings back after this.
    unsafe fn draw(
        &self,
        gl: &glow::Context,
        lens: Option<&Lens>,
        rect: Rect,
        info: &PaintCallbackInfo,
    ) {
        let scale = info.pixels_per_point;
        let [wide, high] = info.screen_size_px.map(|size| size as i32);
        // OpenGL counts from the bottom.
        let pixels = |rect: Rect| {
            let left = ((rect.left() * scale).round() as i32).clamp(0, wide);
            let right = ((rect.right() * scale).round() as i32).clamp(0, wide);
            let bottom = (high - (rect.bottom() * scale).round() as i32).clamp(0, high);
            let top = (high - (rect.top() * scale).round() as i32).clamp(0, high);
            [left, bottom, right - left, top - bottom]
        };
        let [r, g, b, a] = self.tint;
        let reach = if self.shadow > 0.0 { SHADOW } else { 1.0 };
        let [x, y, width, height] = pixels(rect.expand(reach).intersect(info.clip_rect));
        if width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            gl.viewport(0, 0, wide, high);
            gl.enable(glow::SCISSOR_TEST);
            let Some(lens) = lens else {
                // A very old graphics card. Plain, but readable.
                let [x, y, width, height] = pixels(rect.intersect(info.clip_rect));
                gl.scissor(x, y, width, height);
                gl.clear_color(r, g, b, 1.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                return;
            };
            gl.scissor(x, y, width, height);
            gl.use_program(Some(lens.program));
            gl.bind_vertex_array(Some(lens.points));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(lens.behind));
            if self.lens {
                let format = glow::RGBA8;
                gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, format, x, y, width, height, 0);
                // Ever smaller copies, which make a wide blur cheap.
                gl.generate_mipmap(glow::TEXTURE_2D);
                // The shader mixes the edge itself, so nothing sharp shines through.
                gl.disable(glow::BLEND);
            }
            let at = |name: &str| gl.get_uniform_location(lens.program, name);
            let centre = rect.center() * scale;
            let half = rect.size() * scale / 2.0;
            let radius = (self.radius * scale).min(half.x).min(half.y);
            gl.uniform_1_i32(at("behind").as_ref(), 0);
            gl.uniform_4_f32(
                at("place").as_ref(),
                centre.x,
                high as f32 - centre.y,
                half.x,
                half.y,
            );
            let [left, bottom, width, height] = [x, y, width, height].map(|it| it as f32);
            gl.uniform_4_f32(at("copied").as_ref(), left, bottom, width, height);
            gl.uniform_4_f32(at("tint").as_ref(), r, g, b, a);
            let lens = if self.lens { 1.0 } else { 0.0 };
            gl.uniform_4_f32(at("look").as_ref(), radius, self.shadow, self.rim, lens);
            gl.uniform_1_f32(at("scale").as_ref(), scale);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

thread_local! {
    /// Made when the first glass is drawn. `Some(None)` means that it can't be made.
    static LENS: RefCell<Option<Option<Lens>>> = const { RefCell::new(None) };
}

struct Lens {
    program: glow::Program,
    points: glow::VertexArray,
    behind: glow::Texture,
}

impl Lens {
    fn new(gl: &glow::Context) -> Option<Self> {
        let version = ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return None;
        }
        let start = format!("{}precision highp float;\n", version.version_declaration());
        // SAFETY: eframe's context is in use on this thread.
        unsafe {
            let program = gl.create_program().ok()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, CORNERS),
                (glow::FRAGMENT_SHADER, GLASS),
            ] {
                let shader = gl.create_shader(kind).ok()?;
                gl.shader_source(shader, &format!("{start}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    eprintln!("Glass: {}", gl.get_shader_info_log(shader));
                    return None;
                }
                gl.attach_shader(program, shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                eprintln!("Glass: {}", gl.get_program_info_log(program));
                return None;
            }
            let behind = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(behind));
            for (what, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
            }
            Some(Self {
                program,
                points: gl.create_vertex_array().ok()?,
                behind,
            })
        }
    }
}

/// One triangle that covers the whole window.
const CORNERS: &str = "
void main() {
    vec2 at = vec2(float((gl_VertexID & 1) * 4 - 1), float((gl_VertexID & 2) * 2 - 1));
    gl_Position = vec4(at, 0.0, 1.0);
}";

/// Colours here are already multiplied by how solid they are, as egui wants them.
const GLASS: &str = "
uniform sampler2D behind;
uniform vec4 place;  // the centre, and half the size
uniform vec4 copied; // the part of the window in `behind`
uniform vec4 tint;
uniform vec4 look;   // radius, shadow, rim, lens
uniform float scale;
out vec4 result;

// How far a point is from the edge. Less than 0 is inside.
float edge(vec2 p) {
    vec2 q = abs(p) - place.zw + look.x;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - look.x;
}

vec4 blurred(vec2 at) {
    vec4 sum = vec4(0.0);
    for (int i = 0; i < 24; i++) {
        float turn = float(i) * 2.39996;
        float far = sqrt((float(i) + 0.5) / 24.0) * 15.0 * scale;
        vec2 spot = at + vec2(cos(turn), sin(turn)) * far;
        sum += textureLod(behind, (spot - copied.xy) / copied.zw, 2.0 + log2(scale));
    }
    return sum / 24.0;
}

void main() {
    vec2 p = gl_FragCoord.xy - place.xy;
    float d = edge(p);
    float inside = clamp(0.5 - d, 0.0, 1.0);
    vec2 one = vec2(1.0, 0.0);
    vec2 out_ward = vec2(edge(p + one.xy) - edge(p - one.xy),
                         edge(p + one.yx) - edge(p - one.yx));
    out_ward /= max(length(out_ward), 0.001);

    vec4 glass = vec4(tint.rgb * tint.a, tint.a);
    if (look.w > 0.5) {
        // Near the edge the glass is curved, and shows what lies further in.
        float curve = clamp(1.0 + d / (18.0 * scale), 0.0, 1.0);
        vec4 back = blurred(gl_FragCoord.xy - out_ward * curve * curve * 30.0 * scale);
        float grey = dot(back.rgb, vec3(0.3, 0.6, 0.1));
        back.rgb = clamp(mix(vec3(grey), back.rgb, 1.6), 0.0, back.a);
        glass += back * (1.0 - tint.a);
        glass += vec4(curve * curve * curve * 0.06) * (1.0 - glass.a * 0.5);
    }
    // Light from the top left, which also leaves through the opposite corner.
    float facing = dot(out_ward, normalize(vec2(-0.5, 0.85)));
    float lit = facing > 0.0 ? facing * facing : facing * facing * 0.45;
    float line = smoothstep(-1.6 * scale, -0.4 * scale, d);
    float shine = look.z * line * (0.22 + 0.78 * lit);
    shine += 0.035 * look.z * clamp(p.y / place.w, 0.0, 1.0);
    glass = vec4(shine) + glass * (1.0 - shine);
    glass = min(glass, vec4(1.0));

    float below = edge(p + vec2(0.0, 10.0 * scale));
    float dark = 1.0 - smoothstep(-20.0 * scale, 32.0 * scale, below);
    vec4 around = vec4(0.0, 0.0, 0.0, look.y * dark * dark);
    if (look.w > 0.5) {
        vec4 sharp = textureLod(behind, (gl_FragCoord.xy - copied.xy) / copied.zw, 0.0);
        around += sharp * (1.0 - around.a);
    }
    result = mix(around, glass, inside);
}";
