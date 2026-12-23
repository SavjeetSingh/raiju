//! Small line drawings for buttons and lists. They are part of Raiju, so they look the same
//! on every computer, and they are sharp at every size.

use eframe::egui::{Color32, Painter, Pos2, Shape, Stroke, vec2};

/// Where the pen goes, on a square of 24 by 24. `M` starts a line and `L` goes on in a
/// straight one. `Q` turns a corner, and `Z` goes back to the start. `O` is a circle and `D` a
/// dot, with the centre and how far they reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon(&'static str);

pub const FOLDER: Icon = Icon(
    "M 3 17 L 3 7 Q 3 5 5 5 L 9 5 Q 10 5 10.6 5.8 L 11.8 7.4 L 19 7.4 Q 21 7.4 21 9.4 L 21 17 \
     Q 21 19 19 19 L 5 19 Q 3 19 3 17 Z",
);
pub const FOLDER_OPEN: Icon = Icon(
    "M 3.4 17.8 Q 3 17.4 3 17 L 3 7 Q 3 5 5 5 L 9 5 Q 10 5 10.6 5.8 L 11.8 7.4 L 17.4 7.4 \
     Q 19.4 7.4 19.4 9.4 L 19.4 10.8 M 5 19 L 17.4 19 Q 18.8 19 19.3 17.6 L 21.3 12.4 \
     Q 21.8 10.8 20.2 10.8 L 8 10.8 Q 6.7 10.8 6.2 12.1 L 3.9 17.6 Q 3.5 19 5 19 Z",
);
pub const FILE: Icon = Icon(
    "M 14 3 L 7 3 Q 5 3 5 5 L 5 19 Q 5 21 7 21 L 17 21 Q 19 21 19 19 L 19 8 Z M 14 3 L 14 8 \
     L 19 8",
);
pub const NEW_FILE: Icon = Icon(
    "M 14 3 L 7 3 Q 5 3 5 5 L 5 19 Q 5 21 7 21 L 17 21 Q 19 21 19 19 L 19 8 Z M 14 3 L 14 8 \
     L 19 8 M 12 11.4 L 12 17.4 M 9 14.4 L 15 14.4",
);
pub const TEXT: Icon = Icon("M 4.5 6 L 19.5 6 M 4.5 12 L 19.5 12 M 4.5 18 L 13 18");
pub const CODE: Icon = Icon("M 8.4 6.6 L 3 12 L 8.4 17.4 M 15.6 6.6 L 21 12 L 15.6 17.4");
pub const TAGS: Icon =
    Icon("M 7.6 7.4 L 3 12 L 7.6 16.6 M 16.4 7.4 L 21 12 L 16.4 16.6 M 13.8 5 L 10.2 19");
