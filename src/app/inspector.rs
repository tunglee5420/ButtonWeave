use super::*;

impl LogiApp {
    fn target_choices(&mut self, ui: &mut Ui, choices: &[(&str, &str)]) {
        ui.columns(choices.len(), |cols| {
            for (col, &(label, target)) in cols.iter_mut().zip(choices) {
                if choice_button(col, label, self.draft.target == target).clicked() {
                    self.draft.target = target.into();
                }
            }
        });
    }

    fn editor_panel(&mut self, ui: &mut Ui, state: &AppStateView, c: &ControlView) {
        let mut apply = false;
        let mut test = false;
        ScrollArea::vertical()
            .id_salt(("editor", c.cid))
            .max_height(ui.available_height())
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(7.0, 10.0);
                // Thumb wheel directions are scroll axes: offer the natural
                // horizontal-scroll action plus the same custom actions as buttons.
                let is_thumb = engine::is_thumb_cid(c.cid);
                let mapping = state.mappings.iter().find(|m| m.cid == c.cid);
                if let Some(inactive) = mapping.filter(|m| !m.active) {
                    let reason = inactive
                        .error
                        .as_deref()
                        .unwrap_or("已保存的映射尚未生效。");
                    ui.label(RichText::new(reason).font(prop(11.0)).color(WARN));
                }
                if c.manageable && !is_thumb {
                    ui.columns(2, |cols| {
                        for (col, (double, label)) in
                            cols.iter_mut().zip([(false, "单击"), (true, "双击")])
                        {
                            if choice_button(col, label, self.double == double).clicked()
                                && self.double != double
                            {
                                self.capturing = false;
                                self.double = double;
                                std::mem::swap(&mut self.draft, &mut self.other_draft);
                            }
                        }
                    });
                    if self.double {
                        ui.label(
                            RichText::new("300 毫秒内再按一次触发。仅设置双击时，单击无操作。")
                                .font(prop(11.0))
                                .color(MUTED),
                        );
                    } else if let Some(mapping) =
                        mapping.filter(|m| m.active && m.double_action.is_some())
                    {
                        let hint = if mapping.single_configured {
                            "已设置双击，单击等待 300 毫秒后执行。"
                        } else {
                            "当前仅设置了双击，单击无操作。"
                        };
                        ui.label(RichText::new(hint).font(prop(11.0)).color(MUTED));
                    }
                    ui.separator();
                }
                let mut kind = self.draft.kind;
                let kinds: &[(DraftKind, &str)] = if is_thumb {
                    &[
                        (DraftKind::Scroll, "左右滚动"),
                        (DraftKind::Keystroke, "快捷键"),
                        (DraftKind::OpenApp, "打开应用"),
                        (DraftKind::OpenUrl, "打开网址"),
                        (DraftKind::SmartShift, "滚轮阻尼"),
                        (DraftKind::None, "无操作"),
                    ]
                } else {
                    &[
                        (DraftKind::Keystroke, "快捷键"),
                        (DraftKind::OpenApp, "打开应用"),
                        (DraftKind::OpenUrl, "打开网址"),
                        (DraftKind::SmartShift, "滚轮阻尼"),
                        (DraftKind::Scroll, "左右滚动"),
                        (DraftKind::DoubleClick, "双击左键"),
                        (DraftKind::None, "无操作"),
                    ]
                };
                for row in kinds.chunks(if is_thumb { 3 } else { 4 }) {
                    ui.columns(row.len(), |cols| {
                        for (col, (k, label)) in cols.iter_mut().zip(row.iter().copied()) {
                            if choice_button(col, label, kind == k).clicked() {
                                kind = k;
                                self.capturing = false;
                            }
                        }
                    });
                }
                self.draft.kind = kind;
                match kind {
                    DraftKind::Keystroke => {
                        ui.label(RichText::new("快捷键组合").size(12.0).color(MUTED));
                        let title = if self.capturing {
                            "按下按键…（点击取消）".to_owned()
                        } else if let Some(code) = self.draft.code.as_deref() {
                            match (code, self.draft.modifiers.as_slice()) {
                                ("ArrowLeft", [m]) if m == "ctrl" => "Control + ←".to_owned(),
                                ("ArrowRight", [m]) if m == "ctrl" => "Control + →".to_owned(),
                                _ => actions::keystroke_label(code, &self.draft.modifiers),
                            }
                        } else {
                            "点击录制快捷键".to_owned()
                        };
                        if primary_button(
                            ui,
                            &title,
                            ui.available_width(),
                            !self.busy && c.manageable,
                        )
                        .clicked()
                        {
                            if self.capturing {
                                self.capturing = false;
                            } else {
                                self.start_capture();
                            }
                        }
                        let presets: [(&str, &str, &[&str]); 9] = [
                            ("复制 ⌘C", "KeyC", &["meta"]),
                            ("粘贴 ⌘V", "KeyV", &["meta"]),
                            ("撤销 ⌘Z", "KeyZ", &["meta"]),
                            ("截图 ⇧⌘4", "Digit4", &["shift", "meta"]),
                            ("聚焦搜索 ⌘Space", "Space", &["meta"]),
                            ("切换应用 ⌘⇥", "Tab", &["meta"]),
                            ("左侧桌面 ⌃←", "ArrowLeft", &["ctrl"]),
                            ("全部窗口 ⌃↑", "ArrowUp", &["ctrl"]),
                            ("右侧桌面 ⌃→", "ArrowRight", &["ctrl"]),
                        ];
                        for row in presets.chunks(3) {
                            ui.columns(3, |cols| {
                                for (col, &(label, code, mods)) in cols.iter_mut().zip(row) {
                                    let active = !self.capturing
                                        && self.draft.code.as_deref() == Some(code)
                                        && self.draft.modifiers == mods;
                                    if choice_button(col, label, active).clicked() {
                                        self.draft.code = Some(code.into());
                                        self.draft.modifiers =
                                            mods.iter().map(|m| m.to_string()).collect();
                                        self.capturing = false;
                                    }
                                }
                            });
                        }
                    }
                    DraftKind::OpenApp | DraftKind::OpenUrl => {
                        ui.label(
                            RichText::new(if kind == DraftKind::OpenApp {
                                "应用名称"
                            } else {
                                "网址"
                            })
                            .size(12.0)
                            .color(MUTED),
                        );
                        if kind == DraftKind::OpenApp {
                            self.target_choices(
                                ui,
                                &[
                                    ("Safari", "Safari"),
                                    ("邮件", "Mail"),
                                    ("访达", "Finder"),
                                    ("终端", "Terminal"),
                                ],
                            );
                        } else {
                            self.target_choices(
                                ui,
                                &[
                                    ("OpenAI", "https://openai.com"),
                                    ("搜索", "https://google.com"),
                                    ("邮件", "mailto:"),
                                ],
                            );
                        }
                        ui.add(
                            TextEdit::singleline(&mut self.draft.target)
                                .margin(Margin::symmetric(10, 7))
                                .vertical_align(Align::Center)
                                .hint_text(if kind == DraftKind::OpenApp {
                                    "例如 Safari"
                                } else {
                                    "https://example.com"
                                })
                                .desired_width(f32::INFINITY),
                        );
                    }
                    DraftKind::DoubleClick => {
                        ui.label(
                            RichText::new("应用后，触发此按键会在指针位置双击鼠标左键。")
                                .font(prop(12.0))
                                .color(MUTED),
                        );
                    }
                    DraftKind::SmartShift => {
                        ui.label(
                            RichText::new("切换主滚轮的棘轮与自由滚动模式。")
                                .size(12.0)
                                .color(MUTED),
                        );
                    }
                    DraftKind::Scroll => {
                        ui.label(RichText::new("滚动方向").size(12.0).color(MUTED));
                        ui.columns(2, |cols| {
                            for (col, (dir, label)) in cols.iter_mut().zip([
                                (ScrollDirection::Left, "← 向左滚动"),
                                (ScrollDirection::Right, "→ 向右滚动"),
                            ]) {
                                if choice_button(col, label, self.draft.scroll_direction == dir)
                                    .clicked()
                                {
                                    self.draft.scroll_direction = dir;
                                }
                            }
                        });
                        ui.label(
                            RichText::new(if is_thumb {
                                "映射后拨动此方向将向对应方向滚动页面或列表，连续滚动跟随拨动速度。"
                            } else {
                                "映射后每次按下按键会向对应方向滚动一段距离。"
                            })
                            .size(12.0)
                            .color(MUTED),
                        );
                    }
                    DraftKind::None => {
                        ui.label(
                            RichText::new("拦截并忽略此按键事件。")
                                .size(12.0)
                                .color(MUTED),
                        );
                    }
                }
                if !c.manageable {
                    ui.label(
                        RichText::new(if c.reserved {
                            "此按键保留给系统，无法修改。"
                        } else {
                            "此按键当前不可重新映射。"
                        })
                        .size(12.0)
                        .color(MUTED),
                    );
                }
                if matches!(
                    kind,
                    DraftKind::Keystroke | DraftKind::DoubleClick | DraftKind::Scroll
                ) && c.manageable
                {
                    let access = &state.permissions;
                    if !access.listen_granted || !access.accessibility {
                        ui.label(
                            RichText::new("此动作需要输入监控和辅助功能权限。")
                                .size(11.0)
                                .color(WARN),
                        );
                    } else if !access.post_events {
                        ui.label(
                            RichText::new(
                                "macOS 尚未允许发送事件，请确认辅助功能授权后重启 ButtonWeave。",
                            )
                            .size(11.0)
                            .color(WARN),
                        );
                    }
                } else if is_thumb
                    && (!state.permissions.accessibility || !state.permissions.post_events)
                    && !state
                        .mappings
                        .iter()
                        .any(|m| engine::is_thumb_cid(m.cid) && m.cid != c.cid)
                {
                    ui.label(
                        RichText::new("单独设置此方向时，另一方向的默认滚动需要辅助功能权限。")
                            .size(11.0)
                            .color(WARN),
                    );
                }
                ui.horizontal(|ui| {
                    let enabled =
                        !self.busy && !self.capturing && c.manageable && self.draft.is_complete();
                    // A simulated double click here would click the test button itself.
                    if kind != DraftKind::DoubleClick {
                        test = ghost_button(ui, "测试", 68.0, enabled).clicked();
                    }
                    let label = if self.double {
                        "应用双击"
                    } else if is_thumb {
                        "应用"
                    } else {
                        "应用单击"
                    };
                    apply = primary_button(ui, label, ui.available_width(), enabled).clicked();
                });
            });
        if test {
            if let Some(a) = self.draft.action() {
                self.backend.send(UiCommand::TestAction(a));
            }
        }
        if apply {
            if let Some(a) = self.draft.action() {
                self.busy = true;
                self.backend.send(UiCommand::SetMapping {
                    cid: c.cid,
                    action: a,
                    double: self.double,
                });
            }
        }
    }
    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        snapshot: &UiSnapshot,
        hovered_cid: Option<u16>,
    ) -> Option<u16> {
        let state = &snapshot.state;
        let controls = &snapshot.controls;
        let rect = ui.max_rect();
        ui.painter().rect(
            rect,
            CornerRadius::same(18),
            CARD,
            Stroke::new(1.0_f32, LINE),
            StrokeKind::Inside,
        );
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(20.0)));
        let mut hovered = None;
        if !state.connected {
            inner.label(RichText::new("按键与滚轮").size(18.0).strong().color(TEXT));
            inner.add_space(18.0);
            inner.label(RichText::new("尚未连接鼠标").size(15.0).color(TEXT));
            inner.label(
                RichText::new("连接设备后，可在这里查看并自定义按键功能。")
                    .size(13.0)
                    .color(MUTED),
            );
            inner.add_space(12.0);
            if primary_button(&mut inner, "打开设置向导", 150.0, true).clicked() {
                self.onboarding_dismissed = false;
                self.show_onboarding = true;
            }
            return None;
        }
        if !self.editing {
            inner.horizontal(|ui| {
                ui.label(RichText::new("按键与滚轮").size(18.0).strong().color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let count = state.mappings.len();
                    let active = snapshot.active_cids.len();
                    let (title, color) = if active < count {
                        (format!("已生效 {active}/{count} 项"), WARN)
                    } else {
                        (format!("已自定义 {count} 项"), MUTED)
                    };
                    ui.label(RichText::new(title).size(12.0).color(color));
                });
            });
            inner.add_space(12.0);
            let row_height = (inner.available_height() / controls.len().max(1) as f32)
                .floor()
                .clamp(44.0, 60.0);
            ScrollArea::vertical()
                .id_salt("controls")
                .show(&mut inner, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, c) in controls.iter().enumerate() {
                        let (r, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_height),
                            Sense::click(),
                        );
                        if response.hovered() {
                            hovered = Some(c.cid);
                        }
                        let selected = self.selected_cid == Some(c.cid);
                        if selected {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(9), accent_a(20));
                        } else if response.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(9), FIELD);
                        }
                        let p = ui.painter();
                        p.circle_filled(
                            pos2(r.left() + 18.0, r.center().y),
                            11.0,
                            if selected { ACCENT } else { FIELD },
                        );
                        p.text(
                            pos2(r.left() + 18.0, r.center().y),
                            Align2::CENTER_CENTER,
                            format!("{}", i + 1),
                            prop(11.0),
                            if selected { ACCENT_DARK } else { MUTED },
                        );
                        let name = p.text(
                            pos2(r.left() + 39.0, r.center().y),
                            Align2::LEFT_CENTER,
                            &c.name,
                            prop(13.5),
                            TEXT,
                        );
                        let mapping = state.mappings.iter().find(|m| m.cid == c.cid);
                        let label = mapping
                            .map(mapping_label)
                            .unwrap_or_else(|| "系统默认".into());
                        let value = Rect::from_min_max(
                            pos2(name.right() + 10.0, r.top()),
                            pos2(r.right() - 25.0, r.bottom()),
                        );
                        let color = match mapping {
                            Some(m) if !m.active => WARN,
                            Some(_) => ACCENT,
                            None => MUTED,
                        };
                        let mut job =
                            egui::text::LayoutJob::simple_singleline(label, prop(12.0), color);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(value.width());
                        let galley = p.layout_job(job);
                        if let Some(error) = mapping.and_then(|m| m.error.as_deref()) {
                            response.clone().on_hover_ui(|ui| {
                                ui.label(galley.text());
                                ui.label(error);
                            });
                        } else if galley.elided {
                            response.clone().on_hover_text(galley.text());
                        }
                        p.galley(
                            value.right_center()
                                - Vec2::new(galley.size().x, galley.size().y / 2.0),
                            galley,
                            color,
                        );
                        p.text(
                            pos2(r.right() - 7.0, r.center().y),
                            Align2::RIGHT_CENTER,
                            "›",
                            prop(18.0),
                            MUTED,
                        );
                        if response.clicked() {
                            self.select_control(c.cid);
                        }
                        if i + 1 < controls.len() {
                            ui.painter().line_segment(
                                [
                                    pos2(r.left() + 38.0, r.bottom()),
                                    pos2(r.right(), r.bottom()),
                                ],
                                Stroke::new(0.5_f32, LINE),
                            );
                        }
                    }
                });
        } else if let Some(c) = controls.iter().find(|c| Some(c.cid) == self.selected_cid) {
            let button_size = Vec2::new(86.0, 34.0);
            let button = |label: &str| {
                Button::new(RichText::new(label).font(prop(12.0)).color(TEXT_SOFT))
                    .fill(FIELD)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(8)
            };
            let mapping = state.mappings.iter().find(|m| m.cid == c.cid);
            let reset_text = if self.double {
                "清除双击"
            } else if mapping.is_some_and(|m| m.double_action.is_some()) {
                "清除单击"
            } else {
                "恢复默认"
            };
            let (back, reset) = inner
                .horizontal(|ui| {
                    let back = centered_button(ui, button_size, true, button("返回列表"));
                    let space = ui.available_width() - button_size.x - ui.spacing().item_spacing.x;
                    let (title, _) =
                        ui.allocate_exact_size(Vec2::new(space, button_size.y), Sense::hover());
                    ui.painter().text(
                        title.center(),
                        Align2::CENTER_CENTER,
                        &c.name,
                        bold(16.0),
                        TEXT,
                    );
                    let reset = centered_button(
                        ui,
                        button_size,
                        c.manageable && !self.busy,
                        button(reset_text),
                    );
                    (back.clicked(), reset.clicked())
                })
                .inner;
            if back {
                self.editing = false;
                self.capturing = false;
                return None;
            }
            if reset {
                self.capturing = false;
                if mapping
                    .and_then(|m| mapping_action(m, self.double))
                    .is_some()
                {
                    self.busy = true;
                    self.backend.send(UiCommand::ClearMapping {
                        cid: c.cid,
                        double: self.double,
                    });
                } else {
                    self.draft = Draft::for_control(c.cid, None);
                }
            }
            inner.add_space(4.0);
            inner.separator();
            inner.add_space(4.0);
            self.editor_panel(&mut inner, state, c);
        }
        hovered.or(hovered_cid.filter(|cid| controls.iter().any(|c| c.cid == *cid)))
    }
}
