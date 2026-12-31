//! 全局热键解析/冲突检测与 Win32 消息泵，以及电源唤醒/显示拓扑变化监听。

use std::fmt;

/// 平台无关的热键解析结果；`modifiers` 直接使用 Win32 `MOD_*` 位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub modifiers: u32,
    pub virtual_key: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    InvalidAccelerator(String),
    DuplicateAction(u32),
    AlreadyRegistered,
    Platform(i32),
    ThreadUnavailable,
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAccelerator(message) => write!(formatter, "invalid hotkey: {message}"),
            Self::DuplicateAction(action) => write!(formatter, "duplicate hotkey action: {action}"),
            Self::AlreadyRegistered => write!(formatter, "hotkey is already registered"),
            Self::Platform(code) => write!(formatter, "Win32 registration failed: {code}"),
            Self::ThreadUnavailable => write!(formatter, "hotkey message thread unavailable"),
        }
    }
}

impl std::error::Error for HotkeyError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    PowerResumed,
    DisplayChanged,
}

/// 一条全局热键绑定：`action_id` 会原样回传给热键回调。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub action_id: u32,
    pub accelerator: String,
}

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

fn virtual_key(token: &str) -> Option<u32> {
    let upper = token.trim().to_ascii_uppercase();
    let named = match upper.as_str() {
        "UP" => Some(0x26),
        "DOWN" => Some(0x28),
        "LEFT" => Some(0x25),
        "RIGHT" => Some(0x27),
        "SPACE" => Some(0x20),
        "ESC" | "ESCAPE" => Some(0x1B),
        "RETURN" | "ENTER" => Some(0x0D),
        "TAB" => Some(0x09),
        "BACK" | "BACKSPACE" => Some(0x08),
        "DELETE" | "DEL" => Some(0x2E),
        "INSERT" | "INS" => Some(0x2D),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PRIOR" | "PAGEUP" | "PGUP" => Some(0x21),
        "NEXT" | "PAGEDOWN" | "PGDN" => Some(0x22),
        "CAPSLOCK" | "CAPS" => Some(0x14),
        "NUMLOCK" => Some(0x90),
        "SCROLLLOCK" => Some(0x91),
        "PRINTSCREEN" | "PRTSC" | "SNAPSHOT" => Some(0x2C),
        "PAUSE" => Some(0x13),
        "PLUS" | "EQUALS" | "+" | "=" => Some(0xBB),
        "MINUS" | "-" => Some(0xBD),
        "COMMA" | "," => Some(0xBC),
        "PERIOD" | "." => Some(0xBE),
        "SLASH" | "/" => Some(0xBF),
        "BACKSLASH" | "\\" => Some(0xDC),
        "SEMICOLON" | ";" => Some(0xBA),
        "QUOTE" | "'" => Some(0xDE),
        "GRAVE" | "TILDE" | "`" | "~" => Some(0xC0),
        "BRACKETLEFT" | "[" => Some(0xDB),
        "BRACKETRIGHT" | "]" => Some(0xDD),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(number) = upper.strip_prefix('F') {
        if let Ok(index) = number.parse::<u32>() {
            if (1..=24).contains(&index) {
                return Some(0x70 + index - 1);
            }
        }
    }
    if upper.len() == 1 {
        let byte = upper.as_bytes()[0];
        if byte.is_ascii_uppercase() || byte.is_ascii_digit() {
            return Some(byte as u32);
        }
    }
    None
}

fn key_name(virtual_key: u32) -> Option<&'static str> {
    match virtual_key {
        0x26 => Some("Up"),
        0x28 => Some("Down"),
        0x25 => Some("Left"),
        0x27 => Some("Right"),
        0x20 => Some("Space"),
        0x1B => Some("Esc"),
        0x0D => Some("Enter"),
        0x09 => Some("Tab"),
        0x08 => Some("Backspace"),
        0x2E => Some("Delete"),
        0x2D => Some("Insert"),
        0x24 => Some("Home"),
        0x23 => Some("End"),
        0x21 => Some("PageUp"),
        0x22 => Some("PageDown"),
        0x14 => Some("CapsLock"),
        0x90 => Some("NumLock"),
        0x91 => Some("ScrollLock"),
        0x2C => Some("PrintScreen"),
        0x13 => Some("Pause"),
        0xBB => Some("Plus"),
        0xBD => Some("Minus"),
        0xBC => Some("Comma"),
        0xBE => Some("Period"),
        0xBF => Some("Slash"),
        0xDC => Some("Backslash"),
        0xBA => Some("Semicolon"),
        0xDE => Some("Quote"),
        0xC0 => Some("Grave"),
        0xDB => Some("BracketLeft"),
        0xDD => Some("BracketRight"),
        0x70..=0x87 => {
            const FUNCTION_KEYS: [&str; 24] = [
                "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
                "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23",
                "F24",
            ];
            FUNCTION_KEYS.get((virtual_key - 0x70) as usize).copied()
        }
        _ => None,
    }
}

