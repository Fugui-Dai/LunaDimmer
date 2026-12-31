//! 集中式桌面状态：调光引擎、原生遮罩、节律、护眼、豁免、托盘动作与状态广播。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use luna_domain::brightness::compute_synced_brightness;
use luna_domain::circadian::{CircadianMode, CircadianScheduler};
use luna_domain::config::{
    default_scene_presets, load_config, save_config_atomic, AppConfig, HotkeysConfig, ScenePreset,
};
use luna_domain::display_rules::is_app_excluded;
use luna_domain::eyecare::EyeCareGuardian;
use luna_overlay::OverlayController;
use luna_session::{BrightnessEngine, EngineOptions, EngineSnapshot};
use luna_win32::hotkeys::{
    normalize_hotkey_string, parse_hotkey_string, test_hotkey_availability, HotkeyBinding,
    HotkeyListener, SystemEvent, SystemEventWatcher,
};
use luna_win32::system::{
    get_foreground_process_name, get_user_idle_seconds, is_autostart_enabled,
    is_fullscreen_window_active, is_hdr_active_any, set_autostart as apply_autostart,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use tracing::{debug, warn};

use crate::updater::{UpdateSnapshot, Updater};

pub const STATE_EVENT: &str = "luna://state";
pub const ACTION_EVENT: &str = "luna://action";
pub const SYSTEM_EVENT: &str = "luna://system-event";
pub const HUD_EVENT: &str = "luna://hud-notice";

const ACTION_BRIGHTNESS_UP: u32 = 1;
const ACTION_BRIGHTNESS_DOWN: u32 = 2;
const ACTION_TOGGLE_SLEEP: u32 = 3;
const ACTION_TOGGLE_STEALTH: u32 = 4;
const ACTION_TOGGLE_PANEL: u32 = 5;
const ACTION_OPEN_SETTINGS: u32 = 6;
const ACTION_TOGGLE_SPOTLIGHT: u32 = 7;
const ACTION_PANIC_RESTORE: u32 = 8;
const WINDOW_POSITION_SETTLE_DELAY: Duration = Duration::from_millis(320);
const MAX_HOTKEY_ACTIONS: usize = 64;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ActionEventPayload {
    action: String,
    hide_host_on_close: bool,
}

const ZH_CN_JSON: &str = include_str!("../../../packages/luna-i18n/src/locales/zh-CN.json");
const EN_US_JSON: &str = include_str!("../../../packages/luna-i18n/src/locales/en-US.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScenePresetView {
    pub key: String,
    pub name: String,
    pub icon: String,
    pub brightness: u8,
    pub warmth: u8,
    pub boost2x: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenePresetInput {
    pub key: String,
    pub name: String,
    pub icon: String,
    pub brightness: u8,
    pub warmth: u8,
    pub boost2x: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotkeysView {
    pub brightness_up: String,
    pub brightness_down: String,
    pub toggle_sleep: String,
    pub toggle_stealth: String,
    pub toggle_panel: String,
    pub open_settings: String,
    pub toggle_spotlight: String,
    pub panic_restore: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsView {
    pub theme: String,
    pub language: String,
    pub autostart: bool,
    pub remember_window_position: bool,
    pub auto_update: bool,
    pub smooth_wake: bool,
    pub fullscreen_guard: bool,
    pub circadian_enabled: bool,
    pub circadian_mode: String,
    pub circadian_wake_hour: f64,
    pub circadian_sleep_hour: f64,
    pub eyecare_enabled: bool,
    pub eyecare_interval_minutes: u32,
    pub app_exclusion_enabled: bool,
    pub excluded_apps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DisplaySnapshot {
    pub brightness: u8,
    pub warmth: u8,
    #[serde(rename = "enhanced2x")]
    pub enhanced_2x: bool,
    pub theme: String,
    pub locale: String,
    pub display_scope: String,
    pub secondary_display_index: usize,
    pub display_count: usize,
    pub stealth_active: bool,
    pub spotlight_enabled: bool,
    pub hardware_available: bool,
    pub hardware_channel: String,
    pub hdr_active: bool,
    pub fullscreen_exempt: bool,
    pub session_recovered: bool,
    pub previewing_preset: Option<String>,
    pub settings: AppSettingsView,
    pub presets: Vec<ScenePresetView>,
    pub hotkeys: HotkeysView,
    pub update: UpdateSnapshot,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub theme: Option<String>,
    pub language: Option<String>,
    pub autostart: Option<bool>,
    pub remember_window_position: Option<bool>,
    pub auto_update: Option<bool>,
    pub smooth_wake: Option<bool>,
    pub fullscreen_guard: Option<bool>,
    pub circadian_enabled: Option<bool>,
    pub circadian_mode: Option<CircadianMode>,
    pub circadian_wake_hour: Option<f64>,
    pub circadian_sleep_hour: Option<f64>,
    pub eyecare_enabled: Option<bool>,
    pub eyecare_interval_minutes: Option<u32>,
    pub app_exclusion_enabled: Option<bool>,
    pub excluded_apps: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyTestResult {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HudNotice {
    pub title: String,
    pub subtitle: String,
    pub icon: String,
}

#[derive(Debug, Clone)]
struct RuntimeState {
    display_scope: String,
    secondary_display_index: usize,
    stealth_active: bool,
    spotlight_enabled: bool,
    hdr_active: bool,
    fullscreen_active: bool,
    app_exclusion_active: bool,
    previewing_preset: Option<String>,
}

#[derive(Debug, Clone)]
struct PreviewState {
    key: String,
    previous: EngineSnapshot,
}

#[derive(Debug, Clone, Copy)]
struct PendingWindowPosition {
    position: [i32; 2],
    changed_at: Instant,
}

#[derive(Clone)]
pub struct RestoreCoordinator {
    engine: Arc<BrightnessEngine>,
    overlay: Arc<OverlayController>,
    restore_serial: Arc<Mutex<()>>,
}

impl RestoreCoordinator {
    pub fn restore(&self) -> bool {
        let _serial = self
            .restore_serial
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !self.engine.restore_gamma_before_exit() {
            warn!("退出前 Gamma 首次同步还原未成功，硬件还原后将继续重试");
        }
        self.shutdown_overlay_with_timeout();
        let restored = self.engine.restore_on_exit();
        if !restored {
            warn!("退出前显示器还原未完全成功，保留会话供崩溃守护接管");
        }
        restored
    }

    fn shutdown_overlay_with_timeout(&self) {
        const OVERLAY_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1800);
        let _ = self.overlay.set_target_opacity(0.0, false, 0);
        let overlay = Arc::clone(&self.overlay);
        let (finished_sender, finished_receiver) = mpsc::sync_channel(1);
        match thread::Builder::new()
            .name("luna-overlay-shutdown".into())
            .spawn(move || {
                overlay.shutdown();
                let _ = finished_sender.send(());
            }) {
            Ok(_) => match finished_receiver.recv_timeout(OVERLAY_SHUTDOWN_TIMEOUT) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    warn!("遮罩线程关闭超时，继续还原物理亮度与 Gamma");
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    warn!("遮罩关闭线程异常退出，继续还原物理亮度与 Gamma");
                }
            },
            Err(error) => {
                warn!(%error, "启动遮罩关闭线程失败，继续还原物理亮度与 Gamma");
            }
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
    pub engine: Arc<BrightnessEngine>,
    pub overlay: Arc<OverlayController>,
    config: Arc<Mutex<AppConfig>>,
    scheduler: Arc<Mutex<CircadianScheduler>>,
    eyecare: Arc<Mutex<EyeCareGuardian>>,
    runtime: Arc<Mutex<RuntimeState>>,
    pending_window_position: Arc<Mutex<Option<PendingWindowPosition>>>,
    preview: Arc<Mutex<Option<PreviewState>>>,
    updater: Arc<Updater>,
    hotkey_listener: Arc<Mutex<Option<HotkeyListener>>>,
    system_watcher: Arc<Mutex<Option<SystemEventWatcher>>>,
    hotkey_actions: Arc<Mutex<VecDeque<u32>>>,
    system_events: Arc<Mutex<VecDeque<SystemEvent>>>,
    wake_requested: Arc<AtomicBool>,
    allow_exit: Arc<AtomicBool>,
    shutdown_requested: Arc<AtomicBool>,
    crash_guard_pid: Arc<AtomicU32>,
    restore_serial: Arc<Mutex<()>>,
}

impl AppState {
    pub fn new(data_dir: impl Into<PathBuf>, mock_hardware: bool) -> Result<Self, String> {
        let data_dir = data_dir.into();
        let config_path = data_dir.join("config.json");
        let mut config = load_config(&config_path);
        config.sanitize();
        let detected_autostart = is_autostart_enabled();
        if config.autostart != detected_autostart {
            config.autostart = detected_autostart;
            if let Err(error) = save_config_atomic(&config_path, &config) {
                warn!(%error, "同步开机自启状态到配置失败");
            }
        }

        let mut options = EngineOptions::new(data_dir.clone());
        options.mock_hardware = mock_hardware;
        let engine = Arc::new(BrightnessEngine::new(options));
        let wake_requested = Arc::new(AtomicBool::new(false));
        let wake_flag = Arc::clone(&wake_requested);
        let overlay = Arc::new(
            OverlayController::start(move || {
                wake_flag.store(true, Ordering::SeqCst);
            })
            .map_err(|error| format!("启动原生遮罩失败: {error}"))?,
        );
        let initial = engine.snapshot();
        if !overlay.set_target_opacity(initial.overlay_opacity, false, 0) {
            warn!("初始化软件遮罩透明度失败，原生遮罩线程可能已退出");
        }

        let scheduler = CircadianScheduler::new(
            config.circadian_enabled,
            config.circadian_mode,
            config.circadian_wake_hour,
            config.circadian_sleep_hour,
            config.circadian_override_minutes,
        );
        let eyecare = EyeCareGuardian::new(
            config.eyecare_enabled,
            config.eyecare_interval_minutes,
            60.0,
        );
        let state = Self {
            data_dir: data_dir.clone(),
            config_path,
            engine,
            overlay,
            config: Arc::new(Mutex::new(config.clone())),
            scheduler: Arc::new(Mutex::new(scheduler)),
            eyecare: Arc::new(Mutex::new(eyecare)),
            runtime: Arc::new(Mutex::new(RuntimeState {
                display_scope: "sync".into(),
                secondary_display_index: 1,
                stealth_active: false,
                spotlight_enabled: false,
                hdr_active: is_hdr_active_any(),
                fullscreen_active: false,
                app_exclusion_active: false,
                previewing_preset: None,
            })),
            pending_window_position: Arc::new(Mutex::new(None)),
            preview: Arc::new(Mutex::new(None)),
            updater: Arc::new(Updater::new(data_dir)?),
            hotkey_listener: Arc::new(Mutex::new(None)),
            system_watcher: Arc::new(Mutex::new(None)),
            hotkey_actions: Arc::new(Mutex::new(VecDeque::new())),
            system_events: Arc::new(Mutex::new(VecDeque::new())),
            wake_requested,
            allow_exit: Arc::new(AtomicBool::new(false)),
            shutdown_requested: Arc::new(AtomicBool::new(false)),
            crash_guard_pid: Arc::new(AtomicU32::new(0)),
            restore_serial: Arc::new(Mutex::new(())),
        };
        if let Err(error) = state.reinstall_hotkeys(&config.hotkeys) {
            warn!(%error, "启动全局热键失败");
        }
        state.start_system_watcher();
        Ok(state)
    }

    pub fn restore_coordinator(&self) -> RestoreCoordinator {
        RestoreCoordinator {
            engine: Arc::clone(&self.engine),
            overlay: Arc::clone(&self.overlay),
            restore_serial: Arc::clone(&self.restore_serial),
        }
    }

    pub fn allow_exit(&self) {
        self.flush_main_window_position(true);
        self.allow_exit.store(true, Ordering::SeqCst);
        self.set_shutdown_requested();
    }

    pub fn remembered_main_window_position(&self) -> Option<[i32; 2]> {
        let config = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if config.remember_window_position {
            config.window_pos
        } else {
            None
        }
    }

    pub fn record_main_window_position(&self, position: [i32; 2]) {
        if position[0] <= -10_000 || position[1] <= -10_000 {
            return;
        }
        let remember = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remember_window_position;
        if !remember {
            return;
        }
        *self
            .pending_window_position
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(PendingWindowPosition {
            position,
            changed_at: Instant::now(),
        });
    }

    pub fn flush_main_window_position(&self, force: bool) {
        let pending = {
            let mut pending = self
                .pending_window_position
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(current) = *pending else {
                return;
            };
            if !force && current.changed_at.elapsed() < WINDOW_POSITION_SETTLE_DELAY {
                return;
            }
            pending.take()
        };
        let Some(pending) = pending else {
            return;
        };
        let mut config = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !config.remember_window_position || config.window_pos == Some(pending.position) {
            return;
        }
        config.window_pos = Some(pending.position);
        if let Err(error) = save_config_atomic(&self.config_path, &config) {
            warn!(%error, "保存主面板位置失败");
        }
    }

    pub fn set_shutdown_requested(&self) {
        self.shutdown_requested.store(true, Ordering::SeqCst);
    }

    pub fn exit_is_allowed(&self) -> bool {
        self.allow_exit.load(Ordering::SeqCst)
    }

    pub fn set_crash_guard_pid(&self, pid: u32) {
        self.crash_guard_pid.store(pid, Ordering::SeqCst);
    }

    pub fn crash_guard_pid(&self) -> Option<u32> {
        let pid = self.crash_guard_pid.load(Ordering::SeqCst);
        (pid > 0).then_some(pid)
    }

    pub fn snapshot(&self) -> DisplaySnapshot {
        let config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let engine = self.engine.snapshot();
        let display_count = engine
            .display_names
            .len()
            .max(engine.display_hw_support.keys().next_back().map_or(1, |index| index + 1))
            .max(1);
        let hardware_available = engine.display_hw_support.values().any(|supported| *supported);
        let updater = &self.updater;
        DisplaySnapshot {
            brightness: engine.brightness,
            warmth: engine.warmth,
            enhanced_2x: engine.enhanced_2x,
            theme: config.theme.clone(),
            locale: config.language.clone(),
            display_scope: runtime.display_scope.clone(),
            secondary_display_index: runtime.secondary_display_index.min(display_count.saturating_sub(1)),
            display_count,
            stealth_active: runtime.stealth_active,
            spotlight_enabled: runtime.spotlight_enabled,
            hardware_available,
            hardware_channel: if hardware_available { "hardware" } else { "software" }.into(),
            hdr_active: runtime.hdr_active,
            fullscreen_exempt: runtime.fullscreen_active || runtime.app_exclusion_active,
            session_recovered: engine.recovered_from_unclean_exit,
            previewing_preset: runtime.previewing_preset.clone(),
            settings: settings_view(&config),
            presets: preset_views(&config),
            hotkeys: hotkeys_view(&config.hotkeys),
            update: updater.snapshot(),
        }
    }

    pub fn publish(&self, app: &AppHandle) {
        let snapshot = self.snapshot();
        if let Err(error) = app.emit(STATE_EVENT, snapshot) {
            warn!(%error, "广播桌面状态失败");
        }
    }

    pub fn start_background(self, app: AppHandle) {
        let state = self.clone();
        if let Err(error) = thread::Builder::new()
            .name("luna-app-coordinator".into())
            .spawn(move || coordinator_loop(state, app))
        {
            warn!(%error, "启动桌面协调线程失败");
        }
    }

    pub fn set_brightness(&self, value: u8, source: &str) -> DisplaySnapshot {
        let value = value.clamp(1, 100);
        let snapshot = self.engine.snapshot();
        let count = snapshot
            .display_names
            .len()
            .max(snapshot.display_hw_support.keys().next_back().map_or(1, |index| index + 1))
            .max(1);
        let scope = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .display_scope
            .clone();
        let secondary = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .secondary_display_index
            .min(count.saturating_sub(1));
        let config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        if scope == "sync" && config.sync_brightness_mode == "relative" && count > 1 {
            let anchor = snapshot.initial_brightness_map.get(&0).copied().unwrap_or(100) as i32;
            for index in 0..count {
                let initial = snapshot
                    .initial_brightness_map
                    .get(&index)
                    .copied()
                    .unwrap_or(snapshot.initial_brightness as u8) as i32;
                let target = compute_synced_brightness(value as i32, initial - anchor);
                self.engine
                    .set_brightness_for_display(Some(index), target, index == 0);
            }
        } else {
            match scope.as_str() {
                "primary" => {
                    self.engine.set_brightness_for_display(Some(0), value, true);
                }
                "secondary" if secondary > 0 => {
                    self.engine
                        .set_brightness_for_display(Some(secondary), value, true);
                }
                _ => {
                    self.engine.set_brightness(value);
                }
            }
        }
        drop(config);

        let snapshot = self.engine.snapshot();
        self.persist_display_values(&snapshot);
        if source != "system" && source != "circadian" {
            self.notify_manual_adjustment();
        }
        self.refresh_visual_output(false);
        snapshot_view(self)
    }

    pub fn set_warmth(&self, value: u8, source: &str) -> DisplaySnapshot {
        let snapshot = self.engine.set_warmth(value.min(100));
        self.persist_display_values(&snapshot);
        if source != "system" && source != "circadian" {
            self.notify_manual_adjustment();
        }
        self.refresh_visual_output(false);
        snapshot_view(self)
    }

    pub fn set_enhanced_2x(&self, enabled: bool) -> DisplaySnapshot {
        let snapshot = self.engine.set_enhanced_2x(enabled);
        self.persist_display_values(&snapshot);
        self.notify_manual_adjustment();
        self.refresh_visual_output(false);
        snapshot_view(self)
    }

    pub fn set_display_scope(
        &self,
        scope: &str,
        secondary_index: Option<usize>,
    ) -> Result<DisplaySnapshot, String> {
        if !matches!(scope, "sync" | "primary" | "secondary") {
            return Err("未知的多屏作用域".into());
        }
        let count = self.snapshot().display_count;
        if scope == "secondary" && count < 2 {
            return Err("当前没有可选的副屏".into());
        }
        if let Some(index) = secondary_index {
            if index == 0 || index >= count {
                return Err("副屏索引越界".into());
            }
        }
        let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        runtime.display_scope = scope.into();
        if let Some(index) = secondary_index {
            runtime.secondary_display_index = index;
        }
        drop(runtime);
        Ok(snapshot_view(self))
    }

    pub fn reset_to_system_default(&self) -> DisplaySnapshot {
        self.wake_requested.store(false, Ordering::SeqCst);
        self.preview
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .previewing_preset = None;
        let snapshot = self.engine.snapshot();
        self.engine
            .apply(snapshot.initial_brightness, 0, false);
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            runtime.stealth_active = false;
        }
        self.overlay.set_target_opacity(0.0, false, 0);
        let mut config = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        config.brightness = None;
        config.warmth = 0;
        config.enhanced_2x = false;
        if let Err(error) = save_config_atomic(&self.config_path, &config) {
            warn!(%error, "保存恢复原状配置失败");
        }
        drop(config);
        snapshot_view(self)
    }

    pub fn apply_settings(&self, patch: SettingsPatch) -> Result<DisplaySnapshot, String> {
        let old = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let mut candidate = old.clone();
        if let Some(value) = patch.theme {
            candidate.theme = value;
        }
        if let Some(value) = patch.language {
            candidate.language = value;
        }
        if let Some(value) = patch.autostart {
            candidate.autostart = value;
        }
        if let Some(value) = patch.remember_window_position {
            candidate.remember_window_position = value;
        }
        if let Some(value) = patch.auto_update {
            candidate.auto_update = value;
        }
        if let Some(value) = patch.smooth_wake {
            candidate.smooth_wake = value;
        }
        if let Some(value) = patch.fullscreen_guard {
            candidate.fullscreen_guard = value;
        }
        if let Some(value) = patch.circadian_enabled {
            candidate.circadian_enabled = value;
        }
        if let Some(value) = patch.circadian_mode {
            candidate.circadian_mode = value;
        }
        if let Some(value) = patch.circadian_wake_hour {
            candidate.circadian_wake_hour = value;
        }
        if let Some(value) = patch.circadian_sleep_hour {
            candidate.circadian_sleep_hour = value;
        }
        if let Some(value) = patch.eyecare_enabled {
            candidate.eyecare_enabled = value;
        }
        if let Some(value) = patch.eyecare_interval_minutes {
            candidate.eyecare_interval_minutes = value;
        }
        if let Some(value) = patch.app_exclusion_enabled {
            candidate.app_exclusion_enabled = value;
        }
        if let Some(value) = patch.excluded_apps {
            candidate.excluded_apps = value
                .into_iter()
                .map(|item| item.trim().to_ascii_lowercase())
                .filter(|item| !item.is_empty())
                .collect();
        }
        candidate.sanitize();

        let autostart_changed = candidate.autostart != old.autostart;
        if autostart_changed && !apply_autostart(candidate.autostart) {
            return Err("写入 Windows 开机自启注册表失败".into());
        }
        if let Err(error) = save_config_atomic(&self.config_path, &candidate) {
            if autostart_changed {
                if !apply_autostart(old.autostart) {
                    warn!("保存配置失败后回滚开机自启注册表失败");
                }
            }
            return Err(format!("保存配置失败: {error}"));
        }
        *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = candidate.clone();

        let circadian_changed = candidate.circadian_enabled != old.circadian_enabled
            || candidate.circadian_mode != old.circadian_mode
            || candidate.circadian_wake_hour != old.circadian_wake_hour
            || candidate.circadian_sleep_hour != old.circadian_sleep_hour;
        {
            let mut scheduler = self
                .scheduler
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *scheduler = CircadianScheduler::new(
                candidate.circadian_enabled,
                candidate.circadian_mode,
                candidate.circadian_wake_hour,
                candidate.circadian_sleep_hour,
                candidate.circadian_override_minutes,
            );
        }
        if old.circadian_enabled && !candidate.circadian_enabled {
            self.restore_manual_display_state();
        } else if circadian_changed && candidate.circadian_enabled {
            self.apply_circadian(true);
        }

        if old.eyecare_enabled != candidate.eyecare_enabled
            || old.eyecare_interval_minutes != candidate.eyecare_interval_minutes
        {
            let mut guardian = self
                .eyecare
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guardian.set_interval_minutes(candidate.eyecare_interval_minutes);
            guardian.set_enabled(candidate.eyecare_enabled);
        }
        if old.app_exclusion_enabled && !candidate.app_exclusion_enabled {
            let was_excluded = self
                .runtime
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .app_exclusion_active;
            if was_excluded {
                self.set_app_exclusion_active(false);
            }
        }
        Ok(snapshot_view(self))
    }

    pub fn apply_preset_key(&self, key: &str) -> Result<DisplaySnapshot, String> {
        let preset = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .scene_presets
            .get(key)
            .cloned()
            .ok_or_else(|| format!("场景预设不存在: {key}"))?;
        self.cancel_preview_internal();
        let stealth_active = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stealth_active;
        if stealth_active {
            self.set_stealth(false);
        }
        self.engine
            .apply(preset.brightness, preset.warmth, preset.boost_2x);
        self.persist_preset_runtime(&preset);
        self.notify_manual_adjustment();
        self.refresh_visual_output(false);
        Ok(snapshot_view(self))
    }

    pub fn preview_preset(
        &self,
        key: &str,
        draft: &ScenePresetInput,
    ) -> Result<DisplaySnapshot, String> {
        if !valid_preset_key(key) || key != draft.key {
            return Err("预设键无效".into());
        }
        let mut preview = self.preview.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if preview.is_none() {
            *preview = Some(PreviewState {
                key: key.into(),
                previous: self.engine.snapshot(),
            });
        } else if let Some(state) = preview.as_mut() {
            state.key = key.into();
        }
        drop(preview);
        self.engine.apply(
            draft.brightness.clamp(1, 100),
            draft.warmth.min(100),
            draft.boost2x,
        );
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            runtime.previewing_preset = Some(key.into());
        }
        self.refresh_visual_output(false);
        Ok(snapshot_view(self))
    }

    pub fn cancel_preset_preview(&self) -> DisplaySnapshot {
        self.cancel_preview_internal();
        self.refresh_visual_output(false);
        snapshot_view(self)
    }

    fn cancel_preview_internal(&self) {
        let previous = self
            .preview
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            .map(|preview| preview.previous);
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .previewing_preset = None;
        if let Some(snapshot) = previous {
            self.engine
                .apply(snapshot.brightness, snapshot.warmth, snapshot.enhanced_2x);
        }
    }

    pub fn save_preset(
        &self,
        preset: ScenePresetInput,
        apply: bool,
    ) -> Result<DisplaySnapshot, String> {
        if !valid_preset_key(&preset.key) {
            return Err("预设键无效".into());
        }
        let mut candidate = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        candidate.scene_presets.insert(
            preset.key.clone(),
            ScenePreset {
                name: preset.name,
                icon: preset.icon,
                brightness: preset.brightness.clamp(1, 100),
                warmth: preset.warmth.min(100),
                boost_2x: preset.boost2x,
            },
        );
        candidate.sanitize();
        if let Err(error) = save_config_atomic(&self.config_path, &candidate) {
            return Err(format!("保存预设失败: {error}"));
        }
        *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = candidate;
        if apply {
            self.preview
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            self.runtime
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .previewing_preset = None;
            self.engine
                .apply(preset.brightness.clamp(1, 100), preset.warmth.min(100), preset.boost2x);
            if let Some(saved) = self
                .config
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .scene_presets
                .get(&preset.key)
                .cloned()
            {
                self.persist_preset_runtime(&saved);
            }
            self.notify_manual_adjustment();
        } else if self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .previewing_preset
            .is_some()
        {
            self.cancel_preview_internal();
        }
        self.refresh_visual_output(false);
        Ok(snapshot_view(self))
    }

    pub fn reset_preset(&self, key: &str) -> Result<ScenePresetView, String> {
        let default_preset = default_scene_presets()
            .remove(key)
            .ok_or_else(|| "未知预设".to_string())?;
        let mut candidate = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        candidate.scene_presets.insert(key.into(), default_preset);
        if let Err(error) = save_config_atomic(&self.config_path, &candidate) {
            return Err(format!("保存预设失败: {error}"));
        }
        *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = candidate;
        self.config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .scene_presets
            .get(key)
            .map(|preset| preset_view(key, preset))
            .ok_or_else(|| "预设恢复失败".to_string())
    }

    pub fn capture_current(&self, brightness: u8, warmth: u8) {
        let key = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .previewing_preset
            .clone()
            .unwrap_or_else(|| "custom_1".into());
        let mut candidate = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(preset) = candidate.scene_presets.get_mut(&key) {
            preset.brightness = brightness.clamp(1, 100);
            preset.warmth = warmth.min(100);
            if let Err(error) = save_config_atomic(&self.config_path, &candidate) {
                warn!(%error, "捕获当前预设失败");
            } else {
                *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = candidate;
            }
        }
    }

    pub fn import_legacy(&self) -> bool {
        let Some(mut imported) = luna_domain::config::import_legacy_v1_config() else {
            return false;
        };
        imported.sanitize();
        let previous = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Err(error) = save_config_atomic(&self.config_path, &imported) {
            warn!(%error, "导入旧配置写盘失败");
            return false;
        }
        *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = imported.clone();
        if previous.autostart != imported.autostart && !apply_autostart(imported.autostart) {
            warn!("导入旧配置后同步开机自启失败");
        }
        *self.scheduler.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            CircadianScheduler::new(
                imported.circadian_enabled,
                imported.circadian_mode,
                imported.circadian_wake_hour,
                imported.circadian_sleep_hour,
                imported.circadian_override_minutes,
            );
        let mut guardian = self
            .eyecare
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guardian.set_interval_minutes(imported.eyecare_interval_minutes);
        guardian.set_enabled(imported.eyecare_enabled);
        drop(guardian);
        if let Err(error) = self.reinstall_hotkeys(&imported.hotkeys) {
            warn!(%error, "导入旧配置后重装热键失败");
        }
        if previous.circadian_enabled && !imported.circadian_enabled {
            self.restore_manual_display_state();
        } else if imported.circadian_enabled {
            self.apply_circadian(true);
        }
        if previous.app_exclusion_enabled && !imported.app_exclusion_enabled {
            let excluded = self
                .runtime
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .app_exclusion_active;
            if excluded {
                self.set_app_exclusion_active(false);
            }
        }
        true
    }

    pub fn reset_factory_defaults(&self) -> DisplaySnapshot {
        let defaults = AppConfig::default();
        if let Err(error) = save_config_atomic(&self.config_path, &defaults) {
            warn!(%error, "保存恢复出厂配置失败");
        }
        *self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = defaults.clone();
        *self.scheduler.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
            CircadianScheduler::new(
                defaults.circadian_enabled,
                defaults.circadian_mode,
                defaults.circadian_wake_hour,
                defaults.circadian_sleep_hour,
                defaults.circadian_override_minutes,
            );
        {
            let mut guardian = self
                .eyecare
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guardian.set_interval_minutes(defaults.eyecare_interval_minutes);
            guardian.set_enabled(defaults.eyecare_enabled);
        }
        if !apply_autostart(defaults.autostart) {
            warn!("恢复出厂设置后同步开机自启注册表失败");
        }
        if let Err(error) = self.reinstall_hotkeys(&defaults.hotkeys) {
            warn!(%error, "恢复出厂后重装热键失败");
        }
        self.reset_to_system_default()
    }

    pub fn set_hotkey(&self, action: &str, accelerator: &str) -> Result<bool, String> {
        let normalized = normalize_hotkey_string(accelerator).map_err(|error| error.to_string())?;
        let old = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).hotkeys.clone();
        let mut candidate = old.clone();
        let current = hotkey_field(&mut candidate, action)
            .ok_or_else(|| "未知热键动作".to_string())?
            .clone();
        if test_hotkey_availability(&normalized, Some(&current)).is_err() {
            return Ok(false);
        }
        let mut duplicate = false;
        visit_hotkeys(&candidate, |name, value| {
            if name != action && value.eq_ignore_ascii_case(&normalized) {
                duplicate = true;
            }
        });
        if duplicate {
            return Ok(false);
        }
        if let Some(field) = hotkey_field(&mut candidate, action) {
            *field = normalized;
        }
        if let Err(error) = self.reinstall_hotkeys(&candidate) {
            if let Err(rollback_error) = self.reinstall_hotkeys(&old) {
                warn!(%rollback_error, "热键注册失败后回滚原热键也失败");
            }
            return Err(error);
        }
        let mut next_config = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        next_config.hotkeys = candidate;
        if let Err(error) = save_config_atomic(&self.config_path, &next_config) {
            if let Err(rollback_error) = self.reinstall_hotkeys(&old) {
                warn!(%rollback_error, "配置写入失败后回滚热键失败");
            }
            return Err(format!("保存热键失败: {error}"));
        }
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = next_config;
        Ok(true)
    }

    pub fn test_hotkey(
        &self,
        accelerator: &str,
        current: Option<&str>,
    ) -> HotkeyTestResult {
        let normalized = match normalize_hotkey_string(accelerator) {
            Ok(value) => value,
            Err(error) => {
                return HotkeyTestResult {
                    available: false,
                    code: None,
                    message: Some(error.to_string()),
                };
            }
        };
        if parse_hotkey_string(&normalized).is_err() {
            return HotkeyTestResult {
                available: false,
                code: None,
                message: Some("快捷键格式无效".into()),
            };
        }
        match test_hotkey_availability(&normalized, current) {
            Ok(()) => HotkeyTestResult {
                available: true,
                code: None,
                message: None,
            },
            Err(error) => HotkeyTestResult {
                available: false,
                code: match &error {
                    luna_win32::hotkeys::HotkeyError::Platform(code) => Some(*code),
                    luna_win32::hotkeys::HotkeyError::AlreadyRegistered => Some(1409),
                    _ => None,
                },
                message: Some(error.to_string()),
            },
        }
    }

    pub fn reset_hotkeys(&self) -> Result<(), String> {
        let old = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .hotkeys
            .clone();
        let defaults = HotkeysConfig::default();
        self.reinstall_hotkeys(&defaults)?;
        let mut candidate = self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        candidate.hotkeys = defaults;
        if let Err(error) = save_config_atomic(&self.config_path, &candidate) {
            if let Err(rollback_error) = self.reinstall_hotkeys(&old) {
                warn!(%rollback_error, "保存默认热键失败后回滚热键失败");
            }
            return Err(format!("保存默认热键失败: {error}"));
        }
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = candidate;
        Ok(())
    }

    pub fn set_stealth(&self, enabled: bool) -> DisplaySnapshot {
        let already = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stealth_active;
        if already == enabled {
            return snapshot_view(self);
        }
        self.wake_requested.store(false, Ordering::SeqCst);
        if enabled {
            if self.overlay.trigger_stealth() {
                let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                runtime.stealth_active = true;
            } else {
                warn!("进入黑屏挂机失败：原生遮罩线程不可用");
            }
        } else {
            {
                let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                runtime.stealth_active = false;
            }
            let target = self.overlay_target_opacity();
            let smooth = self
                .config
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .smooth_wake;
            if !self.overlay.wake_up_bezier(target, smooth) {
                warn!("退出黑屏挂机失败：原生遮罩线程不可用");
            }
        }
        snapshot_view(self)
    }

    pub fn set_spotlight(&self, enabled: bool) -> DisplaySnapshot {
        self.runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .spotlight_enabled = enabled;
        self.overlay.set_spotlight(enabled);
        snapshot_view(self)
    }

    pub fn updater(&self) -> Arc<Updater> {
        Arc::clone(&self.updater)
    }

    pub fn restore_for_update(&self) -> bool {
        self.request_exit()
    }

    pub fn request_exit(&self) -> bool {
        self.restore_coordinator().restore()
    }

    pub fn diagnostic_context(&self) -> crate::diagnostics::DiagnosticContext {
        let snapshot = self.snapshot();
        let config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::diagnostics::DiagnosticContext {
            screen_count: snapshot.display_count,
            hardware_channel: if snapshot.hardware_available {
                "hardware"
            } else {
                "software"
            },
            brightness: snapshot.brightness,
            warmth: snapshot.warmth,
            enhanced_2x: snapshot.enhanced_2x,
            circadian_enabled: config.circadian_enabled,
            eyecare_enabled: config.eyecare_enabled,
            registered_hotkeys: hotkey_values(&config.hotkeys)
                .into_iter()
                .filter(|value| !value.is_empty())
                .count(),
            hdr_active: snapshot.hdr_active,
        }
    }

    fn persist_display_values(&self, snapshot: &EngineSnapshot) {
        let mut config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        config.brightness = Some(snapshot.brightness);
        config.warmth = snapshot.warmth;
        config.enhanced_2x = snapshot.enhanced_2x;
        if let Err(error) = save_config_atomic(&self.config_path, &config) {
            warn!(%error, "保存调光状态失败");
        }
    }

    fn persist_preset_runtime(&self, preset: &ScenePreset) {
        let mut config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        config.brightness = Some(preset.brightness.clamp(1, 100));
        config.warmth = preset.warmth.min(100);
        config.enhanced_2x = preset.boost_2x;
        if let Err(error) = save_config_atomic(&self.config_path, &config) {
            warn!(%error, "保存场景运行值失败");
        }
    }

    fn notify_manual_adjustment(&self) {
        self.scheduler
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .notify_manual_adjustment();
    }

    fn restore_manual_display_state(&self) {
        let config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let current = self.engine.snapshot();
        let brightness = config
            .brightness
            .unwrap_or(current.initial_brightness)
            .clamp(1, 100);
        self.engine
            .apply(brightness, config.warmth.min(100), config.enhanced_2x);
        self.refresh_visual_output(false);
    }

    fn apply_circadian(&self, force: bool) {
        let runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if runtime.stealth_active
            || runtime.app_exclusion_active
            || runtime.previewing_preset.is_some()
        {
            return;
        }
        let current = self.engine.snapshot();
        let target = self
            .scheduler
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .poll(current.brightness, current.warmth, force);
        let Some(target) = target else {
            return;
        };
        let mode = self
            .scheduler
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .mode;
        match mode {
            CircadianMode::WarmthOnly => {
                self.engine.set_warmth(target.warmth);
            }
            CircadianMode::Both => {
                self.engine
                    .apply(target.brightness, target.warmth, target.enhanced_2x);
            }
        }
        self.refresh_visual_output(false);
    }

    fn refresh_system_flags(&self, query_fullscreen: bool) {
        let hdr = is_hdr_active_any();
        let config = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let stealth = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stealth_active;
        let idle_seconds = get_user_idle_seconds();
        let previous_fullscreen = self
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .fullscreen_active;
        let fullscreen = if query_fullscreen {
            config.fullscreen_guard
                && !stealth
                && idle_seconds < 30.0
                && is_fullscreen_window_active()
        } else {
            previous_fullscreen
        };
        let process = if config.app_exclusion_enabled && !stealth {
            get_foreground_process_name()
        } else {
            None
        };
        let excluded = config.app_exclusion_enabled
            && !stealth
            && is_app_excluded(process.as_deref(), &config.excluded_apps);
        let (fullscreen_changed, exclusion_changed) = {
            let mut runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let fullscreen_changed = runtime.fullscreen_active != fullscreen;
            let exclusion_changed = runtime.app_exclusion_active != excluded;
            runtime.hdr_active = hdr;
            runtime.fullscreen_active = fullscreen;
            runtime.app_exclusion_active = excluded;
            (fullscreen_changed, exclusion_changed)
        };
        if exclusion_changed {
            self.set_app_exclusion_active(excluded);
        } else if fullscreen_changed {
            self.refresh_visual_output(false);
        }
    }

    fn set_app_exclusion_active(&self, active: bool) {
        if active {
            self.engine.set_visual_warmth_override(Some(0));
        } else {
            self.engine.set_visual_warmth_override(None);
        }
        self.refresh_visual_output(false);
    }

    fn overlay_target_opacity(&self) -> f32 {
        let runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if runtime.stealth_active || runtime.fullscreen_active || runtime.app_exclusion_active {
            0.0
        } else {
            self.engine.snapshot().overlay_opacity
        }
    }

    fn refresh_visual_output(&self, animate: bool) {
        let runtime = self.runtime.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if runtime.stealth_active {
            return;
        }
        let target = if runtime.fullscreen_active || runtime.app_exclusion_active {
            0.0
        } else {
            self.engine.snapshot().overlay_opacity
        };
        drop(runtime);
        self.overlay.set_target_opacity(target, animate, 0);
    }

    fn reinstall_hotkeys(&self, config: &HotkeysConfig) -> Result<(), String> {
        let old = self.config.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).hotkeys.clone();
        let old_bindings = build_bindings(&old);
        let new_bindings = build_bindings(config);
        {
            let mut listener = self
                .hotkey_listener
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(mut current) = listener.take() {
                current.stop();
            }
        }
        let queue = Arc::clone(&self.hotkey_actions);
        match HotkeyListener::start(new_bindings, move |action| {
            enqueue_hotkey_action(&queue, action);
        }) {
            Ok(listener) => {
                *self
                    .hotkey_listener
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(listener);
                Ok(())
            }
            Err(error) => {
                let queue = Arc::clone(&self.hotkey_actions);
                match HotkeyListener::start(old_bindings, move |action| {
                    enqueue_hotkey_action(&queue, action);
                }) {
                    Ok(restored) => {
                        *self
                            .hotkey_listener
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(restored);
                    }
                    Err(rollback) => {
                        warn!(%rollback, "回滚原热键注册失败");
                    }
                }
                Err(error.to_string())
            }
        }
    }

    fn start_system_watcher(&self) {
        let queue = Arc::clone(&self.system_events);
        match SystemEventWatcher::start(move |event| {
            queue
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push_back(event);
        }) {
            Ok(watcher) => {
                *self
                    .system_watcher
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(watcher);
            }
            Err(error) => warn!(%error, "启动电源与显示拓扑监听失败"),
        }
    }
}

pub fn show_window(app: &AppHandle, label: &str) -> Result<(), String> {
    let started = Instant::now();
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| format!("窗口不存在: {label}"))?;
    window
        .show()
        .map_err(|error| format!("显示窗口失败: {error}"))?;
    if let Err(error) = window.unminimize() {
        warn!(%error, label, "取消窗口最小化失败");
    }
    if let Err(error) = window.set_focus() {
        warn!(%error, label, "聚焦窗口失败");
    }
    debug!(
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        label,
        "预热窗口已唤出"
    );
    Ok(())
}

pub fn hide_window(app: &AppHandle, label: &str) -> Result<(), String> {
    app.get_webview_window(label)
        .ok_or_else(|| format!("窗口不存在: {label}"))?
        .hide()
        .map_err(|error| format!("隐藏窗口失败: {error}"))
}

pub fn toggle_main_window(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主面板窗口不存在".to_string())?;
    let visible = window
        .is_visible()
        .map_err(|error| format!("读取主面板可见状态失败: {error}"))?;
    if visible {
        hide_window(app, "main")
    } else {
        show_window(app, "main")
    }
}

pub fn emit_action(app: &AppHandle, action: &str, hide_host_on_close: bool) {
    let payload = ActionEventPayload {
        action: action.to_string(),
        hide_host_on_close,
    };
    if let Err(error) = app.emit(ACTION_EVENT, payload) {
        warn!(%error, action, "发送桌面动作事件失败");
    }
}

pub fn show_action_window(app: &AppHandle, label: &str, action: &str) -> Result<(), String> {
    let was_visible = app
        .get_webview_window(label)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    show_window(app, label)?;
    emit_action(app, action, !was_visible);
    Ok(())
}

fn enqueue_hotkey_action(queue: &Mutex<VecDeque<u32>>, action: u32) {
    let mut queue = queue
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if queue.len() >= MAX_HOTKEY_ACTIONS {
        queue.pop_front();
    }
    queue.push_back(action);
}

fn coordinator_loop(state: AppState, app: AppHandle) {
    let mut ticks = 0u64;
    let mut last_snapshot = String::new();
    while !state.shutdown_requested.load(Ordering::SeqCst) {
        if state.wake_requested.swap(false, Ordering::SeqCst) {
            state.set_stealth(false);
        }
        process_hotkey_actions(&state, &app);
        process_system_events(&state, &app);
        state.flush_main_window_position(false);
        state.refresh_system_flags(ticks % 4 == 0);
        state.apply_circadian(false);
        if ticks % 3 == 0 {
            tick_eyecare(&state, &app);
        }
        let snapshot = state.snapshot();
        match serde_json::to_string(&snapshot) {
            Ok(encoded) if encoded != last_snapshot => {
                if let Err(error) = app.emit(STATE_EVENT, snapshot) {
                    warn!(%error, "广播协调状态失败");
                } else {
                    last_snapshot = encoded;
                }
            }
            Ok(_) => {}
            Err(error) => warn!(%error, "序列化桌面状态失败"),
        }
        ticks = ticks.wrapping_add(1);
        thread::sleep(Duration::from_millis(160));
    }
}

fn process_hotkey_actions(state: &AppState, app: &AppHandle) {
    let actions: Vec<u32> = {
        let mut queue = state
            .hotkey_actions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.drain(..).collect()
    };
    for action in actions {
        match action {
            ACTION_BRIGHTNESS_UP => {
                let value = state.engine.snapshot().brightness.saturating_add(5).min(100);
                state.set_brightness(value, "manual");
            }
            ACTION_BRIGHTNESS_DOWN => {
                let value = state.engine.snapshot().brightness.saturating_sub(5).max(1);
                state.set_brightness(value, "manual");
            }
            ACTION_TOGGLE_SLEEP => {
                if let Err(error) = state.apply_preset_key("sleep") {
                    warn!(%error, "热键应用助眠预设失败");
                }
            }
            ACTION_TOGGLE_STEALTH => {
                let current = state
                    .runtime
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .stealth_active;
                state.set_stealth(!current);
            }
            ACTION_TOGGLE_PANEL => {
                if let Err(error) = toggle_main_window(app) {
                    warn!(%error, "热键切换主面板失败");
                }
            }
            ACTION_OPEN_SETTINGS => {
                if let Err(error) = show_window(app, "settings") {
                    warn!(%error, "热键打开设置中心失败");
                }
            }
            ACTION_TOGGLE_SPOTLIGHT => {
                let current = state
                    .runtime
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .spotlight_enabled;
                state.set_spotlight(!current);
            }
            ACTION_PANIC_RESTORE => {
                state.reset_to_system_default();
                if let Err(error) = show_window(app, "main") {
                    warn!(%error, "紧急恢复后打开主面板失败");
                }
            }
            _ => warn!(action, "收到未知热键动作编号"),
        }
    }
}

fn process_system_events(state: &AppState, app: &AppHandle) {
    let events: Vec<SystemEvent> = {
        let mut queue = state
            .system_events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.drain(..).collect()
    };
    for event in events {
        match event {
            SystemEvent::DisplayChanged => {
                state.engine.refresh_displays();
                state.overlay.refresh_virtual_geometry();
                if let Err(error) = app.emit(
                    SYSTEM_EVENT,
                    serde_json::json!({ "kind": "display_changed" }),
                ) {
                    warn!(%error, "广播显示拓扑变化失败");
                }
                state.refresh_visual_output(false);
            }
            SystemEvent::PowerResumed => {
                state.engine.refresh_displays();
                state.overlay.refresh_virtual_geometry();
                if let Err(error) = app.emit(
                    SYSTEM_EVENT,
                    serde_json::json!({ "kind": "power_resumed" }),
                ) {
                    warn!(%error, "广播电源恢复事件失败");
                }
                state.refresh_visual_output(false);
            }
        }
    }
}

fn tick_eyecare(state: &AppState, app: &AppHandle) {
    let stealth = state
        .runtime
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .stealth_active;
    let idle = get_user_idle_seconds();
    let fullscreen = if !stealth && idle < 30.0 {
        is_fullscreen_window_active()
    } else {
        false
    };
    let reminded = state
        .eyecare
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .tick(idle, fullscreen, stealth);
    let Some(minutes) = reminded else {
        return;
    };
    let language = state
        .config
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .language
        .clone();
    let notice = HudNotice {
        title: translate(&language, "hud_eyecare_title"),
        subtitle: translate(&language, "hud_eyecare_sub").replace("{mins}", &minutes.to_string()),
        icon: "👁️".into(),
    };
    if let Err(error) = app.emit(HUD_EVENT, notice) {
        warn!(%error, "广播护眼提醒失败");
    }
    if let Err(error) = show_window(app, "hud") {
        warn!(%error, "显示护眼 HUD 失败");
    }
}

fn settings_view(config: &AppConfig) -> AppSettingsView {
    AppSettingsView {
        theme: config.theme.clone(),
        language: config.language.clone(),
        autostart: config.autostart,
        remember_window_position: config.remember_window_position,
        auto_update: config.auto_update,
        smooth_wake: config.smooth_wake,
        fullscreen_guard: config.fullscreen_guard,
        circadian_enabled: config.circadian_enabled,
        circadian_mode: match config.circadian_mode {
            CircadianMode::Both => "both",
            CircadianMode::WarmthOnly => "warmth_only",
        }
        .into(),
        circadian_wake_hour: config.circadian_wake_hour,
        circadian_sleep_hour: config.circadian_sleep_hour,
        eyecare_enabled: config.eyecare_enabled,
        eyecare_interval_minutes: config.eyecare_interval_minutes,
        app_exclusion_enabled: config.app_exclusion_enabled,
        excluded_apps: config.excluded_apps.clone(),
    }
}

fn preset_view(key: &str, preset: &ScenePreset) -> ScenePresetView {
    ScenePresetView {
        key: key.into(),
        name: preset.name.clone(),
        icon: preset.icon.clone(),
        brightness: preset.brightness.clamp(1, 100),
        warmth: preset.warmth.min(100),
        boost2x: preset.boost_2x,
    }
}

fn preset_views(config: &AppConfig) -> Vec<ScenePresetView> {
    ["work", "night", "sleep", "noon", "custom_1", "custom_2"]
        .into_iter()
        .filter_map(|key| {
            config
                .scene_presets
                .get(key)
                .map(|preset| preset_view(key, preset))
        })
        .collect()
}

fn hotkeys_view(config: &HotkeysConfig) -> HotkeysView {
    HotkeysView {
        brightness_up: config.brightness_up.clone(),
        brightness_down: config.brightness_down.clone(),
        toggle_sleep: config.toggle_sleep.clone(),
        toggle_stealth: config.toggle_stealth.clone(),
        toggle_panel: config.toggle_panel.clone(),
        open_settings: config.open_settings.clone(),
        toggle_spotlight: config.toggle_spotlight.clone(),
        panic_restore: config.panic_restore.clone(),
    }
}

fn hotkey_values(config: &HotkeysConfig) -> [&str; 8] {
    [
        &config.brightness_up,
        &config.brightness_down,
        &config.toggle_sleep,
        &config.toggle_stealth,
        &config.toggle_panel,
        &config.open_settings,
        &config.toggle_spotlight,
        &config.panic_restore,
    ]
}

fn build_bindings(config: &HotkeysConfig) -> Vec<HotkeyBinding> {
    let entries = [
        (ACTION_BRIGHTNESS_UP, &config.brightness_up),
        (ACTION_BRIGHTNESS_DOWN, &config.brightness_down),
        (ACTION_TOGGLE_SLEEP, &config.toggle_sleep),
        (ACTION_TOGGLE_STEALTH, &config.toggle_stealth),
        (ACTION_TOGGLE_PANEL, &config.toggle_panel),
        (ACTION_OPEN_SETTINGS, &config.open_settings),
        (ACTION_TOGGLE_SPOTLIGHT, &config.toggle_spotlight),
        (ACTION_PANIC_RESTORE, &config.panic_restore),
    ];
    entries
        .into_iter()
        .filter(|(_, accelerator)| !accelerator.trim().is_empty())
        .map(|(action_id, accelerator)| HotkeyBinding {
            action_id,
            accelerator: accelerator.clone(),
        })
        .collect()
}

fn hotkey_field<'a>(config: &'a mut HotkeysConfig, action: &str) -> Option<&'a mut String> {
    match action {
        "brightness_up" => Some(&mut config.brightness_up),
        "brightness_down" => Some(&mut config.brightness_down),
        "toggle_sleep" => Some(&mut config.toggle_sleep),
        "toggle_stealth" => Some(&mut config.toggle_stealth),
        "toggle_panel" => Some(&mut config.toggle_panel),
        "open_settings" => Some(&mut config.open_settings),
        "toggle_spotlight" => Some(&mut config.toggle_spotlight),
        "panic_restore" => Some(&mut config.panic_restore),
        _ => None,
    }
}

