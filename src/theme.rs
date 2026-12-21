use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Margin, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextStyle, Vec2, Visuals,
};
use std::borrow::Cow;
use std::f32::consts::{PI, TAU};
use std::fs;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(243, 245, 249);
pub const SIDEBAR: Color32 = Color32::from_rgb(248, 249, 252);
pub const CARD: Color32 = Color32::from_rgb(255, 255, 255);
pub const CARD_HOVER: Color32 = Color32::from_rgb(247, 248, 252);
pub const FIELD: Color32 = Color32::from_rgb(241, 243, 248);
pub const LINE: Color32 = Color32::from_rgb(229, 232, 239);
pub const LINE_STRONG: Color32 = Color32::from_rgb(216, 220, 230);
pub const TEXT: Color32 = Color32::from_rgb(32, 35, 50);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(70, 76, 96);
pub const MUTED: Color32 = Color32::from_rgb(101, 108, 128);
pub const DIM: Color32 = Color32::from_rgb(123, 130, 148);
pub const ACCENT: Color32 = Color32::from_rgb(82, 84, 222);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(111, 113, 232);
pub const ACCENT_DARK: Color32 = Color32::WHITE;
pub const DANGER: Color32 = Color32::from_rgb(169, 55, 58);
pub const WARN: Color32 = Color32::from_rgb(145, 91, 27);
pub const BLUE: Color32 = Color32::from_rgb(76, 113, 194);
pub const SUCCESS: Color32 = Color32::from_rgb(38, 130, 88);

pub fn prop(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn white_a(a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, a)
}

pub fn accent_a(a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(82, 84, 222, a)
}

/// Read a font file once and leak it as a `'static` slice.
///
/// epaint parses `Cow::Borrowed` bytes in place, while `Cow::Owned` bytes are
/// cloned once per parsed font (`ab_glyph_font_from_font_data`). Leaking the
/// buffer keeps a single copy that every font entry can borrow.
fn load_font_bytes(path: &str) -> Option<&'static [u8]> {
    fs::read(path)
        .ok()
        .map(|bytes| &*Box::leak(bytes.into_boxed_slice()))
}

fn add_font(
    fonts: &mut FontDefinitions,
    name: &str,
    bytes: &'static [u8],
    index: u32,
    y_offset_factor: f32,
) {
    let data = FontData {
        font: Cow::Borrowed(bytes),
        index,
        tweak: egui::FontTweak {
            y_offset_factor,
            ..Default::default()
        },
    };
    fonts.font_data.insert(name.to_string(), Arc::new(data));
}

/// Load `path` as a font entry. Returns whether it succeeded.
fn add_path(fonts: &mut FontDefinitions, name: &str, path: &str, index: u32) -> bool {
    match load_font_bytes(path) {
        Some(bytes) => {
            // Hiragino's glyphs sit above the centre of its line box.
            let y_offset_factor = if path.ends_with("Hiragino Sans GB.ttc") {
                0.15
            } else {
                0.0
            };
            add_font(fonts, name, bytes, index, y_offset_factor);
            true
        }
        None => false,
    }
}