pub const BRACES: Icon = Icon(
    "M 9.4 4 Q 6.4 4 6.4 7 L 6.4 9.4 Q 6.4 12 4 12 Q 6.4 12 6.4 14.6 L 6.4 17 Q 6.4 20 9.4 20 \
     M 14.6 4 Q 17.6 4 17.6 7 L 17.6 9.4 Q 17.6 12 20 12 Q 17.6 12 17.6 14.6 L 17.6 17 \
     Q 17.6 20 14.6 20",
);
pub const HASH: Icon = Icon("M 9.6 4 L 7.4 20 M 16.6 4 L 14.4 20 M 4.6 9 L 20 9 M 4 15 L 19.4 15");
pub const SLIDERS: Icon = Icon(
    "M 4 7.5 L 12.4 7.5 M 17.6 7.5 L 20 7.5 O 15 7.5 2.6 M 4 16.5 L 6.4 16.5 \
     M 11.6 16.5 L 20 16.5 O 9 16.5 2.6",
);
pub const IMAGE: Icon = Icon(
    "M 3.5 6.5 Q 3.5 4.5 5.5 4.5 L 18.5 4.5 Q 20.5 4.5 20.5 6.5 L 20.5 17.5 \
     Q 20.5 19.5 18.5 19.5 L 5.5 19.5 Q 3.5 19.5 3.5 17.5 Z O 8.6 9.4 1.6 M 4 18.2 L 10.4 13 \
     L 13.4 15.6 L 16.6 12.4 L 20.4 16",
);
pub const LOCK: Icon = Icon(
    "M 5.5 12.5 Q 5.5 10.5 7.5 10.5 L 16.5 10.5 Q 18.5 10.5 18.5 12.5 L 18.5 18 \
     Q 18.5 20 16.5 20 L 7.5 20 Q 5.5 20 5.5 18 Z M 8 10.5 L 8 8 Q 8 4 12 4 Q 16 4 16 8 \
     L 16 10.5",
);
pub const SEARCH: Icon = Icon("O 10.8 10.8 6.6 M 15.6 15.6 L 20.4 20.4");
pub const BRANCH: Icon = Icon(
    "O 6.8 5.6 2.4 O 6.8 18.4 2.4 O 17.2 8 2.4 M 6.8 8 L 6.8 16 M 17.2 10.4 \
     Q 17.2 13.6 14 13.6 L 10 13.6 Q 6.8 13.6 6.8 16",
);
pub const WARNING: Icon = Icon(
    "M 10.5 4.7 Q 12 2.3 13.5 4.7 L 21 17.4 Q 22.4 20 19.5 20 L 4.5 20 Q 1.6 20 3 17.4 Z \
     M 12 9.4 L 12 13.6 D 12 16.6 1.2",
);
pub const TERMINAL: Icon = Icon(
    "M 3.5 6.5 Q 3.5 4.5 5.5 4.5 L 18.5 4.5 Q 20.5 4.5 20.5 6.5 L 20.5 17.5 \
     Q 20.5 19.5 18.5 19.5 L 5.5 19.5 Q 3.5 19.5 3.5 17.5 Z M 7.4 9 L 10.4 12 L 7.4 15 \
     M 13 15 L 16.6 15",
);
pub const PROMPT: Icon = Icon("M 4.6 6.6 L 10 12 L 4.6 17.4 M 12.6 17.6 L 19.4 17.6");
pub const SPARK: Icon = Icon(
    "M 12 3.4 Q 12.6 11.4 20.6 12 Q 12.6 12.6 12 20.6 Q 11.4 12.6 3.4 12 Q 11.4 11.4 12 3.4 Z",
);
pub const PULSE: Icon = Icon("M 3 12.6 L 7.2 12.6 L 10 5.4 L 14 18.8 L 16.8 12.6 L 21 12.6");
pub const PLAY: Icon = Icon(
    "M 7.6 5.6 Q 7.6 3.8 9.2 4.7 L 19.2 10.8 Q 20.8 12 19.2 13.2 L 9.2 19.3 Q 7.6 20.2 7.6 18.4 Z",
);
pub const FLASK: Icon = Icon(
    "M 8.6 3.5 L 15.4 3.5 M 10 3.5 L 10 9.2 L 4.9 17.6 Q 3.4 20.5 6.6 20.5 L 17.4 20.5 \
     Q 20.6 20.5 19.1 17.6 L 14 9.2 L 14 3.5 M 7.4 14.8 L 16.6 14.8",
);
pub const LIST: Icon =
    Icon("D 5 6.5 1.2 M 9 6.5 L 20 6.5 D 5 12 1.2 M 9 12 L 20 12 D 5 17.5 1.2 M 9 17.5 L 20 17.5");
pub const SIDEBAR: Icon = Icon(
    "M 3.5 6.5 Q 3.5 4.5 5.5 4.5 L 18.5 4.5 Q 20.5 4.5 20.5 6.5 L 20.5 17.5 \
     Q 20.5 19.5 18.5 19.5 L 5.5 19.5 Q 3.5 19.5 3.5 17.5 Z M 9.4 4.5 L 9.4 19.5",
);
pub const COPY: Icon = Icon(
    "M 9 11 Q 9 9 11 9 L 18 9 Q 20 9 20 11 L 20 18 Q 20 20 18 20 L 11 20 Q 9 20 9 18 Z \
     M 6 15 Q 4 15 4 13 L 4 6 Q 4 4 6 4 L 13 4 Q 15 4 15 6",
);
pub const CHECK: Icon = Icon("M 5 12.8 L 9.8 17.4 L 19 7");
pub const CROSS: Icon = Icon("M 6.6 6.6 L 17.4 17.4 M 17.4 6.6 L 6.6 17.4");
pub const PLUS: Icon = Icon("M 12 5 L 12 19 M 5 12 L 19 12");
pub const MINUS: Icon = Icon("M 5 12 L 19 12");
pub const UP: Icon = Icon("M 12 19.4 L 12 5 M 6 11 L 12 5 L 18 11");
pub const DOWN: Icon = Icon("M 12 4.6 L 12 19 M 6 13 L 12 19 L 18 13");
pub const NEXT: Icon = Icon("M 6 9.4 L 12 15.4 L 18 9.4");
pub const PREVIOUS: Icon = Icon("M 6 14.6 L 12 8.6 L 18 14.6");
pub const OPENS: Icon = Icon("M 9.4 6 L 15.4 12 L 9.4 18");

