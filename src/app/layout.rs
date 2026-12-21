use super::*;

const NAV_HEIGHT: f32 = 68.0;

/// Keep the device in view while switching between the control list and an editor.
struct Workspace {
    device: Rect,
    inspector: Rect,
}

impl Workspace {
    fn new(available: Rect) -> Self {
        let margin = (available.width() * 0.033).clamp(28.0, 48.0);
        let size = Vec2::new(
            (available.width() - margin * 2.0).min(1340.0),
            (available.height() - 60.0).min(760.0),
        );
        let area = Rect::from_center_size(available.center(), size);
        let inspector_width = (area.width() * 0.405).clamp(410.0, 500.0).round();
        let mut inspector = area;
        inspector.min.x = inspector.right() - inspector_width;
        let mut device = area;
        device.max.x = inspector.left() - margin;
        Self { device, inspector }
    }
}

impl LogiApp {
    pub(super) fn workspace(&mut self, ui: &mut Ui, snapshot: &UiSnapshot) {
        let state = &snapshot.state;
        let mut body = ui.max_rect();
        let mut nav = body;
        nav.max.y = nav.top() + NAV_HEIGHT;
        body.min.y = nav.bottom();
        self.navigation(ui, nav, state);
        match self.page {
            Page::Buttons => self.buttons(ui, snapshot, Workspace::new(body)),
            Page::Device | Page::Settings => {
                let mut page = body.shrink2(Vec2::new(34.0, 0.0));
                page.set_width(page.width().min(1200.0));
                page.set_center(body.center());
                let mut content = ui.new_child(egui::UiBuilder::new().max_rect(page));
                content.set_clip_rect(page.intersect(ui.clip_rect()));
                ScrollArea::vertical()
                    .id_salt(("page", self.page as u8))
                    .auto_shrink([false, false])
                    .show(&mut content, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_space(26.0);
                        if self.page == Page::Device {
                            self.page_device(ui, state);
                        } else {
                            self.page_settings(ui, state);
                        }
                        ui.add_space(32.0);
                    });
            }
        }
    }

    fn navigation(&mut self, ui: &mut Ui, nav: Rect, state: &AppStateView) {
        let p = ui.painter().clone();
        p.rect_filled(nav, 0, CARD);
        p.hline(
            nav.x_range(),
            nav.bottom() - 0.5,
            Stroke::new(1.0_f32, LINE),
        );
        let cy = nav.center().y;
        let inset = ((nav.width() - 1340.0) / 2.0).max(30.0);
        let logo = Rect::from_center_size(pos2(nav.left() + inset + 16.0, cy), Vec2::splat(32.0));
        p.rect_filled(logo, 10, ACCENT);
        icon(&p, logo.shrink(4.0), Icon::Mouse, Color32::WHITE, 1.7);
        p.text(
            pos2(logo.right() + 10.0, cy),
            Align2::LEFT_CENTER,
            "ButtonWeave",
            bold(17.0),
            TEXT,
        );

        let pitch = (nav.width() * 0.108).clamp(108.0, 126.0);
        for (index, (page, label, symbol)) in [
            (Page::Buttons, "按键配置", Icon::Grid),
            (Page::Device, "设备状态", Icon::Mouse),
            (Page::Settings, "设置与权限", Icon::Sliders),
        ]
        .into_iter()
        .enumerate()
        {
            let cx = nav.center().x + (index as f32 - 1.0) * pitch;
            let rect = Rect::from_center_size(pos2(cx, cy), Vec2::new(pitch - 6.0, nav.height()));
            let response = ui
                .interact(rect, ui.id().with(("nav", index)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() && self.page != page {
                self.page = page;
                self.capturing = false;
                self.hovered_row = None;
            }
            let active = self.page == page;
            let color = if active {
                ACCENT
            } else if response.hovered() {
                TEXT
            } else {
                MUTED
            };
            let text = p.layout_no_wrap(label.into(), bold(13.5), color);
            let start = cx - (text.size().x + 24.0) * 0.5;
            icon(
                &p,
                Rect::from_center_size(pos2(start + 8.0, cy), Vec2::splat(18.0)),
                symbol,
                color,
                1.45,
            );
            p.galley(pos2(start + 24.0, cy - text.size().y * 0.5), text, color);
            if active {
                p.rect_filled(
                    Rect::from_center_size(pos2(cx, nav.bottom() - 1.5), Vec2::new(78.0, 3.0)),
                    2,
                    ACCENT,
                );
            }
            if page == Page::Settings
                && (!state.permissions.listen_granted || !state.permissions.accessibility)
            {
                p.circle_filled(pos2(rect.right() - 4.0, cy - 9.0), 3.0, WARN);
            }
        }

        let refresh =
            Rect::from_center_size(pos2(nav.right() - inset - 17.0, cy), Vec2::splat(34.0));
        let response = ui
            .interact(
                refresh,
                ui.id().with("refresh"),
                if self.refreshing {
                    Sense::hover()
                } else {
                    Sense::click()
                },
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("重新检测设备与权限");
        if response.hovered() {
            p.rect_filled(refresh, 8, FIELD);
        }
        if self.refreshing {
            ui.place(refresh, egui::Spinner::new().size(16.0).color(ACCENT));
        } else {
            icon(&p, refresh.shrink(6.0), Icon::Refresh, TEXT_SOFT, 1.6);
        }
        if response.clicked() {
            self.refresh();
        }
        let mut right = refresh.left() - 16.0;
        if let Some(dev) = state.device.as_ref().filter(|_| state.connected) {
            let b = &dev.battery;
            let value = b
                .percent
                .map(|n| format!("{n}%"))
                .unwrap_or_else(|| "—".into());
            let text = p.text(
                pos2(right, cy),
                Align2::RIGHT_CENTER,
                value,
                prop(12.5),
                TEXT_SOFT,
            );
            let cell = Rect::from_center_size(pos2(text.left() - 22.0, cy), Vec2::new(22.0, 12.0));
            p.rect_stroke(cell, 3, Stroke::new(1.2_f32, MUTED), StrokeKind::Inside);
            p.rect_filled(
                Rect::from_center_size(pos2(cell.right() + 1.7, cy), Vec2::new(1.6, 4.0)),
                1,
                MUTED,
            );
            if let Some(percent) = b.percent {
                let mut level = cell.shrink(2.25);
                level.set_width(level.width() * percent.min(100) as f32 / 100.0);
                p.rect_filled(level, 1, if percent <= 15 { DANGER } else { SUCCESS });
            }
            let mut battery = cell.union(text);
            if b.charging {
                let bolt = Rect::from_center_size(pos2(cell.left() - 10.0, cy), Vec2::splat(15.0));
                icon(&p, bolt, Icon::Bolt, SUCCESS, 1.4);
                battery = battery.union(bolt);
            }
            ui.interact(battery, ui.id().with("battery"), Sense::hover())
                .on_hover_text(&b.status);
            right = battery.left() - 15.0;
            p.vline(
                right,
                cy - 8.0..=cy + 8.0,
                Stroke::new(1.0_f32, LINE_STRONG),
            );
            right -= 15.0;
        }
        let (status, dot) = if state.connected {
            ("蓝牙已连接", SUCCESS)
        } else if !state.permissions.listen_granted {
            ("等待授权", WARN)
        } else if state.connecting {
            ("连接中", MUTED)
        } else {
            ("未连接", MUTED)
        };
        let label = p.text(
            pos2(right, cy),
            Align2::RIGHT_CENTER,
            status,
            prop(12.5),
            TEXT_SOFT,
        );
        p.circle_filled(pos2(label.left() - 10.0, cy), 3.5, dot);
    }

    fn buttons(&mut self, ui: &mut Ui, snapshot: &UiSnapshot, layout: Workspace) {
        let state = &snapshot.state;
        let controls = &snapshot.controls;
        let device = layout.device;
        let cx = device.center().x;
        let p = ui.painter().clone();
        let name = state
            .device
            .as_ref()
            .map(|d| d.name.as_str())
            .unwrap_or("MX Master 3 / 3S / 4");
        let online = !controls.is_empty() && state.connected;
        let title_y = device.top() + 32.0;
        p.text(
            pos2(cx, title_y),
            Align2::CENTER_CENTER,
            name,
            bold(31.0),
            TEXT,
        );
        let hint = if !online {
            "连接鼠标后即可配置按键"
        } else if !self.show_labels {
            "从右侧列表选择要设置的按键"
        } else if self.editing {
            "点击其他编号可切换按键"
        } else {
            "点击图中编号或右侧列表，自定义按键动作"
        };
        p.text(
            pos2(cx, title_y + 35.0),
            Align2::CENTER_CENTER,
            hint,
            prop(13.0),
            MUTED,
        );
        let art = Rect::from_min_max(
            pos2(device.left(), device.top() + 90.0),
            pos2(device.right(), device.bottom() - 70.0),
        );
        let toolbar =
            Rect::from_center_size(pos2(cx, device.bottom() - 30.0), Vec2::new(202.0, 38.0));
        let mut hovered = None;
        if online {
            self.label_toggle(ui, toolbar);
            let selected = self
                .hovered_row
                .or(self.selected_cid.filter(|_| self.editing));
            let (clicked, over) = crate::device_art::stage(
                ui,
                art,
                controls,
                selected,
                &snapshot.active_cids,
                self.show_labels,
            );
            hovered = over;
            if let Some(cid) = clicked {
                if !self.editing || self.selected_cid != Some(cid) {
                    self.select_control(cid);
                }
            }
        } else {
            crate::device_art::thumbnail(ui, art.shrink(20.0));
            let mut actions = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(toolbar)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            if ghost_button(&mut actions, "重新检测", 96.0, !self.busy).clicked() {
                self.refresh();
            }
            if primary_button(&mut actions, "设置向导", 96.0, true).clicked() {
                self.onboarding_dismissed = false;
                self.show_onboarding = true;
            }
        }
        let mut panel = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(layout.inspector)
                .layout(Layout::top_down(Align::Min)),
        );
        let row = self.inspector(&mut panel, snapshot, hovered);
        if row != self.hovered_row {
            self.hovered_row = row;
            ui.ctx().request_repaint();
        }
    }

    fn label_toggle(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(rect, 12, Color32::from_rgb(228, 231, 240));
        for (i, (labels, text)) in [(true, "按键标注"), (false, "仅看鼠标")]
            .into_iter()
            .enumerate()
        {
            let half = rect.width() / 2.0;
            let cx = rect.left() + half * (i as f32 + 0.5);
            let button = Rect::from_center_size(
                pos2(cx, rect.center().y),
                Vec2::new(half - 6.0, rect.height() - 6.0),
            );
            let response = ui
                .interact(button, ui.id().with(("labels", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() {
                self.show_labels = labels;
            }
            let active = self.show_labels == labels;
            if active {
                p.rect_filled(button, 9, CARD);
            }
            p.text(
                button.center(),
                Align2::CENTER_CENTER,
                text,
                bold(12.5),
                if active {
                    ACCENT
                } else if response.hovered() {
                    TEXT
                } else {
                    MUTED
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_minimum_windows_fit_all_controls() {
        for (width, height) in [(1000.0, 680.0), (1180.0, 780.0), (1920.0, 1080.0)] {
            let body = Rect::from_min_max(pos2(0.0, NAV_HEIGHT), pos2(width, height));
            let layout = Workspace::new(body);
            assert!(body.contains_rect(layout.device));
            assert!(body.contains_rect(layout.inspector));
            assert!(layout.device.right() + 28.0 <= layout.inspector.left());
            assert!(layout.device.width() >= 480.0);
            assert!(layout.inspector.width() >= 410.0);
            assert!(layout.inspector.height() >= 550.0);
        }
    }
}
