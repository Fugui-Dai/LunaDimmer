#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod diagnostics;
mod state;
mod updater;

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

use luna_domain::config::default_data_dir;
use luna_win32::system::spawn_session_shutdown_listener;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Monitor, PhysicalSize, RunEvent, WindowEvent};
use tracing::{error, info, warn};
use tracing_subscriber::fmt::MakeWriter;

use crate::state::{
    emit_action, show_action_window, show_window, toggle_main_window, translate, AppState,
    RestoreCoordinator,
};

static RESTORE_COORDINATOR: OnceLock<Arc<RestoreCoordinator>> = OnceLock::new();
static PANIC_RESTORE_ACTIVE: AtomicBool = AtomicBool::new(false);
const RUNTIME_LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;
const WINDOW_TITLE_STRIP_HEIGHT: i32 = 36;
const MIN_VISIBLE_TITLE_WIDTH: i32 = 96;
const MIN_VISIBLE_TITLE_HEIGHT: i32 = 24;

#[derive(Clone)]
struct RuntimeLogWriter {
    path: PathBuf,
}

struct RuntimeLogHandle {
    path: PathBuf,
}

impl<'a> MakeWriter<'a> for RuntimeLogWriter {
    type Writer = RuntimeLogHandle;

    fn make_writer(&'a self) -> Self::Writer {
        RuntimeLogHandle {
            path: self.path.clone(),
        }
    }
}

fn runtime_log_lock() -> &'static Mutex<()> {
    static LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOG_LOCK.get_or_init(|| Mutex::new(()))
}

fn rolled_log_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

impl Write for RuntimeLogHandle {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let _guard = runtime_log_lock()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let should_rotate = match fs::metadata(&self.path) {
            Ok(metadata) => metadata
                .len()
                .saturating_add(buffer.len() as u64)
                > RUNTIME_LOG_MAX_BYTES,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        if should_rotate {
            let old = rolled_log_path(&self.path);
            match fs::remove_file(&old) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    eprintln!("轮转运行日志前清理旧文件失败: {error}");
                }
            }
            if let Err(error) = fs::rename(&self.path, &old) {
                eprintln!("轮转运行日志失败，继续追加当前日志: {error}");
            }
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(buffer)?;
        file.flush()?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(windows, not(debug_assertions)))]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        window: *mut std::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        message_type: u32,
    ) -> i32;
}

#[cfg(all(windows, not(debug_assertions)))]
fn show_startup_error_dialog(message: &str) {
    use std::os::windows::ffi::OsStrExt;

    let message: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let caption: Vec<u16> = std::ffi::OsStr::new("Luna Dimmer")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            caption.as_ptr(),
            0x0000_0010,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--crash-guard") {
        luna_crash_guard::run_guard_args(&args[1..]);
        return;
    }
    init_tracing();
    if let Err(error) = run_application() {
        let message = format!("Luna Dimmer 启动失败: {error}");
        eprintln!("{message}");
        error!(%error, "Luna Dimmer 启动失败");
        if let Some(coordinator) = RESTORE_COORDINATOR.get() {
            coordinator.restore();
        }
        #[cfg(all(windows, not(debug_assertions)))]
        show_startup_error_dialog(&message);
        std::process::exit(1);
    }
}

fn init_tracing() {
    let log_path = default_data_dir().join("logs").join("luna_runtime.log");
    if let Some(parent) = log_path.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            eprintln!("创建运行日志目录失败: {error}");
        }
    }
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if let Err(error) = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(false)
        .with_writer(RuntimeLogWriter { path: log_path })
        .try_init()
    {
        eprintln!("初始化日志失败: {error}");
    }
}

