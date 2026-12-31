//! 全局配置模型、边界清洗、原子落盘（.tmp + rename + .bak 自愈）与旧版配置只读导入。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::circadian::{normalize_schedule, CircadianMode, DEFAULT_SLEEP_HOUR, DEFAULT_WAKE_HOUR};
use crate::display_rules::DEFAULT_EXCLUDED_APPS;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScenePreset {
    pub name: String,
    pub icon: String,
    pub brightness: u8,
    pub warmth: u8,
    pub boost_2x: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotkeysConfig {
    pub brightness_up: String,
    pub brightness_down: String,
    pub toggle_sleep: String,
    pub toggle_stealth: String,
    pub toggle_panel: String,
    pub open_settings: String,
    pub toggle_spotlight: String,
    pub panic_restore: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            brightness_up: "Ctrl+Alt+Up".into(),
            brightness_down: "Ctrl+Alt+Down".into(),
            toggle_sleep: "Ctrl+Alt+S".into(),
            toggle_stealth: "Ctrl+Alt+B".into(),
            toggle_panel: "Ctrl+Alt+L".into(),
            open_settings: "Ctrl+Alt+P".into(),
            toggle_spotlight: "Ctrl+Alt+F".into(),
            panic_restore: "Ctrl+Alt+Backspace".into(),
        }
    }
}

pub fn default_scene_presets() -> BTreeMap<String, ScenePreset> {
    let mut map = BTreeMap::new();
    map.insert(
        "work".into(),
        ScenePreset {
            name: "白天办公".into(),
            icon: "☀️".into(),
            brightness: 90,
            warmth: 0,
            boost_2x: false,
        },
    );
    map.insert(
        "night".into(),
        ScenePreset {
            name: "夜间阅读".into(),
            icon: "🌙".into(),
            brightness: 30,
            warmth: 45,
            boost_2x: false,
        },
    );
    map.insert(
        "sleep".into(),
        ScenePreset {
            name: "睡前极暗".into(),
            icon: "🛌".into(),
            brightness: 5,
            warmth: 70,
            boost_2x: true,
        },
    );
    map.insert(
        "noon".into(),
        ScenePreset {
            name: "午间休息".into(),
            icon: "☕".into(),
            brightness: 65,
            warmth: 25,
            boost_2x: false,
        },
    );
    map.insert(
        "custom_1".into(),
        ScenePreset {
            name: "自定义 1".into(),
            icon: "🎨".into(),
            brightness: 50,
            warmth: 35,
            boost_2x: false,
        },
    );
    map.insert(
        "custom_2".into(),
        ScenePreset {
            name: "自定义 2".into(),
            icon: "🌟".into(),
            brightness: 20,
            warmth: 55,
            boost_2x: false,
        },
    );
    map
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// 首次启动为 None：默认继承屏幕当前真实物理亮度，不区分白夜；调节后即刻保存。
    pub brightness: Option<u8>,
    pub warmth: u8,
    pub enhanced_2x: bool,
    pub remember_window_position: bool,
    pub window_pos: Option<[i32; 2]>,
    pub auto_update: bool,
    pub smooth_wake: bool,
    pub theme: String,
    pub language: String,
    pub autostart: bool,
    pub fullscreen_guard: bool,
    pub circadian_enabled: bool,
    pub circadian_override_minutes: u32,
    pub circadian_mode: CircadianMode,
    pub circadian_wake_hour: f64,
    pub circadian_sleep_hour: f64,
    pub eyecare_enabled: bool,
    pub eyecare_interval_minutes: u32,
    pub app_exclusion_enabled: bool,
    pub excluded_apps: Vec<String>,
    pub sync_brightness_mode: String,
    pub hotkeys: HotkeysConfig,
    pub scene_presets: BTreeMap<String, ScenePreset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            brightness: None,
            warmth: 0,
            enhanced_2x: false,
            remember_window_position: true,
            window_pos: None,
            auto_update: true,
            smooth_wake: true,
            theme: "dark".into(),
            language: "zh-CN".into(),
            autostart: false,
            fullscreen_guard: true,
            circadian_enabled: false,
            circadian_override_minutes: 60,
            circadian_mode: CircadianMode::Both,
            circadian_wake_hour: DEFAULT_WAKE_HOUR,
            circadian_sleep_hour: DEFAULT_SLEEP_HOUR,
            eyecare_enabled: false,
            eyecare_interval_minutes: 20,
            app_exclusion_enabled: false,
            excluded_apps: DEFAULT_EXCLUDED_APPS.iter().map(|s| (*s).to_string()).collect(),
            sync_brightness_mode: "direct".into(),
            hotkeys: HotkeysConfig::default(),
            scene_presets: default_scene_presets(),
        }
    }
}

