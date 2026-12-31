//! 独立配置目录中的崩溃恢复凭证：活动会话、逐屏 Gamma 基线与干净退出标记。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::Local;
use luna_domain::gamma::{GammaLut, GAMMA_LUT_SIZE};
use serde::{Deserialize, Serialize};
use tracing::warn;

pub const ACTIVE_SESSION_FILE: &str = "active_session.json";
pub const CRASH_GAMMA_FILE: &str = "crash_gamma_backup.json";
pub const CLEAN_EXIT_FILE: &str = "clean_exit.flag";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionJournal {
    pub version: u32,
    pub pid: u32,
    pub initial_brightness: u8,
    pub initial_brightness_map: BTreeMap<usize, u8>,
    #[serde(default)]
    pub initial_brightness_by_device: BTreeMap<String, u8>,
    pub display_hw_support: BTreeMap<usize, bool>,
    pub display_names: Vec<String>,
    pub gamma_backup_path: String,
    #[serde(alias = "created_at")]
    pub timestamp: String,
}

impl Default for SessionJournal {
    fn default() -> Self {
        Self {
            version: 1,
            pid: std::process::id(),
            initial_brightness: 100,
            initial_brightness_map: BTreeMap::new(),
            initial_brightness_by_device: BTreeMap::new(),
            display_hw_support: BTreeMap::new(),
            display_names: Vec::new(),
            gamma_backup_path: CRASH_GAMMA_FILE.into(),
            timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        }
    }
}

impl SessionJournal {
    pub fn sanitized(mut self) -> Self {
        self.version = 1;
        self.initial_brightness = self.initial_brightness.clamp(1, 100);
        self.initial_brightness_map = self
            .initial_brightness_map
            .into_iter()
            .filter(|(index, value)| *index < 64 && (1..=100).contains(value))
            .collect();
        self.initial_brightness_by_device = self
            .initial_brightness_by_device
            .into_iter()
            .filter(|(device, value)| {
                !device.trim().is_empty() && (1..=100).contains(value)
            })
            .collect();
        self.display_hw_support = self
            .display_hw_support
            .into_iter()
            .filter(|(index, _)| *index < 64)
            .collect();
        self.display_names.truncate(64);
        self
    }

    pub fn primary_initial_brightness(&self) -> u8 {
        self.initial_brightness_map
            .get(&0)
            .copied()
            .or_else(|| self.initial_brightness_map.values().next().copied())
            .or_else(|| self.initial_brightness_by_device.values().next().copied())
            .unwrap_or(self.initial_brightness)
            .clamp(1, 100)
    }
}

#[derive(Debug, Clone)]
pub struct JournalStore {
    data_dir: PathBuf,
}

impl JournalStore {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn active_session_path(&self) -> PathBuf {
        self.data_dir.join(ACTIVE_SESSION_FILE)
    }

    pub fn gamma_backup_path(&self) -> PathBuf {
        self.data_dir.join(CRASH_GAMMA_FILE)
    }

    pub fn clean_exit_path(&self) -> PathBuf {
        self.data_dir.join(CLEAN_EXIT_FILE)
    }

    pub fn gamma_backup_reference(&self) -> String {
        self.gamma_backup_path().to_string_lossy().into_owned()
    }

