//! 专用 Win32 遮罩线程：60fps OutCubic 动画、30ms/250ms 自适应聚光灯刷新与句柄 RAII。

use std::fmt;
use std::sync::mpsc;
use std::thread::JoinHandle;

pub const MAX_OVERLAY_OPACITY: f32 = 0.995;
pub const STEALTH_FADE_MILLIS: u32 = 800;
pub const WAKE_ANIMATION_MILLIS: u32 = 1500;
pub const SPOTLIGHT_RADIUS: f32 = 100.0;

#[derive(Debug, Clone, Copy)]
pub enum OverlayCommand {
    SetTargetOpacity {
        opacity: f32,
        animate: bool,
        duration_ms: u32,
    },
    TriggerStealth,
    WakeUpBezier {
        target_opacity: f32,
        smooth: bool,
    },
    SetSpotlight(bool),
    RefreshVirtualGeometry,
    Shutdown,
}

pub struct OverlayController {
    sender: mpsc::Sender<OverlayCommand>,
    thread: std::sync::Mutex<Option<JoinHandle<()>>>,
}

impl OverlayController {
    pub fn start<F>(wake_callback: F) -> Result<Self, String>
    where
        F: Fn() + Send + 'static,
    {
        platform::start(wake_callback)
    }

    pub fn set_target_opacity(
        &self,
        opacity: f32,
        animate: bool,
        duration_ms: u32,
    ) -> bool {
        self.sender
            .send(OverlayCommand::SetTargetOpacity {
                opacity: opacity.clamp(0.0, MAX_OVERLAY_OPACITY),
                animate,
                duration_ms,
            })
            .is_ok()
    }

    pub fn trigger_stealth(&self) -> bool {
        self.sender.send(OverlayCommand::TriggerStealth).is_ok()
    }

    pub fn wake_up_bezier(&self, target_opacity: f32, smooth: bool) -> bool {
        self.sender
            .send(OverlayCommand::WakeUpBezier {
                target_opacity: target_opacity.clamp(0.0, MAX_OVERLAY_OPACITY),
                smooth,
            })
            .is_ok()
    }

    pub fn set_spotlight(&self, enabled: bool) -> bool {
        self.sender
            .send(OverlayCommand::SetSpotlight(enabled))
            .is_ok()
    }

    pub fn refresh_virtual_geometry(&self) -> bool {
        self.sender
            .send(OverlayCommand::RefreshVirtualGeometry)
            .is_ok()
    }

    pub fn shutdown(&self) {
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(handle) = handle {
            let _ = self.sender.send(OverlayCommand::Shutdown);
            let _ = handle.join();
        }
    }
}

impl Drop for OverlayController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl fmt::Debug for OverlayController {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OverlayController")
            .finish_non_exhaustive()
    }
}

#[cfg(windows)]
mod platform {
    use super::{
        OverlayCommand, OverlayController, SPOTLIGHT_RADIUS, STEALTH_FADE_MILLIS,
        WAKE_ANIMATION_MILLIS,
    };
    use std::mem::size_of;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::thread;
    use std::time::{Duration, Instant};

    use tracing::{debug, warn};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        GetLastError, COLORREF, HANDLE, POINT, SIZE, ERROR_CLASS_ALREADY_EXISTS,
        HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HDC, HGDIOBJ,
        AC_SRC_ALPHA, AC_SRC_OVER,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
        GetSystemMetrics, PeekMessageW, PostQuitMessage, RegisterClassExW,
        SetWindowPos, ShowWindow, TranslateMessage, UnregisterClassW,
        UpdateLayeredWindow, HMENU, HWND_TOPMOST, MSG, PM_REMOVE, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA,
        WM_DESTROY, WNDCLASSEXW, WNDCLASS_STYLES, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    const CLASS_NAME: PCWSTR = w!("LunaDimmer.LayeredOverlay");
    const FRAME_INTERVAL: Duration = Duration::from_millis(16);
    const SPOTLIGHT_ACTIVE_INTERVAL: Duration = Duration::from_millis(30);
    const SPOTLIGHT_IDLE_INTERVAL: Duration = Duration::from_millis(250);
    const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(100);
    const STEALTH_ARM_COOLDOWN: Duration = Duration::from_millis(350);
    const STEALTH_POLL_INTERVAL: Duration = Duration::from_millis(50);
    const STEALTH_WIGGLE_DISTANCE_SQ: i64 = 400;

