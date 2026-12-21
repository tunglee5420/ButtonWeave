use crate::model::ControlView;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};

const IMAGE: &[u8] = include_bytes!("../assets/mx-master-3s-graphite.png");
// Pixel coordinates measured on Logitech's 2500x2160 source image.
const POINTS: [(f32, f32); 9] = [
    (0.171, 0.542), // left button
    (0.108, 0.420), // right button
    (0.212, 0.407), // middle click
    (0.404, 0.318), // thumb wheel / mode switch
    (0.606, 0.519), // forward
    (0.805, 0.752), // back
    (0.389, 0.470), // SmartShift
    (0.617, 0.422), // main wheel up
    (0.617, 0.422), // main wheel down
];
const CROP: (f32, f32, f32, f32) = (0.14, 0.27, 0.85, 0.76);
fn texture_id() -> egui::Id { egui::Id::new("mx-master-3s-texture") }

fn texture(ui: &egui::Ui) -> egui::TextureHandle {
    if let Some(handle) = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(texture_id()))
    {
        return handle;
    }
    let image = image::load_from_memory(IMAGE)
        .expect("bundled product image")
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let handle = ui.ctx().load_texture(
        "mx-master-3s",
        egui::ColorImage::from_rgba_unmultiplied(size, &image),
        egui::TextureOptions::LINEAR,
    );
    ui.ctx()
        .data_mut(|data| data.insert_temp(texture_id(), handle.clone()));
    handle
}

fn image_rect(rect: Rect) -> Rect {
    let area = rect.shrink2(Vec2::new(42.0, 36.0));
    let aspect = (2500.0 * (CROP.2 - CROP.0)) / (2160.0 * (CROP.3 - CROP.1));
    let mut size = area.size();
    if size.x / size.y > aspect {
        size.x = size.y * aspect;
    } else {
        size.y = size.x / aspect;
    }
    Rect::from_center_size(area.center(), size)
}

fn point_on(rect: Rect, uv: (f32, f32)) -> Pos2 {
    let p = Pos2::new(
        (uv.0 - CROP.min.x) / (CROP.2 - CROP.0),
        (uv.1 - CROP.min.y) / (CROP.3 - CROP.1),
    );
    Pos2::new(
        rect.left() + rect.width() * p.x,
        rect.top() + rect.height() * p.y,
    )
}

pub fn thumbnail(ui: &egui::Ui, rect: Rect) {
    let target = image_rect(rect);
    ui.painter()
        .image(texture(ui).id(), target, Rect::from_min_max(Pos2::new(CROP.0,CROP.1),Pos2::new(CROP.2,CROP.3)), Color32::WHITE);
}

pub fn stage(
    ui: &mut egui::Ui,
    rect: Rect,
    controls: &[ControlView],
    selected: Option<u16>,
    mapped: &[u16],
    show_labels: bool,
) -> (Option<u16>, Option<u16>) {
    thumbnail(ui, rect);
    if !show_labels {
        return (None, None);
    }
    let painter = ui.painter();
    let mut clicked = None;
    let mut hovered = None;
    let image = image_rect(rect);
    for (i, control) in controls.iter().take(9).enumerate() {
        let point = point_on(image, POINTS[i]);
        let side = (3..=6).contains(&i);
        let x = if side {
            rect.left() + 22.0
        } else {
            rect.right() - 22.0
        };
        let y = rect.top() + 28.0 + i as f32 * 38.0;
        let anchor = Pos2::new(x, y);
        let response = ui.interact(
            Rect::from_center_size(anchor, Vec2::splat(29.0)),
            ui.id().with(("device-control", control.cid)),
            Sense::click(),
        );
        if response.clicked() {
            clicked = Some(control.cid);
        }
        if response.hovered() {
            hovered = Some(control.cid);
        }
        let mapped_here = mapped.contains(&control.cid);
        let active = selected == Some(control.cid) || response.hovered();
        let color = if active || mapped_here {
            Color32::from_rgb(82, 84, 222)
        } else {
            Color32::from_rgb(125, 133, 148)
        };
        let bend = Pos2::new(
            if side {
                anchor.x + 20.0
            } else {
                anchor.x - 20.0
            },
            anchor.y,
        );
        painter.line_segment(
            [anchor, bend],
            Stroke::new(if active { 1.8 } else { 1.15 }, color),
        );
        painter.line_segment(
            [bend, point],
            Stroke::new(if active { 1.8 } else { 1.15 }, color),
        );
        painter.circle_filled(point, 4.0, Color32::WHITE);
        painter.circle_stroke(point, 4.0, Stroke::new(1.3, color));
        painter.circle_filled(anchor, 11.5, Color32::WHITE);
        painter.circle_stroke(
            anchor,
            1.2,
            Stroke::new(if active { 2.0 } else { 1.2 }, color),
        );
        painter.text(
            anchor,
            egui::Align2::CENTER_CENTER,
            (i + 1).to_string(),
            crate::theme::bold(12.0),
            color,
        );
    }
    (clicked, hovered)
}
