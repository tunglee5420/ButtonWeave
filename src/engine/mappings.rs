use super::*;

fn needs_post(action: &Action) -> bool {
    matches!(
        action,
        Action::Keystroke { .. } | Action::DoubleClick | Action::ScrollHorizontal { .. }
    )
}

impl Engine {
    // A diverted wheel reports both directions, so the native direction
    // of a one-sided mapping also needs permission to post scroll events.
    fn desired_state(&self, mappings: &Mappings, cid: u16) -> Result<bool, &'static str> {
        let actions = if is_thumb_cid(cid) {
            [CID_THUMB_UP, CID_THUMB_DOWN].map(|id| mappings.get(&id).map(|r| &r.action))
        } else if let Some(r) = mappings.get(&cid) {
            [
                (!r.double_only).then_some(&r.action),
                r.double_action.as_ref(),
            ]
        } else {
            return Ok(false);
        };
        if actions.iter().all(Option::is_none) {
            return Ok(false);
        }
        if actions
            .iter()
            .flatten()
            .any(|a| matches!(a, Action::ToggleSmartShift))
            && self
                .session
                .as_ref()
                .and_then(|s| s.index(FEAT_SMART_SHIFT))
                .is_none()
        {
            return Err("当前设备不支持滚轮阻尼切换");
        }
        if !self.can_post()
            && (actions.iter().flatten().any(|a| needs_post(a))
                || (is_thumb_cid(cid) && actions.iter().any(Option::is_none)))
        {
            return Err("正在等待辅助功能授权，授权后会自动启用");
        }
        Ok(true)
    }

    pub(super) fn inactive_reason(&self, cid: u16) -> String {
        if self.pending_release(cid) {
            return "设备未确认恢复，正在重试".into();
        }
        self.desired_state(&self.mappings, cid)
            .err()
            .unwrap_or("尚未生效，请重新检测设备")
            .into()
    }

    fn validate_control(&self, cid: u16) -> Result<(), String> {
        if self.transport.is_none() {
            return Err("鼠标未连接，无法应用按键映射".into());
        }
        if is_thumb_cid(cid) {
            return self
                .tw_available
                .then_some(())
                .ok_or_else(|| "当前设备未提供拇指滚轮".into());
        }
        let control = self
            .device
            .as_ref()
            .and_then(|d| d.controls.iter().find(|c| c.cid == cid))
            .ok_or_else(|| "当前设备未提供这个按键".to_string())?;
        if !control.manageable {
            return Err("系统保留或固件管理的按键无法修改".into());
        }
        Ok(())
    }

    pub fn set_mapping(&mut self, cid: u16, action: Action, double: bool) -> Result<(), String> {
        self.validate_control(cid)?;
        if double && is_thumb_cid(cid) {
            return Err("拇指滚轮不支持双击映射".into());
        }
        let action = validate_action(action)?;
        if matches!(action, Action::ToggleSmartShift)
            && self
                .session
                .as_ref()
                .and_then(|s| s.index(FEAT_SMART_SHIFT))
                .is_none()
        {
            return Err("当前设备不支持滚轮阻尼切换".into());
        }
        let label = action.label();
        let mut next = self.mappings.clone();
        let record = next.entry(cid).or_insert(MappingRecord {
            action: Action::None,
            double_action: None,
            double_only: true,
            original_mapping_flags: None,
            original_mapped_to: None,
        });
        if double {
            record.double_action = Some(action);
        } else {
            record.action = action;
            record.double_only = false;
        }
        self.commit_mappings(next, Some(cid))?;
        let gesture = if double {
            "双击"
        } else if is_thumb_cid(cid) {
            ""
        } else {
            "单击"
        };
        let message = format!("{}{} → {label}", control_meta(cid).0, gesture);
        self.notice = Some(message.clone());
        self.log("info", message);
        Ok(())
    }

    pub fn clear_mapping(&mut self, cid: u16, double: bool) -> Result<(), String> {
        let mut next = self.mappings.clone();
        let Some(record) = next.get_mut(&cid) else {
            return Ok(());
        };
        if double {
            if record.double_action.take().is_none() {
                return Ok(());
            }
        } else {
            if record.double_only {
                return Ok(());
            }
            record.action = Action::None;
            record.double_only = true;
        }
        let name = control_meta(cid).0;
        let message = if record.double_only && record.double_action.is_none() {
            next.remove(&cid);
            format!("{name} 已恢复默认功能")
        } else {
            let gesture = if double { "双击" } else { "单击" };
            format!("已清除{name}的{gesture}动作")
        };
        self.commit_mappings(next, Some(cid))?;
        self.notice = Some(message.clone());
        self.log("info", message);
        Ok(())
    }

    pub fn restore_defaults(&mut self) -> Result<(), String> {
        let count = self.mappings.len();
        self.commit_mappings(Mappings::new(), None)?;
        let message = format!("已恢复全部按键的默认功能（{count} 个）");
        self.notice = Some(message.clone());
        self.log("success", message);
        Ok(())
    }

    /// Publish bindings to the action thread only after hardware and disk
    /// agree. A partial reset rolls back all controls already changed.
    fn commit_mappings(&mut self, next: Mappings, edited: Option<u16>) -> Result<(), String> {
        if let Some(error) = &self.config_error {
            return Err(error.clone());
        }
        let staged =
            config::StagedConfig::write(&self.config_path, &next, self.launch_agent_path.exists())?;
        let controls = match edited {
            Some(cid) => vec![cid],
            None => self.owned_controls(),
        };
        let mut undo = Vec::new();
        let result = controls
            .into_iter()
            .try_for_each(|cid| {
                let active = self.is_active(cid);
                let enable = self.desired_state(&next, cid).unwrap_or(false);
                undo.push((cid, active));
                self.drive_control(cid, enable)
            })
            .and_then(|()| staged.commit(&self.config_path));

        if let Err(mut error) = result {
            for (cid, active) in undo.into_iter().rev() {
                if let Err(e) = self.drive_control(cid, active) {
                    error.push_str(&format!("，恢复{}失败：{e}", control_meta(cid).0));
                }
            }
            self.sync_shared_actions();
            self.log("error", error.clone());
            return Err(error);
        }
        self.mappings = next;
        self.sync_shared_actions();
        Ok(())
    }

    pub(super) fn owned_controls(&self) -> Vec<u16> {
        let mut ids: Vec<_> = self.originals.keys().copied().collect();
        if self.tw_owned {
            ids.push(CID_THUMB_UP);
        }
        ids
    }

    fn is_active(&self, cid: u16) -> bool {
        if is_thumb_cid(cid) {
            self.tw_applied
        } else {
            self.applied.contains(&cid)
        }
    }

    fn pending_release(&self, cid: u16) -> bool {
        if is_thumb_cid(cid) {
            self.tw_owned && !self.tw_applied
        } else {
            self.originals.contains_key(&cid) && !self.applied.contains(&cid)
        }
    }

    pub(super) fn retry_releases(&mut self) {
        if self.tw_owned == self.tw_applied && self.originals.len() == self.applied.len() {
            return;
        }
        for cid in self.owned_controls() {
            if self.pending_release(cid) && self.drive_control(cid, false).is_ok() {
                self.log("info", format!("已恢复{}的默认功能", control_meta(cid).0));
            }
        }
    }

    /// Recheck hardware only on explicit refresh. A mouse may lose temporary
    /// diversion on wake even if macOS kept the same connection.
    pub(super) fn recheck_controls(&mut self) -> Result<(), String> {
        let (Some(session), Some(transport), Some(device)) =
            (&self.session, &self.transport, &mut self.device)
        else {
            return Ok(());
        };
        let controls = session.read_controls(transport)?;
        if controls.is_empty()
            || device
                .controls
                .iter()
                .any(|old| !controls.iter().any(|c| c.cid == old.cid))
        {
            return Err("按键信息不完整，已保留上次状态".into());
        }
        self.applied
            .retain(|cid| controls.iter().any(|c| c.cid == *cid && c.is_diverted()));
        device.controls = controls.iter().map(build_control_view).collect();
        if session.index(FEAT_THUMB_WHEEL).is_some() {
            let (diverted, inverted) = session
                .read_thumbwheel_mode(transport)
                .ok_or_else(|| "读取拇指滚轮状态失败".to_string())?;
            self.tw_available = true;
            self.tw_diverted = diverted;
            self.tw_inverted = inverted;
            self.tw_applied &= diverted;
        }
        Ok(())
    }

    /// A reconnect or permission change should not make healthy bindings
    /// depend on whether another control can be configured.
    pub(super) fn reconcile_mappings(&mut self) {
        let mut ids: Vec<_> = self
            .mappings
            .keys()
            .copied()
            .filter(|c| !is_thumb_cid(*c))
            .collect();
        if self.mappings.contains_key(&CID_THUMB_UP) || self.mappings.contains_key(&CID_THUMB_DOWN)
        {
            ids.push(CID_THUMB_UP);
        }
        for cid in ids {
            let enable = self.desired_state(&self.mappings, cid).unwrap_or(false);
            if let Err(e) = self.drive_control(cid, enable) {
                let name = control_meta(cid).0;
                let mut error = format!("更新{name}失败：{e}");
                if enable {
                    if let Err(restore) = self.drive_control(cid, false) {
                        error.push_str(&format!("，恢复失败：{restore}"));
                    }
                }
                self.log("error", error.clone());
                self.notice = Some(error);
            }
        }
        self.sync_shared_actions();
    }

    pub(super) fn drive_control(&mut self, cid: u16, enable: bool) -> Result<(), String> {
        let owned = if is_thumb_cid(cid) {
            self.tw_owned
        } else {
            self.originals.contains_key(&cid)
        };
        if (enable && self.is_active(cid)) || (!enable && !owned) {
            return Ok(());
        }
        if enable {
            self.validate_control(cid)?;
        }
        let (Some(session), Some(transport)) = (&self.session, &self.transport) else {
            return Err("鼠标未连接".into());
        };
        if is_thumb_cid(cid) {
            // set_thumbwheel_mode already reads back both bits. Keep ownership
            // until a confirmed release, even if a write timed out.
            self.tw_owned = true;
            self.tw_applied = false;
            session.set_thumbwheel_mode(transport, enable, self.tw_inverted)?;
            self.tw_diverted = enable;
            self.tw_applied = enable;
            self.tw_owned = enable;
            return Ok(());
        }

        let (flags, mapped_to) = if enable {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.originals.entry(cid) {
                let (flags, target) = session.read_cid_reporting(transport, cid)?;
                // Temporary diversion is released on exit. Persistent diversion
                // belongs to the firmware and must survive the session.
                entry.insert((flags & !1, target));
            }
            session.set_cid_reporting(transport, cid, true, None)?;
            let current = session.read_cid_reporting(transport, cid)?;
            if current.0 & 1 == 0 {
                return Err("设备没有确认拦截状态，映射未保存".into());
            }
            self.applied.insert(cid);
            current
        } else {
            self.applied.remove(&cid);
            let (flags, target) = self.originals[&cid];
            let persistent = flags & 0x04 != 0;
            session.set_cid_reporting(transport, cid, persistent, Some(target))?;
            self.originals.remove(&cid);
            (flags | u16::from(persistent), target)
        };
        if let Some(control) = self
            .device
            .as_mut()
            .and_then(|d| d.controls.iter_mut().find(|c| c.cid == cid))
        {
            control.mapping_flags = flags;
            control.mapped_to = mapped_to;
            control.diverted = flags & 1 != 0;
        }
        Ok(())
    }
}