    pub fn read_active(&self) -> Option<SessionJournal> {
        let path = self.active_session_path();
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn!(%error, path = %path.display(), "读取 active_session.json 失败");
                return None;
            }
        };
        match serde_json::from_str::<SessionJournal>(&raw) {
            Ok(journal) => Some(journal.sanitized()),
            Err(error) => {
                warn!(%error, "active_session.json 无法解析，拒绝把损坏快照当成基线");
                None
            }
        }
    }

    pub fn write_active(&self, journal: &SessionJournal) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(journal).map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidData, error)
        })?;
        atomic_write(&self.active_session_path(), &bytes)
    }

    pub fn remove_active(&self) -> bool {
        remove_if_exists(&self.active_session_path())
    }

    pub fn write_gamma_backup(
        &self,
        snapshot: &BTreeMap<String, GammaLut>,
    ) -> io::Result<()> {
        let encoded: BTreeMap<String, Vec<u16>> = snapshot
            .iter()
            .map(|(name, lut)| (name.clone(), lut.to_vec()))
            .collect();
        let bytes = serde_json::to_vec(&encoded).map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidData, error)
        })?;
        atomic_write(&self.gamma_backup_path(), &bytes)
    }

    pub fn read_gamma_backup(&self) -> Option<BTreeMap<String, GammaLut>> {
        let path = self.gamma_backup_path();
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn!(%error, path = %path.display(), "读取 crash_gamma_backup.json 失败");
                return None;
            }
        };
        match serde_json::from_slice::<BTreeMap<String, Vec<u16>>>(&raw) {
            Ok(snapshot) => {
                let mut decoded = BTreeMap::new();
                for (name, values) in snapshot {
                    if values.len() != GAMMA_LUT_SIZE {
                        warn!(
                            display = %name,
                            actual = values.len(),
                            expected = GAMMA_LUT_SIZE,
                            "Gamma 基线长度非法，忽略损坏屏"
                        );
                        continue;
                    }
                    let lut: GammaLut = match values.try_into() {
                        Ok(lut) => lut,
                        Err(_) => continue,
                    };
                    decoded.insert(name, lut);
                }
                if decoded.is_empty() {
                    warn!("Gamma 备份中没有有效显示器 LUT，拒绝把空快照当成恢复基线");
                    None
                } else {
                    Some(decoded)
                }
            }
            Err(error) => {
                warn!(%error, "crash_gamma_backup.json 无法解析，保留会话等待重试");
                None
            }
        }
    }

    pub fn remove_gamma_backup(&self) -> bool {
        remove_if_exists(&self.gamma_backup_path())
    }

    /// 仅由调用方在硬件与 Gamma 均确认还原成功后调用。
    pub fn write_clean_exit(&self) -> io::Result<()> {
        self.write_clean_exit_for_pid(std::process::id())
    }

    pub fn write_clean_exit_for_pid(&self, pid: u32) -> io::Result<()> {
        let content = format!(
            "clean\npid={pid}\n{}\n",
            Local::now().format("%Y-%m-%d %H:%M:%S")
        );
        atomic_write(&self.clean_exit_path(), content.as_bytes())
    }

    pub fn clean_exit_flag_exists(&self) -> bool {
        self.clean_exit_path().is_file()
    }

    pub fn clean_exit_pid(&self) -> Option<u32> {
        let content = fs::read_to_string(self.clean_exit_path()).ok()?;
        content
            .lines()
            .find_map(|line| line.strip_prefix("pid="))
            .and_then(|pid| pid.trim().parse::<u32>().ok())
    }

    pub fn clean_exit_is_for_pid(&self, pid: u32) -> bool {
        self.clean_exit_pid() == Some(pid)
    }

    pub fn active_session_is_newer_than_clean_exit(&self) -> bool {
        let active = fs::metadata(self.active_session_path())
            .and_then(|metadata| metadata.modified());
        let clean = fs::metadata(self.clean_exit_path())
            .and_then(|metadata| metadata.modified());
        match (active, clean) {
            (Ok(active), Ok(clean)) => active > clean,
            _ => false,
        }
    }

    pub fn remove_clean_exit(&self) -> bool {
        remove_if_exists(&self.clean_exit_path())
    }
}

fn remove_if_exists(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(error) => {
            warn!(%error, path = %path.display(), "清理会话凭证失败");
            false
        }
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("data")
    ));
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(())
}

/// 崩溃自愈后仅清除三类运行时覆盖，保留用户的主题、语言、热键与场景偏好。
pub fn reset_runtime_overrides(config_path: &Path) -> io::Result<()> {
    if !config_path.exists() {
        return Ok(());
    }
    let raw = fs::read_to_string(config_path)?;
    let mut value: serde_json::Value = serde_json::from_str(&raw).map_err(|error| {
        io::Error::new(io::ErrorKind::InvalidData, error)
    })?;
    let Some(object) = value.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "config.json root is not an object",
        ));
    };
    object.insert(
        "brightness".into(),
        serde_json::Value::Null,
    );
    object.insert("warmth".into(), serde_json::Value::from(0));
    object.insert("enhanced_2x".into(), serde_json::Value::Bool(false));
    let bytes = serde_json::to_vec_pretty(&value).map_err(|error| {
        io::Error::new(io::ErrorKind::InvalidData, error)
    })?;
    atomic_write(config_path, &bytes)
}
