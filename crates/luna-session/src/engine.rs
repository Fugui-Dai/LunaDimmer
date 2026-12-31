//! 线程安全异步调光引擎：40ms 按屏合并队列、Gamma 节流与幂等退出还原。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use luna_domain::brightness::compute_levels;
use luna_domain::config::load_config;
use luna_win32::display::{
    enumerate_displays, restore_monitors_brightness_by_identity,
    set_display_brightness, DisplayInfo,
};
use luna_win32::gamma::GammaController;
use serde::{Deserialize, Serialize};
use tracing::{debug, error, warn};

use crate::journal::{reset_runtime_overrides, JournalStore, SessionJournal};

const MAX_DISPLAYS: usize = 64;
const HARDWARE_MIN_INTERVAL: Duration = Duration::from_millis(40);
const GAMMA_MIN_INTERVAL: Duration = Duration::from_millis(40);
const GAMMA_TRAILING_DELAY: Duration = Duration::from_millis(60);
const RESTORE_RETRY_BASE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone)]
pub struct EngineOptions {
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
    pub mock_hardware: bool,
}

impl EngineOptions {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        let config_path = data_dir.join("config.json");
        Self {
            data_dir,
            config_path,
            mock_hardware: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub brightness: u8,
    pub warmth: u8,
    pub enhanced_2x: bool,
    pub hardware_brightness: u8,
    pub overlay_opacity: f32,
    pub initial_brightness: u8,
    pub initial_brightness_map: BTreeMap<usize, u8>,
    pub display_hw_support: BTreeMap<usize, bool>,
    pub display_names: Vec<String>,
    pub recovered_from_unclean_exit: bool,
    pub restore_done: bool,
    pub restore_ok: bool,
}

struct EngineState {
    active: bool,
    brightness: u8,
    warmth: u8,
    enhanced_2x: bool,
    hardware_brightness: u8,
    overlay_opacity: f32,
    initial_brightness: u8,
    initial_brightness_map: BTreeMap<usize, u8>,
    initial_brightness_by_device: BTreeMap<String, u8>,
    display_hw_support: BTreeMap<usize, bool>,
    display_names: Vec<String>,
    recovered_from_unclean_exit: bool,
    restore_done: bool,
    restore_ok: bool,
    gamma_generation: u64,
    applied_warmth: Option<u8>,
}

struct HardwareQueue {
    running: bool,
    pending: HashMap<Option<usize>, u8>,
}

struct GammaSignal {
    running: bool,
    requested_generation: u64,
}

struct Shared {
    options: EngineOptions,
    journal: JournalStore,
    gamma: GammaController,
    state: Mutex<EngineState>,
    hardware_queue: Mutex<HardwareQueue>,
    hardware_condition: Condvar,
    gamma_signal: Mutex<GammaSignal>,
    gamma_condition: Condvar,
    visual_warmth_override: Mutex<Option<u8>>,
    hardware_io_lock: Mutex<()>,
    gamma_io_lock: Mutex<()>,
    restore_gate: Mutex<()>,
    worker_failed: AtomicBool,
}

pub struct BrightnessEngine {
    shared: Arc<Shared>,
    hardware_thread: Mutex<Option<JoinHandle<()>>>,
    gamma_thread: Mutex<Option<JoinHandle<()>>>,
}

impl BrightnessEngine {
    pub fn new(options: EngineOptions) -> Self {
        let recovery_gate = luna_win32::system::RecoveryGate::acquire();
        if recovery_gate.is_none() {
            warn!("创建跨进程恢复互斥体失败，继续以单进程方式初始化会话");
        }
        let journal = JournalStore::new(options.data_dir.clone());
        let gamma = GammaController::new();
        let mut recovered_from_unclean_exit = false;
        let mut restart_session = true;

        if journal.clean_exit_flag_exists() {
            if journal.active_session_is_newer_than_clean_exit() {
                journal.remove_clean_exit();
            } else {
                journal.remove_active();
                journal.remove_gamma_backup();
                journal.remove_clean_exit();
            }
        }

        let stale_session = if options.mock_hardware {
            None
        } else {
            journal.read_active()
        };

        let mut initial_brightness = 100u8;
        let mut initial_brightness_map = BTreeMap::new();
        let mut initial_brightness_by_device = BTreeMap::new();
        let mut display_hw_support = BTreeMap::new();
        let display_names;

        if let Some(stale) = stale_session {
            let stale = stale.sanitized();
            recovered_from_unclean_exit = true;
            initial_brightness = stale.primary_initial_brightness();
            initial_brightness_map = stale.initial_brightness_map.clone();
            initial_brightness_by_device = stale.initial_brightness_by_device.clone();
            display_hw_support = stale.display_hw_support.clone();
            display_names = stale.display_names.clone();

            if let Some(snapshot) = journal.read_gamma_backup() {
                gamma.install_snapshot(snapshot);
            } else if !options.mock_hardware {
                if !gamma.install_neutral_snapshot() {
                    warn!("异常退出时无可用显示器，无法建立中性 Gamma 安全基线");
                }
                let snapshot = gamma.snapshot();
                if !snapshot.is_empty() {
                    if let Err(error) = journal.write_gamma_backup(&snapshot) {
                        warn!(%error, "崩溃自愈时写入 Gamma 基线失败");
                    }
                }
            }

            let restore_targets = RestoreTargets {
                initial_brightness_map: initial_brightness_map.clone(),
                initial_brightness_by_device: initial_brightness_by_device.clone(),
                display_names: display_names.clone(),
            };
            let hardware_ok = options.mock_hardware
                || restore_displays_with_identity(&restore_targets, 2);
            let gamma_ok = options.mock_hardware
                || restore_gamma_with_retry(&gamma, 2);
            if let Err(error) = reset_runtime_overrides(&options.config_path) {
                warn!(%error, "崩溃自愈后清空 config.json 运行时覆盖失败");
            }
            restart_session = hardware_ok && gamma_ok;
            if !restart_session {
                warn!(
                    hardware_ok,
                    gamma_ok,
                    "异常退出自愈未完全成功，继续保留原会话快照供下次接管"
                );
            }
        } else {
            if options.mock_hardware {
                display_names = vec!["Display 1".into(), "Display 2".into()];
                display_hw_support.insert(0, true);
                display_hw_support.insert(1, true);
            } else {
                if gamma.backup_all() {
                    let snapshot = gamma.snapshot();
                    if let Err(error) = journal.write_gamma_backup(&snapshot) {
                        warn!(%error, "首次备份 Gamma 基线写入失败");
                    }
                }
                let displays = enumerate_displays();
                let capture = capture_initial_displays(&displays);
                initial_brightness = capture.initial_brightness;
                initial_brightness_map = capture.initial_brightness_map;
                initial_brightness_by_device = capture.initial_brightness_by_device;
                display_hw_support = capture.display_hw_support;
                display_names = capture.display_names;
            }
        }

        let config = load_config(&options.config_path);
        let (brightness, warmth, enhanced_2x) = if recovered_from_unclean_exit {
            (initial_brightness.clamp(1, 100), 0, false)
        } else {
            (
                config.brightness.unwrap_or(initial_brightness).clamp(1, 100),
                config.warmth.min(100),
                config.enhanced_2x,
            )
        };
        let levels = compute_levels(brightness, enhanced_2x);

        let shared = Arc::new(Shared {
            options: options.clone(),
            journal,
            gamma,
            state: Mutex::new(EngineState {
                active: true,
                brightness,
                warmth,
                enhanced_2x,
                hardware_brightness: levels.hardware_brightness,
                overlay_opacity: levels.overlay_opacity,
                initial_brightness,
                initial_brightness_map,
                initial_brightness_by_device,
                display_hw_support,
                display_names,
                recovered_from_unclean_exit,
                restore_done: false,
                restore_ok: false,
                gamma_generation: if warmth > 0 { 1 } else { 0 },
                applied_warmth: if options.mock_hardware {
                    Some(warmth)
                } else {
                    None
                },
            }),
            hardware_queue: Mutex::new(HardwareQueue {
                running: true,
                pending: HashMap::new(),
            }),
            hardware_condition: Condvar::new(),
            gamma_signal: Mutex::new(GammaSignal {
                running: true,
                requested_generation: if warmth > 0 { 1 } else { 0 },
            }),
            gamma_condition: Condvar::new(),
            visual_warmth_override: Mutex::new(None),
            hardware_io_lock: Mutex::new(()),
            gamma_io_lock: Mutex::new(()),
            restore_gate: Mutex::new(()),
            worker_failed: AtomicBool::new(false),
        });

        if restart_session || !recovered_from_unclean_exit {
            if !options.mock_hardware {
                let snapshot = shared.gamma.snapshot();
                if !snapshot.is_empty() {
                    if let Err(error) = shared.journal.write_gamma_backup(&snapshot) {
                        warn!(%error, "会话启动时刷新 Gamma 备份失败");
                    }
                }
            }
            let journal_payload = build_journal(&shared);
            if let Err(error) = shared.journal.write_active(&journal_payload) {
                warn!(%error, "活动会话快照写入失败");
            }
        }

        let hardware_handle = {
            let worker_shared = Arc::clone(&shared);
            match thread::Builder::new()
                .name("LunaHwBrightnessWorker".into())
                .spawn(move || hardware_worker_loop(worker_shared))
            {
                Ok(handle) => Some(handle),
                Err(error) => {
                    shared.worker_failed.store(true, Ordering::SeqCst);
                    if let Ok(mut queue) = shared.hardware_queue.lock() {
                        queue.running = false;
                        queue.pending.clear();
                    }
                    error!(%error, "启动硬件亮度后台线程失败");
                    None
                }
            }
        };
        let gamma_handle = {
            let worker_shared = Arc::clone(&shared);
            match thread::Builder::new()
                .name("LunaGammaWorker".into())
                .spawn(move || gamma_worker_loop(worker_shared))
            {
                Ok(handle) => Some(handle),
                Err(error) => {
                    shared.worker_failed.store(true, Ordering::SeqCst);
                    if let Ok(mut signal) = shared.gamma_signal.lock() {
                        signal.running = false;
                    }
                    error!(%error, "启动 Gamma 后台线程失败");
                    None
                }
            }
        };

        let engine = Self {
            shared,
            hardware_thread: Mutex::new(hardware_handle),
            gamma_thread: Mutex::new(gamma_handle),
        };
        if !recovered_from_unclean_exit {
            if !engine.shared.options.mock_hardware && config.brightness.is_some() {
                engine.enqueue_hardware(levels.hardware_brightness, None);
            }
            if config.warmth > 0 {
                engine.notify_gamma();
            }
        }
        engine
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        let state = self.lock_state();
        EngineSnapshot {
            brightness: state.brightness,
            warmth: state.warmth,
            enhanced_2x: state.enhanced_2x,
            hardware_brightness: state.hardware_brightness,
            overlay_opacity: state.overlay_opacity,
            initial_brightness: state.initial_brightness,
            initial_brightness_map: state.initial_brightness_map.clone(),
            display_hw_support: state.display_hw_support.clone(),
            display_names: state.display_names.clone(),
            recovered_from_unclean_exit: state.recovered_from_unclean_exit,
            restore_done: state.restore_done,
            restore_ok: state.restore_ok,
        }
    }

