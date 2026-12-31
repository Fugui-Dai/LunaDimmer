//! 独立无窗口崩溃守护核心：内核级阻塞等待主进程退出，异常退出时执行末级还原。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use chrono::Local;
use luna_domain::config::default_data_dir;
use luna_session::{
    reset_runtime_overrides, restore_displays_with_identity, restore_gamma_with_retry,
    JournalStore, RestoreTargets,
};
use luna_win32::gamma::GammaController;

fn argument_value(args: &[String], name: &str) -> Option<String> {
    let mut positions = args.iter().enumerate();
    while let Some((_index, value)) = positions.next() {
        if value == name {
            return positions.next().map(|(_, value)| value.clone());
        }
    }
    None
}

fn append_log(data_dir: &Path, message: &str) {
    if fs::create_dir_all(data_dir).is_err() {
        return;
    }
    let path = data_dir.join("crash_guard.log");
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let _ = writeln!(
        file,
        "{} {}",
        Local::now().format("%Y-%m-%d %H:%M:%S"),
        message
    );
    let _ = file.flush();
}

#[cfg(windows)]
fn wait_for_process_exit(pid: u32, data_dir: &Path) -> bool {
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, WaitForSingleObject, INFINITE,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    const STILL_ACTIVE: u32 = 259;
    const ERROR_ACCESS_DENIED_HRESULT: i32 = 0x8007_0005u32 as i32;
    const ERROR_INVALID_PARAMETER_HRESULT: i32 = 0x8007_0057u32 as i32;

    let process = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(handle) => OwnedHandle(handle),
        Err(error) if error.code().0 == ERROR_INVALID_PARAMETER_HRESULT => return true,
        Err(error) if error.code().0 == ERROR_ACCESS_DENIED_HRESULT => {
            append_log(
                data_dir,
                "OpenProcess(PROCESS_SYNCHRONIZE) 被拒（ERROR_ACCESS_DENIED），改用 GetExitCodeProcess 持续确认主进程退出",
            );
            loop {
                match unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                } {
                    Ok(handle) => {
                        let process = OwnedHandle(handle);
                        let mut exit_code = 0u32;
                        if unsafe { GetExitCodeProcess(process.0, &mut exit_code) }.is_err()
                        {
                            append_log(data_dir, "GetExitCodeProcess 无法读取主进程退出码");
                            return false;
                        }
                        if exit_code != STILL_ACTIVE {
                            return true;
                        }
                    }
                    Err(error) if error.code().0 == ERROR_INVALID_PARAMETER_HRESULT => {
                        return true;
                    }
                    Err(error) if error.code().0 == ERROR_ACCESS_DENIED_HRESULT => {}
                    Err(error) => {
                        append_log(
                            data_dir,
                            &format!(
                                "受限查询主进程退出状态失败: {} (GetLastError={:?})",
                                error,
                                unsafe { GetLastError() }
                            ),
                        );
                        return false;
                    }
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
        Err(error) => {
            append_log(
                data_dir,
                &format!("OpenProcess 等待主进程退出失败: {error}"),
            );
            return false;
        }
    };
    let result = unsafe { WaitForSingleObject(process.0, INFINITE) };
    if result == WAIT_OBJECT_0 || result == WAIT_ABANDONED {
        true
    } else {
        append_log(
            data_dir,
            &format!("WaitForSingleObject 等待主进程退出返回异常状态: {:?}", result),
        );
        false
    }
}

#[cfg(not(windows))]
fn wait_for_process_exit(_pid: u32, _data_dir: &Path) -> bool {
    false
}

fn recover_after_crash(data_dir: &Path, monitored_pid: u32) {
    let recovery_gate = luna_win32::system::RecoveryGate::acquire();
    if recovery_gate.is_none() {
        append_log(data_dir, "创建崩溃恢复互斥体失败，继续执行末级还原");
    }
    let store = JournalStore::new(data_dir);
    if store.clean_exit_is_for_pid(monitored_pid)
        && !store.active_session_is_newer_than_clean_exit()
    {
        let owns_active = store
            .read_active()
            .is_some_and(|journal| journal.pid == monitored_pid);
        if owns_active {
            store.remove_active();
            store.remove_gamma_backup();
        }
        store.remove_clean_exit();
        append_log(data_dir, "主进程已确认干净退出，守护进程静默结束");
        return;
    }

    let Some(journal) = store.read_active() else {
        if store.clean_exit_is_for_pid(monitored_pid) {
            store.remove_clean_exit();
        }
        append_log(data_dir, "未发现活动会话凭证，无需还原");
        return;
    };
    if journal.pid != monitored_pid {
        if store.clean_exit_is_for_pid(monitored_pid) {
            store.remove_clean_exit();
        }
        append_log(
            data_dir,
            &format!(
                "活动会话属于 PID {}，不属于被监控 PID {monitored_pid}，拒绝跨会话写入",
                journal.pid
            ),
        );
        return;
    }
    let journal = journal.sanitized();
    let fallback_brightness = journal.primary_initial_brightness();
    let mut restore_targets = RestoreTargets {
        initial_brightness_map: journal.initial_brightness_map,
        initial_brightness_by_device: journal.initial_brightness_by_device,
        display_names: journal.display_names,
    };
    if restore_targets.initial_brightness_map.is_empty()
        && restore_targets.initial_brightness_by_device.is_empty()
    {
        restore_targets
            .initial_brightness_map
            .insert(0, fallback_brightness);
        append_log(data_dir, "会话缺少逐屏映射，按兼容单值基线还原");
    }

    let gamma_controller = GammaController::new();
    if let Some(snapshot) = store.read_gamma_backup() {
        gamma_controller.install_snapshot(snapshot);
    } else if !gamma_controller.install_neutral_snapshot() {
        append_log(
            data_dir,
            "Gamma 备份缺失且当前无可用显示器，无法建立中性安全基线",
        );
    }
    let gamma_ok = restore_gamma_with_retry(&gamma_controller, 2);
    let hardware_ok = restore_displays_with_identity(&restore_targets, 3);
    let config_path = data_dir.join("config.json");
    let config_ok = match reset_runtime_overrides(&config_path) {
        Ok(()) => true,
        Err(error) => {
            append_log(
                data_dir,
                &format!("清空 config.json 运行时覆盖失败: {error}"),
            );
            false
        }
    };

    if hardware_ok && gamma_ok && config_ok {
        if store.clean_exit_is_for_pid(monitored_pid) {
            store.remove_clean_exit();
        }
        store.remove_active();
        store.remove_gamma_backup();
        append_log(
            data_dir,
            &format!(
                "非正常退出自愈完成：硬件 {hardware_ok}，Gamma {gamma_ok}，配置清洗 {config_ok}"
            ),
        );
    } else {
        if store.clean_exit_is_for_pid(monitored_pid) {
            store.remove_clean_exit();
        }
        append_log(
            data_dir,
            &format!(
                "自愈未完全成功并保留快照：硬件 {hardware_ok}，Gamma {gamma_ok}，配置清洗 {config_ok}"
            ),
        );
    }
}

/// 供独立二进制与主程序 `--crash-guard` 自托管模式共用的守护入口。
pub fn run_guard_args(args: &[String]) {
    let data_dir = argument_value(args, "--data-dir")
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    let Some(pid) = argument_value(args, "--pid").and_then(|value| value.parse::<u32>().ok())
    else {
        append_log(&data_dir, "缺少合法 --pid，守护进程退出");
        return;
    };

    if !wait_for_process_exit(pid, &data_dir) {
        append_log(&data_dir, "无法确认主进程退出，拒绝执行破坏性还原");
        return;
    }
    thread::sleep(Duration::from_millis(150));
    recover_after_crash(&data_dir, pid);
}