pub fn setup(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let latin = add_path(
        &mut fonts,
        "lm_latin",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        0,
    );
    let latin_bold = add_path(
        &mut fonts,
        "lm_latin_bold",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        0,
    );
    // Hiragino Sans GB is a ~22 MB TTC with four faces. Read it once and share
    // the same buffer between the regular (face 0) and bold (face 1) entries;
    // reading the path twice would keep two separate 22 MB copies alive.
    let (cjk, cjk_bold) = match load_font_bytes("/System/Library/Fonts/Hiragino Sans GB.ttc") {
        Some(bytes) => {
            add_font(&mut fonts, "lm_cjk", bytes, 0, 0.15);
            add_font(&mut fonts, "lm_cjk_bold", bytes, 1, 0.15);
            (true, true)
        }
        None => {
            let mut cjk = add_path(&mut fonts, "lm_cjk", "/System/Library/Fonts/STHeiti Light.ttc", 0);
            if !cjk {
                cjk = add_path(
                    &mut fonts,
                    "lm_cjk",
                    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                    0,
                );
            }
            let mut cjk_bold = add_path(
                &mut fonts,
                "lm_cjk_bold",
                "/System/Library/Fonts/STHeiti Medium.ttc",
                0,
            );
            if !cjk_bold {
                cjk_bold = add_path(
                    &mut fonts,
                    "lm_cjk_bold",
                    "/System/Library/Fonts/STHeiti Light.ttc",
                    0,
                );
            }
            (cjk, cjk_bold)
        }
    };
    let symbols = add_path(
        &mut fonts,
        "lm_symbols",
        "/System/Library/Fonts/Apple Symbols.ttf",
        0,
    );

    if latin || cjk {
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        if latin {
            fam.insert(0, "lm_latin".to_string());
        }
        // Use one Han+Latin family for both scripts. Mixing Arial for ASCII with
        // Hiragino for Han made digits/letters sit on a different optical centre
        // and line height than adjacent Chinese text. Hiragino Sans GB contains
        // Latin glyphs too, so it leads and Arial remains only as a fallback.
        if cjk {
            fam.insert(0, "lm_cjk".to_string());
        }
    }
    if cjk {
        let fam = fonts.families.entry(FontFamily::Monospace).or_default();
        fam.push("lm_cjk".to_string());
    }
    if symbols {
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        fam.push("lm_symbols".to_string());
    }
    if latin_bold || cjk_bold {
        let mut list = Vec::new();
        if cjk_bold {
            list.push("lm_cjk_bold".to_string());
        }
        if cjk {
            list.push("lm_cjk".to_string());
        }
        if latin_bold {
            list.push("lm_latin_bold".to_string());
        }
        if latin {
            list.push("lm_latin".to_string());
        }
        if symbols {
            list.push("lm_symbols".to_string());
        }
        fonts.families.insert(bold_family(), list);
    } else {
        fonts.families.insert(
            bold_family(),
            fonts.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(fonts);

    let mut visuals = Visuals::light();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.window_stroke = Stroke::new(1.0_f32, LINE_STRONG);
    visuals.override_text_color = Some(TEXT);
    visuals.extreme_bg_color = FIELD;
    visuals.faint_bg_color = CARD;
    visuals.selection.bg_fill = accent_a(75);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SOFT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_SOFT);
    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 22);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 22);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.active.bg_fill = accent_a(42);
    visuals.widgets.active.weak_bg_fill = accent_a(42);
    visuals.widgets.open.bg_fill = CARD_HOVER;
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, prop(13.0));
    style.text_styles.insert(TextStyle::Button, prop(12.0));
    style.text_styles.insert(TextStyle::Small, prop(11.0));
    style.text_styles.insert(TextStyle::Heading, bold(28.0));
    style.text_styles.insert(TextStyle::Monospace, mono(11.0));
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size = Vec2::new(24.0, 24.0);
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(Margin::same(18))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(12),
        })
}

#[derive(Clone, Copy, Debug)]
pub enum Icon {
    Grid,
    Mouse,
    Sliders,
    Refresh,
    ChevronRight,
    Shield,
    Lock,
    Keyboard,
    AppWindow,
    Globe,
    Ban,
    Play,
    Rotate,
    Info,
    Alert,
    Check,
    Bolt,
    Finger,
    Command,
    Battery,
    Bluetooth,
    Copy,
    Trash,
    Spark,
    WheelUp,
    WheelDown,
}

