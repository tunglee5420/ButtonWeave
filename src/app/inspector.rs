use super::*;

impl LogiApp {
    fn editor_panel(&mut self, ui: &mut Ui, state: &AppStateView, c: &ControlView) {
        let mut kind = self.draft.kind;
        let mut apply = false;
        let mut test = false;
        ScrollArea::vertical()
            .max_height(ui.available_height())
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(7.0, 7.0);
                ui.horizontal(|ui| {
                    for (k, label) in [
                        (DraftKind::Keystroke, "快捷键"),
                        (DraftKind::OpenApp, "打开应用"),
                        (DraftKind::OpenUrl, "打开网址"),
                        (DraftKind::SmartShift, "滚轮阻尼"),
                        (DraftKind::None, "无操作"),
                    ] {
                        if small_chip(ui, label, kind == k).clicked() {
                            kind = k;
                            self.capturing = false;
                        }
                    }
                });
                self.draft.kind = kind;
                match kind {
                    DraftKind::Keystroke => {
                        ui.label(RichText::new("快捷键组合").size(12.0).color(MUTED));
                        let title = if self.capturing {
                            "按下按键…（点击取消）"
                        } else if let Some(code) = self.draft.code.as_deref() {
                            actions::keystroke_label(code, &self.draft.modifiers).leak()
                        } else {
                            "点击录制快捷键"
                        };
                        if primary_button(
                            ui,
                            title,
                            ui.available_width(),
                            !self.busy && c.manageable,
                        )
                        .clicked()
                        {
                            if self.capturing {
                                self.capturing = false;
                            } else {
                                self.capturing = true;
                                self.draft.code = None;
                                self.draft.modifiers.clear();
                            }
                        }
                        ui.horizontal(|ui| {
                            for (label, code, mods) in [
                                ("复制 ⌘C", "KeyC", vec!["meta"]),
                                ("粘贴 ⌘V", "KeyV", vec!["meta"]),
                                ("截图 ⇧⌘4", "Digit4", vec!["meta", "shift"]),
                                ("聚焦搜索 ⌘Space", "Space", vec!["meta"]),
                                ("切换应用 ⌘⇥", "Tab", vec!["meta"]),
                                ("撤销 ⌘Z", "KeyZ", vec!["meta"]),
                                ("全部窗口 ⌃↑", "ArrowUp", vec!["ctrl"]),
                            ] {
                                if small_chip(ui, label, false).clicked() {
                                    self.draft.code = Some(code.into());
                                    self.draft.modifiers =
                                        mods.iter().map(|m| m.to_string()).collect();
                                    self.capturing = false;
                                }
                            }
                        });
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
                            ui.horizontal(|ui| {
                                for (label, target) in [
                                    ("Safari", "Safari"),
                                    ("邮件", "Mail"),
                                    ("访达", "Finder"),
                                    ("终端", "Terminal"),
                                ] {
                                    if small_chip(ui, label, self.draft.target == target).clicked()
                                    {
                                        self.draft.target = target.into();
                                    }
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                for (label, target) in [
                                    ("OpenAI", "https://openai.com"),
                                    ("搜索", "https://google.com"),
                                    ("邮件", "mailto:"),
                                ] {
                                    if small_chip(ui, label, self.draft.target == target).clicked()
                                    {
                                        self.draft.target = target.into();
                                    }
                                }
                            });
                        }
                        ui.add(
                            TextEdit::singleline(&mut self.draft.target)
                                .hint_text(if kind == DraftKind::OpenApp {
                                    "例如 Safari"
                                } else {
                                    "https://example.com"
                                })
                                .desired_width(f32::INFINITY),
                        );
                    }
                    DraftKind::SmartShift => {
                        ui.label(
                            RichText::new("切换主滚轮的棘轮与自由滚动模式。")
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
                if kind == DraftKind::Keystroke
                    && (!state.permissions.listen_granted || !state.permissions.accessibility)
                {
                    ui.label(
                        RichText::new("需要输入监控与辅助功能权限才能应用按键映射。")
                            .size(11.0)
                            .color(MUTED),
                    );
                }
                ui.horizontal(|ui| {
                    let enabled = !self.busy && c.manageable && self.draft.action().is_some();
                    test = ghost_button(ui, "测试", 68.0, enabled).clicked();
                    apply = primary_button(ui, "应用", ui.available_width(), enabled).clicked();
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
                });
            }
        }
    }
    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        state: &AppStateView,
        controls: &[ControlView],
        hovered_cid: Option<u16>,
    ) -> Option<u16> {
        let rect = ui.max_rect();
        ui.painter().rect(
            rect,
            CornerRadius::same(18),
            CARD,
            Stroke::new(1.0, LINE),
            StrokeKind::Inside,
        );
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(20.0)));
        let mut hovered = None;
        if !state.connected {
            inner.heading("按键与滚轮");
            inner.add_space(18.0);
            inner.label(RichText::new("尚未连接鼠标").size(15.0).color(TEXT));
            inner.label(
                RichText::new("连接设备后，可在这里查看并自定义按键功能。")
                    .size(13.0)
                    .color(MUTED),
            );
            inner.add_space(12.0);
            if primary_button(&mut inner, "打开设置向导", 150.0, true).clicked() {
                self.page = Page::Settings;
            }
            return None;
        }
        if !self.editing {
            inner.horizontal(|ui| {
                ui.label(RichText::new("按键与滚轮").size(18.0).strong().color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("已自定义 {} 项", state.mappings.len()))
                            .size(12.0)
                            .color(MUTED),
                    );
                });
            });
            inner.add_space(12.0);
            ScrollArea::vertical().show(&mut inner, |ui| {
                for (i, c) in controls.iter().enumerate() {
                    let (r, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click());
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
                    p.text(
                        pos2(r.left() + 39.0, r.center().y),
                        Align2::LEFT_CENTER,
                        &c.name,
                        prop(13.5),
                        TEXT,
                    );
                    p.text(
                        pos2(r.right() - 25.0, r.center().y),
                        Align2::RIGHT_CENTER,
                        state
                            .mappings
                            .iter()
                            .find(|m| m.cid == c.cid)
                            .map(|m| action_label(&m.action))
                            .unwrap_or_else(|| "系统默认".into()),
                        prop(12.0),
                        if state.mappings.iter().any(|m| m.cid == c.cid) {
                            ACCENT
                        } else {
                            MUTED
                        },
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
                            Stroke::new(0.5, LINE),
                        );
                    }
                }
            });
        } else if let Some(c) = controls.iter().find(|c| Some(c.cid) == self.selected_cid) {
            inner.horizontal(|ui| {
                if ghost_button(ui, "‹ 返回按键列表", 145.0, true).clicked() {
                    self.editing = false;
                }
            });
            inner.horizontal(|ui| {
                ui.label(RichText::new(&c.name).size(18.0).strong().color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_chip(ui, "恢复默认", false).clicked() {
                        self.backend.send(UiCommand::ClearMapping { cid: c.cid });
                    }
                });
            });
            inner.separator();
            self.editor_panel(&mut inner, state, c);
        }
        hovered.or(hovered_cid.filter(|cid| controls.iter().any(|c| c.cid == *cid)))
    }
}