    pub fn recovered_from_unclean_exit(&self) -> bool {
        self.lock_state().recovered_from_unclean_exit
    }

    pub fn set_brightness(&self, brightness: u8) -> EngineSnapshot {
        self.set_brightness_for_display(None, brightness, true)
    }

    pub fn set_brightness_for_display(
        &self,
        display: Option<usize>,
        brightness: u8,
        update_global: bool,
    ) -> EngineSnapshot {
        let brightness = brightness.clamp(1, 100);
        let (hardware, overlay) = {
            let mut state = self.lock_state();
            if update_global {
                state.brightness = brightness;
            }
            let levels = compute_levels(brightness, state.enhanced_2x);
            if update_global {
                state.hardware_brightness = levels.hardware_brightness;
                state.overlay_opacity = levels.overlay_opacity;
            }
            (levels.hardware_brightness, levels.overlay_opacity)
        };
        let _ = overlay;
        if !self.shared.options.mock_hardware && self.lock_state().active {
            self.enqueue_hardware(hardware, display);
        }
        self.snapshot()
    }

    pub fn set_enhanced_2x(&self, enabled: bool) -> EngineSnapshot {
        let brightness = {
            let mut state = self.lock_state();
            state.enhanced_2x = enabled;
            state.brightness
        };
        self.set_brightness(brightness)
    }