    #[derive(Debug, Clone, Copy)]
    struct VirtualRect {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }

    impl VirtualRect {
        fn current() -> Option<Self> {
            let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
            let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
            let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
            let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
            (width > 0 && height > 0).then_some(Self {
                x,
                y,
                width,
                height,
            })
        }
    }

    struct DibSurface {
        dc: HDC,
        bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
        previous: HGDIOBJ,
        pixels: *mut u32,
        width: i32,
        height: i32,
    }

    impl DibSurface {
        fn new(width: i32, height: i32) -> Option<Self> {
            if width <= 0 || height <= 0 {
                return None;
            }
            let dc = unsafe { CreateCompatibleDC(HDC::default()) };
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = match unsafe {
                CreateDIBSection(
                    dc,
                    &info,
                    DIB_RGB_COLORS,
                    &mut bits,
                    HANDLE::default(),
                    0,
                )
            } {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    warn!(%error, "CreateDIBSection 失败");
                    unsafe {
                        let _ = DeleteDC(dc);
                    }
                    return None;
                }
            };
            let previous = unsafe { SelectObject(dc, bitmap) };
            if previous.0.is_null() || previous.0 as isize == -1 {
                warn!("SelectObject 无法挂载遮罩 DIB");
                unsafe {
                    let _ = DeleteObject(bitmap);
                    let _ = DeleteDC(dc);
                }
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                previous,
                pixels: bits as *mut u32,
                width,
                height,
            })
        }

        fn fill(&mut self, opacity: f32, spotlight: bool, cursor_buffer: Option<(i32, i32)>) {
            let count = match (self.width as usize).checked_mul(self.height as usize) {
                Some(count) if !self.pixels.is_null() => count,
                _ => return,
            };
            let pixels = unsafe { std::slice::from_raw_parts_mut(self.pixels, count) };
            let base_alpha = (opacity.clamp(0.0, 0.995) * 255.0)
                .round()
                .clamp(0.0, 254.0) as u8;
            let word = (base_alpha as u32) << 24;
            pixels.fill(word);
            if !spotlight || opacity <= 0.5 {
                return;
            }

            let Some(cursor) = cursor_buffer else {
                return;
            };
            let radius_squared = SPOTLIGHT_RADIUS * SPOTLIGHT_RADIUS;
            let radius = SPOTLIGHT_RADIUS as i32;
            let left = cursor.0.saturating_sub(radius).max(0);
            let top = cursor.1.saturating_sub(radius).max(0);
            let right = cursor.0.saturating_add(radius + 1).min(self.width);
            let bottom = cursor.1.saturating_add(radius + 1).min(self.height);
            if left >= right || top >= bottom {
                return;
            }
            for y in top..bottom {
                let dy = y as f32 - cursor.1 as f32;
                let row = (y as usize) * (self.width as usize);
                for x in left..right {
                    let dx = x as f32 - cursor.0 as f32;
                    let distance_squared = dx * dx + dy * dy;
                    if distance_squared < radius_squared {
                        let normalized = 1.0 - distance_squared.sqrt() / SPOTLIGHT_RADIUS;
                        let glow = normalized * normalized;
                        let alpha =
                            (base_alpha as f32 * (1.0 - 0.90 * glow)).round() as u32;
                        pixels[row + x as usize] = alpha << 24;
                    }
                }
            }
        }
    }

    impl Drop for DibSurface {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.0.is_null() {
                    let _ = SelectObject(self.dc, self.previous);
                }
                let _ = DeleteObject(self.bitmap);
                let _ = DeleteDC(self.dc);
            }
        }
    }

    #[derive(Clone, Copy)]
    enum Easing {
        OutCubic,
    }

    #[derive(Clone, Copy)]
    struct Animation {
        started: Instant,
        duration: Duration,
        from: f32,
        to: f32,
        easing: Easing,
    }

    impl Animation {
        fn sample(&self, now: Instant) -> (f32, bool) {
            let duration = self.duration.as_secs_f32().max(0.001);
            let t = ((now.saturating_duration_since(self.started).as_secs_f32()) / duration)
                .clamp(0.0, 1.0);
            let eased = match self.easing {
                Easing::OutCubic => 1.0 - (1.0 - t).powi(3),
            };
            (self.from + (self.to - self.from) * eased, t >= 1.0)
        }
    }

    struct OverlayWindow {
        hwnd: HWND,
        instance: HINSTANCE,
        geometry: VirtualRect,
        dib: DibSurface,
        visible: bool,
    }

    impl OverlayWindow {
        fn create() -> Result<Self, String> {
            let geometry = VirtualRect::current()
                .ok_or_else(|| "无法读取虚拟桌面几何信息".to_string())?;
            let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
                .map_err(|error| format!("GetModuleHandleW 失败: {error}"))?;
            let instance = HINSTANCE(module.0);
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: WNDCLASS_STYLES(0),
                lpfnWndProc: Some(overlay_window_proc),
                hInstance: instance,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            let atom = unsafe { RegisterClassExW(&class) };
            if atom == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_CLASS_ALREADY_EXISTS {
                    return Err(format!("RegisterClassExW 失败: {error:?}"));
                }
            }
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    CLASS_NAME,
                    w!("Luna Dimmer Overlay"),
                    WS_POPUP,
                    geometry.x,
                    geometry.y,
                    geometry.width,
                    geometry.height,
                    HWND::default(),
                    HMENU::default(),
                    instance,
                    None,
                )
            }
            .map_err(|error| format!("CreateWindowExW 失败: {error}"))?;
            let Some(dib) = DibSurface::new(geometry.width, geometry.height) else {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                    let _ = UnregisterClassW(CLASS_NAME, instance);
                }
                return Err("无法创建 32bpp 预乘 Alpha DIB".into());
            };
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            Ok(Self {
                hwnd,
                instance,
                geometry,
                dib,
                visible: false,
            })
        }

        fn refresh_geometry(&mut self) -> bool {
            let Some(geometry) = VirtualRect::current() else {
                return false;
            };
            if geometry.x == self.geometry.x
                && geometry.y == self.geometry.y
                && geometry.width == self.geometry.width
                && geometry.height == self.geometry.height
            {
                return true;
            }
            let Some(dib) = DibSurface::new(geometry.width, geometry.height) else {
                return false;
            };
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    geometry.x,
                    geometry.y,
                    geometry.width,
                    geometry.height,
                    SWP_NOACTIVATE,
                );
            }
            self.dib = dib;
            self.geometry = geometry;
            true
        }

        fn present(&mut self, opacity: f32, spotlight: bool, cursor: Option<POINT>) {
            if opacity <= 0.001 {
                if self.visible {
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_HIDE);
                    }
                    self.visible = false;
                }
                return;
            }
            let relative_cursor = cursor.map(|point| {
                (
                    point.x - self.geometry.x,
                    point.y - self.geometry.y,
                )
            });
            self.dib.fill(opacity, spotlight, relative_cursor);
            let destination = POINT {
                x: self.geometry.x,
                y: self.geometry.y,
            };
            let size = SIZE {
                cx: self.geometry.width,
                cy: self.geometry.height,
            };
            let source = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            if let Err(error) = unsafe {
                UpdateLayeredWindow(
                    self.hwnd,
                    HDC::default(),
                    Some(&destination),
                    Some(&size),
                    self.dib.dc,
                    Some(&source),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            } {
                warn!(%error, opacity, "UpdateLayeredWindow 更新遮罩失败");
                return;
            }
            unsafe {
                if !self.visible {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        self.geometry.x,
                        self.geometry.y,
                        self.geometry.width,
                        self.geometry.height,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    self.visible = true;
                } else {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    impl Drop for OverlayWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                let _ = UnregisterClassW(CLASS_NAME, self.instance);
            }
        }
    }

    unsafe extern "system" fn overlay_window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(window, message, wparam, lparam)
    }

    fn pump_messages() -> bool {
        let mut message = MSG::default();
        loop {
            let has_message = unsafe {
                PeekMessageW(&mut message, HWND::default(), 0, 0, PM_REMOVE)
            }
            .as_bool();
            if !has_message {
                return true;
            }
            if message.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                return false;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    fn cursor_position() -> Option<POINT> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.ok().map(|_| point)
    }

    fn last_input_tick() -> Option<u32> {
        let mut input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        unsafe { GetLastInputInfo(&mut input) }
            .as_bool()
            .then_some(input.dwTime)
    }

    fn any_mouse_button_down() -> bool {
        unsafe {
            (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0
        }
    }

    pub fn start<F>(wake_callback: F) -> Result<OverlayController, String>
    where
        F: Fn() + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel::<OverlayCommand>();
        let (ready_sender, ready_receiver) = mpsc::sync_channel::<Result<(), String>>(1);
        let wake_callback: Box<dyn Fn() + Send> = Box::new(wake_callback);
        let thread = thread::Builder::new()
            .name("LunaNativeOverlay".into())
            .spawn(move || overlay_thread(receiver, ready_sender, wake_callback))
            .map_err(|error| format!("启动原生遮罩线程失败: {error}"))?;
        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(OverlayController {
                sender,
                thread: std::sync::Mutex::new(Some(thread)),
            }),
            Ok(Err(message)) => {
                let _ = thread.join();
                Err(message)
            }
            Err(_) => {
                let _ = thread.join();
                Err("原生遮罩线程在初始化阶段退出".into())
            }
        }
    }

    fn overlay_thread(
        receiver: mpsc::Receiver<OverlayCommand>,
        ready: mpsc::SyncSender<Result<(), String>>,
        wake_callback: Box<dyn Fn() + Send>,
    ) {
        let mut window = match OverlayWindow::create() {
            Ok(window) => window,
            Err(message) => {
                let _ = ready.send(Err(message));
                return;
            }
        };
        if ready.send(Ok(())).is_err() {
            return;
        }

        let mut opacity = 0.0f32;
        let mut animation: Option<Animation> = None;
        let mut spotlight = false;
        let mut last_cursor = cursor_position();
        let mut next_spotlight_at = Instant::now();
        let mut stealth_mode = false;
        let mut stealth_armed = false;
        let mut stealth_started_at = Instant::now();
        let mut stealth_cursor_start: Option<POINT> = None;
        let mut stealth_last_cursor: Option<POINT> = None;
        let mut mouse_was_down = false;
        let mut last_input = last_input_tick().unwrap_or(0);
        let mut next_input_poll = Instant::now();

        loop {
            if !pump_messages() {
                break;
            }
            let now = Instant::now();
            let mut should_render = false;
            if let Some(active_animation) = animation {
                let (value, finished) = active_animation.sample(now);
                opacity = value;
                if finished {
                    opacity = active_animation.to;
                    animation = None;
                }
                should_render = true;
            }

            let cursor = cursor_position();
            if spotlight {
                if now >= next_spotlight_at {
                    let moved = cursor != last_cursor;
                    last_cursor = cursor;
                    should_render = true;
                    next_spotlight_at = now
                        + if moved {
                            SPOTLIGHT_ACTIVE_INTERVAL
                        } else {
                            SPOTLIGHT_IDLE_INTERVAL
                        };
                }
            } else {
                last_cursor = cursor;
            }

            if stealth_mode && now >= next_input_poll {
                next_input_poll = now + STEALTH_POLL_INTERVAL;
                let tick = last_input_tick();
                let mouse_down = any_mouse_button_down();
                if !stealth_armed {
                    stealth_cursor_start = cursor;
                    stealth_last_cursor = cursor;
                    if let Some(tick) = tick {
                        last_input = tick;
                    }
                    mouse_was_down = mouse_down;
                    if now.saturating_duration_since(stealth_started_at) >= STEALTH_ARM_COOLDOWN {
                        stealth_armed = true;
                        debug!("黑屏挂机唤醒检测已就绪");
                    }
                } else {
                    let mut wake_reason: Option<&'static str> = None;
                    if let (Some(start), Some(curr)) = (stealth_cursor_start, cursor) {
                        let dx = (curr.x - start.x) as i64;
                        let dy = (curr.y - start.y) as i64;
                        if dx * dx + dy * dy >= STEALTH_WIGGLE_DISTANCE_SQ {
                            wake_reason = Some("cursor_wiggle");
                        }
                    } else if stealth_cursor_start.is_none() {
                        stealth_cursor_start = cursor;
                    }
                    if wake_reason.is_none() && mouse_down && !mouse_was_down {
                        wake_reason = Some("mouse_click");
                    }
                    if let Some(tick) = tick {
                        if wake_reason.is_none()
                            && tick != last_input
                            && cursor == stealth_last_cursor
                        {
                            wake_reason = Some("keyboard_or_wheel");
                        }
                        last_input = tick;
                    }
                    mouse_was_down = mouse_down;
                    stealth_last_cursor = cursor;
                    if let Some(reason) = wake_reason {
                        debug!(reason, "检测到用户操作，触发黑屏挂机苏醒");
                        stealth_mode = false;
                        stealth_armed = false;
                        wake_callback();
                    }
                }
            }

            if should_render {
                window.present(opacity, spotlight, cursor);
            }

            let timeout = if animation.is_some() {
                FRAME_INTERVAL
            } else if spotlight && opacity > 0.5 {
                SPOTLIGHT_ACTIVE_INTERVAL.min(SPOTLIGHT_IDLE_INTERVAL)
            } else if stealth_mode {
                STEALTH_POLL_INTERVAL
            } else {
                IDLE_POLL_INTERVAL
            };
            match receiver.recv_timeout(timeout) {
                Ok(command) => match command {
                    OverlayCommand::SetTargetOpacity {
                        opacity: requested,
                        animate,
                        duration_ms,
                    } => {
                        let requested = requested.clamp(0.0, 0.995);
                        stealth_mode = false;
                        stealth_armed = false;
                        if animate && duration_ms > 0 {
                            animation = Some(Animation {
                                started: Instant::now(),
                                duration: Duration::from_millis((duration_ms as u64).max(1)),
                                from: opacity,
                                to: requested,
                                easing: Easing::OutCubic,
                            });
                        } else {
                            animation = None;
                            opacity = requested;
                            window.present(opacity, spotlight, cursor_position());
                        }
                    }
                    OverlayCommand::TriggerStealth => {
                        let cmd_now = Instant::now();
                        let curr_cursor = cursor_position();
                        stealth_mode = true;
                        stealth_armed = false;
                        stealth_started_at = cmd_now;
                        stealth_cursor_start = curr_cursor;
                        stealth_last_cursor = curr_cursor;
                        last_cursor = curr_cursor;
                        last_input = last_input_tick().unwrap_or(0);
                        mouse_was_down = any_mouse_button_down();
                        next_input_poll = cmd_now + STEALTH_POLL_INTERVAL;
                        debug!("进入黑屏挂机模式（800ms 渐变至 99.5%，350ms 唤醒防抖）");
                        animation = Some(Animation {
                            started: cmd_now,
                            duration: Duration::from_millis(STEALTH_FADE_MILLIS as u64),
                            from: opacity,
                            to: 0.995,
                            easing: Easing::OutCubic,
                        });
                    }
                    OverlayCommand::WakeUpBezier {
                        target_opacity: requested,
                        smooth,
                    } => {
                        let requested = requested.clamp(0.0, 0.995);
                        stealth_mode = false;
                        stealth_armed = false;
                        if smooth && opacity > 0.001 {
                            animation = Some(Animation {
                                started: Instant::now(),
                                duration: Duration::from_millis(
                                    WAKE_ANIMATION_MILLIS as u64,
                                ),
                                from: opacity,
                                to: requested,
                                easing: Easing::OutCubic,
                            });
                        } else {
                            animation = None;
                            opacity = requested;
                            window.present(opacity, spotlight, cursor_position());
                        }
                    }
                    OverlayCommand::SetSpotlight(enabled) => {
                        spotlight = enabled;
                        next_spotlight_at = Instant::now();
                        window.present(opacity, spotlight, cursor_position());
                    }
                    OverlayCommand::RefreshVirtualGeometry => {
                        if window.refresh_geometry() {
                            window.present(opacity, spotlight, cursor_position());
                        }
                    }
                    OverlayCommand::Shutdown => break,
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        debug!("原生遮罩线程已安全退出");
    }
}

#[cfg(not(windows))]
mod platform {
    use super::OverlayController;

    pub fn start<F>(_wake_callback: F) -> Result<OverlayController, String>
    where
        F: Fn() + Send + 'static,
    {
        Err("原生分层遮罩仅支持 Windows".into())
    }
}
