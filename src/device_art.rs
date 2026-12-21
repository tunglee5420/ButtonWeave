use crate::model::ControlView;
use crate::theme::{accent_a, bold, ACCENT, CARD, LINE_STRONG, MUTED, TEXT};
use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2};

const IMAGE: &[u8] = include_bytes!("../assets/mx-master-3s-graphite.png");

// The original 2500 × 2160 PNG contains wide transparent margins. Keep all
// measurements in the source's pixel space, independent of window size/DPI.
const SOURCE: Rect = Rect::from_min_max(pos2(370.0, 570.0), pos2(2110.0, 1590.0));

fn texture(ui: &egui::Ui) -> egui::TextureHandle {
    let id = egui::Id::new("mx-master-3s-graphite");
    if let Some(handle) = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return handle;
    }
    let pixels = image::load_from_memory_with_format(IMAGE, image::ImageFormat::Png)
        .expect("bundled MX Master 3S PNG")
        .crop_imm(
            SOURCE.left() as u32,
            SOURCE.top() as u32,
            SOURCE.width() as u32,
            SOURCE.height() as u32,
        )
        .into_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    let handle = ui.ctx().load_texture(
        "mx-master-3s",
        egui::ColorImage::from_rgba_unmultiplied(size, &pixels),
        egui::TextureOptions::LINEAR,
    );
    ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

fn fit(area: Rect) -> Rect {
    let scale = (area.width() / SOURCE.width()).min(area.height() / SOURCE.height());
    Rect::from_center_size(area.center(), SOURCE.size() * scale)
}

fn paint_product(ui: &egui::Ui, target: Rect) {
    let p = ui.painter();
    if target.width() > 220.0 {
        let center = target.center_bottom() + vec2(0.0, target.height() * 0.055);
        for n in 1..=16 {
            let k = n as f32 / 16.0;
            p.add(egui::Shape::ellipse_filled(
                center,
                target.size() * vec2(0.44, 0.075) * k.sqrt(),
                Color32::from_rgba_unmultiplied(38, 41, 63, (4.0 * (1.0 - k)).round() as u8),
            ));
        }
    }
    p.image(
        texture(ui).id(),
        target,
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

pub fn thumbnail(ui: &egui::Ui, rect: Rect) {
    paint_product(ui, fit(rect));
}

// Slot names are stable when the device reports only a subset of controls.
// Each leader ends on the physical part, then bends towards the outer margin.
fn leader(slot: &str, image: Rect) -> Option<[Pos2; 3]> {
    let (tip, elbow, left) = match slot {
        "left" => (pos2(690.0, 1315.0), pos2(485.0, 1520.0), true),
        "right" => (pos2(585.0, 1060.0), pos2(495.0, 1150.0), true),
        "middle" => (pos2(758.0, 1032.0), pos2(506.0, 780.0), true),
        "modeshift" => (pos2(1056.0, 796.0), pos2(776.0, 516.0), true),
        "thumb_up" => (pos2(1434.0, 908.0), pos2(1826.0, 516.0), false),
        "thumb_down" => (pos2(1456.0, 968.0), pos2(1760.0, 767.0), false),
        "back" => (pos2(1580.0, 1005.0), pos2(1790.0, 1005.0), false),
        "forward" => (pos2(1415.0, 1120.0), pos2(1545.0, 1250.0), false),
        "gesture" => (pos2(1745.0, 1404.0), pos2(1861.0, 1520.0), false),
        _ => return None,
    };
    let map = egui::emath::RectTransform::from_to(SOURCE, image);
    let elbow = map * elbow;
    let x = if left {
        image.left() - 31.0
    } else {
        image.right() + 31.0
    };
    Some([map * tip, elbow, pos2(x, elbow.y)])
}

pub fn stage(
    ui: &mut egui::Ui,
    rect: Rect,
    controls: &[ControlView],
    selected: Option<u16>,
    mapped: &[u16],
    show_labels: bool,
) -> (Option<u16>, Option<u16>) {
    let image = fit(rect.shrink2(vec2(56.0, 52.0)));
    paint_product(ui, image);
    if !show_labels {
        return (None, None);
    }
    let p = ui.painter().clone();
    let mut clicked = None;
    let mut hovered = None;
    for (i, control) in controls.iter().enumerate() {
        let Some([tip, elbow, anchor]) = leader(&control.slot, image) else {
            continue;
        };
        let response = ui
            .interact(
                Rect::from_center_size(anchor, Vec2::splat(38.0)),
                ui.id().with(("device-control", control.cid)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&control.name);
        if response.clicked() {
            clicked = Some(control.cid);
        }
        if response.hovered() {
            hovered = Some(control.cid);
        }
        let active = selected == Some(control.cid) || response.hovered();
        let bound = mapped.contains(&control.cid);
        let line = if active || bound {
            ACCENT
        } else {
            Color32::from_rgb(148, 155, 177)
        };
        let width: f32 = if active { 2.0 } else { 1.25 };
        let stroke = Stroke::new(width, line);
        p.add(egui::Shape::line(vec![tip, elbow, anchor], stroke));
        p.circle(
            tip,
            if active { 5.0 } else { 3.8 },
            if active || bound { ACCENT } else { TEXT },
            Stroke::new(1.6_f32, CARD),
        );
        if active {
            p.circle_filled(anchor, 22.0, accent_a(34));
        }
        p.circle(
            anchor,
            15.0,
            if active || bound { ACCENT } else { CARD },
            Stroke::new(1.25_f32, if active || bound { ACCENT } else { LINE_STRONG }),
        );
        let fg = if active || bound {
            CARD
        } else if control.reserved {
            MUTED
        } else {
            TEXT
        };
        p.text(
            anchor,
            egui::Align2::CENTER_CENTER,
            (i + 1).to_string(),
            bold(13.0),
            fg,
        );
    }
    (clicked, hovered)
}