    pub fn set_warmth(&self, warmth: u8) -> EngineSnapshot {
        let warmth = warmth.min(100);
        {
            let mut state = self.lock_state();
            state.warmth = warmth;
            if self.shared.options.mock_hardware {
                state.applied_warmth = Some(warmth);
            } else if state.active {
                state.gamma_generation = state.gamma_generation.saturating_add(1);
            }
        }
        if !self.shared.options.mock_hardware && self.lock_state().active {
            self.notify_gamma();
        }
        self.snapshot()
    }

    /// 色准应用豁免时仅替换屏幕上的临时 Gamma 输出，不改变引擎状态、配置或会话基线。
    pub fn set_visual_warmth_override(&self, warmth: Option<u8>) -> bool {
        *self
            .shared
            .visual_warmth_override
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = warmth.map(|value| value.min(100));
        if self.shared.options.mock_hardware {
            return true;
        }
        let target = warmth.unwrap_or_else(|| self.lock_state().warmth).min(100);
        let _io = self
            .shared
            .hardware_io_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.shared.gamma.apply_uniform(target, 1.0)
    }

    pub fn apply(
        &self,
        brightness: u8,
        warmth: u8,
        enhanced_2x: bool,
    ) -> EngineSnapshot {
        {
            let mut state = self.lock_state();
            state.enhanced_2x = enhanced_2x;
        }
        let _ = self.set_warmth(warmth);
        self.set_brightness(brightness)
    }