pub fn icon(painter: &Painter, rect: Rect, which: Icon, color: Color32, width: f32) {
    let side = rect.width().min(rect.height());
    let s = side / 24.0;
    let o = rect.center() - Vec2::splat(12.0 * s);
    let p = |x: f32, y: f32| o + Vec2::new(x * s, y * s);
    let stroke = Stroke::new(width.max(1.0), color);
    let line = |pts: &[(f32, f32)]| {
        painter.add(Shape::line(
            pts.iter().map(|&(x, y)| p(x, y)).collect(),
            stroke,
        ));
    };
    let rrect = |x0: f32, y0: f32, x1: f32, y1: f32, r: u8, fill: Color32| {
        painter.rect(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same(r),
            fill,
            stroke,
            StrokeKind::Inside,
        );
    };
    match which {
        Icon::Grid => {
            for (x, y) in [(3.5, 3.5), (13.5, 3.5), (3.5, 13.5), (13.5, 13.5)] {
                rrect(x, y, x + 7.0, y + 7.0, 3, Color32::TRANSPARENT);
            }
        }
        Icon::Mouse => {
            rrect(6.5, 2.5, 17.5, 21.5, 8, Color32::TRANSPARENT);
            line(&[(12.0, 2.8), (12.0, 9.2)]);
            line(&[(6.5, 9.2), (17.5, 9.2)]);
            line(&[(12.0, 12.2), (12.0, 14.8)]);
        }
        Icon::Sliders => {
            line(&[(4.0, 7.0), (11.0, 7.0)]);
            line(&[(16.5, 7.0), (20.0, 7.0)]);
            line(&[(4.0, 17.0), (7.0, 17.0)]);
            line(&[(12.5, 17.0), (20.0, 17.0)]);
            painter.circle_stroke(p(13.8, 7.0), 2.3 * s, stroke);
            painter.circle_stroke(p(9.8, 17.0), 2.3 * s, stroke);
        }
        Icon::Refresh => {
            draw_arc(painter, p(12.0, 12.0), 8.0 * s, 0.18, 5.50, 30, stroke);
            line(&[(17.65, 6.35), (20.5, 9.2)]);
            line(&[(20.5, 3.2), (20.5, 9.2), (14.5, 9.2)]);
        }
        Icon::Rotate => {
            draw_arc(painter, p(12.0, 12.0), 7.8 * s, 1.4, 6.4, 24, stroke);
            line(&[(4.0, 4.2), (4.0, 10.6), (10.4, 10.6)]);
        }
        Icon::ChevronRight => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::Shield => {
            line(&[
                (12.0, 2.8),
                (4.5, 6.0),
                (4.5, 11.5),
                (6.1, 15.4),
                (9.2, 18.6),
                (12.0, 20.3),
                (14.8, 18.6),
                (17.9, 15.4),
                (19.5, 11.5),
                (19.5, 6.0),
                (12.0, 2.8),
            ]);
            line(&[(8.8, 12.0), (11.1, 14.3), (15.4, 9.8)]);
        }
        Icon::Lock => {
            rrect(4.5, 10.0, 19.5, 21.0, 5, Color32::TRANSPARENT);
            draw_arc(painter, p(12.0, 10.0), 4.0 * s, PI, TAU, 16, stroke);
            line(&[(8.0, 10.0), (8.0, 8.5)]);
            line(&[(16.0, 10.0), (16.0, 8.5)]);
        }
        Icon::Keyboard => {
            rrect(2.5, 6.0, 21.5, 18.0, 5, Color32::TRANSPARENT);
            for x in [6.0f32, 9.5, 13.0, 16.5, 19.0] {
                painter.circle_filled(p(x, 10.2), 0.85 * s, color);
            }
            line(&[(6.5, 14.0), (17.5, 14.0)]);
        }
        Icon::AppWindow => {
            rrect(3.0, 4.0, 21.0, 20.0, 5, Color32::TRANSPARENT);
            line(&[(3.5, 8.5), (20.5, 8.5)]);
            painter.circle_filled(p(7.0, 6.3), 0.8 * s, color);
            painter.circle_filled(p(9.7, 6.3), 0.8 * s, color);
        }
        Icon::Globe => {
            painter.circle_stroke(p(12.0, 12.0), 8.6 * s, stroke);
            line(&[(3.4, 12.0), (20.6, 12.0)]);
            ellipse_stroke(painter, p(12.0, 12.0), 3.9 * s, 8.6 * s, stroke, 32);
        }
        Icon::Ban => {
            painter.circle_stroke(p(12.0, 12.0), 8.6 * s, stroke);
            line(&[(5.8, 5.8), (18.2, 18.2)]);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![p(8.0, 5.0), p(19.0, 12.0), p(8.0, 19.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Info => {
            painter.circle_stroke(p(12.0, 12.0), 8.6 * s, stroke);
            line(&[(12.0, 11.0), (12.0, 16.5)]);
            painter.circle_filled(p(12.0, 7.8), 1.05 * s, color);
        }
        Icon::Alert => {
            line(&[(12.0, 3.5), (2.8, 19.5), (21.2, 19.5), (12.0, 3.5)]);
            line(&[(12.0, 9.5), (12.0, 14.0)]);
            painter.circle_filled(p(12.0, 17.0), 1.0 * s, color);
        }
        Icon::Check => line(&[(5.0, 12.5), (9.5, 17.0), (19.0, 7.0)]),
        Icon::Bolt => {
            line(&[
                (13.2, 2.5),
                (5.2, 13.2),
                (11.2, 13.2),
                (10.5, 21.5),
                (19.0, 10.3),
                (12.8, 10.3),
                (13.2, 2.5),
            ]);
        }
        Icon::Finger => {
            rrect(8.0, 4.0, 12.2, 14.5, 6, Color32::TRANSPARENT);
            rrect(12.2, 6.5, 16.4, 15.0, 6, Color32::TRANSPARENT);
            rrect(4.2, 9.0, 8.4, 16.0, 6, Color32::TRANSPARENT);
            line(&[
                (8.1, 16.0),
                (8.1, 18.0),
                (11.0, 20.5),
                (16.0, 20.5),
                (19.2, 17.0),
            ]);
        }
        Icon::Command => {
            draw_arc(painter, p(7.0, 7.0), 2.8 * s, 0.0, TAU, 20, stroke);
            draw_arc(painter, p(17.0, 7.0), 2.8 * s, 0.0, TAU, 20, stroke);
            draw_arc(painter, p(7.0, 17.0), 2.8 * s, 0.0, TAU, 20, stroke);
            draw_arc(painter, p(17.0, 17.0), 2.8 * s, 0.0, TAU, 20, stroke);
            line(&[(7.0, 9.8), (7.0, 14.2)]);
            line(&[(17.0, 9.8), (17.0, 14.2)]);
            line(&[(9.8, 7.0), (14.2, 7.0)]);
            line(&[(9.8, 17.0), (14.2, 17.0)]);
        }
        Icon::Battery => {
            rrect(2.5, 7.0, 19.5, 17.0, 5, Color32::TRANSPARENT);
            line(&[(22.0, 10.5), (22.0, 13.5)]);
            painter.rect_filled(
                Rect::from_min_max(p(6.0, 10.0), p(14.0, 14.0)),
                CornerRadius::same(2),
                color,
            );
        }
        Icon::Bluetooth => {
            line(&[
                (7.0, 8.0),
                (17.0, 16.0),
                (12.0, 20.0),
                (12.0, 4.0),
                (17.0, 8.0),
                (7.0, 16.0),
            ]);
        }
        Icon::Copy => {
            rrect(8.0, 8.0, 20.0, 20.0, 4, Color32::TRANSPARENT);
            line(&[
                (16.0, 8.0),
                (16.0, 6.5),
                (13.5, 4.0),
                (6.5, 4.0),
                (4.0, 6.5),
                (4.0, 13.5),
                (6.5, 16.0),
                (8.0, 16.0),
            ]);
        }
        Icon::Trash => {
            line(&[(4.0, 7.0), (20.0, 7.0)]);
            line(&[(9.0, 7.0), (9.0, 4.5), (15.0, 4.5), (15.0, 7.0)]);
            line(&[(6.5, 7.0), (7.5, 20.0), (16.5, 20.0), (17.5, 7.0)]);
            line(&[(10.0, 11.0), (10.0, 16.5)]);
            line(&[(14.0, 11.0), (14.0, 16.5)]);
        }
        Icon::Spark => {
            line(&[
                (12.0, 3.5),
                (13.8, 9.0),
                (19.3, 10.8),
                (13.8, 12.6),
                (12.0, 18.0),
                (10.2, 12.6),
                (4.7, 10.8),
                (10.2, 9.0),
                (12.0, 3.5),
            ]);
        }
        Icon::WheelUp | Icon::WheelDown => {
            // Thumb wheel silhouette with ridges and a direction chevron.
            rrect(10.0, 5.0, 20.0, 23.0, 5, Color32::TRANSPARENT);
            line(&[(12.0, 8.0), (18.0, 8.0)]);
            line(&[(12.0, 11.5), (18.0, 11.5)]);
            line(&[(12.0, 15.0), (18.0, 15.0)]);
            if matches!(which, Icon::WheelUp) {
                line(&[(2.0, 10.5), (6.0, 6.5), (10.0, 10.5)]);
                line(&[(6.0, 6.5), (6.0, 18.0)]);
            } else {
                line(&[(2.0, 13.5), (6.0, 17.5), (10.0, 13.5)]);
                line(&[(6.0, 17.5), (6.0, 6.0)]);
            }
        }
    }
}

pub fn draw_arc(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start: f32,
    end: f32,
    n: usize,
    stroke: Stroke,
) {
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + (end - start) * i as f32 / n as f32;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

pub fn ellipse_stroke(painter: &Painter, center: Pos2, rx: f32, ry: f32, stroke: Stroke, n: usize) {
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = TAU * i as f32 / n as f32;
            center + Vec2::new(a.cos() * rx, a.sin() * ry)
        })
        .collect();
    painter.add(Shape::line(pts, stroke));
}

pub fn ellipses_fill(painter: &Painter, center: Pos2, rx: f32, ry: f32, fill: Color32) {
    let pts: Vec<Pos2> = (0..32)
        .map(|i| {
            let a = TAU * i as f32 / 32.0;
            center + Vec2::new(a.cos() * rx, a.sin() * ry)
        })
        .collect();
    painter.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
}

pub fn rounded_rect(
    painter: &Painter,
    rect: Rect,
    r: impl Into<CornerRadius>,
    fill: Color32,
    stroke: Stroke,
) {
    painter.rect(rect, r.into(), fill, stroke, StrokeKind::Inside);
}

pub fn pill(
    painter: &Painter,
    rect: Rect,
    fill: Color32,
    stroke: Stroke,
    dot: Option<Color32>,
    text: &str,
    font: FontId,
    text_color: Color32,
) {
    painter.rect(
        rect,
        CornerRadius::same((rect.height() * 0.5).min(120.0) as u8),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 12.0;
    if let Some(c) = dot {
        painter.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.0, c);
        x += 12.0;
    }
    painter.text(
        Pos2::new(x, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        text_color,
    );
}

pub fn paint_wrapped(
    painter: &Painter,
    pos: Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> f32 {
    let galley = painter.layout(text.to_string(), font, color, max_width);
    let height = galley.size().y;
    painter.galley(pos, galley, color);
    height
}

pub fn paint_text_right(
    painter: &Painter,
    right: f32,
    center_y: f32,
    text: &str,
    font: FontId,
    color: Color32,
) {
    painter.text(
        Pos2::new(right, center_y),
        Align2::RIGHT_CENTER,
        text,
        font,
        color,
    );
}