/// 将 `"ctrl+alt+up"` 等用户输入解析为 Win32 修饰位与虚拟键码。
pub fn parse_hotkey_string(value: &str) -> Result<ParsedHotkey, HotkeyError> {
    let raw = value.trim();
    if raw.is_empty() {
        return Err(HotkeyError::InvalidAccelerator("empty accelerator".into()));
    }

    let mut tokens: Vec<&str> = Vec::new();
    let trimmed = raw.trim();
    let plus_key = trimmed.ends_with("++") || trimmed.ends_with("+ +");
    let modifier_source = if plus_key {
        trimmed
            .strip_suffix("+ +")
            .or_else(|| trimmed.strip_suffix("++"))
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    for token in modifier_source.split('+') {
        let token = token.trim();
        if !token.is_empty() {
            tokens.push(token);
        }
    }
    if plus_key {
        tokens.push("+");
    }
    if tokens.is_empty() {
        return Err(HotkeyError::InvalidAccelerator(value.to_string()));
    }

    let mut modifiers = MOD_NOREPEAT;
    let mut key = 0u32;
    for token in tokens {
        let upper = token.to_ascii_uppercase();
        match upper.as_str() {
            "CTRL" | "CONTROL" => modifiers |= MOD_CONTROL,
            "ALT" => modifiers |= MOD_ALT,
            "SHIFT" => modifiers |= MOD_SHIFT,
            "WIN" | "WINDOWS" | "SUPER" | "META" => modifiers |= MOD_WIN,
            _ => {
                if key != 0 {
                    return Err(HotkeyError::InvalidAccelerator(format!(
                        "multiple keys in '{value}'"
                    )));
                }
                key = virtual_key(token).ok_or_else(|| {
                    HotkeyError::InvalidAccelerator(format!("unknown key '{token}'"))
                })?;
            }
        }
    }
    if key == 0 {
        return Err(HotkeyError::InvalidAccelerator(format!(
            "'{value}' does not contain a key"
        )));
    }
    Ok(ParsedHotkey {
        modifiers,
        virtual_key: key,
    })
}

/// 将快捷键规范化为 `Ctrl+Alt+Up` 形式，修饰键顺序固定。
pub fn normalize_hotkey_string(value: &str) -> Result<String, HotkeyError> {
    let parsed = parse_hotkey_string(value)?;
    let mut parts = Vec::with_capacity(5);
    if parsed.modifiers & MOD_CONTROL != 0 {
        parts.push("Ctrl".to_string());
    }
    if parsed.modifiers & MOD_ALT != 0 {
        parts.push("Alt".to_string());
    }
    if parsed.modifiers & MOD_SHIFT != 0 {
        parts.push("Shift".to_string());
    }
    if parsed.modifiers & MOD_WIN != 0 {
        parts.push("Win".to_string());
    }
    if let Some(name) = key_name(parsed.virtual_key) {
        parts.push(name.to_string());
    } else if (b'A' as u32..=b'Z' as u32).contains(&parsed.virtual_key)
        || (b'0' as u32..=b'9' as u32).contains(&parsed.virtual_key)
    {
        parts.push(char::from_u32(parsed.virtual_key).unwrap_or('?').to_string());
    } else {
        parts.push(format!("VK_{}", parsed.virtual_key));
    }
    Ok(parts.join("+"))
}

#[cfg(windows)]
mod platform {
    use super::{
        parse_hotkey_string, HotkeyBinding, HotkeyError, ParsedHotkey, SystemEvent,
    };
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, HINSTANCE, LPARAM, LRESULT,
        WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage,
        HMENU, HWND_MESSAGE, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
        PM_NOREMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
        WM_DISPLAYCHANGE, WM_HOTKEY, WM_POWERBROADCAST, WNDCLASSEXW, WNDCLASS_STYLES, WNDPROC,
    };

    const HOTKEY_CLASS: PCWSTR = w!("LunaDimmer.GlobalHotkeys");
    const EVENT_CLASS: PCWSTR = w!("LunaDimmer.SystemEvents");
    const STOP_WATCH_MESSAGE: u32 = WM_APP + 1;
    const TEST_HOTKEY_ID: i32 = 0x6FFE;
    const ERROR_HOTKEY_ALREADY_REGISTERED_HRESULT: i32 = 0x8007_0581u32 as i32;
    const SYSTEM_EVENT_DEBOUNCE: Duration = Duration::from_millis(2500);

    #[derive(Debug, Clone, Copy)]
    enum RawSystemEvent {
        PowerResumed,
        DisplayChanged,
    }

    static SYSTEM_EVENT_SENDERS: OnceLock<
        Mutex<HashMap<usize, mpsc::Sender<RawSystemEvent>>>,
    > = OnceLock::new();
    type HotkeyCallback = Arc<dyn Fn(u32) + Send + Sync + 'static>;
    static HOTKEY_CALLBACKS: OnceLock<Mutex<HashMap<usize, HotkeyCallback>>> =
        OnceLock::new();

    fn event_senders() -> &'static Mutex<HashMap<usize, mpsc::Sender<RawSystemEvent>>> {
        SYSTEM_EVENT_SENDERS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    fn hotkey_callbacks() -> &'static Mutex<HashMap<usize, HotkeyCallback>> {
        HOTKEY_CALLBACKS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    unsafe fn create_message_window(
        class_name: PCWSTR,
        window_proc: WNDPROC,
    ) -> Result<(HWND, HINSTANCE), String> {
        let module = GetModuleHandleW(PCWSTR::null())
            .map_err(|error| format!("GetModuleHandleW failed: {error}"))?;
        let instance = HINSTANCE(module.0);
        let window_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: window_proc,
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        let atom = RegisterClassExW(&window_class);
        if atom == 0 {
            let error = GetLastError();
            if error != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!("RegisterClassExW failed: {error:?}"));
            }
        }
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("LunaDimmer"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            HMENU::default(),
            instance,
            None,
        )
        .map_err(|error| format!("CreateWindowExW failed: {error}"))?;
        Ok((window, instance))
    }

    unsafe extern "system" fn stop_window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == STOP_WATCH_MESSAGE {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        if message == WM_HOTKEY {
            let key = window.0 as usize;
            let callback = hotkey_callbacks()
                .lock()
                .ok()
                .and_then(|callbacks| callbacks.get(&key).cloned());
            if let Some(callback) = callback {
                if catch_unwind(AssertUnwindSafe(|| callback(wparam.0 as u32))).is_err() {
                    tracing::error!("全局热键回调发生异常，消息泵继续运行");
                }
            }
            return LRESULT(0);
        }
        DefWindowProcW(window, message, wparam, lparam)
    }

    unsafe extern "system" fn system_event_window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == STOP_WATCH_MESSAGE {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        let raw_event = if message == WM_DISPLAYCHANGE {
            Some(RawSystemEvent::DisplayChanged)
        } else if message == WM_POWERBROADCAST {
            let event = wparam.0 as u32;
            if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMESUSPEND {
                Some(RawSystemEvent::PowerResumed)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(raw_event) = raw_event {
            let key = window.0 as usize;
            if let Ok(senders) = event_senders().lock() {
                if let Some(sender) = senders.get(&key) {
                    let _ = sender.send(raw_event);
                }
            }
            return LRESULT(0);
        }
        DefWindowProcW(window, message, wparam, lparam)
    }

    fn registration_error(error: &windows::core::Error) -> HotkeyError {
        if error.code().0 == ERROR_HOTKEY_ALREADY_REGISTERED_HRESULT {
            HotkeyError::AlreadyRegistered
        } else {
            HotkeyError::Platform(error.code().0)
        }
    }

    /// 注册全部热键；任一条失败时按逆序注销本轮已注册项，绝不留下半注册状态。
    fn run_hotkey_thread(
        parsed_bindings: Vec<(i32, ParsedHotkey)>,
        callback: HotkeyCallback,
        ready: mpsc::SyncSender<Result<isize, HotkeyError>>,
    ) {
        let (window, _instance) = match unsafe {
            create_message_window(HOTKEY_CLASS, Some(stop_window_proc))
        } {
            Ok(value) => value,
            Err(message) => {
                let _ = ready.send(Err(HotkeyError::Platform(0)));
                tracing::error!(%message, "创建全局热键消息窗口失败");
                return;
            }
        };
        let mut registered = Vec::new();
        for (id, binding) in &parsed_bindings {
            let result = unsafe {
                RegisterHotKey(
                    window,
                    *id,
                    HOT_KEY_MODIFIERS(binding.modifiers),
                    binding.virtual_key,
                )
            };
            if let Err(error) = result {
                for registered_id in registered.iter().rev() {
                    unsafe {
                        let _ = UnregisterHotKey(window, *registered_id);
                    }
                }
                let _ = ready.send(Err(registration_error(&error)));
                unsafe {
                    let _ = DestroyWindow(window);
                }
                return;
            }
            registered.push(*id);
        }
        let key = window.0 as usize;
        let callbacks_registered = hotkey_callbacks()
            .lock()
            .map(|mut callbacks| {
                callbacks.insert(key, callback);
            })
            .is_ok();
        if !callbacks_registered {
            for id in &registered {
                unsafe {
                    let _ = UnregisterHotKey(window, *id);
                }
            }
            let _ = ready.send(Err(HotkeyError::ThreadUnavailable));
            unsafe {
                let _ = DestroyWindow(window);
            }
            return;
        }
        if ready.send(Ok(window.0 as isize)).is_err() {
            for id in registered {
                unsafe {
                    let _ = UnregisterHotKey(window, id);
                }
            }
            if let Ok(mut callbacks) = hotkey_callbacks().lock() {
                callbacks.remove(&key);
            }
            unsafe {
                let _ = DestroyWindow(window);
            }
            return;
        }

        let mut message = MSG::default();
        loop {
            let result = unsafe { GetMessageW(&mut message, HWND::default(), 0, 0) }.0;
            if result == 0 || result == -1 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        for id in registered {
            unsafe {
                let _ = UnregisterHotKey(window, id);
            }
        }
        if let Ok(mut callbacks) = hotkey_callbacks().lock() {
            callbacks.remove(&key);
        }
        unsafe {
            let _ = DestroyWindow(window);
        }
    }

    /// 一条热键回调在进程内按 action_id 注册；Drop 时发送停止消息并等待线程退出。
    pub struct HotkeyListener {
        window: isize,
        thread: Option<JoinHandle<()>>,
    }

    impl HotkeyListener {
        pub fn start<F>(
            bindings: Vec<HotkeyBinding>,
            callback: F,
        ) -> Result<Self, HotkeyError>
        where
            F: Fn(u32) + Send + Sync + 'static,
        {
            let mut ids = HashSet::new();
            let mut parsed_bindings = Vec::with_capacity(bindings.len());
            for binding in bindings {
                if binding.action_id == 0 || binding.action_id > i32::MAX as u32 {
                    return Err(HotkeyError::InvalidAccelerator(format!(
                        "invalid action id {}",
                        binding.action_id
                    )));
                }
                if !ids.insert(binding.action_id) {
                    return Err(HotkeyError::DuplicateAction(binding.action_id));
                }
                let parsed = parse_hotkey_string(&binding.accelerator)?;
                parsed_bindings.push((binding.action_id as i32, parsed));
            }
            if parsed_bindings.is_empty() {
                return Err(HotkeyError::InvalidAccelerator(
                    "at least one hotkey binding is required".into(),
                ));
            }

            let callback: HotkeyCallback = Arc::new(callback);
            let (ready_tx, ready_rx) = mpsc::sync_channel(1);
            let thread = thread::Builder::new()
                .name("luna-global-hotkeys".into())
                .spawn(move || run_hotkey_thread(parsed_bindings, callback, ready_tx))
                .map_err(|_| HotkeyError::ThreadUnavailable)?;
            match ready_rx.recv() {
                Ok(Ok(window)) => Ok(Self {
                    window,
                    thread: Some(thread),
                }),
                Ok(Err(error)) => {
                    let _ = thread.join();
                    Err(error)
                }
                Err(_) => {
                    let _ = thread.join();
                    Err(HotkeyError::ThreadUnavailable)
                }
            }
        }

        pub fn stop(&mut self) {
            if let Some(thread) = self.thread.take() {
                unsafe {
                    let _ = PostMessageW(
                        HWND(self.window as *mut c_void),
                        STOP_WATCH_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                let _ = thread.join();
            }
        }
    }

    impl Drop for HotkeyListener {
        fn drop(&mut self) {
            self.stop();
        }
    }

    /// 在当前线程短暂注册后立即注销，用来检测被系统或其他程序占用的组合键。
    pub fn test_hotkey_availability(
        accelerator: &str,
        current_accelerator: Option<&str>,
    ) -> Result<(), HotkeyError> {
        let parsed = parse_hotkey_string(accelerator)?;
        if let Some(current) = current_accelerator {
            if let Ok(current) = parse_hotkey_string(current) {
                if current.modifiers == parsed.modifiers
                    && current.virtual_key == parsed.virtual_key
                {
                    return Ok(());
                }
            }
        }
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(
                &mut message,
                HWND::default(),
                0,
                0,
                PM_NOREMOVE,
            );
        }
        match unsafe {
            RegisterHotKey(
                HWND::default(),
                TEST_HOTKEY_ID,
                HOT_KEY_MODIFIERS(parsed.modifiers),
                parsed.virtual_key,
            )
        } {
            Ok(()) => {
                unsafe {
                    let _ = UnregisterHotKey(HWND::default(), TEST_HOTKEY_ID);
                }
                Ok(())
            }
            Err(error) => Err(registration_error(&error)),
        }
    }

    fn debounce_system_events<F>(
        receiver: mpsc::Receiver<RawSystemEvent>,
        callback: F,
    ) where
        F: Fn(SystemEvent) + Send + 'static,
    {
        let mut power_resumed = false;
        let mut display_changed = false;
        let mut deadline: Option<Instant> = None;

        loop {
            let event = if let Some(until) = deadline {
                let now = Instant::now();
                if now >= until {
                    None
                } else {
                    match receiver.recv_timeout(until.saturating_duration_since(now)) {
                        Ok(raw_event) => Some(raw_event),
                        Err(RecvTimeoutError::Timeout) => {
                            if power_resumed {
                                callback(SystemEvent::PowerResumed);
                            }
                            if display_changed {
                                callback(SystemEvent::DisplayChanged);
                            }
                            power_resumed = false;
                            display_changed = false;
                            deadline = None;
                            continue;
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            if power_resumed {
                                callback(SystemEvent::PowerResumed);
                            }
                            if display_changed {
                                callback(SystemEvent::DisplayChanged);
                            }
                            break;
                        }
                    }
                }
            } else {
                match receiver.recv() {
                    Ok(raw_event) => Some(raw_event),
                    Err(_) => break,
                }
            };

            if let Some(raw_event) = event {
                match raw_event {
                    RawSystemEvent::PowerResumed => power_resumed = true,
                    RawSystemEvent::DisplayChanged => display_changed = true,
                }
                deadline = Some(Instant::now() + SYSTEM_EVENT_DEBOUNCE);
            } else if deadline.is_some_and(|until| Instant::now() >= until) {
                if power_resumed {
                    callback(SystemEvent::PowerResumed);
                }
                if display_changed {
                    callback(SystemEvent::DisplayChanged);
                }
                power_resumed = false;
                display_changed = false;
                deadline = None;
            }
        }
    }

    /// 隐藏消息窗口监听电源唤醒与显示拓扑变化，并以 2.5 秒尾部防抖串行回调。
    pub struct SystemEventWatcher {
        window: isize,
        window_thread: Option<JoinHandle<()>>,
        debounce_thread: Option<JoinHandle<()>>,
    }

    impl SystemEventWatcher {
        pub fn start<F>(callback: F) -> Result<Self, String>
        where
            F: Fn(SystemEvent) + Send + 'static,
        {
            let (raw_sender, raw_receiver) = mpsc::channel::<RawSystemEvent>();
            let debounce_thread = thread::Builder::new()
                .name("luna-system-event-debounce".into())
                .spawn(move || debounce_system_events(raw_receiver, callback))
                .map_err(|error| format!("spawn system event debounce thread: {error}"))?;

            let (ready_sender, ready_receiver) = mpsc::sync_channel::<Result<isize, String>>(1);
            let window_thread = match thread::Builder::new()
                .name("luna-system-events".into())
                .spawn(move || {
                    let (window, _instance) = match unsafe {
                        create_message_window(EVENT_CLASS, Some(system_event_window_proc))
                    } {
                        Ok(value) => value,
                        Err(message) => {
                            let _ = ready_sender.send(Err(message));
                            return;
                        }
                    };
                    let key = window.0 as usize;
                    if let Ok(mut senders) = event_senders().lock() {
                        senders.insert(key, raw_sender);
                    } else {
                        let _ = ready_sender.send(Err(
                            "system event sender registry is poisoned".into(),
                        ));
                        unsafe {
                            let _ = DestroyWindow(window);
                        }
                        return;
                    }
                    if ready_sender.send(Ok(window.0 as isize)).is_err() {
                        if let Ok(mut senders) = event_senders().lock() {
                            senders.remove(&key);
                        }
                        unsafe {
                            let _ = DestroyWindow(window);
                        }
                        return;
                    }
                    let mut message = MSG::default();
                    loop {
                        let result =
                            unsafe { GetMessageW(&mut message, HWND::default(), 0, 0) }.0;
                        if result == 0 || result == -1 {
                            break;
                        }
                        unsafe {
                            let _ = TranslateMessage(&message);
                            DispatchMessageW(&message);
                        }
                    }
                    if let Ok(mut senders) = event_senders().lock() {
                        senders.remove(&key);
                    }
                    unsafe {
                        let _ = DestroyWindow(window);
                    }
                })
            {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = debounce_thread.join();
                    return Err(format!("spawn system event window thread: {error}"));
                }
            };

            match ready_receiver.recv() {
                Ok(Ok(window)) => Ok(Self {
                    window,
                    window_thread: Some(window_thread),
                    debounce_thread: Some(debounce_thread),
                }),
                Ok(Err(message)) => {
                    let _ = window_thread.join();
                    let _ = debounce_thread.join();
                    Err(message)
                }
                Err(_) => {
                    let _ = window_thread.join();
                    let _ = debounce_thread.join();
                    Err("system event thread exited during startup".into())
                }
            }
        }

        pub fn stop(&mut self) {
            if let Some(thread) = self.window_thread.take() {
                unsafe {
                    let _ = PostMessageW(
                        HWND(self.window as *mut c_void),
                        STOP_WATCH_MESSAGE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                let _ = thread.join();
            }
            if let Some(thread) = self.debounce_thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Drop for SystemEventWatcher {
        fn drop(&mut self) {
            self.stop();
        }
    }

}

#[cfg(not(windows))]
mod platform {
    use super::{HotkeyBinding, HotkeyError, SystemEvent};
    use std::thread::JoinHandle;

    pub struct HotkeyListener {
        _thread: Option<JoinHandle<()>>,
    }

    impl HotkeyListener {
        pub fn start<F>(
            _bindings: Vec<HotkeyBinding>,
            _callback: F,
        ) -> Result<Self, HotkeyError>
        where
            F: Fn(u32) + Send + Sync + 'static,
        {
            Err(HotkeyError::Platform(0))
        }

        pub fn stop(&mut self) {
            self._thread = None;
        }
    }

    pub fn test_hotkey_availability(
        accelerator: &str,
        _current_accelerator: Option<&str>,
    ) -> Result<(), HotkeyError> {
        super::parse_hotkey_string(accelerator).map(|_| ())
    }

    pub struct SystemEventWatcher {
        active: bool,
    }

    impl SystemEventWatcher {
        pub fn start<F>(_callback: F) -> Result<Self, String>
        where
            F: Fn(SystemEvent) + Send + 'static,
        {
            Err("system event watcher is unavailable on this platform".into())
        }

        pub fn stop(&mut self) {
            self.active = false;
        }
    }
}

pub use platform::{
    test_hotkey_availability, HotkeyListener, SystemEventWatcher,
};