    pub fn refresh_displays(&self) -> Vec<DisplayInfo> {
        if self.shared.options.mock_hardware {
            return Vec::new();
        }
        let displays = enumerate_displays();
        let mut changed = false;
        {
            let mut state = self.lock_state();
            for display in &displays {
                if display.index >= MAX_DISPLAYS {
                    continue;
                }
                if state.display_names.len() <= display.index {
                    state.display_names.resize(
                        display.index + 1,
                        format!("Display {}", display.index + 1),
                    );
                }
                if !display.physical_name.trim().is_empty() {
                    state.display_names[display.index] = display.physical_name.clone();
                }
                if let Some(current) = display.current_brightness {
                    let current = current.clamp(1, 100);
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        state.initial_brightness_map.entry(display.index)
                    {
                        entry.insert(current);
                        changed = true;
                    }
                    if !display.device_name.trim().is_empty()
                        && !state
                            .initial_brightness_by_device
                            .contains_key(&display.device_name)
                    {
                        state
                            .initial_brightness_by_device
                            .insert(display.device_name.clone(), current);
                        changed = true;
                    }
                }
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    state.display_hw_support.entry(display.index)
                {
                    entry.insert(display.supports_brightness);
                    changed = true;
                }
            }
        }

        if self.shared.gamma.backup_missing() {
            changed = true;
        }
        if changed {
            if !self.shared.options.mock_hardware {
                let snapshot = self.shared.gamma.snapshot();
                if !snapshot.is_empty() {
                    if let Err(error) = self.shared.journal.write_gamma_backup(&snapshot) {
                        warn!(%error, "热插拔后写入 Gamma 基线失败");
                    }
                }
            }
            let journal = build_journal(&self.shared);
            if let Err(error) = self.shared.journal.write_active(&journal) {
                warn!(%error, "热插拔后刷新活动会话失败");
            }
        }
        displays
    }

    /// 在遮罩和硬件恢复前优先停用 Gamma 工作线程并写回 LUT 基线。
    pub fn restore_gamma_before_exit(&self) -> bool {
        if self.shared.options.mock_hardware {
            return true;
        }
        if let Ok(mut signal) = self.shared.gamma_signal.lock() {
            signal.running = false;
            self.shared.gamma_condition.notify_all();
        }
        let _io = self
            .shared
            .gamma_io_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        restore_gamma_with_retry(&self.shared.gamma, 2)
    }