fn visit_hotkeys(config: &HotkeysConfig, mut visitor: impl FnMut(&str, &str)) {
    let fields = [
        ("brightness_up", config.brightness_up.as_str()),
        ("brightness_down", config.brightness_down.as_str()),
        ("toggle_sleep", config.toggle_sleep.as_str()),
        ("toggle_stealth", config.toggle_stealth.as_str()),
        ("toggle_panel", config.toggle_panel.as_str()),
        ("open_settings", config.open_settings.as_str()),
        ("toggle_spotlight", config.toggle_spotlight.as_str()),
        ("panic_restore", config.panic_restore.as_str()),
    ];
    for (name, value) in fields {
        visitor(name, value);
    }
}

fn snapshot_view(state: &AppState) -> DisplaySnapshot {
    state.snapshot()
}

fn valid_preset_key(key: &str) -> bool {
    matches!(key, "work" | "night" | "sleep" | "noon" | "custom_1" | "custom_2")
}

fn translation_table(language: &str) -> &'static Value {
    static ZH: OnceLock<Value> = OnceLock::new();
    static EN: OnceLock<Value> = OnceLock::new();
    if language == "en-US" {
        EN.get_or_init(|| serde_json::from_str(EN_US_JSON).unwrap_or(Value::Null))
    } else {
        ZH.get_or_init(|| serde_json::from_str(ZH_CN_JSON).unwrap_or(Value::Null))
    }
}

pub fn translate(language: &str, key: &str) -> String {
    translation_table(language)
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(key)
        .to_string()
}