fn run_application() -> Result<(), String> {
    let silent_start = std::env::args().any(|arg| arg == "--silent");
    let data_dir = default_data_dir();
    let crash_guard_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
    let crash_guard_for_setup = Arc::clone(&crash_guard_slot);
    let data_dir_for_setup = data_dir.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _cwd| {
            if arguments.iter().any(|arg| arg == "--silent") {
                return;
            }
            if let Err(error) = show_window(app, "main") {
                warn!(%error, "已运行实例唤出主面板失败");
            }
            emit_action(app, "instance-activated", false);
        }))
        .setup(move |app| {
            let state = AppState::new(data_dir_for_setup.clone(), false)
                .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            let restore = Arc::new(state.restore_coordinator());
            RESTORE_COORDINATOR
                .set(Arc::clone(&restore))
                .map_err(|_| Box::<dyn std::error::Error>::from("退出还原协调器重复初始化"))?;
            install_panic_restore();

            let guard_child = spawn_crash_guard(&data_dir_for_setup)
                .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            if let Some(ref child) = guard_child {
                state.set_crash_guard_pid(child.id());
            }
            if let Ok(mut slot) = crash_guard_for_setup.lock() {
                *slot = guard_child;
            }

            let handle = app.handle().clone();
            app.manage(state.clone());
            state.clone().start_background(handle.clone());
            setup_tray(&handle)
                .map_err(|error| format!("初始化系统托盘失败: {error}"))?;
            configure_window_handlers(&handle, &state)
                .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            restore_main_window_position(&handle, &state);
            install_console_signal_handler(handle.clone(), Arc::clone(&restore))
                .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            let query_restore_started = Arc::new(AtomicBool::new(false));
            let shutdown_coordinator = Arc::clone(&restore);
            let session_shutdown_guard = spawn_session_shutdown_listener(move |ending| {
                if ending {
                    let _ = shutdown_coordinator.restore();
                } else if !query_restore_started.swap(true, Ordering::SeqCst) {
                    let coordinator = Arc::clone(&shutdown_coordinator);
                    if let Err(error) = std::thread::Builder::new()
                        .name("luna-session-pre-restore".into())
                        .spawn(move || {
                            let _ = coordinator.restore();
                        })
                    {
                        warn!(%error, "启动关机前预还原线程失败，等待 WM_ENDSESSION 同步兜底");
                    }
                }
            })
            .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
            if !app.manage(session_shutdown_guard) {
                return Err(Box::<dyn std::error::Error>::from(
                    "注册 Windows 关机还原监听器失败",
                ));
            }
            if silent_start {
                info!("Luna Dimmer 以静默托盘模式启动 (--silent)");
            } else {
                show_window(&handle, "main")
                    .map_err(|error| Box::<dyn std::error::Error>::from(error))?;
                info!("Luna Dimmer 桌面宿主就绪");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::set_brightness,
            commands::set_warmth,
            commands::set_enhanced_2x,
            commands::set_display_scope,
            commands::reset_to_system_default,
            commands::set_theme,
            commands::set_locale,
            commands::set_stealth,
            commands::set_spotlight,
            commands::save_settings,
            commands::apply_preset,
            commands::preview_preset,
            commands::cancel_preset_preview,
            commands::save_preset,
            commands::reset_preset,
            commands::capture_current,
            commands::import_legacy_v1_config,
            commands::reset_factory_defaults,
            commands::set_hotkey,
            commands::test_hotkey,
            commands::reset_hotkeys,
            commands::check_update,
            commands::download_update,
            commands::cancel_update,
            commands::apply_update_and_restart,
            commands::open_update_download,
            commands::open_external,
            commands::copy_text,
            commands::copy_diagnostics,
            commands::submit_feedback,
            commands::archive_feedback,
            commands::minimize_window,
            commands::close_window,
            commands::toggle_visibility,
            commands::open_settings_window,
            commands::open_settings_dialog,
            commands::hide_window_by_label,
            commands::reveal_main_window
        ])
        .build(tauri::generate_context!())
        .map_err(|error| format!("构建 Tauri 应用失败: {error}"))?;

    app.run(|_app_handle, event| match event {
        RunEvent::ExitRequested { .. } | RunEvent::Exit => {
            restore_global();
        }
        _ => {}
    });
    drop(crash_guard_slot);
    Ok(())
}

fn install_panic_restore() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = catch_unwind(AssertUnwindSafe(|| previous(info)));
        if PANIC_RESTORE_ACTIVE
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            if let Some(coordinator) = RESTORE_COORDINATOR.get() {
                let coordinator = Arc::clone(coordinator);
                let (result_sender, result_receiver) = mpsc::sync_channel(1);
                let spawned = std::thread::Builder::new()
                    .name("luna-panic-cleanup".into())
                    .spawn(move || {
                        let restored = coordinator.restore();
                        let _ = result_sender.send(restored);
                    });
                match spawned {
                    Ok(_) => match result_receiver.recv_timeout(Duration::from_secs(3)) {
                        Ok(restored) => std::process::exit(if restored { 0 } else { 1 }),
                        Err(_) => {
                            warn!("panic 同步还原超时或中断，交给独立崩溃守护接管");
                            std::process::exit(1);
                        }
                    },
                    Err(error) => {
                        warn!(%error, "启动 panic 同步还原线程失败，交给独立崩溃守护接管");
                        std::process::exit(1);
                    }
                }
            }
        }
    }));
}

fn restore_global() {
    if let Some(coordinator) = RESTORE_COORDINATOR.get() {
        coordinator.restore();
    }
}