    /// 幂等退出还原：Gamma 先同步兜底，再 join 后台线程并重试硬件与 Gamma。
    pub fn restore_on_exit(&self) -> bool {
        let _gate = self
            .shared
            .restore_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let already_succeeded = {
            let state = self.lock_state();
            state.restore_done && state.restore_ok
        };
        if already_succeeded {
            return true;
        }

        {
            let mut state = self.lock_state();
            state.active = false;
        }
        if let Ok(mut queue) = self.shared.hardware_queue.lock() {
            queue.running = false;
            queue.pending.clear();
            self.shared.hardware_condition.notify_all();
        }
        if let Ok(mut signal) = self.shared.gamma_signal.lock() {
            signal.running = false;
            self.shared.gamma_condition.notify_all();
        }
        let mock = self.shared.options.mock_hardware;
        let gamma_first_ok = if mock {
            true
        } else {
            let _io = self
                .shared
                .gamma_io_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            restore_gamma_with_retry(&self.shared.gamma, 2)
        };
        self.join_workers();

        let targets = {
            let state = self.lock_state();
            RestoreTargets {
                initial_brightness_map: state.initial_brightness_map.clone(),
                initial_brightness_by_device: state
                    .initial_brightness_by_device
                    .clone(),
                display_names: state.display_names.clone(),
            }
        };
        let hardware_ok = if mock {
            true
        } else {
            let _io = self
                .shared
                .hardware_io_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            restore_displays_with_identity(&targets, 3)
        };
        let gamma_ok = mock
            || gamma_first_ok
            || {
                let _io = self
                    .shared
                    .gamma_io_lock
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                restore_gamma_with_retry(&self.shared.gamma, 2)
            };
        let all_ok = hardware_ok && gamma_ok;

        if all_ok {
            if let Err(error) = self.shared.journal.write_clean_exit() {
                warn!(%error, "写入 clean_exit.flag 失败，保留会话快照供下次自愈");
            } else {
                self.shared.journal.remove_active();
                self.shared.journal.remove_gamma_backup();
            }
        } else {
            self.shared.journal.remove_clean_exit();
            warn!(
                hardware_ok,
                gamma_ok,
                "退出还原未完全成功，活动会话与 Gamma 基线已保留"
            );
        }

        {
            let mut state = self.lock_state();
            state.restore_done = true;
            state.restore_ok = all_ok;
            state.brightness = state.initial_brightness;
            state.hardware_brightness = state.initial_brightness;
            state.overlay_opacity = 0.0;
            state.warmth = 0;
            state.enhanced_2x = false;
            state.applied_warmth = Some(0);
        }
        all_ok
    }

    fn enqueue_hardware(&self, brightness: u8, display: Option<usize>) -> bool {
        if self.shared.worker_failed.load(Ordering::SeqCst) {
            return false;
        }
        let Ok(mut queue) = self.shared.hardware_queue.lock() else {
            return false;
        };
        if !queue.running {
            return false;
        }
        queue.pending.insert(display, brightness.min(100));
        self.shared.hardware_condition.notify_one();
        true
    }

    fn notify_gamma(&self) {
        let generation = self.lock_state().gamma_generation;
        if let Ok(mut signal) = self.shared.gamma_signal.lock() {
            if signal.running {
                signal.requested_generation =
                    signal.requested_generation.max(generation);
                self.shared.gamma_condition.notify_one();
            }
        }
    }

