//! 系统环境感知：HDR、全屏前台进程、键鼠空闲、开机自启、DWM 与单实例互斥。

#[cfg(windows)]
mod native {
    use std::collections::HashMap;
    use std::ffi::{c_void, OsStr};
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::path::Path;
    use std::sync::{mpsc, Arc, Mutex, OnceLock};
    use std::thread::{self, JoinHandle};

    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_PATH_INFO, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, SetLastError, BOOL, ERROR_ALREADY_EXISTS,
        ERROR_CLASS_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER,
        ERROR_SUCCESS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DWMWCP_ROUND,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::{GetTickCount, OSVERSIONINFOW};
    use windows::Win32::System::Threading::{
        CreateMutexW, GetCurrentProcessId, OpenProcess, ReleaseMutex, WaitForSingleObject,
        INFINITE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClassNameW,
        GetForegroundWindow, GetMessageW, GetShellWindow, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, PostQuitMessage,
        RegisterClassExW, TranslateMessage, HMENU, MSG, WINDOW_EX_STYLE,
        WM_APP, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSEXW, WNDCLASS_STYLES, WS_POPUP,
    };
    use windows::Wdk::System::SystemServices::RtlGetVersion;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const AUTOSTART_VALUE: &str = "LunaDimmer";
    const SINGLE_INSTANCE_NAME: &str = r"Global\LunaDimmer_SingleInstance";
    const RECOVERY_GATE_NAME: &str = r"Local\LunaDimmer_RecoveryGate";
    const SHUTDOWN_WINDOW_CLASS: PCWSTR = w!("LunaDimmer.SessionShutdown");
    const SHUTDOWN_STOP_MESSAGE: u32 = WM_APP + 2;
    const SHELL_CLASSES: [&str; 5] = [
        "WorkerW",
        "Progman",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "DV2ControlHost",
    ];