impl AppConfig {
    /// 清洗所有标量与集合边界，确保损坏配置永不阻断启动。
    pub fn sanitize(&mut self) {
        if let Some(b) = self.brightness {
            if b == 0 || b > 100 {
                warn!("配置项 brightness 非法，已回退 None: {}", b);
                self.brightness = None;
            }
        }
        if self.warmth > 100 {
            self.warmth = 0;
        }
        if !matches!(self.theme.as_str(), "dark" | "light" | "liquid_glass") {
            self.theme = "dark".into();
        }
        if !matches!(self.language.as_str(), "zh-CN" | "en-US") {
            self.language = "zh-CN".into();
        }
        if !matches!(self.sync_brightness_mode.as_str(), "direct" | "relative") {
            self.sync_brightness_mode = "direct".into();
        }
        self.circadian_override_minutes = self.circadian_override_minutes.clamp(5, 240);
        self.eyecare_interval_minutes = self.eyecare_interval_minutes.clamp(5, 120);
        let (wake, sleep) = normalize_schedule(self.circadian_wake_hour, self.circadian_sleep_hour);
        self.circadian_wake_hour = wake;
        self.circadian_sleep_hour = sleep;

        let defaults = default_scene_presets();
        for (key, def_preset) in defaults {
            let entry = self.scene_presets.entry(key).or_insert(def_preset);
            entry.brightness = entry.brightness.clamp(1, 100);
            entry.warmth = entry.warmth.min(100);
        }
    }
}

/// 应用数据目录：`%APPDATA%\LunaDimmer`。
pub fn default_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("LunaDimmer")
}

/// 兼容旧版配置路径：`%APPDATA%\LunaDimmer\config.json`（现与当前数据目录一致，仅作只读兼容导入）。
pub fn legacy_v1_config_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("LunaDimmer").join("config.json")
}

/// 原子加载配置（主文件损坏时自动从 `.bak` 自愈）。
pub fn load_config(path: &Path) -> AppConfig {
    let bak = path.with_extension("json.bak");
    for candidate in [path, bak.as_path()] {
        if let Ok(raw) = fs::read_to_string(candidate) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
                cfg.sanitize();
                return cfg;
            }
        }
    }
    AppConfig::default()
}

/// 原子保存配置（先滚动 `.bak`，再写 `.tmp` 并 `fs::rename` 替换）。
pub fn save_config_atomic(path: &Path, config: &AppConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut sanitized = config.clone();
    sanitized.sanitize();

    if path.exists() {
        let bak = path.with_extension("json.bak");
        if let Err(error) = fs::copy(path, &bak) {
            warn!(%error, path = %bak.display(), "滚动配置备份失败");
        }
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&sanitized)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut file = File::create(&tmp)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)?;
    Ok(())
}

/// 从旧版 `%APPDATA%\LunaDimmer\config.json` 只读导入偏好（绝不修改旧版文件）。
pub fn import_legacy_v1_config() -> Option<AppConfig> {
    let legacy = legacy_v1_config_path();
    let raw = fs::read_to_string(legacy).ok()?;
    let mut cfg: AppConfig = serde_json::from_str(&raw).ok()?;
    cfg.sanitize();
    Some(cfg)
}