    fn join_workers(&self) {
        let hardware = self
            .hardware_thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = hardware {
            if handle.join().is_err() {
                warn!("硬件亮度后台线程异常退出");
            }
        }
        let gamma = self
            .gamma_thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = gamma {
            if handle.join().is_err() {
                warn!("Gamma 后台线程异常退出");
            }
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, EngineState> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for BrightnessEngine {
    fn drop(&mut self) {
        let _ = self.restore_on_exit();
    }
}

struct InitialCapture {
    initial_brightness: u8,
    initial_brightness_map: BTreeMap<usize, u8>,
    initial_brightness_by_device: BTreeMap<String, u8>,
    display_hw_support: BTreeMap<usize, bool>,
    display_names: Vec<String>,
}

fn capture_initial_displays(displays: &[DisplayInfo]) -> InitialCapture {
    let mut initial_brightness_map = BTreeMap::new();
    let mut initial_brightness_by_device = BTreeMap::new();
    let mut display_hw_support = BTreeMap::new();
    let mut display_names = Vec::new();
    let mut primary_brightness = None;
    let mut first_brightness = None;
    for display in displays {
        if display.index >= MAX_DISPLAYS {
            continue;
        }
        if display_names.len() <= display.index {
            display_names.resize(
                display.index + 1,
                format!("Display {}", display.index + 1),
            );
        }
        if !display.physical_name.trim().is_empty() {
            display_names[display.index] = display.physical_name.clone();
        }
        display_hw_support.insert(display.index, display.supports_brightness);
        if let Some(current) = display.current_brightness {
            let current = current.clamp(1, 100);
            initial_brightness_map.insert(display.index, current);
            if !display.device_name.trim().is_empty() {
                initial_brightness_by_device
                    .entry(display.device_name.clone())
                    .or_insert(current);
            }
            first_brightness.get_or_insert(current);
            if display.primary {
                primary_brightness = Some(current);
            }
        }
    }
    InitialCapture {
        initial_brightness: primary_brightness
            .or(first_brightness)
            .unwrap_or(100),
        initial_brightness_map,
        initial_brightness_by_device,
        display_hw_support,
        display_names,
    }
}

fn build_journal(shared: &Shared) -> SessionJournal {
    let state = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    SessionJournal {
        version: 1,
        pid: std::process::id(),
        initial_brightness: state.initial_brightness,
        initial_brightness_map: state.initial_brightness_map.clone(),
        initial_brightness_by_device: state.initial_brightness_by_device.clone(),
        display_hw_support: state.display_hw_support.clone(),
        display_names: state.display_names.clone(),
        gamma_backup_path: shared.journal.gamma_backup_reference(),
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    }
}

fn hardware_worker_loop(shared: Arc<Shared>) {
    let mut next_allowed = Instant::now();
    loop {
        let batch = {
            let mut queue = match shared.hardware_queue.lock() {
                Ok(queue) => queue,
                Err(poisoned) => poisoned.into_inner(),
            };
            loop {
                if !queue.running {
                    queue.pending.clear();
                    return;
                }
                let now = Instant::now();
                if !queue.pending.is_empty() && now >= next_allowed {
                    break;
                }
                if queue.pending.is_empty() {
                    queue = match shared
                        .hardware_condition
                        .wait(queue)
                    {
                        Ok(queue) => queue,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                } else {
                    let wait = next_allowed.saturating_duration_since(now);
                    queue = match shared
                        .hardware_condition
                        .wait_timeout(queue, wait)
                    {
                        Ok((queue, _)) => queue,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                }
            }
            std::mem::take(&mut queue.pending)
        };

        let _io = shared
            .hardware_io_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut ordered: Vec<(Option<usize>, u8)> = batch.into_iter().collect();
        ordered.sort_by_key(|(display, _)| display.unwrap_or(usize::MAX));
        for (display, brightness) in ordered {
            if !shared
                .hardware_queue
                .lock()
                .map(|queue| queue.running)
                .unwrap_or(false)
            {
                break;
            }
            if shared.options.mock_hardware {
                continue;
            }
            if let Some(index) = display {
                if !set_display_brightness(index, brightness.min(100)) {
                    debug!(display = index, brightness, "逐屏硬件亮度写入未确认");
                }
            } else {
                let displays = enumerate_displays();
                if displays.is_empty() {
                    if !set_display_brightness(0, brightness.min(100)) {
                        debug!(
                            brightness,
                            "未枚举到显示器，WMI 内屏亮度写入也未确认"
                        );
                    }
                } else {
                    for display_info in displays {
                        if !set_display_brightness(
                            display_info.index,
                            brightness.min(100),
                        ) {
                            debug!(
                                display = display_info.index,
                                brightness,
                                "同步硬件亮度写入未确认"
                            );
                        }
                    }
                }
            }
        }
        drop(_io);
        next_allowed = Instant::now() + HARDWARE_MIN_INTERVAL;
    }
}

fn gamma_worker_loop(shared: Arc<Shared>) {
    let mut applied_generation = 0u64;
    let mut last_write: Option<Instant> = None;
    let mut trailing_deadline: Option<Instant> = None;

    loop {
        let (requested_generation, trailing_due) = {
            let mut signal = match shared.gamma_signal.lock() {
                Ok(signal) => signal,
                Err(poisoned) => poisoned.into_inner(),
            };
            loop {
                if !signal.running {
                    return;
                }
                let now = Instant::now();
                let pending = signal.requested_generation > applied_generation;
                let trailing_due =
                    trailing_deadline.is_some_and(|deadline| now >= deadline);
                if pending || trailing_due {
                    break (signal.requested_generation, trailing_due);
                }
                let wait = trailing_deadline
                    .map(|deadline| deadline.saturating_duration_since(now))
                    .unwrap_or_else(|| Duration::from_secs(3600));
                signal = match shared
                    .gamma_condition
                    .wait_timeout(signal, wait)
                {
                    Ok((signal, _)) => signal,
                    Err(poisoned) => poisoned.into_inner().0,
                };
            }
        };

        if let Some(previous) = last_write {
            let elapsed = previous.elapsed();
            if elapsed < GAMMA_MIN_INTERVAL {
                thread::sleep(GAMMA_MIN_INTERVAL - elapsed);
            }
        }
        if !shared
            .gamma_signal
            .lock()
            .map(|signal| signal.running)
            .unwrap_or(false)
        {
            return;
        }

        let (live_warmth, generation) = {
            let state = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (state.warmth, state.gamma_generation)
        };
        let pending_work = requested_generation > applied_generation;
        let warmth = if shared.options.mock_hardware {
            shared
                .visual_warmth_override
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .unwrap_or(live_warmth)
        } else {
            let _io = shared
                .gamma_io_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !shared
                .gamma_signal
                .lock()
                .map(|signal| signal.running)
                .unwrap_or(false)
            {
                return;
            }
            let live_warmth = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .warmth;
            let warmth = shared
                .visual_warmth_override
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .unwrap_or(live_warmth);
            if !shared.gamma.apply_uniform(warmth, 1.0) {
                warn!(warmth, "Gamma 输出未能确认写入，保留基线并等待下次重试");
            }
            warmth
        };
        applied_generation = applied_generation.max(generation);
        last_write = Some(Instant::now());
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.applied_warmth = Some(warmth);
        drop(state);
        trailing_deadline = if pending_work || !trailing_due {
            Some(Instant::now() + GAMMA_TRAILING_DELAY)
        } else {
            None
        };
    }
}

/// 退出与自愈所需的逐屏恢复身份；旧版仅含索引的快照保持向后兼容。
#[derive(Debug, Clone, Default)]
pub struct RestoreTargets {
    pub initial_brightness_map: BTreeMap<usize, u8>,
    pub initial_brightness_by_device: BTreeMap<String, u8>,
    pub display_names: Vec<String>,
}

/// 3 次退避还原；按设备名优先、旧索引安全回退，成功设备跨轮保留。
pub fn restore_displays_with_identity(
    targets: &RestoreTargets,
    max_attempts: u32,
) -> bool {
    if targets.initial_brightness_map.is_empty()
        && targets.initial_brightness_by_device.is_empty()
    {
        return true;
    }
    let mut succeeded_keys = HashSet::new();
    for attempt in 1..=max_attempts.max(1) {
        let mut succeeded_indices = HashSet::new();
        if restore_monitors_brightness_by_identity(
            &targets.initial_brightness_map,
            &targets.initial_brightness_by_device,
            &targets.display_names,
            &mut succeeded_keys,
            &mut succeeded_indices,
        ) {
            return true;
        }
        if attempt < max_attempts.max(1) {
            thread::sleep(RESTORE_RETRY_BASE * attempt);
        }
    }
    false
}

/// 兼容入口：仅提供索引基线时沿用旧版安全回退语义。
pub fn restore_displays_with_retry(
    targets: &BTreeMap<usize, u8>,
    max_attempts: u32,
) -> bool {
    let targets = RestoreTargets {
        initial_brightness_map: targets.clone(),
        ..Default::default()
    };
    restore_displays_with_identity(&targets, max_attempts)
}

/// Gamma 基线最多重试两次；没有基线时无需写回并按成功处理。
pub fn restore_gamma_with_retry(
    controller: &GammaController,
    max_attempts: u32,
) -> bool {
    if controller.snapshot().is_empty() {
        return true;
    }
    for attempt in 1..=max_attempts.max(1) {
        if controller.restore_system() {
            return true;
        }
        if attempt < max_attempts.max(1) {
            thread::sleep(Duration::from_millis(100));
        }
    }
    false
}
