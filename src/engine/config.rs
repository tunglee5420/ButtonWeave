use super::*;
use std::io::Write;
use std::path::Path;

pub(super) fn load(path: &Path) -> Result<Mappings, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Mappings::new()),
        Err(e) => return Err(e.to_string()),
    };
    let cfg: PersistedConfig = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if cfg.version > 1 {
        return Err(format!("不支持配置版本 {}", cfg.version));
    }
    let mut mappings = Mappings::new();
    for (key, mut record) in cfg.mappings {
        let hex = key
            .strip_prefix("0x")
            .or_else(|| key.strip_prefix("0X"))
            .unwrap_or(&key);
        let cid = u16::from_str_radix(hex, 16).map_err(|_| format!("无效按键编号 {key}"))?;
        if is_reserved(cid)
            || (is_thumb_cid(cid) && record.double_action.is_some())
            || (record.double_only && record.double_action.is_none())
        {
            return Err(format!("按键 {key} 的映射无效"));
        }
        record.action = validate_action(record.action)?;
        record.double_action = record.double_action.map(validate_action).transpose()?;
        // Older files contain a previous mouse's firmware state. Restore only
        // from the live session, even when two mice have the same product ID.
        record.original_mapping_flags = None;
        record.original_mapped_to = None;
        if mappings.insert(cid, record).is_some() {
            return Err(format!("按键 {key} 重复配置"));
        }
    }
    Ok(mappings)
}

/// Stage before touching the device. Only publish the file once the firmware
/// has confirmed every change. Drop cleans up uncommitted writes.
pub(super) struct StagedConfig(PathBuf);

impl StagedConfig {
    pub fn write(path: &Path, mappings: &Mappings, launch_at_login: bool) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("无法创建配置目录：{e}"))?;
        }
        let cfg = PersistedConfig {
            version: 1,
            mappings: mappings
                .iter()
                .map(|(cid, rec)| (format!("{cid:04x}"), rec.clone()))
                .collect(),
            launch_at_login,
        };
        let bytes = serde_json::to_vec_pretty(&cfg).map_err(|e| format!("序列化配置失败：{e}"))?;
        let tmp_path = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), now_ms()));
        let mut file =
            fs::File::create_new(&tmp_path).map_err(|e| format!("无法创建临时配置：{e}"))?;
        let tmp = Self(tmp_path);
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("写入配置失败：{e}"))?;
        Ok(tmp)
    }

    pub fn commit(self, path: &Path) -> Result<(), String> {
        fs::rename(&self.0, path).map_err(|e| format!("保存配置失败：{e}"))
    }
}

impl Drop for StagedConfig {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