fn spawn_crash_guard(data_dir: &Path) -> Result<Option<Child>, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("读取当前可执行文件路径失败: {error}"))?;
    let mut command = Command::new(&executable);
    command
        .arg("--crash-guard")
        .arg("--pid")
        .arg(std::process::id().to_string())
        .arg("--data-dir")
        .arg(data_dir)
        .env("PYINSTALLER_RESET_ENVIRONMENT", "1");
    for (key, _) in std::env::vars_os() {
        if let Some(name) = key.to_str() {
            if name == "_MEIPASS2" || name.starts_with("_PYI_") {
                command.env_remove(key);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let child = command
        .spawn()
        .map_err(|error| format!("启动内置崩溃守护失败: {error}"))?;
    info!(pid = child.id(), "已启动单文件内置崩溃守护");
    Ok(Some(child))
}

fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let language = app.state::<AppState>().snapshot().locale;
    let show = MenuItem::with_id(
        app,
        "show",
        translate(&language, "tray_show"),
        true,
        None::<&str>,
    )?;
    let work = MenuItem::with_id(
        app,
        "work",
        translate(&language, "tray_work"),
        true,
        None::<&str>,
    )?;
    let night = MenuItem::with_id(
        app,
        "night",
        translate(&language, "tray_night"),
        true,
        None::<&str>,
    )?;
    let sleep = MenuItem::with_id(
        app,
        "sleep",
        translate(&language, "tray_sleep"),
        true,
        None::<&str>,
    )?;
    let stealth = MenuItem::with_id(
        app,
        "stealth",
        translate(&language, "tray_stealth"),
        true,
        None::<&str>,
    )?;
    let reset = MenuItem::with_id(
        app,
        "reset",
        translate(&language, "tray_reset"),
        true,
        None::<&str>,
    )?;
    let settings = MenuItem::with_id(
        app,
        "settings",
        translate(&language, "tray_settings"),
        true,
        None::<&str>,
    )?;
    let check_update = MenuItem::with_id(
        app,
        "check_update",
        translate(&language, "tray_check_update"),
        true,
        None::<&str>,
    )?;
    let feedback = MenuItem::with_id(
        app,
        "feedback",
        translate(&language, "tray_feedback"),
        true,
        None::<&str>,
    )?;
    let sponsor = MenuItem::with_id(
        app,
        "sponsor",
        translate(&language, "tray_sponsor"),
        true,
        None::<&str>,
    )?;
    let exit = MenuItem::with_id(
        app,
        "exit",
        translate(&language, "tray_exit"),
        true,
        None::<&str>,
    )?;
    let separator_one = PredefinedMenuItem::separator(app)?;
    let separator_two = PredefinedMenuItem::separator(app)?;
    let separator_three = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &separator_one,
            &work,
            &night,
            &sleep,
            &stealth,
            &reset,
            &separator_two,
            &settings,
            &check_update,
            &feedback,
            &sponsor,
            &separator_three,
            &exit,
        ],
    )?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("应用缺少默认托盘图标")?;
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip(translate(&language, "tray_tooltip"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_tray_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Err(error) = toggle_main_window(tray.app_handle()) {
                    warn!(%error, "托盘左键切换主面板失败");
                }
            }
        })
        .build(app)?;
    Ok(())
}

fn handle_tray_menu(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    match id {
        "show" => {
            if let Err(error) = show_window(app, "main") {
                warn!(%error, "托盘打开主面板失败");
            }
        }
        "work" | "night" | "sleep" => {
            if let Err(error) = state.apply_preset_key(id) {
                warn!(%error, id, "托盘应用场景预设失败");
            }
            state.publish(app);
        }
        "stealth" => {
            let active = state.snapshot().stealth_active;
            state.set_stealth(!active);
            state.publish(app);
        }
        "reset" => {
            state.reset_to_system_default();
            state.publish(app);
        }
        "settings" => {
            if let Err(error) = show_window(app, "settings") {
                warn!(%error, "托盘打开设置中心失败");
            }
        }
        "check_update" => {
            if let Err(error) = show_action_window(app, "settings", "check-update") {
                warn!(%error, "托盘打开设置窗口检查更新失败");
            }
        }
        "feedback" => {
            if let Err(error) = show_action_window(app, "settings", "open-feedback") {
                warn!(%error, "托盘打开设置窗口反馈入口失败");
            }
        }
        "sponsor" => {
            if let Err(error) = show_action_window(app, "settings", "open-sponsor") {
                warn!(%error, "托盘打开设置窗口赞赏入口失败");
            }
        }
        "exit" => {
            let restored = state.restore_for_update();
            state.allow_exit();
            app.exit(if restored { 0 } else { 1 });
        }
        _ => warn!(id, "收到未知托盘菜单动作"),
    }
}