    fn wide_null(value: &str) -> Vec<u16> {
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn utf16_string(values: &[u16]) -> String {
        let end = values
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(values.len());
        String::from_utf16_lossy(&values[..end])
    }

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

    struct RegistryKey(HKEY);

    impl Drop for RegistryKey {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    /// 跨进程串行化会话快照清理、崩溃自愈与新实例启动。
    pub struct RecoveryGate {
        handle: OwnedHandle,
    }

    impl RecoveryGate {
        pub fn acquire() -> Option<Self> {
            let name = wide_null(RECOVERY_GATE_NAME);
            let handle = unsafe {
                CreateMutexW(None, false, PCWSTR(name.as_ptr()))
            }
            .ok()?;
            let wait = unsafe {
                WaitForSingleObject(handle, INFINITE)
            };
            if wait == windows::Win32::Foundation::WAIT_OBJECT_0
                || wait == windows::Win32::Foundation::WAIT_ABANDONED
            {
                Some(Self {
                    handle: OwnedHandle(handle),
                })
            } else {
                unsafe {
                    let _ = CloseHandle(handle);
                }
                None
            }
        }
    }

    impl Drop for RecoveryGate {
        fn drop(&mut self) {
            unsafe {
                let _ = ReleaseMutex(self.handle.0);
            }
        }
    }

    type SessionShutdownCallback = Arc<dyn Fn(bool) + Send + Sync + 'static>;

    fn session_shutdown_callbacks(
    ) -> &'static Mutex<HashMap<isize, SessionShutdownCallback>> {
        static CALLBACKS: OnceLock<
            Mutex<HashMap<isize, SessionShutdownCallback>>,
        > = OnceLock::new();
        CALLBACKS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn dispatch_session_shutdown(window: HWND, ending: bool) {
        let callback = session_shutdown_callbacks()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&(window.0 as isize))
            .cloned();
        if let Some(callback) = callback {
            if catch_unwind(AssertUnwindSafe(|| callback(ending))).is_err() {
                tracing::error!(ending, "Windows 关机还原回调发生异常");
            }
        }
    }

    unsafe extern "system" fn session_shutdown_window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => {
                dispatch_session_shutdown(window, false);
                LRESULT(1)
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    dispatch_session_shutdown(window, true);
                }
                LRESULT(0)
            }
            SHUTDOWN_STOP_MESSAGE => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }

    /// 隐藏但为顶级的 WS_POPUP 窗口；会话结束消息不会发送给 HWND_MESSAGE。
    pub struct SessionShutdownGuard {
        window: isize,
        thread: Mutex<Option<JoinHandle<()>>>,
    }

    impl SessionShutdownGuard {
        pub fn stop(&mut self) {
            let handle = self
                .thread
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            let Some(handle) = handle else {
                return;
            };
            unsafe {
                let _ = PostMessageW(
                    HWND(self.window as *mut c_void),
                    SHUTDOWN_STOP_MESSAGE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            let _ = handle.join();
        }
    }

    impl Drop for SessionShutdownGuard {
        fn drop(&mut self) {
            self.stop();
        }
    }

    pub fn spawn_session_shutdown_listener<F>(
        callback: F,
    ) -> Result<SessionShutdownGuard, String>
    where
        F: Fn(bool) + Send + Sync + 'static,
    {
        let callback: SessionShutdownCallback = Arc::new(callback);
        let (ready_sender, ready_receiver) =
            mpsc::sync_channel::<Result<isize, String>>(1);
        let thread = thread::Builder::new()
            .name("luna-session-shutdown".into())
            .spawn(move || {
                let module = match unsafe { GetModuleHandleW(PCWSTR::null()) } {
                    Ok(module) => module,
                    Err(error) => {
                        let _ = ready_sender.send(Err(format!(
                            "GetModuleHandleW 失败: {error}"
                        )));
                        return;
                    }
                };
                let instance = HINSTANCE(module.0);
                let window_class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: WNDCLASS_STYLES(0),
                    lpfnWndProc: Some(session_shutdown_window_proc),
                    hInstance: instance,
                    lpszClassName: SHUTDOWN_WINDOW_CLASS,
                    ..Default::default()
                };
                let atom = unsafe { RegisterClassExW(&window_class) };
                if atom == 0 {
                    let error = unsafe { GetLastError() };
                    if error != ERROR_CLASS_ALREADY_EXISTS {
                        let _ = ready_sender.send(Err(format!(
                            "RegisterClassExW 失败: {error:?}"
                        )));
                        return;
                    }
                }
                let window = match unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        SHUTDOWN_WINDOW_CLASS,
                        w!("LunaDimmer"),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        HWND::default(),
                        HMENU::default(),
                        instance,
                        None,
                    )
                } {
                    Ok(window) => window,
                    Err(error) => {
                        let _ = ready_sender.send(Err(format!(
                            "CreateWindowExW 失败: {error}"
                        )));
                        return;
                    }
                };
                let key = window.0 as isize;
                session_shutdown_callbacks()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(key, callback);
                if ready_sender.send(Ok(key)).is_err() {
                    session_shutdown_callbacks()
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .remove(&key);
                    unsafe {
                        let _ = DestroyWindow(window);
                    }
                    return;
                }
                let mut message = MSG::default();
                loop {
                    let result = unsafe {
                        GetMessageW(&mut message, HWND::default(), 0, 0)
                    }
                    .0;
                    if result == 0 || result == -1 {
                        break;
                    }
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                session_shutdown_callbacks()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(&key);
                unsafe {
                    let _ = DestroyWindow(window);
                }
            })
            .map_err(|error| format!("启动 Windows 会话监听线程失败: {error}"))?;
        match ready_receiver.recv() {
            Ok(Ok(window)) => Ok(SessionShutdownGuard {
                window,
                thread: Mutex::new(Some(thread)),
            }),
            Ok(Err(message)) => {
                let _ = thread.join();
                Err(message)
            }
            Err(_) => {
                let _ = thread.join();
                Err("Windows 会话监听线程在初始化阶段退出".into())
            }
        }
    }

    /// 单实例 Named Mutex；`is_primary == false` 表示已有实例持有互斥体。
    pub struct SingleInstanceGuard {
        _handle: OwnedHandle,
        primary: bool,
    }

    impl SingleInstanceGuard {
        pub fn is_primary(&self) -> bool {
            self.primary
        }
    }

    pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
        let name = wide_null(SINGLE_INSTANCE_NAME);
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
            let primary = GetLastError() != ERROR_ALREADY_EXISTS;
            Some(SingleInstanceGuard {
                _handle: OwnedHandle(handle),
                primary,
            })
        }
    }

    fn windows_product_name(major: u32, build: u32) -> String {
        let family = if major >= 10 && build >= 22_000 {
            "Windows 11"
        } else if major == 10 {
            let release = match build {
                19_045..=u32::MAX => Some("22H2"),
                19_044 => Some("21H2"),
                19_043 => Some("21H1"),
                19_042 => Some("20H2"),
                19_041 => Some("2004"),
                _ => None,
            };
            return match release {
                Some(release) => format!("Windows 10 {release} (Build {build})"),
                None => format!("Windows 10 (Build {build})"),
            };
        } else if major == 6 && build >= 2 {
            "Windows 8"
        } else if major == 6 && build == 1 {
            "Windows 7"
        } else {
            "Windows"
        };
        format!("{family} (Build {build})")
    }

    pub fn get_windows_version_name() -> String {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        let status = unsafe { RtlGetVersion(&mut version) };
        if status.0 >= 0 {
            windows_product_name(version.dwMajorVersion, version.dwBuildNumber)
        } else {
            "Windows".into()
        }
    }

    fn active_display_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
        for _ in 0..3 {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            let size_status = unsafe {
                GetDisplayConfigBufferSizes(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut path_count,
                    &mut mode_count,
                )
            };
            if size_status != ERROR_SUCCESS || path_count == 0 {
                return None;
            }

            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let mut returned_paths = path_count;
            let mut returned_modes = mode_count;
            let status = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut returned_paths,
                    paths.as_mut_ptr(),
                    &mut returned_modes,
                    modes.as_mut_ptr(),
                    None,
                )
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if status != ERROR_SUCCESS {
                return None;
            }
            paths.truncate(returned_paths as usize);
            return Some(paths);
        }
        None
    }

    /// 只要任一活动显示器同时支持并启用了高级色彩/HDR 即返回 true。
    pub fn is_hdr_active_any() -> bool {
        let Some(paths) = active_display_paths() else {
            return false;
        };
        for path in paths {
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
            info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            info.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            info.header.adapterId = path.targetInfo.adapterId;
            info.header.id = path.targetInfo.id;
            let status = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
            if status != 0 {
                continue;
            }
            let value = unsafe { info.Anonymous.value };
            if value & 0x1 != 0 && value & 0x2 != 0 {
                return true;
            }
        }
        false
    }

    /// 返回前台窗口所属进程的可执行文件名；壳层、自身进程与读取失败均返回 None。
    pub fn get_foreground_process_name() -> Option<String> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        let mut process_id = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process_id));
        }
        if process_id == 0 || process_id == unsafe { GetCurrentProcessId() } {
            return None;
        }
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                process_id,
            )
        }
        .ok()?;
        let process = OwnedHandle(process);
        let mut buffer = vec![0u16; 2048];
        let mut length = buffer.len() as u32;
        unsafe {
            windows::Win32::System::Threading::QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        buffer.truncate(length as usize);
        let full_path = String::from_utf16_lossy(&buffer);
        Path::new(&full_path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
    }

    /// 前台窗口完整覆盖其所在显示器时返回 true；Shell 与 Luna Dimmer 自身不算全屏应用。
    pub fn is_fullscreen_window_active() -> bool {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return false;
        }
        let shell = unsafe { GetShellWindow() };
        if hwnd.0 == shell.0 {
            return false;
        }
        if !unsafe { IsWindowVisible(hwnd).as_bool() }
            || unsafe { IsIconic(hwnd).as_bool() }
        {
            return false;
        }

        let mut class_buffer = [0u16; 256];
        let class_length = unsafe { GetClassNameW(hwnd, &mut class_buffer) };
        if class_length > 0 {
            let class_name = String::from_utf16_lossy(&class_buffer[..class_length as usize]);
            if SHELL_CLASSES
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(&class_name))
            {
                return false;
            }
        }

        let mut process_id = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process_id));
        }
        if process_id == 0 || process_id == unsafe { GetCurrentProcessId() } {
            return false;
        }

        let mut window_rect = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut window_rect) }.is_err() {
            return false;
        }
        let hmonitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if hmonitor.0.is_null() {
            return false;
        }
        let mut monitor_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe {
            GetMonitorInfoW(
                hmonitor,
                &mut monitor_info as *mut MONITORINFO,
            )
            .as_bool()
        } {
            return false;
        }
        let monitor_rect = monitor_info.rcMonitor;
        window_rect.left <= monitor_rect.left
            && window_rect.top <= monitor_rect.top
            && window_rect.right >= monitor_rect.right
            && window_rect.bottom >= monitor_rect.bottom
    }

    /// 使用 32 位无符号减法处理 `GetTickCount` 的 49.7 天回绕。
    pub fn get_user_idle_seconds() -> f64 {
        let mut input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !unsafe { GetLastInputInfo(&mut input).as_bool() } {
            return 0.0;
        }
        let elapsed_ms = unsafe { GetTickCount() }.wrapping_sub(input.dwTime);
        (elapsed_ms as f64) / 1000.0
    }

    fn autostart_command() -> Option<String> {
        let executable = std::env::current_exe().ok()?;
        let executable = executable.to_string_lossy();
        Some(format!("\"{executable}\" --silent"))
    }

    /// 写入或移除当前用户 Run 项。关闭一个原本不存在的值按幂等成功处理。
    pub fn set_autostart(enabled: bool) -> bool {
        let subkey = wide_null(RUN_KEY);
        let value_name = wide_null(AUTOSTART_VALUE);
        let mut raw_key = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut raw_key,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return false;
        }
        let key = RegistryKey(raw_key);
        if enabled {
            let Some(command) = autostart_command() else {
                return false;
            };
            let wide_command = wide_null(&command);
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    wide_command.as_ptr() as *const u8,
                    wide_command.len() * size_of::<u16>(),
                )
            };
            let result = unsafe {
                RegSetValueExW(
                    key.0,
                    PCWSTR(value_name.as_ptr()),
                    0,
                    REG_SZ,
                    Some(bytes),
                )
            };
            result == ERROR_SUCCESS
        } else {
            let result =
                unsafe { RegDeleteValueW(key.0, PCWSTR(value_name.as_ptr())) };
            result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND
        }
    }

    /// 读取当前用户 Run 项中的自启命令；未设置或读取失败返回 None。
    pub fn read_autostart_command() -> Option<String> {
        let subkey = wide_null(RUN_KEY);
        let value_name = wide_null(AUTOSTART_VALUE);
        let mut raw_key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut raw_key,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let key = RegistryKey(raw_key);
        let mut byte_count = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(value_name.as_ptr()),
                None,
                None,
                None,
                Some(&mut byte_count),
            )
        };
        if status != ERROR_SUCCESS || byte_count == 0 {
            return None;
        }
        let mut buffer = vec![0u16; (byte_count as usize).div_ceil(2) + 1];
        let mut returned_bytes = (buffer.len() * size_of::<u16>()) as u32;
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(value_name.as_ptr()),
                None,
                None,
                Some(buffer.as_mut_ptr() as *mut u8),
                Some(&mut returned_bytes),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let returned_words = (returned_bytes as usize).div_ceil(2);
        buffer.truncate(returned_words.min(buffer.len()));
        let command = utf16_string(&buffer);
        (!command.is_empty()).then_some(command)
    }

    pub fn is_autostart_enabled() -> bool {
        read_autostart_command().is_some()
    }

    /// 应用 DWM 圆角、深浅色标题栏与 Win11 主窗 backdrop；旧系统不支持时安全返回 false。
    pub fn apply_window_materials(
        hwnd: isize,
        dark_mode: bool,
        rounded: bool,
        backdrop: bool,
    ) -> bool {
        if hwnd == 0 {
            return false;
        }
        let hwnd = HWND(hwnd as *mut c_void);
        let mut requested = 0usize;
        let mut succeeded = 0usize;

        requested += 1;
        let dark = BOOL(dark_mode as i32);
        if unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const BOOL as *const c_void,
                size_of::<BOOL>() as u32,
            )
        }
        .is_ok()
        {
            succeeded += 1;
        }

        requested += 1;
        let corner = if rounded {
            DWMWCP_ROUND
        } else {
            DWMWCP_DONOTROUND
        };
        if unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const c_void,
                size_of_val(&corner) as u32,
            )
        }
        .is_ok()
        {
            succeeded += 1;
        }

        requested += 1;
        let material = if backdrop {
            DWMSBT_MAINWINDOW
        } else {
            DWMSBT_NONE
        };
        if unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &material as *const _ as *const c_void,
                size_of_val(&material) as u32,
            )
        }
        .is_ok()
        {
            succeeded += 1;
        }

        succeeded == requested
    }
}

