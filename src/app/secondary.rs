use super::*;

impl LogiApp {
    fn page_heading(
        &mut self,
        ui: &mut Ui,
        eyebrow: &str,
        title: &str,
        subtitle: &str,
        action: Option<(&str, &'static str)>,
    ) {
        let avail = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 94.0), Sense::hover());
        let p = ui.painter().clone();
        let x = rect.left() + 2.0;
        p.line_segment(
            [pos2(x, rect.top() + 9.0), pos2(x + 19.0, rect.top() + 9.0)],
            Stroke::new(1.0, ACCENT),
        );
        p.text(
            pos2(x + 27.0, rect.top() + 9.0),
            Align2::LEFT_CENTER,
            eyebrow,
            prop(11.0),
            MUTED,
        );
        p.text(
            pos2(x, rect.top() + 35.0),
            Align2::LEFT_CENTER,
            title,
            bold(29.0),
            TEXT,
        );
        let clip = p.with_clip_rect(Rect::from_min_max(
            pos2(x, rect.top() + 53.0),
            pos2(rect.right() - 100.0, rect.bottom()),
        ));
        let g = clip.layout(subtitle.to_string(), prop(11.8), MUTED, avail - 120.0);
        p.with_clip_rect(Rect::from_min_max(
            pos2(x, rect.top() + 53.0),
            pos2(rect.right() - 100.0, rect.bottom()),
        ))
        .galley(pos2(x, rect.top() + 54.0), g, MUTED);
        if let Some((label, action_id)) = action {
            let btn_rect = Rect::from_min_size(
                pos2(rect.right() - 84.0, rect.top() + 42.0),
                Vec2::new(84.0, 32.0),
            );
            let btn = ui.put(
                btn_rect,
                Button::new(RichText::new(label).font(prop(11.0)).color(TEXT_SOFT))
                    .fill(LINE)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(CornerRadius::same(9)),
            );
            if btn.clicked() {
                match action_id {
                    "refresh" => self.refresh(),
                    "connect" => self.backend.send(UiCommand::Connect),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn page_device(&mut self, ui: &mut Ui, state: &AppStateView) {
        ui.add_space(6.0);
        self.page_heading(
            ui,
            "DEVICE OVERVIEW",
            "设备状态",
            "通过 HID++ 2.0 直接与鼠标通信，不经过 Logi Options+ 后台服务。",
            Some(("重新检测", "refresh")),
        );
        ui.add_space(12.0);
        let Some(dev) = state.device.as_ref() else {
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let w = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 230.0), Sense::hover());
                let p = ui.painter().clone();
                let orb = Rect::from_center_size(
                    pos2(rect.center().x, rect.top() + 70.0),
                    Vec2::splat(52.0),
                );
                p.rect(
                    orb,
                    CornerRadius::same(17),
                    LINE,
                    Stroke::new(1.0, LINE),
                    StrokeKind::Inside,
                );
                icon(
                    &p,
                    Rect::from_center_size(orb.center(), Vec2::splat(24.0)),
                    Icon::Bluetooth,
                    MUTED,
                    1.5,
                );
                p.text(
                    pos2(rect.center().x, rect.top() + 115.0),
                    Align2::CENTER_CENTER,
                    "尚未连接鼠标",
                    bold(14.0),
                    TEXT_SOFT,
                );
                theme::paint_wrapped(
                    &p,
                    pos2(rect.center().x - 180.0, rect.top() + 130.0),
                    state
                        .notice
                        .as_deref()
                        .unwrap_or("请确认已授予输入监控权限，并且 MX Master 3S 已通过蓝牙连接。"),
                    prop(11.0),
                    MUTED,
                    360.0,
                );
            });
            return;
        };
        let avail = ui.available_width();
        if avail >= 660.0 {
            let hero_w = (avail - 14.0) * 0.56;
            let batt_w = avail - 14.0 - hero_w;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(hero_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(hero_w);
                        self.device_hero_card(ui, state, dev);
                    },
                );
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(batt_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(batt_w);
                        self.battery_card(ui, dev);
                    },
                );
            });
        } else {
            self.device_hero_card(ui, state, dev);
            ui.add_space(12.0);
            self.battery_card(ui, dev);
        }
        ui.add_space(14.0);
        self.device_info_card(ui, state, dev);
        ui.add_space(14.0);
        self.device_controls_card(ui, state);
    }

    fn device_hero_card(&mut self, ui: &mut Ui, state: &AppStateView, dev: &DeviceView) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            ui.horizontal(|ui| {
                let (art, _) = ui.allocate_exact_size(Vec2::new(94.0, 104.0), Sense::hover());
                crate::device_art::thumbnail(ui, art.shrink(3.0));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    ui.horizontal(|ui| {
                        let (drect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(drect.center(), 3.0, ACCENT);
                        ui.label(
                            RichText::new("CONNECTED VIA BLUETOOTH LE")
                                .font(prop(11.0))
                                .color(SUCCESS),
                        );
                    });
                    ui.label(RichText::new(&dev.name).font(bold(21.0)).color(TEXT));
                    ui.add(
                        Label::new(
                            RichText::new(format!(
                                "设备索引 0x{:02X} · {} · PID 0x{:04X}",
                                dev.device_index, dev.protocol_version, dev.product_id
                            ))
                            .font(prop(11.0))
                            .color(MUTED),
                        )
                        .wrap(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                        tiny_badge(ui, "● 已连接", accent_a(22), SUCCESS);
                        tiny_badge(ui, "HID++ 2.0", LINE, TEXT_SOFT);
                        tiny_badge(ui, "蓝牙低功耗", LINE, TEXT_SOFT);
                    });
                });
            });
        });
    }

    fn battery_card(&mut self, ui: &mut Ui, dev: &DeviceView) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let w = ui.available_width();
            let p = ui.painter().clone();
            p.text(
                pos2(ui.cursor().min.x, ui.cursor().min.y + 7.0),
                Align2::LEFT_CENTER,
                "BATTERY",
                prop(11.0),
                MUTED,
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let percent = dev
                    .battery
                    .percent
                    .map(|v| format!("{v}%"))
                    .unwrap_or_else(|| "--".to_string());
                ui.label(RichText::new(percent).font(bold(37.0)).color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (orb, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                    ui.painter().rect(
                        orb,
                        CornerRadius::same(10),
                        accent_a(22),
                        Stroke::new(1.0, accent_a(42)),
                        StrokeKind::Inside,
                    );
                    icon(
                        ui.painter(),
                        Rect::from_center_size(orb.center(), Vec2::splat(18.0)),
                        Icon::Battery,
                        SUCCESS,
                        1.6,
                    );
                });
            });
            let percent = dev.battery.percent.unwrap_or(0);
            let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(w, 7.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(bar_rect, CornerRadius::same(4), LINE);
            let fill_w = (bar_rect.width() * percent as f32 / 100.0)
                .max(4.0)
                .min(bar_rect.width());
            let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
            let fill_color = if percent <= 20 && !dev.battery.charging {
                WARN
            } else {
                SUCCESS
            };
            p.rect_filled(fill_rect, CornerRadius::same(4), fill_color);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if dev.battery.charging {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    icon(ui.painter(), ir, Icon::Bolt, ACCENT, 1.4);
                }
                ui.label(RichText::new(&dev.battery.status).font(prop(11.0)).color(
                    if dev.battery.charging {
                        SUCCESS
                    } else {
                        TEXT_SOFT
                    },
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("每 20 秒刷新").font(prop(11.0)).color(DIM));
                });
            });
            ui.add_space(1.0);
            ui.label(
                RichText::new("电量通过鼠标 HID++ 2.0 电池特性直接读取。")
                    .font(prop(11.0))
                    .color(MUTED),
            );
        });
    }

    fn device_info_card(&mut self, ui: &mut Ui, state: &AppStateView, dev: &DeviceView) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
            let p = ui.painter().clone();
            p.text(
                pos2(ui.cursor().min.x + 1.0, ui.cursor().min.y + 9.0),
                Align2::LEFT_CENTER,
                "连接与固件",
                bold(14.5),
                TEXT,
            );
            ui.add_space(24.0);
            let w = ui.available_width();
            let manifestable = dev.controls.iter().filter(|c| c.manageable).count();
            let mut rows: Vec<(String, String)> = vec![
                ("传输方式".into(), dev.transport.clone()),
                (
                    "厂商 ID / 产品 ID".into(),
                    format!("0x{:04X} / 0x{:04X}", dev.vendor_id, dev.product_id),
                ),
                (
                    "HID++ 设备索引".into(),
                    format!("0x{:02X}（蓝牙直连）", dev.device_index),
                ),
                (
                    "固件版本".into(),
                    dev.firmware
                        .clone()
                        .unwrap_or_else(|| "未读取到固件信息".to_string()),
                ),
                ("HID++ 协议".into(), dev.protocol_version.clone()),
                (
                    "已识别控制".into(),
                    format!("{} 个（{} 个可自定义）", dev.controls.len(), manifestable),
                ),
            ];
            if state.thumbwheel.available {
                rows.push((
                    "滚轮特性".into(),
                    "MagSpeed · SmartShift · THUMB_WHEEL".into(),
                ));
            }
            for (i, (label, value)) in rows.iter().enumerate() {
                let (row, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
                let p = ui.painter().clone();
                if i > 0 {
                    p.line_segment(
                        [pos2(row.left(), row.top()), pos2(row.right(), row.top())],
                        Stroke::new(1.0, LINE),
                    );
                }
                p.text(
                    pos2(row.left() + 1.0, row.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    prop(11.0),
                    MUTED,
                );
                let val_color = if i == 3 && dev.firmware.is_none() {
                    MUTED
                } else {
                    TEXT
                };
                p.with_clip_rect(Rect::from_min_max(
                    pos2(row.left() + w * 0.34, row.top()),
                    row.max,
                ))
                .text(
                    pos2(row.right() - 1.0, row.center().y),
                    Align2::RIGHT_CENTER,
                    value,
                    prop(11.0),
                    val_color,
                );
            }
        });
    }

    fn device_controls_card(&mut self, ui: &mut Ui, state: &AppStateView) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
            let w = ui.available_width();
            let p = ui.painter().clone();
            let top = ui.cursor().min;
            p.text(
                pos2(top.x + 1.0, top.y + 9.0),
                Align2::LEFT_CENTER,
                "HID++ 控制清单",
                bold(14.5),
                TEXT,
            );
            p.text(
                pos2(top.x + 1.0, top.y + 26.0),
                Align2::LEFT_CENTER,
                "设备固件实际暴露的按键能力；不会展示或猜测不存在的按键",
                prop(11.0),
                MUTED,
            );
            ui.add_space(38.0);
            // Only firmware-exposed REPROG_CONTROLS_V4 entries belong in the raw
            // HID++ control inventory, including the read-only virtual control.
            // The thumb wheel (THUMB_WHEEL 0x2150) is an axis and is not listed.
            let mut ordered: Vec<ControlView> = state
                .device
                .as_ref()
                .map(|d| d.controls.clone())
                .unwrap_or_default();
            ordered.sort_by_key(|c| (slot_order(&c.slot), c.cid));
            let cols = [w * 0.27, w * 0.36, w * 0.62];
            let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
            let p = ui.painter().clone();
            for (i, text) in ["控制", "CONTROL ID", "固件能力", "当前状态"]
                .iter()
                .enumerate()
            {
                let x = match i {
                    0 => hdr.left(),
                    1 => hdr.left() + cols[0],
                    2 => hdr.left() + cols[1],
                    _ => hdr.right(),
                };
                p.text(
                    pos2(x, hdr.center().y),
                    if i == 3 {
                        Align2::RIGHT_CENTER
                    } else {
                        Align2::LEFT_CENTER
                    },
                    *text,
                    prop(11.0),
                    MUTED,
                );
            }
            for (idx, c) in ordered.iter().enumerate() {
                let (row, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
                let p = ui.painter().clone();
                p.line_segment(
                    [pos2(row.left(), row.top()), pos2(row.right(), row.top())],
                    Stroke::new(1.0, LINE),
                );
                let cy = row.center().y;
                p.text(
                    pos2(row.left() + 1.0, cy),
                    Align2::LEFT_CENTER,
                    format!("{}. {}", idx + 1, c.name),
                    prop(11.0),
                    TEXT,
                );
                p.text(
                    pos2(row.left() + cols[0], cy),
                    Align2::LEFT_CENTER,
                    &c.cid_hex,
                    mono(9.8),
                    MUTED,
                );
                // capability chips
                let mut cx = row.left() + cols[1];
                let caps: Vec<(&str, Color32, Color32)> = if c.reserved {
                    vec![(
                        "系统保留",
                        Color32::from_rgba_unmultiplied(237, 198, 141, 20),
                        WARN,
                    )]
                } else if c.manageable {
                    let mut v = vec![("可拦截", accent_a(22), SUCCESS)];
                    if c.flags & 0x10 != 0 {
                        v.push(("可重映射", LINE, TEXT_SOFT));
                    }
                    if c.flags & 0x40 != 0 {
                        v.push(("可持久拦截", LINE, MUTED));
                    }
                    v
                } else if c.virtual_key {
                    vec![("虚拟按键", LINE, MUTED)]
                } else {
                    vec![("固件管理", LINE, MUTED)]
                };
                for (cap, fill, fg) in caps {
                    let g = p.layout_no_wrap(cap.to_string(), prop(11.0), fg);
                    let cw = g.size().x + 13.0;
                    if cx + cw > row.left() + cols[2] - 8.0 {
                        break;
                    }
                    let chip = Rect::from_center_size(pos2(cx + cw * 0.5, cy), Vec2::new(cw, 18.0));
                    p.rect_filled(chip, CornerRadius::same(6), fill);
                    p.text(chip.center(), Align2::CENTER_CENTER, cap, prop(11.0), fg);
                    cx += cw + 5.0;
                }
                // current state
                let mapping = state.mappings.iter().find(|m| m.cid == c.cid);
                let (text, color) = if let Some(m) = mapping {
                    (truncate_chars(&action_label(&m.action), 12), SUCCESS)
                } else if c.diverted {
                    ("被外部程序接管".to_string(), MUTED)
                } else if c.manageable {
                    ("未自定义".to_string(), MUTED)
                } else {
                    ("默认功能".to_string(), DIM)
                };
                p.text(
                    pos2(row.right() - 1.0, cy),
                    Align2::RIGHT_CENTER,
                    text,
                    prop(11.0),
                    color,
                );
            }
        });
    }

    // Settings page
    pub(super) fn page_settings(&mut self, ui: &mut Ui, state: &AppStateView) {
        ui.add_space(6.0);
        self.page_heading(
            ui,
            "LOCAL & PRIVATE",
            "设置与权限",
            "应用完全在本地运行。你的按键映射只保存在当前用户的配置文件中。",
            None,
        );
        ui.add_space(12.0);
        let avail = ui.available_width();
        let mut perm_req: Option<&'static str> = None;
        let mut open_perm: Option<&'static str> = None;

        // macOS permissions card (full width)
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
            let w = ui.available_width();
            let p = ui.painter().clone();
            let top = ui.cursor().min;
            p.text(pos2(top.x + 1.0, top.y + 9.0), Align2::LEFT_CENTER, "macOS 权限", bold(14.5), TEXT);
            p.text(pos2(top.x + 1.0, top.y + 26.0), Align2::LEFT_CENTER, "两项权限都在本机系统设置中管理，可随时撤销", prop(11.0), MUTED);
            ui.add_space(37.0);
            let items: [(&'static str, Icon, &'static str, &'static str, bool, &'static str, &'static str); 2] = [
                (
                    "输入监控",
                    Icon::Keyboard,
                    "用于打开鼠标的 HID++ 接口，读取电量并接管中键、侧键、手势键、横向拇指滚轮与主滚轮阻尼动作。不会记录其他键盘输入。",
                    "开启权限",
                    state.permissions.listen_granted,
                    "listen",
                    "listen",
                ),
                (
                    "辅助功能",
                    Icon::Command,
                    "用于把按键映射转换成快捷键，例如 ⌘C、⌘⇧4 或 ⌃↑。不开启仍可打开应用或网址。",
                    "开启权限",
                    state.permissions.accessibility,
                    "accessibility",
                    "accessibility",
                ),
            ];
            for (i, (title, ic, desc, grant_label, granted, req_kind, settings_kind)) in items.iter().enumerate() {
                let (row, _) = ui.allocate_exact_size(Vec2::new(w, 76.0), Sense::hover());
                let p = ui.painter().clone();
                p.line_segment([pos2(row.left(), row.top()), pos2(row.right(), row.top())], Stroke::new(1.0, LINE));
                let orb = Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(36.0));
                p.rect(orb, CornerRadius::same(11), LINE, Stroke::new(1.0, LINE), StrokeKind::Inside);
                icon(&p, Rect::from_center_size(orb.center(), Vec2::splat(18.0)), *ic, ACCENT, 1.5);
                let tx = row.left() + 48.0;
                p.text(pos2(tx, row.top() + 21.0), Align2::LEFT_CENTER, *title, prop(12.3), TEXT);
                // badge
                let (badge_text, badge_fill, badge_fg) = if *granted {
                    ("已授权", accent_a(24), SUCCESS)
                } else {
                    ("待开启", Color32::from_rgba_unmultiplied(237, 198, 141, 22), WARN)
                };
                let bg = p.layout_no_wrap(badge_text.to_string(), prop(11.0), badge_fg);
                let bw = bg.size().x + 14.0;
                let title_galley = p.layout_no_wrap(title.to_string(), prop(12.3), TEXT);
                let badge_rect = Rect::from_min_size(pos2(tx + title_galley.size().x + 7.0, row.top() + 12.0), Vec2::new(bw, 18.0));
                p.rect_filled(badge_rect, CornerRadius::same(9), badge_fill);
                p.text(badge_rect.center(), Align2::CENTER_CENTER, badge_text, prop(11.0), badge_fg);
                // description
                let desc_w = (w - 48.0 - 176.0 - 12.0).max(180.0);
                let g = p.layout(desc.to_string(), prop(11.0), MUTED, desc_w);
                p.with_clip_rect(Rect::from_min_max(pos2(tx, row.top() + 31.0), pos2(row.left() + 48.0 + desc_w, row.bottom() - 3.0)))
                    .galley(pos2(tx, row.top() + 32.0), g, MUTED);

                // buttons
                let settings_rect = Rect::from_min_size(pos2(row.right() - 72.0, row.center().y - 15.0), Vec2::new(72.0, 30.0));
                let settings_btn = ui.put(
                    settings_rect,
                    Button::new(RichText::new("系统设置").font(prop(11.0)).color(TEXT_SOFT))
                        .fill(LINE)
                        .stroke(Stroke::new(1.0, LINE))
                        .corner_radius(CornerRadius::same(8)),
                );
                if settings_btn.clicked() {
                    open_perm = Some(settings_kind);
                }
                let grant_rect = Rect::from_min_size(pos2(settings_rect.left() - 6.0 - 82.0, row.center().y - 15.0), Vec2::new(82.0, 30.0));
                let grant_btn = ui.put(
                    grant_rect,
                    Button::new(
                        RichText::new(if *granted { "已授权" } else { *grant_label })
                            .font(prop(11.0))
                            .color(if *granted { SUCCESS } else { SUCCESS }),
                    )
                    .fill(if *granted { accent_a(18) } else { accent_a(27) })
                    .stroke(Stroke::new(1.0, accent_a(if *granted { 26 } else { 46 })))
                    .corner_radius(CornerRadius::same(8)),
                );
                if grant_btn.clicked() && !*granted {
                    perm_req = Some(req_kind);
                }
                if i == 0 {
                    ui.add_space(2.0);
                }
            }
            ui.add_space(4.0);
            let (tip, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(tip, CornerRadius::same(9), LINE);
            icon(&p, Rect::from_center_size(pos2(tip.left() + 18.0, tip.center().y), Vec2::splat(13.0)), Icon::Info, MUTED, 1.3);
            p.text(pos2(tip.left() + 30.0, tip.center().y), Align2::LEFT_CENTER, "授权后回到本应用通常会自动重新检测；也可点击右上角的刷新按钮。", prop(11.0), MUTED);
        });
        if let Some(kind) = perm_req {
            self.request_permission(kind);
        }
        if let Some(kind) = open_perm {
            self.open_privacy(kind);
        }
        ui.add_space(14.0);

        // Two smaller cards: startup behavior + restore defaults
        let mut set_launch: Option<bool> = None;
        let mut open_confirm = false;
        if avail >= 720.0 {
            let cw = (avail - 14.0) * 0.5;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(cw, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(cw);
                        set_launch = self.startup_card(ui, state);
                    },
                );
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(cw, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(cw);
                        if self.restore_card(ui) {
                            open_confirm = true;
                        }
                    },
                );
            });
        } else {
            set_launch = self.startup_card(ui, state);
            ui.add_space(14.0);
            if self.restore_card(ui) {
                open_confirm = true;
            }
        }
        if let Some(enabled) = set_launch {
            self.backend.send(UiCommand::SetLaunchAtLogin(enabled));
        }
        if open_confirm {
            self.confirm_restore = true;
        }
        ui.add_space(14.0);
        self.logs_card(ui, state);
        ui.add_space(14.0);
        self.about_card(ui, state);
    }

    fn startup_card(&mut self, ui: &mut Ui, state: &AppStateView) -> Option<bool> {
        let mut toggled: Option<bool> = None;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
            let w = ui.available_width();
            let p = ui.painter().clone();
            let top = ui.cursor().min;
            p.text(
                pos2(top.x + 1.0, top.y + 9.0),
                Align2::LEFT_CENTER,
                "启动与行为",
                bold(14.5),
                TEXT,
            );
            p.text(
                pos2(top.x + 1.0, top.y + 26.0),
                Align2::LEFT_CENTER,
                "让映射在登录后自动恢复",
                prop(11.0),
                MUTED,
            );
            ui.add_space(36.0);

            let (row, _) = ui.allocate_exact_size(Vec2::new(w, 58.0), Sense::hover());
            let p = ui.painter().clone();
            p.line_segment(
                [pos2(row.left(), row.top()), pos2(row.right(), row.top())],
                Stroke::new(1.0, LINE),
            );
            p.text(
                pos2(row.left() + 1.0, row.top() + 18.0),
                Align2::LEFT_CENTER,
                "登录时自动启动",
                prop(11.8),
                TEXT,
            );
            theme::paint_wrapped(
                &p,
                pos2(row.left() + 1.0, row.top() + 29.0),
                "写入当前用户的启动项，下次登录自动启动并重新启用按键映射。",
                prop(11.0),
                MUTED,
                w - 62.0,
            );
            let sw_rect = Rect::from_center_size(
                pos2(row.right() - 21.0, row.top() + 23.0),
                Vec2::new(38.0, 22.0),
            );
            let sw_resp = ui.interact(sw_rect, ui.id().with("launch_switch"), Sense::click());
            let on = state.settings.launch_at_login;
            p.rect(
                sw_rect,
                CornerRadius::same(11),
                if on { SUCCESS } else { LINE },
                Stroke::new(1.0, if on { accent_a(120) } else { LINE }),
                StrokeKind::Inside,
            );
            let knob_x = if on {
                sw_rect.right() - 12.0
            } else {
                sw_rect.left() + 12.0
            };
            p.circle_filled(
                pos2(knob_x, sw_rect.center().y),
                7.5,
                if on { TEXT } else { TEXT },
            );
            if sw_resp.clicked() {
                toggled = Some(!on);
            }
            if sw_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            let (row2, _) = ui.allocate_exact_size(Vec2::new(w, 48.0), Sense::hover());
            let p = ui.painter().clone();
            p.line_segment(
                [
                    pos2(row2.left(), row2.top()),
                    pos2(row2.right(), row2.top()),
                ],
                Stroke::new(1.0, LINE),
            );
            p.text(
                pos2(row2.left() + 1.0, row2.top() + 17.0),
                Align2::LEFT_CENTER,
                "退出时恢复默认",
                prop(11.8),
                TEXT,
            );
            theme::paint_wrapped(
                &p,
                pos2(row2.left() + 1.0, row2.top() + 28.0),
                "关闭窗口时把按键交还给鼠标固件，下次启动再自动接管。",
                prop(11.0),
                MUTED,
                w - 90.0,
            );
            p.text(
                pos2(row2.right() - 1.0, row2.top() + 19.0),
                Align2::RIGHT_CENTER,
                "始终开启",
                prop(11.0),
                SUCCESS,
            );

            ui.add_space(4.0);
            let (path_rect, _) = ui.allocate_exact_size(Vec2::new(w, 43.0), Sense::hover());
            let p = ui.painter().clone();
            p.rect(
                path_rect,
                CornerRadius::same(9),
                FIELD,
                Stroke::new(1.0, LINE),
                StrokeKind::Inside,
            );
            p.text(
                pos2(path_rect.left() + 10.0, path_rect.top() + 11.0),
                Align2::LEFT_CENTER,
                "配置文件",
                prop(11.0),
                DIM,
            );
            let shown = state
                .settings
                .config_path
                .replace(std::env::var("HOME").unwrap_or_default().as_str(), "~");
            p.with_clip_rect(path_rect.shrink2(Vec2::new(8.0, 0.0)))
                .text(
                    pos2(path_rect.left() + 10.0, path_rect.top() + 29.0),
                    Align2::LEFT_CENTER,
                    shown,
                    mono(8.8),
                    MUTED,
                );
        });
        toggled
    }

    fn restore_card(&mut self, ui: &mut Ui) -> bool {
        let mut clicked = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
            let w = ui.available_width();
            let p = ui.painter().clone();
            let top = ui.cursor().min;
            p.text(pos2(top.x + 1.0, top.y + 9.0), Align2::LEFT_CENTER, "恢复默认", bold(14.5), TEXT);
            p.text(pos2(top.x + 1.0, top.y + 26.0), Align2::LEFT_CENTER, "清除所有自定义映射", prop(11.0), MUTED);
            ui.add_space(36.0);
            let (row, _) = ui.allocate_exact_size(Vec2::new(w, 108.0), Sense::hover());
            let p = ui.painter().clone();
            p.line_segment([pos2(row.left(), row.top()), pos2(row.right(), row.top())], Stroke::new(1.0, LINE));
            p.text(pos2(row.left() + 1.0, row.top() + 19.0), Align2::LEFT_CENTER, "所有按键恢复鼠标默认功能", prop(11.8), TEXT);
            theme::paint_wrapped(&p, pos2(row.left() + 1.0, row.top() + 31.0), "中键、侧键、手势键、主滚轮阻尼动作与横向拇指滚轮都会恢复默认；已保存的映射会被清除，原生横向滚动会重新启用。", prop(11.0), MUTED, w - 8.0);
            let btn_rect = Rect::from_min_size(pos2(row.left() + 1.0, row.top() + 70.0), Vec2::new(124.0, 31.0));
            let btn = ui.put(
                btn_rect,
                Button::new(RichText::new("全部恢复默认").font(prop(11.0)).color(DANGER))
                    .fill(Color32::from_rgba_unmultiplied(255, 117, 107, 18))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 117, 107, 42)))
                    .corner_radius(CornerRadius::same(8)),
            );
            if btn.clicked() {
                clicked = true;
            }
        });
        clicked
    }

    fn logs_card(&mut self, ui: &mut Ui, state: &AppStateView) {
        let mut copy = false;
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            let w = ui.available_width();
            let (head, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
            let p = ui.painter().clone();
            p.text(
                pos2(head.left() + 1.0, head.top() + 9.0),
                Align2::LEFT_CENTER,
                "运行日志",
                bold(14.5),
                TEXT,
            );
            p.text(
                pos2(head.left() + 1.0, head.top() + 26.0),
                Align2::LEFT_CENTER,
                "最近的 HID++ 操作与按键事件",
                prop(11.0),
                MUTED,
            );
            let copy_rect = Rect::from_min_size(
                pos2(head.right() - 72.0, head.top() + 4.0),
                Vec2::new(72.0, 27.0),
            );
            let copy_resp = ui.put(
                copy_rect,
                Button::new(RichText::new("复制日志").font(prop(11.0)).color(TEXT_SOFT))
                    .fill(LINE)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(CornerRadius::same(7)),
            );
            if copy_resp.clicked() {
                copy = true;
            }
            Frame::new()
                .fill(FIELD)
                .stroke(Stroke::new(1.0, LINE))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(9, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
                    ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .max_height(162.0)
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if state.logs.is_empty() {
                                ui.label(RichText::new("暂无日志").font(prop(11.0)).color(DIM));
                            }
                            for log in &state.logs {
                                let time = format_time(log.time_ms);
                                let color = match log.level.as_str() {
                                    "success" => ACCENT,
                                    "error" => DANGER,
                                    "warn" => WARN,
                                    "event" => BLUE,
                                    _ => MUTED,
                                };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new(time).font(mono(8.8)).color(MUTED));
                                    let (drect, _) =
                                        ui.allocate_exact_size(Vec2::splat(5.0), Sense::hover());
                                    ui.painter().circle_filled(drect.center(), 2.4, color);
                                    ui.add(
                                        Label::new(
                                            RichText::new(&log.message)
                                                .font(prop(11.0))
                                                .color(MUTED),
                                        )
                                        .wrap(),
                                    );
                                });
                            }
                        });
                });
        });
        if copy {
            let text = state
                .logs
                .iter()
                .map(|l| format!("[{}] {}", format_time(l.time_ms), l.message))
                .collect::<Vec<_>>()
                .join("\n");
            ui.ctx().copy_text(text);
            self.set_toast("info", "已复制运行日志");
        }
    }

    fn about_card(&mut self, ui: &mut Ui, state: &AppStateView) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("logi").font(bold(22.0)).color(TEXT));
                ui.label(RichText::new("mouse").font(prop(14.0)).color(ACCENT));
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Logi Mouse · Rust / egui 原生重写版").font(prop(11.5)).color(TEXT));
                        tiny_badge(ui, &format!("v{}", state.app_version), LINE, MUTED);
                    });
                    ui.add(
                        Label::new(
                            RichText::new("非 Logitech 官方产品。仅面向 MX Master 3S 系列，通过公开的 HID++ 2.0 协议在本地与鼠标通信。不包含遥测、账号或云同步。")
                                .font(prop(11.0))
                                .color(MUTED),
                        )
                        .wrap(),
                    );
                });
            });
        });
    }
}