fn configure_window_handlers(app: &AppHandle, state: &AppState) -> Result<(), String> {
    for label in ["main", "settings", "hud"] {
        let is_main = label == "main";
        let window = app
            .get_webview_window(label)
            .ok_or_else(|| format!("初始化窗口缺失: {label}"))?;
        let hide_target = window.clone();
        let state = state.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if state.exit_is_allowed() {
                    return;
                }
                api.prevent_close();
                if let Err(error) = hide_target.hide() {
                    warn!(%error, "拦截窗口关闭并隐藏失败");
                }
            }
            WindowEvent::Moved(position) if is_main => {
                state.record_main_window_position([position.x, position.y]);
            }
            _ => {}
        });
    }
    Ok(())
}

fn restore_main_window_position(app: &AppHandle, state: &AppState) {
    let Some(position) = state.remembered_main_window_position() else {
        return;
    };
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let size = window
        .outer_size()
        .unwrap_or_else(|_| PhysicalSize::new(446, 576));
    let monitors = window.available_monitors().unwrap_or_default();
    let visible = !monitors.is_empty()
        && titlebar_is_reachable(position, size, &monitors);
    let target = if visible {
        Some(position)
    } else {
        warn!(?position, "保存的主面板位置不在任何显示器可见标题栏范围内，回退居中");
        let primary = window.primary_monitor().ok().flatten();
        primary
            .as_ref()
            .or_else(|| monitors.first())
            .and_then(|monitor| centered_window_position(monitor, size))
    };
    let Some(target) = target else {
        warn!("无法获取可用显示器或窗口尺寸，跳过应用离屏坐标");
        return;
    };
    if let Err(error) = window.set_position(tauri::PhysicalPosition::new(target[0], target[1])) {
        warn!(%error, "恢复主面板上次位置失败");
    }
}

fn titlebar_is_reachable(
    position: [i32; 2],
    size: PhysicalSize<u32>,
    monitors: &[Monitor],
) -> bool {
    let width = i32::try_from(size.width).unwrap_or(i32::MAX).max(1);
    let height = i32::try_from(size.height).unwrap_or(i32::MAX).max(1);
    let title_height = WINDOW_TITLE_STRIP_HEIGHT.min(height);
    let required_width = MIN_VISIBLE_TITLE_WIDTH.min(width);
    let required_height = MIN_VISIBLE_TITLE_HEIGHT.min(title_height);
    let window_left = position[0];
    let window_top = position[1];
    let window_right = window_left.saturating_add(width);
    let title_bottom = window_top.saturating_add(title_height);
    monitors.iter().any(|monitor| {
        let monitor_left = monitor.position().x;
        let monitor_top = monitor.position().y;
        let monitor_right = monitor_left
            .saturating_add(i32::try_from(monitor.size().width).unwrap_or(i32::MAX));
        let monitor_bottom = monitor_top
            .saturating_add(i32::try_from(monitor.size().height).unwrap_or(i32::MAX));
        let overlap_width = window_right
            .min(monitor_right)
            .saturating_sub(window_left.max(monitor_left));
        let overlap_height = title_bottom
            .min(monitor_bottom)
            .saturating_sub(window_top.max(monitor_top));
        overlap_width >= required_width && overlap_height >= required_height
    })
}

fn centered_window_position(
    monitor: &Monitor,
    size: PhysicalSize<u32>,
) -> Option<[i32; 2]> {
    let monitor_width = i32::try_from(monitor.size().width).ok()?;
    let monitor_height = i32::try_from(monitor.size().height).ok()?;
    let window_width = i32::try_from(size.width).ok()?;
    let window_height = i32::try_from(size.height).ok()?;
    if monitor_width <= 0 || monitor_height <= 0 {
        return None;
    }
    Some([
        monitor
            .position()
            .x
            .saturating_add(monitor_width.saturating_sub(window_width) / 2),
        monitor
            .position()
            .y
            .saturating_add(monitor_height.saturating_sub(window_height) / 2),
    ])
}

fn install_console_signal_handler(
    app: AppHandle,
    coordinator: Arc<RestoreCoordinator>,
) -> Result<(), String> {
    ctrlc::set_handler(move || {
        let restored = coordinator.restore();
        if let Some(state) = app.try_state::<AppState>() {
            state.allow_exit();
        }
        app.exit(if restored { 0 } else { 1 });
    })
    .map_err(|error| format!("注册控制台与关机信号处理器失败: {error}"))
}