#[cfg(not(windows))]
mod native {
    use std::sync::Mutex;
    use std::thread::JoinHandle;

    pub struct SingleInstanceGuard {
        primary: bool,
    }

    impl SingleInstanceGuard {
        pub fn is_primary(&self) -> bool {
            self.primary
        }
    }

    pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard { primary: true })
    }

    pub struct RecoveryGate;

    impl RecoveryGate {
        pub fn acquire() -> Option<Self> {
            Some(Self)
        }
    }

    pub struct SessionShutdownGuard {
        thread: Mutex<Option<JoinHandle<()>>>,
    }

    impl SessionShutdownGuard {
        pub fn stop(&mut self) {
            self.thread
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
        }
    }

    pub fn spawn_session_shutdown_listener<F>(
        _callback: F,
    ) -> Result<SessionShutdownGuard, String>
    where
        F: Fn(bool) + Send + Sync + 'static,
    {
        Ok(SessionShutdownGuard {
            thread: Mutex::new(None),
        })
    }

    pub fn get_windows_version_name() -> String {
        "Windows".into()
    }

    pub fn is_hdr_active_any() -> bool {
        false
    }

    pub fn get_foreground_process_name() -> Option<String> {
        None
    }

    pub fn is_fullscreen_window_active() -> bool {
        false
    }

    pub fn get_user_idle_seconds() -> f64 {
        0.0
    }

    pub fn set_autostart(_enabled: bool) -> bool {
        false
    }

    pub fn read_autostart_command() -> Option<String> {
        None
    }

    pub fn is_autostart_enabled() -> bool {
        false
    }

    pub fn apply_window_materials(
        _hwnd: isize,
        _dark_mode: bool,
        _rounded: bool,
        _backdrop: bool,
    ) -> bool {
        false
    }
}

pub use native::{
    acquire_single_instance, apply_window_materials, get_foreground_process_name,
    get_user_idle_seconds, get_windows_version_name, is_autostart_enabled,
    is_fullscreen_window_active, is_hdr_active_any, read_autostart_command, set_autostart,
    spawn_session_shutdown_listener, RecoveryGate, SessionShutdownGuard,
    SingleInstanceGuard,
};

/// HDR 探测的无状态命名空间入口。
pub struct DisplayConfig;

impl DisplayConfig {
    pub fn is_hdr_active_any() -> bool {
        is_hdr_active_any()
    }
}