fn format_time(time_ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(time_ms as i64)
        .single()
        .map(|d| d.format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "--:--:--".to_string())
}

// Modals & toast

impl LogiApp {
    pub(super) fn modals_ui(&mut self, ctx: &Context, state: &AppStateView) {
        let ready =
            state.connected && state.permissions.listen_granted && state.permissions.accessibility;
        if self.show_onboarding && !ready {
            self.onboarding_modal(ctx, state);
        }
        if self.confirm_restore && !(self.show_onboarding && !ready) {
            self.confirm_restore_modal(ctx);
        }
    }

    fn onboarding_modal(&mut self, ctx: &Context, state: &AppStateView) {
        let listen = state.permissions.listen_granted;
        let ax = state.permissions.accessibility;
        let step = if !listen {
            0usize
        } else if !state.connected {
            1usize
        } else {
            2usize
        };
        let mut perm_req: Option<&'static str> = None;
        let mut open_perm: Option<&'static str> = None;
        let mut refresh = false;
        let mut connect = false;
        let mut dismiss = false;

        egui::Modal::new(Id::new("onboarding_modal"))
            .backdrop_color(Color32::from_black_alpha(90))
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(CornerRadius::same(22))
                    .inner_margin(Margin::ZERO)
                    .shadow(Shadow {
                        offset: [0, 24],
                        blur: 70,
                        spread: 0,
                        color: Color32::from_black_alpha(30),
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(748.0);
                ui.set_height(366.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
                    let (vis, _) = ui.allocate_exact_size(Vec2::new(246.0, 366.0), Sense::hover());
                    draw_onboarding_visual(ui, vis, step);
                    ui.allocate_ui_with_layout(
                        Vec2::new(502.0, 366.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            Frame::new()
                                .inner_margin(Margin { left: 32, right: 30, top: 31, bottom: 23 })
                                .show(ui, |ui| {
                                    ui.set_width(440.0);
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    let (step_label, title, lead): (&str, &str, String) = match step {
                                        0 => (
                                            "第 1 步 / 共 3 步  ·  输入监控",
                                            "先让 Logi Mouse 读取鼠标",
                                            "Logi Mouse 通过 macOS 的“输入监控”权限打开鼠标的 HID++ 接口。授权后即可读取电量、识别按键并拦截侧键。".to_string(),
                                        ),
                                        1 => (
                                            "第 2 步 / 共 3 步  ·  蓝牙连接",
                                            "正在等待鼠标连接",
                                            state.notice.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "请确认 MX Master 3S 已通过蓝牙连接并已唤醒鼠标，然后点击“重新检测”。".to_string()),
                                        ),
                                        _ => (
                                            "第 3 步 / 共 3 步  ·  辅助功能",
                                            "最后一步：允许发送快捷键",
                                            "鼠标已经连接，可以开始自定义按键了。要发送 ⌘C、⌘⇧4 等键盘组合，还需要 macOS 的“辅助功能”权限；打开应用或网址不需要它。".to_string(),
                                        ),
                                    };
                                    ui.label(RichText::new(step_label).font(prop(11.0)).color(MUTED));
                                    ui.label(RichText::new(title).font(bold(24.0)).color(TEXT));
                                    ui.add_space(2.0);
                                    ui.add(Label::new(RichText::new(lead).font(prop(11.2)).color(MUTED)).wrap());
                                    ui.add_space(8.0);

                                    let items = [
                                        ("授权“输入监控”", listen, step == 0, "仅用于 Logi Mouse 自己的 HID++ 通信"),
                                        ("连接 MX Master 3S", state.connected, step == 1, "保持系统蓝牙连接，鼠标已唤醒"),
                                        ("允许发送快捷键", ax, step == 2, "用于合成 ⌘C、⌘⇧4 等组合键"),
                                    ];
                                    for (i, (label, done, active, sub)) in items.iter().enumerate() {
                                        let (row, _) = ui.allocate_exact_size(Vec2::new(440.0, 35.0), Sense::hover());
                                        let p = ui.painter().clone();
                                        let cy = row.center().y;
                                        let orb = Rect::from_center_size(pos2(row.left() + 11.0, cy), Vec2::splat(21.0));
                                        if *done {
                                            p.circle_filled(orb.center(), 10.5, accent_a(38));
                                            icon(&p, Rect::from_center_size(orb.center(), Vec2::splat(12.0)), Icon::Check, SUCCESS, 1.9);
                                        } else if *active {
                                            p.circle_filled(orb.center(), 10.5, ACCENT);
                                            p.text(orb.center(), Align2::CENTER_CENTER, (i + 1).to_string(), bold(9.5), ACCENT_DARK);
                                        } else {
                                            p.circle(orb.center(), 10.5, LINE, Stroke::new(1.0, LINE));
                                            p.text(orb.center(), Align2::CENTER_CENTER, (i + 1).to_string(), bold(9.5), MUTED);
                                        }
                                        p.text(pos2(row.left() + 30.0, cy - 7.0), Align2::LEFT_CENTER, *label, prop(11.2), if *done || *active { TEXT } else { MUTED });
                                        p.text(pos2(row.left() + 30.0, cy + 8.0), Align2::LEFT_CENTER, *sub, prop(11.0), MUTED);
                                    }

                                    // Spacer to push actions toward the bottom.
                                    let rest = ui.available_height();
                                    if rest > 14.0 {
                                        ui.add_space((rest - 78.0).max(2.0));
                                    }
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 7.0;
                                        match step {
                                            0 => {
                                                if primary_button(ui, "开启输入监控权限", 132.0, true).clicked() {
                                                    perm_req = Some("listen");
                                                }
                                                if ghost_button(ui, "打开系统设置", 104.0, true).clicked() {
                                                    open_perm = Some("listen");
                                                }
                                            }
                                            1 => {
                                                if primary_button(ui, "重新检测", 92.0, true).clicked() {
                                                    connect = true;
                                                }
                                                if ghost_button(ui, "打开蓝牙设置", 104.0, true).clicked() {
                                                    open_perm = Some("bluetooth");
                                                }
                                                if ghost_button(ui, "刷新权限", 78.0, true).clicked() {
                                                    refresh = true;
                                                }
                                            }
                                            _ => {
                                                if primary_button(ui, "开启辅助功能权限", 132.0, true).clicked() {
                                                    perm_req = Some("accessibility");
                                                }
                                                if ghost_button(ui, "打开系统设置", 104.0, true).clicked() {
                                                    open_perm = Some("accessibility");
                                                }
                                            }
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let skip = ui.add(
                                                Button::new(RichText::new(if step == 2 { "暂不开启" } else { "稍后设置" }).font(prop(11.0)).color(MUTED))
                                                    .frame(false)
                                                    .fill(Color32::TRANSPARENT),
                                            );
                                            if skip.clicked() {
                                                dismiss = true;
                                            }
                                        });
                                    });
                                    ui.add_space(2.0);
                                    let tip = match step {
                                        0 => "点击后按 macOS 提示前往“隐私与安全性 → 输入监控”，打开 Logi Mouse 的开关。",
                                        1 => "如果系统还没有列出鼠标，请先点一下鼠标按键，或重新开关它的蓝牙连接。",
                                        _ => "点击后按 macOS 提示前往“隐私与安全性 → 辅助功能”，打开 Logi Mouse 的开关。",
                                    };
                                    ui.label(RichText::new(tip).font(prop(11.0)).color(MUTED));
                                });
                        },
                    );
                });
            });

        if let Some(kind) = perm_req {
            self.request_permission(kind);
        }
        if let Some(kind) = open_perm {
            self.open_privacy(kind);
        }
        if refresh {
            self.refresh();
        }
        if connect {
            self.backend.send(UiCommand::Connect);
        }
        if dismiss {
            self.onboarding_dismissed = true;
            self.show_onboarding = false;
            self.set_toast(
                "info",
                "可以随时点击侧边栏权限入口或离线提示中的“设置向导”重新打开。",
            );
        }
    }

    fn confirm_restore_modal(&mut self, ctx: &Context) {
        let mut close = false;
        let mut confirm = false;
        egui::Modal::new(Id::new("confirm_restore_modal"))
            .backdrop_color(Color32::from_black_alpha(90))
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, LINE))
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(24, 23))
                    .shadow(Shadow {
                        offset: [0, 20],
                        blur: 60,
                        spread: 0,
                        color: Color32::from_black_alpha(30),
                    }),
            )
            .show(ctx, |ui| {
                ui.set_width(344.0);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                    let (orb, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                    ui.painter().rect(
                        orb,
                        CornerRadius::same(14),
                        Color32::from_rgba_unmultiplied(255, 117, 107, 22),
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 117, 107, 48)),
                        StrokeKind::Inside,
                    );
                    icon(ui.painter(), Rect::from_center_size(orb.center(), Vec2::splat(21.0)), Icon::Alert, DANGER, 1.5);
                    ui.label(RichText::new("恢复全部默认？").font(bold(16.0)).color(TEXT));
                    ui.add(Label::new(RichText::new("所有自定义映射都会被清除；按键、主滚轮阻尼动作与横向拇指滚轮均恢复默认，拇指滚轮重新用于原生横向滚动。").font(prop(11.0)).color(MUTED)).wrap());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let ok = ui.add(
                                Button::new(RichText::new("恢复默认").font(prop(11.0)).color(Color32::WHITE))
                                    .fill(DANGER)
                                    .stroke(Stroke::new(1.0, LINE))
                                    .corner_radius(CornerRadius::same(9))
                                    .min_size(Vec2::new(84.0, 32.0)),
                            );
                            if ok.clicked() {
                                confirm = true;
                            }
                            let cancel = ui.add(
                                Button::new(RichText::new("取消").font(prop(11.0)).color(TEXT_SOFT))
                                    .fill(LINE)
                                    .stroke(Stroke::new(1.0, LINE))
                                    .corner_radius(CornerRadius::same(9))
                                    .min_size(Vec2::new(64.0, 32.0)),
                            );
                            if cancel.clicked() {
                                close = true;
                            }
                        });
                    });
                });
            });
        if close {
            self.confirm_restore = false;
        }
        if confirm {
            self.confirm_restore = false;
            self.busy = true;
            self.capturing = false;
            self.backend.send(UiCommand::RestoreDefaults);
        }
    }

    pub(super) fn toast_ui(&mut self, ctx: &Context) {
        let Some(t) = &self.toast else {
            return;
        };
        let (fill, stroke, text_color) = match t.kind {
            "success" => (CARD, Stroke::new(1.0, accent_a(78)), SUCCESS),
            "error" => (
                CARD,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 117, 107, 92)),
                DANGER,
            ),
            _ => (CARD, Stroke::new(1.0, LINE), TEXT),
        };
        egui::Area::new(Id::new("toast_area"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -22.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(Margin::symmetric(16, 9))
                    .shadow(Shadow {
                        offset: [0, 10],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(18),
                    })
                    .show(ui, |ui| {
                        ui.set_max_width(540.0);
                        ui.add(
                            Label::new(
                                RichText::new(&t.message).font(prop(11.0)).color(text_color),
                            )
                            .wrap(),
                        );
                    });
            });
    }
}

fn draw_onboarding_visual(ui: &mut Ui, rect: Rect, step: usize) {
    let p = ui.painter().clone();
    p.rect_filled(
        rect,
        CornerRadius {
            nw: 22,
            ne: 0,
            sw: 0,
            se: 22,
        },
        Color32::from_rgb(241, 243, 249),
    );
    let art = Rect::from_center_size(
        pos2(rect.center().x, rect.center().y - 8.0),
        Vec2::new(130.0, 190.0),
    );
    crate::device_art::thumbnail(ui, art);
    let caption = match step {
        0 => "输入监控",
        1 => "蓝牙连接",
        _ => "辅助功能",
    };
    p.text(
        pos2(rect.center().x, rect.bottom() - 26.0),
        Align2::CENTER_CENTER,
        caption,
        prop(12.0),
        MUTED,
    );
}