impl Icon {
    /// Draws it around a point, `size` wide and high.
    pub fn paint(self, painter: &Painter, centre: Pos2, size: f32, color: Color32) {
        let scale = size / 24.0;
        let stroke = Stroke::new((size * 0.082).max(1.15), color);
        let mut line: Vec<Pos2> = Vec::new();
        let finish = |line: &mut Vec<Pos2>, closed: bool| {
            let points = std::mem::take(line);
            if points.len() > 1 {
                painter.add(match closed {
                    true => Shape::closed_line(points, stroke),
                    false => Shape::line(points, stroke),
                });
            }
        };
        let mut words = self.0.split_whitespace();
        while let Some(word) = words.next() {
            let mut number = || {
                words
                    .next()
                    .and_then(|it| it.parse().ok())
                    .unwrap_or(0.0f32)
            };
            let mut place = || centre + vec2(number() - 12.0, number() - 12.0) * scale;
            match word {
                "M" => {
                    finish(&mut line, false);
                    line.push(place());
                }
                "L" => line.push(place()),
                "Q" => {
                    let (corner, end) = (place(), place());
                    let start = line.last().copied().unwrap_or(corner);
                    line.extend((1..=5).map(|step| {
                        let part = step as f32 / 5.0;
                        start.lerp(corner, part).lerp(corner.lerp(end, part), part)
                    }));
                }
                "Z" => finish(&mut line, true),
                "O" => {
                    let at = place();
                    painter.circle_stroke(at, number() * scale, stroke);
                }
                "D" => {
                    let at = place();
                    painter.circle_filled(at, number() * scale, color);
                }
                _ => {}
            }
        }
        finish(&mut line, false);
    }
}

/// The drawing for a file, and which of the theme's 16 colours it gets.
pub fn of_file(name: &str) -> (Icon, usize) {
    let name = name.to_lowercase();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    match ending {
        _ if name.starts_with(".git") => (BRANCH, 1),
        "rs" => (CODE, 9),
        "js" | "mjs" | "cjs" | "jsx" => (CODE, 3),
        "ts" | "tsx" | "mts" | "cts" => (CODE, 4),
        "py" | "pyi" | "pyw" => (CODE, 6),
        "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "go" | "java" | "kt" | "lua" | "php" | "rb"
        | "swift" | "zig" => (CODE, 5),
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" => (TAGS, 1),
        "css" | "scss" | "less" => (HASH, 4),
        "json" | "jsonc" | "json5" => (BRACES, 3),
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env" => (SLIDERS, 5),
        "md" | "markdown" | "txt" | "rst" => (TEXT, 4),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" => (IMAGE, 2),
        "sh" | "bash" | "ps1" | "bat" | "cmd" => (PROMPT, 2),
        "lock" => (LOCK, 8),
        _ => (FILE, 8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slip in one of the drawings would otherwise only show as a crooked icon.
    #[test]
    fn every_drawing_can_be_read_and_stays_on_its_square() {
        let all = [
            FOLDER,
            FOLDER_OPEN,
            FILE,
            NEW_FILE,
            TEXT,
            CODE,
            TAGS,
            BRACES,
            HASH,
            SLIDERS,
            IMAGE,
            LOCK,
            SEARCH,
            BRANCH,
            WARNING,
            TERMINAL,
            PROMPT,
            SPARK,
            PULSE,
            PLAY,
            FLASK,
            LIST,
            SIDEBAR,
            COPY,
            CHECK,
            CROSS,
            PLUS,
            MINUS,
            UP,
            DOWN,
            NEXT,
            PREVIOUS,
            OPENS,
        ];
        for Icon(path) in all {
            let mut words = path.split_whitespace();
            while let Some(word) = words.next() {
                let count = match word {
                    "M" | "L" => 2,
                    "Q" => 4,
                    "O" | "D" => 3,
                    "Z" => 0,
                    other => panic!("{other} in {path}"),
                };
                for _ in 0..count {
                    let number: f32 = words.next().unwrap().parse().unwrap();
                    assert!((0.0..=24.0).contains(&number), "{number} in {path}");
                }
            }
        }
    }
}
