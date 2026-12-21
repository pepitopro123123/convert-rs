//! Vector icons (Lucide-style strokes on a 24-unit grid), Material-style file icons,
//! the rotate-arrows logo and the RGBA window icon.
//!
//! The paths mirror the icons the original web UI imports from `lucide-preact`, so
//! buttons, chips and file badges keep the same silhouette.

use convert_core::formats::{Category, FormatCategory};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// Stroke icons used across the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Settings,
    HelpCircle,
    Files,
    Sliders,
    Search,
    X,
    ArrowRight,
    ArrowLeft,
    Plus,
    Download,
    Play,
    Pause,
    RotateCcw,
    Check,
    ChevronDown,
    Upload,
    Image,
    PenTool,
    Video,
    Music,
    Text,
    Braces,
    Code,
    FileText,
    Sheet,
    Presentation,
    Archive,
    Type,
    Box,
    Database,
    File,
    Folder,
    Github,
}

struct Pen<'a> {
    painter: &'a Painter,
    center: Pos2,
    unit: f32,
    width: f32,
    color: Color32,
}

impl Pen<'_> {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        pos2(
            self.center.x + (x - 12.0) * self.unit,
            self.center.y + (y - 12.0) * self.unit,
        )
    }

    fn stroke(&self, width_mul: f32) -> Stroke {
        Stroke::new(self.width * width_mul, self.color)
    }

    fn line(&self, pts: &[(f32, f32)]) {
        let points: Vec<Pos2> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.painter.add(Shape::line(points, self.stroke(1.0)));
    }

    fn closed(&self, pts: &[(f32, f32)]) {
        let points: Vec<Pos2> = pts.iter().map(|&(x, y)| self.p(x, y)).collect();
        self.painter
            .add(Shape::closed_line(points, self.stroke(1.0)));
    }

    fn circle(&self, cx: f32, cy: f32, r: f32) {
        self.painter
            .circle_stroke(self.p(cx, cy), r * self.unit, self.stroke(1.0));
    }

    fn dot(&self, cx: f32, cy: f32, r: f32) {
        self.painter
            .circle_filled(self.p(cx, cy), r * self.unit, self.color);
    }

    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) {
        let rect = Rect::from_two_pos(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_stroke(
            rect,
            crate::widgets::corner_radius(radius * self.unit),
            self.stroke(1.0),
            egui::StrokeKind::Inside,
        );
    }

    fn fill_round_rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) {
        let rect = Rect::from_two_pos(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_filled(
            rect,
            crate::widgets::corner_radius(radius * self.unit),
            self.color,
        );
    }

    fn arc(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        a0_deg: f32,
        a1_deg: f32,
        steps: usize,
    ) -> Vec<(f32, f32)> {
        let mut out = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = (a0_deg + (a1_deg - a0_deg) * t).to_radians();
            out.push((cx + radius * a.cos(), cy + radius * a.sin()));
        }
        out
    }

    fn ellipse_arc(
        &self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        a0_deg: f32,
        a1_deg: f32,
        steps: usize,
    ) -> Vec<(f32, f32)> {
        let mut out = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = (a0_deg + (a1_deg - a0_deg) * t).to_radians();
            out.push((cx + rx * a.cos(), cy + ry * a.sin()));
        }
        out
    }
}

fn bezier(
    p0: (f32, f32),
    c1: (f32, f32),
    c2: (f32, f32),
    p3: (f32, f32),
    steps: usize,
) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x =
            u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p3.0;
        let y =
            u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p3.1;
        out.push((x, y));
    }
    out
}

fn append(points: &mut Vec<(f32, f32)>, more: Vec<(f32, f32)>) {
    for p in more {
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
}

fn page_outline(x: f32, y: f32, w: f32, h: f32, fold: f32) -> Vec<(f32, f32)> {
    vec![
        (x + 0.9, y + h),
        (x + 0.2, y + h - 0.7),
        (x, y + h - 1.3),
        (x, y + 1.3),
        (x + 0.2, y + 0.7),
        (x + 0.9, y),
        (x + w - fold, y),
        (x + w, y + fold),
        (x + w, y + h - 1.3),
        (x + w - 0.2, y + h - 0.7),
        (x + w - 0.9, y + h),
    ]
}

/// Paints `icon` centered in `rect` using a Lucide-compatible 24-unit grid.
///
/// `stroke_scale` multiplies the default 2-unit stroke (the logo uses 1.25).
pub fn paint_icon_stroke(
    painter: &Painter,
    icon: Icon,
    rect: Rect,
    color: Color32,
    stroke_scale: f32,
) {
    let size = rect.width().min(rect.height());
    if size <= 0.0 {
        return;
    }
    let unit = size / 24.0;
    let pen = Pen {
        painter,
        center: rect.center(),
        unit,
        width: 2.0 * unit * stroke_scale,
        color,
    };
    paint_with_pen(&pen, icon);
}

/// Paints `icon` with the standard stroke width.
pub fn paint_icon(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    paint_icon_stroke(painter, icon, rect, color, 1.0);
}

fn paint_with_pen(pen: &Pen<'_>, icon: Icon) {
    match icon {
        Icon::Settings => {
            // 8-tooth gear outline + hub.
            let mut pts: Vec<(f32, f32)> = Vec::with_capacity(96);
            for k in 0..8 {
                let base = k as f32 * 45.0;
                let (r, half) = (7.3_f32, 40.5_f32);
                for step in 0..10 {
                    let t = step as f32 / 9.0; // 0..1 across the tooth
                    let angle = base - half + (2.0 * half) * t;
                    let tooth = (t * std::f32::consts::PI).sin().max(0.0).powf(0.55);
                    let radius = r
                        + (10.2 - r)
                            * tooth.clamp(0.0, 1.0)
                            * if t > 0.08 && t < 0.92 { 1.0 } else { 0.72 };
                    let a = angle.to_radians();
                    pts.push((12.0 + radius * a.cos(), 12.0 + radius * a.sin()));
                }
            }
            pen.closed(&pts);
            pen.circle(12.0, 12.0, 3.0);
        }
        Icon::HelpCircle => {
            pen.circle(12.0, 12.0, 10.0);
            let mut q: Vec<(f32, f32)> = Vec::new();
            append(
                &mut q,
                bezier((8.9, 8.8), (9.5, 6.6), (10.8, 5.4), (12.3, 5.4), 10),
            );
            append(
                &mut q,
                bezier((12.3, 5.4), (14.2, 5.4), (15.3, 6.7), (15.3, 8.5), 8),
            );
            append(
                &mut q,
                bezier((15.3, 8.5), (15.3, 10.6), (12.2, 10.4), (12.2, 12.7), 10),
            );
            q.push((12.2, 13.9));
            pen.line(&q);
            pen.dot(12.2, 17.1, 1.25);
        }
        Icon::Files => {
            // Front sheet with a folded corner.
            let (x, y, w, h, fold) = (6.8, 4.0, 11.4, 15.6, 4.4);
            pen.closed(&page_outline(x, y, w, h, fold));
            let fx = x + w - fold;
            let fy = y + fold;
            pen.line(&[(fx, y), (fx, fy - 0.5), (fx + 0.5, fy), (x + w, fy)]);
            // Back sheet peeking out on the left/bottom.
            pen.line(&[
                (4.2, 7.4),
                (4.2, 18.6),
                (4.5, 19.6),
                (5.5, 20.2),
                (15.6, 20.2),
            ]);
        }
        Icon::Sliders => {
            for (y, knob) in [(4.6_f32, 15.0_f32), (12.0, 8.4), (19.4, 16.4)] {
                pen.line(&[(3.2, y), (knob - 2.4, y)]);
                pen.line(&[(knob + 2.4, y), (20.8, y)]);
                pen.line(&[(knob, y - 2.6), (knob, y + 2.6)]);
            }
        }
        Icon::Search => {
            pen.circle(11.0, 11.0, 7.4);
            pen.line(&[(16.4, 16.4), (20.6, 20.6)]);
        }
        Icon::X => {
            pen.line(&[(5.6, 5.6), (18.4, 18.4)]);
            pen.line(&[(18.4, 5.6), (5.6, 18.4)]);
        }
        Icon::ArrowRight => {
            pen.line(&[(4.6, 12.0), (19.2, 12.0)]);
            pen.line(&[(13.4, 6.2), (19.2, 12.0), (13.4, 17.8)]);
        }
        Icon::ArrowLeft => {
            pen.line(&[(19.4, 12.0), (4.8, 12.0)]);
            pen.line(&[(10.6, 6.2), (4.8, 12.0), (10.6, 17.8)]);
        }
        Icon::Plus => {
            pen.line(&[(12.0, 5.0), (12.0, 19.0)]);
            pen.line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Download | Icon::Upload => {
            let tray = [
                (3.6, 15.2),
                (3.6, 18.6),
                (4.0, 19.6),
                (4.8, 20.3),
                (5.8, 20.6),
                (18.2, 20.6),
                (19.2, 20.3),
                (20.0, 19.6),
                (20.4, 18.6),
                (20.4, 15.2),
            ];
            pen.line(&tray);
            if icon == Icon::Download {
                pen.line(&[(12.0, 3.4), (12.0, 15.2)]);
                pen.line(&[(7.4, 10.6), (12.0, 15.2), (16.6, 10.6)]);
            } else {
                pen.line(&[(12.0, 15.4), (12.0, 3.6)]);
                pen.line(&[(7.4, 8.2), (12.0, 3.6), (16.6, 8.2)]);
            }
        }
        Icon::Play => {
            pen.closed(&[(7.4, 4.6), (19.4, 12.0), (7.4, 19.4)]);
        }
        Icon::Pause => {
            pen.fill_round_rect(6.4, 4.4, 9.8, 19.6, 1.0);
            pen.fill_round_rect(14.2, 4.4, 17.6, 19.6, 1.0);
        }
        Icon::RotateCcw => {
            let arc = pen.arc(12.0, 12.0, 8.8, 180.0, -150.0, 44);
            pen.line(&arc);
            pen.line(&[(3.4, 3.6), (3.4, 8.6), (8.4, 8.6)]);
        }
        Icon::Check => {
            pen.line(&[(4.8, 12.6), (9.6, 17.4), (19.2, 6.8)]);
        }
        Icon::ChevronDown => {
            pen.line(&[(5.6, 9.0), (12.0, 15.4), (18.4, 9.0)]);
        }
        Icon::Image => {
            pen.rect(3.4, 4.4, 20.6, 19.6, 2.2);
            pen.circle(8.8, 9.4, 1.6);
            pen.line(&[
                (4.8, 18.2),
                (11.4, 11.6),
                (14.0, 14.2),
                (15.8, 12.4),
                (19.2, 15.8),
            ]);
        }
        Icon::PenTool => {
            pen.closed(&[(15.4, 20.6), (13.8, 19.0), (19.0, 13.8), (20.6, 15.4)]);
            pen.line(&[
                (18.4, 12.6),
                (17.0, 6.3),
                (3.1, 2.3),
                (2.3, 3.1),
                (6.4, 17.0),
                (12.9, 18.6),
            ]);
            pen.line(&[(2.5, 2.7), (8.9, 9.1)]);
            pen.circle(10.6, 10.6, 1.8);
        }
        Icon::Video => {
            pen.rect(2.8, 6.4, 16.2, 17.6, 2.2);
            pen.closed(&[(16.2, 10.4), (21.2, 7.4), (21.2, 16.6), (16.2, 13.6)]);
        }
        Icon::Music => {
            pen.line(&[(9.4, 17.4), (9.4, 4.8), (19.6, 3.0), (19.6, 15.2)]);
            pen.circle(6.6, 17.4, 2.8);
            pen.circle(16.8, 15.2, 2.8);
        }
        Icon::Text => {
            pen.line(&[(4.2, 6.6), (19.8, 6.6)]);
            pen.line(&[(4.2, 12.0), (19.8, 12.0)]);
            pen.line(&[(4.2, 17.4), (14.6, 17.4)]);
        }
        Icon::Braces => {
            pen.line(&[
                (8.8, 3.2),
                (7.6, 3.6),
                (6.7, 4.6),
                (6.2, 6.0),
                (6.2, 9.4),
                (5.5, 10.7),
                (4.0, 12.0),
                (5.5, 13.3),
                (6.2, 14.6),
                (6.2, 18.0),
                (6.7, 19.4),
                (7.6, 20.4),
                (8.8, 20.8),
            ]);
            pen.line(&[
                (15.2, 3.2),
                (16.4, 3.6),
                (17.3, 4.6),
                (17.8, 6.0),
                (17.8, 9.4),
                (18.5, 10.7),
                (20.0, 12.0),
                (18.5, 13.3),
                (17.8, 14.6),
                (17.8, 18.0),
                (17.3, 19.4),
                (16.4, 20.4),
                (15.2, 20.8),
            ]);
        }
        Icon::Code => {
            pen.line(&[(15.6, 18.0), (21.0, 12.0), (15.6, 6.0)]);
            pen.line(&[(8.4, 6.0), (3.0, 12.0), (8.4, 18.0)]);
        }
        Icon::FileText | Icon::File => {
            let (x, y, w, h, fold) = (6.4, 3.8, 11.2, 16.4, 4.4);
            pen.closed(&page_outline(x, y, w, h, fold));
            pen.line(&[
                (x + w - fold, y),
                (x + w - fold, y + fold - 0.5),
                (x + w - fold + 0.5, y + fold),
                (x + w, y + fold),
            ]);
            if icon == Icon::FileText {
                pen.line(&[(x + 2.8, y + 6.8), (x + 4.2, y + 6.8)]);
                pen.line(&[(x + 2.8, y + 10.4), (x + w - 2.6, y + 10.4)]);
                pen.line(&[(x + 2.8, y + 13.8), (x + w - 2.6, y + 13.8)]);
            }
        }
        Icon::Sheet => {
            pen.rect(3.4, 3.4, 20.6, 20.6, 2.2);
            pen.line(&[(3.4, 9.0), (20.6, 9.0)]);
            pen.line(&[(3.4, 15.0), (20.6, 15.0)]);
            pen.line(&[(12.0, 3.4), (12.0, 20.6)]);
        }
        Icon::Presentation => {
            pen.line(&[(2.6, 3.8), (21.4, 3.8)]);
            pen.line(&[
                (20.2, 3.8),
                (20.2, 13.6),
                (20.0, 14.6),
                (19.4, 15.4),
                (18.6, 15.8),
                (5.4, 15.8),
                (4.6, 15.4),
                (4.0, 14.6),
                (3.8, 13.6),
                (3.8, 3.8),
            ]);
            pen.line(&[(8.4, 21.0), (12.0, 16.2), (15.6, 21.0)]);
        }
        Icon::Archive => {
            pen.rect(2.8, 3.6, 21.2, 8.2, 1.4);
            pen.line(&[
                (4.6, 8.2),
                (4.6, 19.2),
                (4.9, 20.0),
                (5.5, 20.6),
                (6.2, 20.8),
                (17.8, 20.8),
                (18.5, 20.6),
                (19.1, 20.0),
                (19.4, 19.2),
                (19.4, 8.2),
            ]);
            pen.line(&[(9.8, 12.4), (14.2, 12.4)]);
        }
        Icon::Type => {
            pen.line(&[(4.2, 7.2), (4.2, 4.4), (19.8, 4.4), (19.8, 7.2)]);
            pen.line(&[(9.2, 19.6), (14.8, 19.6)]);
            pen.line(&[(12.0, 4.4), (12.0, 19.6)]);
        }
        Icon::Box => {
            pen.closed(&[
                (12.0, 2.8),
                (20.4, 7.4),
                (20.4, 16.6),
                (12.0, 21.2),
                (3.6, 16.6),
                (3.6, 7.4),
            ]);
            pen.line(&[(3.6, 7.4), (12.0, 12.2), (20.4, 7.4)]);
            pen.line(&[(12.0, 12.2), (12.0, 21.2)]);
        }
        Icon::Database => {
            let top = pen.ellipse_arc(12.0, 5.8, 7.6, 2.9, 0.0, 360.0, 28);
            pen.closed(&top);
            pen.line(&[(4.4, 5.8), (4.4, 18.2)]);
            pen.line(&[(19.6, 5.8), (19.6, 18.2)]);
            pen.line(&pen.ellipse_arc(12.0, 12.0, 7.6, 2.9, 0.0, 180.0, 16));
            pen.line(&pen.ellipse_arc(12.0, 18.2, 7.6, 2.9, 0.0, 180.0, 16));
        }
        Icon::Folder => {
            pen.closed(&[
                (3.2, 4.8),
                (3.6, 4.0),
                (4.6, 3.8),
                (9.2, 3.8),
                (10.0, 4.2),
                (11.0, 5.4),
                (11.4, 6.4),
                (19.4, 6.4),
                (20.2, 6.8),
                (20.8, 7.6),
                (20.8, 18.6),
                (20.5, 19.2),
                (19.8, 19.8),
                (19.2, 20.0),
                (4.8, 20.0),
                (4.0, 19.6),
                (3.4, 18.8),
                (3.2, 18.2),
            ]);
        }
        Icon::Github => {
            // Filled octocat silhouette: head, ears and shoulders.
            pen.dot(12.0, 9.8, 4.7);
            let ear_l = vec![pen.p(7.7, 8.6), pen.p(8.5, 3.2), pen.p(11.3, 5.9)];
            let ear_r = vec![pen.p(16.3, 8.6), pen.p(15.5, 3.2), pen.p(12.7, 5.9)];
            pen.painter
                .add(Shape::convex_polygon(ear_l, pen.color, Stroke::NONE));
            pen.painter
                .add(Shape::convex_polygon(ear_r, pen.color, Stroke::NONE));
            let mut body: Vec<Pos2> = pen
                .arc(12.0, 20.0, 5.2, 180.0, 360.0, 20)
                .into_iter()
                .map(|(x, y)| pen.p(x, y))
                .collect();
            body.push(pen.p(17.2, 20.6));
            body.push(pen.p(6.8, 20.6));
            pen.painter
                .add(Shape::convex_polygon(body, pen.color, Stroke::NONE));
        }
    }
}

// ---------------------------------------------------------------------------
// Logo
// ---------------------------------------------------------------------------

fn rotate(p: Pos2, center: Pos2, angle: f32) -> Pos2 {
    if angle == 0.0 {
        return p;
    }
    let (sin, cos) = angle.sin_cos();
    let d = p - center;
    center + vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
}

/// Product name shown in the window title, logo row and Help heading.
pub const BRAND_NAME: &str = "ConvertRS";

/// Brand orange used for the rotate-arrows logo in the UI.
pub const LOGO_ORANGE: Color32 = rgb(0xf97316);

/// The `RefreshCcw` logo (two arcs with bracket arrowheads), optionally rotated.
pub fn paint_logo(painter: &Painter, rect: Rect, color: Color32, rotation_rad: f32) {
    let size = rect.width().min(rect.height());
    if size <= 0.0 {
        return;
    }
    let unit = size / 24.0;
    let center = rect.center();
    let stroke = Stroke::new(2.5 * unit, color);
    let p = |x: f32, y: f32| {
        rotate(
            pos2(center.x + (x - 12.0) * unit, center.y + (y - 12.0) * unit),
            center,
            rotation_rad,
        )
    };
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32, steps: usize| -> Vec<Pos2> {
        (0..=steps)
            .map(|i| {
                let t = i as f32 / steps as f32;
                let a = (a0 + (a1 - a0) * t).to_radians();
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    // Arc 1: right -> top -> upper-left, arrow bracket at upper-left.
    painter.add(Shape::line(arc(12.0, 12.0, 9.0, 0.0, -156.0, 36), stroke));
    painter.add(Shape::line(
        vec![p(3.0, 3.0), p(3.0, 8.0), p(8.0, 8.0)],
        stroke,
    ));
    // Arc 2: left -> bottom -> lower-right, arrow bracket at lower-right.
    painter.add(Shape::line(arc(12.0, 12.0, 9.0, 180.0, 24.0, 36), stroke));
    painter.add(Shape::line(
        vec![p(16.0, 16.0), p(21.0, 16.0), p(21.0, 21.0)],
        stroke,
    ));
}

// ---------------------------------------------------------------------------
// File icons
// ---------------------------------------------------------------------------

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn extension_icon(extension: &str) -> Option<(Icon, Color32)> {
    Some(match extension {
        "json" | "bson" | "toon" => (Icon::Braces, rgb(0xcbcb41)),
        "txt" | "md" | "log" => (Icon::FileText, rgb(0x6d8086)),
        "bat" | "cmd" | "ps1" | "sh" => (Icon::Code, rgb(0x89e051)),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "ico" | "cur" | "ani" => {
            (Icon::Image, rgb(0xa074c4))
        }
        "svg" => (Icon::PenTool, rgb(0xffb13b)),
        "mp4" | "mov" | "webm" | "mkv" | "avi" => (Icon::Video, rgb(0xfd4b6b)),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => (Icon::Music, rgb(0xf55385)),
        "html" | "htm" | "xml" | "css" => (Icon::Code, rgb(0xe34c26)),
        "py" => (Icon::Code, rgb(0x3572a5)),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => (Icon::Code, rgb(0xcbcb41)),
        "c" | "h" => (Icon::Code, rgb(0x599eff)),
        "cpp" | "cc" | "cxx" | "hpp" => (Icon::Code, rgb(0xf34b7d)),
        "cs" => (Icon::Code, rgb(0x9b4f96)),
        "go" => (Icon::Code, rgb(0x00add8)),
        "rs" => (Icon::Code, rgb(0xdea584)),
        "pdf" => (Icon::FileText, rgb(0xfd4b6b)),
        "csv" | "tsv" | "xlsx" | "xls" | "ods" => (Icon::Sheet, rgb(0x89e051)),
        "zip" | "tar" | "gz" | "7z" | "rar" => (Icon::Archive, rgb(0xafb42b)),
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "3ds" => (Icon::Box, rgb(0x29b6f6)),
        "ttf" | "otf" | "woff" | "woff2" => (Icon::Type, rgb(0xfd4b6b)),
        "db" | "sqlite" | "sql" => (Icon::Database, rgb(0xffb13b)),
        _ => return None,
    })
}

fn category_icon(category: Category) -> (Icon, Color32) {
    match category {
        Category::Image => (Icon::Image, rgb(0xa074c4)),
        Category::Vector => (Icon::PenTool, rgb(0xffb13b)),
        Category::Video => (Icon::Video, rgb(0xfd4b6b)),
        Category::Audio => (Icon::Music, rgb(0xf55385)),
        Category::Text => (Icon::FileText, rgb(0x6d8086)),
        Category::Data => (Icon::Braces, rgb(0xcbcb41)),
        Category::Code => (Icon::Code, rgb(0xcbcb41)),
        Category::Document => (Icon::FileText, rgb(0x6d8086)),
        Category::Spreadsheet => (Icon::Sheet, rgb(0x89e051)),
        Category::Presentation => (Icon::Presentation, rgb(0xfd4b6b)),
        Category::Archive => (Icon::Archive, rgb(0xafb42b)),
        Category::Font => (Icon::Type, rgb(0xfd4b6b)),
        Category::Model => (Icon::Box, rgb(0x29b6f6)),
        Category::Database => (Icon::Database, rgb(0xffb13b)),
    }
}

/// Paints the Material-style file icon for a file extension (falling back to the
/// format's first category, then to a generic muted file glyph).
pub fn paint_file_icon(
    painter: &Painter,
    rect: Rect,
    extension: &str,
    category: Option<&FormatCategory>,
    muted: Color32,
) {
    let ext = extension.trim_start_matches('.').to_lowercase();
    let (icon, color) = extension_icon(&ext)
        .or_else(|| {
            category
                .and_then(|c| c.to_vec().first().copied())
                .map(category_icon)
        })
        .unwrap_or((Icon::File, muted));
    paint_icon_stroke(painter, icon, rect, color, 0.95);
}

/// Tests whether `p` lies inside the triangle `t` (same-side cross products).
fn point_in_triangle(p: (f32, f32), t: &[(f32, f32); 3]) -> bool {
    let cross = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        (a.0 - c.0) * (b.1 - c.1) - (b.0 - c.0) * (a.1 - c.1)
    };
    let d1 = cross(p, t[0], t[1]);
    let d2 = cross(p, t[1], t[2]);
    let d3 = cross(p, t[2], t[0]);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Generates the 256x256 RGBA window/taskbar icon: white rotate arrows on an orange
/// rounded square, supersampled 4x4 for smooth edges.
pub fn app_icon() -> egui::IconData {
    const SIZE: usize = 256;
    const SS: usize = 4;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let c = 128.0_f32;
    let half = 118.0_f32;
    let corner = 54.0_f32;
    let arc_radius = 64.0_f32;
    let arc_half_width = 11.5_f32;
    let arrow_half = 24.0_f32;

    let arcs: [(f32, f32); 2] = [(195.0, 305.0), (15.0, 125.0)];
    let triangles: Vec<[(f32, f32); 3]> = arcs
        .iter()
        .map(|&(_, base_deg)| {
            let base = base_deg.to_radians();
            let radial = (base.cos(), base.sin());
            let bx = c + arc_radius * radial.0;
            let by = c + arc_radius * radial.1;
            let p1 = (bx + radial.0 * arrow_half, by + radial.1 * arrow_half);
            let p2 = (bx - radial.0 * arrow_half, by - radial.1 * arrow_half);
            let tip_angle = base + 42.0_f32.to_radians();
            let tip = (
                c + arc_radius * tip_angle.cos(),
                c + arc_radius * tip_angle.sin(),
            );
            [tip, p1, p2]
        })
        .collect();

    let top = [0xfb_u8 as f32, 0x92_u8 as f32, 0x3c_u8 as f32];
    let bottom = [0xea_u8 as f32, 0x58_u8 as f32, 0x0c_u8 as f32];
    let samples = (SS * SS) as f32;

    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut bg_cov = 0.0_f32;
            let mut arrow_cov = 0.0_f32;
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f32 + (sx as f32 + 0.5) / SS as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / SS as f32;
                    let qx = (x - c).abs() - (half - corner);
                    let qy = (y - c).abs() - (half - corner);
                    let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt()
                        + qx.max(qy).min(0.0)
                        - corner;
                    if dist > 0.0 {
                        continue;
                    }
                    bg_cov += 1.0;
                    let dx = x - c;
                    let dy = y - c;
                    let r = (dx * dx + dy * dy).sqrt();
                    let mut on_arrow = false;
                    if (r - arc_radius).abs() <= arc_half_width {
                        let mut angle = dy.atan2(dx).to_degrees();
                        if angle < 0.0 {
                            angle += 360.0;
                        }
                        on_arrow = arcs
                            .iter()
                            .any(|&(start, end)| angle >= start && angle <= end);
                    }
                    if !on_arrow {
                        on_arrow = triangles.iter().any(|tri| point_in_triangle((x, y), tri));
                    }
                    if on_arrow {
                        arrow_cov += 1.0;
                    }
                }
            }
            let bg = bg_cov / samples;
            if bg <= 0.0 {
                continue;
            }
            let arrow = (arrow_cov / samples) / bg;
            let t = py as f32 / (SIZE as f32 - 1.0);
            let mut color = [0.0_f32; 3];
            for k in 0..3 {
                let base = top[k] + (bottom[k] - top[k]) * t;
                color[k] = base + (255.0 - base) * arrow;
            }
            let idx = (py * SIZE + px) * 4;
            rgba[idx] = color[0].round() as u8;
            rgba[idx + 1] = color[1].round() as u8;
            rgba[idx + 2] = color[2].round() as u8;
            rgba[idx + 3] = (bg * 255.0).round() as u8;
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_is_convert_rs_with_orange_app_icon() {
        assert_eq!(BRAND_NAME, "ConvertRS");
        assert_eq!(LOGO_ORANGE, Color32::from_rgb(0xf9, 0x73, 0x16));

        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        let pixel = |x: usize, y: usize| {
            let i = (y * 256 + x) * 4;
            [
                icon.rgba[i],
                icon.rgba[i + 1],
                icon.rgba[i + 2],
                icon.rgba[i + 3],
            ]
        };
        let top = pixel(128, 18);
        assert_eq!(top[3], 255);
        assert!(
            top[0] > 230 && (120..180).contains(&top[1]) && top[2] < 100,
            "top background should be orange: {top:?}"
        );
        let bottom = pixel(128, 238);
        assert_eq!(bottom[3], 255);
        assert!(
            bottom[0] > 210 && bottom[1] < 120 && bottom[2] < 50,
            "bottom background should be deep orange: {bottom:?}"
        );
        assert_eq!(pixel(128, 56), [255, 255, 255, 255]);
    }
}
