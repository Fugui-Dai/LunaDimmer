//! 物理显示器亮度：dxva2.dll 逐屏通道为主，笔记本内屏通过 WMI 只读查询/受控写入兜底。

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

/// 一台逻辑显示器的可序列化描述；`index` 与 dxva2 物理屏枚举顺序一致。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: usize,
    pub name: String,
    pub device_name: String,
    pub physical_name: String,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
    pub supports_brightness: bool,
    pub wmi_brightness_capable: bool,
    pub current_brightness: Option<u8>,
}

#[cfg(windows)]
mod native {
    use super::DisplayInfo;
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use tracing::{debug, warn};

    use windows::core::PCWSTR;
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{BOOL as WinBool, HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW,
        DISPLAY_DEVICE_PRIMARY_DEVICE, HDC, HMONITOR, MONITORINFOEXW,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const POWERSHELL_QUERY_TIMEOUT: Duration = Duration::from_secs(3);
    const POWERSHELL_RECOVERY_TIMEOUT: Duration = Duration::from_secs(4);
    const WMI_WRITE_MIN_INTERVAL: Duration = Duration::from_millis(300);
    const WMI_PROBE_MIN_INTERVAL: Duration = Duration::from_millis(2000);
    const NO_WMI_INDEX: usize = usize::MAX;
    const INVALID_BRIGHTNESS: u8 = u8::MAX;
    static WMI_BRIGHTNESS_READY: AtomicBool = AtomicBool::new(false);
    static WMI_BRIGHTNESS_INDEX: AtomicUsize = AtomicUsize::new(NO_WMI_INDEX);
    static WMI_LAST_BRIGHTNESS: AtomicU8 = AtomicU8::new(INVALID_BRIGHTNESS);
    static WMI_WRITE_GATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    static WMI_PROBE_GATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    static WMI_BOUND_DEVICE: OnceLock<Mutex<String>> = OnceLock::new();

    struct PhysicalMonitorGroup {
        device_name: String,
        width: i32,
        height: i32,
        primary: bool,
        monitors: Vec<PHYSICAL_MONITOR>,
    }

    impl Drop for PhysicalMonitorGroup {
        fn drop(&mut self) {
            if !self.monitors.is_empty() {
                unsafe {
                    let _ = DestroyPhysicalMonitors(&self.monitors);
                }
            }
        }
    }

    unsafe extern "system" fn collect_monitor(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> WinBool {
        if !hmonitor.is_invalid() {
            let monitors = &mut *(lparam.0 as *mut Vec<HMONITOR>);
            monitors.push(hmonitor);
        }
        WinBool(1)
    }

    fn enumerate_hmonitors() -> Vec<HMONITOR> {
        let mut handles: Vec<HMONITOR> = Vec::new();
        let data = LPARAM((&mut handles as *mut Vec<HMONITOR>) as isize);
        unsafe {
            let _ = EnumDisplayMonitors(HDC::default(), None, Some(collect_monitor), data);
        }
        handles
    }

    fn utf16_string(bytes: &[u16]) -> String {
        let end = bytes.iter().position(|value| *value == 0).unwrap_or(bytes.len());
        String::from_utf16_lossy(&bytes[..end])
    }

    fn monitor_geometry(hmonitor: HMONITOR) -> (String, i32, i32, bool) {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let ok = unsafe {
            GetMonitorInfoW(
                hmonitor,
                &mut info.monitorInfo as *mut _ as *mut _,
            )
            .as_bool()
        };
        if !ok {
            return (String::new(), 0, 0, false);
        }
        let rect = info.monitorInfo.rcMonitor;
        let primary = info.monitorInfo.dwFlags & 1 != 0;
        (
            utf16_string(&info.szDevice),
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
            primary,
        )
    }

    fn logical_device_name(index: usize) -> (String, bool) {
        let mut device = DISPLAY_DEVICEW::default();
        device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let ok = unsafe {
            EnumDisplayDevicesW(
                PCWSTR::null(),
                index as u32,
                &mut device,
                0,
            )
            .as_bool()
        };
        if !ok {
            return (String::new(), false);
        }
        (
            utf16_string(&device.DeviceName),
            device.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
        )
    }

    fn collect_groups() -> Vec<PhysicalMonitorGroup> {
        let mut groups = Vec::new();
        for (logical_index, hmonitor) in enumerate_hmonitors().into_iter().enumerate() {
            let mut count = 0u32;
            let count_ok = unsafe {
                GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).is_ok()
            };
            if !count_ok || count == 0 {
                continue;
            }
            let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
            let fetched = unsafe {
                GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut monitors).is_ok()
            };
            if !fetched {
                continue;
            }
            let (device_name, width, height, primary) = monitor_geometry(hmonitor);
            let (fallback_name, fallback_primary) = logical_device_name(logical_index);
            groups.push(PhysicalMonitorGroup {
                device_name: if device_name.is_empty() {
                    fallback_name
                } else {
                    device_name
                },
                width,
                height,
                primary: primary || fallback_primary,
                monitors,
            });
        }
        groups
    }

    fn describe_groups(
        groups: &[PhysicalMonitorGroup],
    ) -> (Vec<DisplayInfo>, Vec<(usize, usize)>) {
        let mut displays = Vec::new();
        let mut locations = Vec::new();
        let mut physical_index = 0usize;
        for (group_index, group) in groups.iter().enumerate() {
            for (monitor_index, monitor) in group.monitors.iter().enumerate() {
                let physical_desc = monitor.szPhysicalMonitorDescription;
                let physical_name = utf16_string(&physical_desc);
                let current = monitor_current_brightness(monitor.hPhysicalMonitor);
                displays.push(DisplayInfo {
                    index: physical_index,
                    name: if physical_name.is_empty() {
                        format!("Display {}", physical_index + 1)
                    } else {
                        physical_name.clone()
                    },
                    device_name: group.device_name.clone(),
                    physical_name,
                    width: group.width,
                    height: group.height,
                    primary: group.primary && monitor_index == 0,
                    supports_brightness: current.is_some(),
                    wmi_brightness_capable: false,
                    current_brightness: current,
                });
                locations.push((group_index, monitor_index));
                physical_index = physical_index.saturating_add(1);
            }
        }
        (displays, locations)
    }

    fn monitor_current_brightness(handle: HANDLE) -> Option<u8> {
        let mut minimum = 0u32;
        let mut current = 0u32;
        let mut maximum = 0u32;
        let ok = unsafe {
            GetMonitorBrightness(handle, &mut minimum, &mut current, &mut maximum) != 0
        };
        if !ok || maximum == 0 {
            return None;
        }
        let normalized = ((current.saturating_sub(minimum) as f64
            / (maximum.saturating_sub(minimum).max(1)) as f64)
            * 100.0)
            .round()
            .clamp(0.0, 100.0);
        Some(normalized as u8)
    }

    fn run_powershell(script: &str, timeout: Duration) -> Option<String> {
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    if let Err(error) = child.kill() {
                        warn!(%error, timeout_ms = timeout.as_millis(), "终止超时 PowerShell 失败");
                    }
                    if let Err(error) = child.wait() {
                        warn!(%error, "回收超时 PowerShell 子进程失败");
                    }
                    warn!(timeout_ms = timeout.as_millis(), "WMI 亮度 PowerShell 调用超时");
                    return None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => {
                    warn!(%error, "等待 PowerShell 子进程失败");
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let output = child.wait_with_output().ok()?;
        if !output.status.success() {
            debug!(
                status = ?status,
                "WMI display brightness fallback command failed"
            );
            return None;
        }
        String::from_utf8(output.stdout).ok().map(|text| text.trim().to_string())
    }

    fn query_wmi_brightness() -> Option<u8> {
        let script = "(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness \
            -ErrorAction Stop | Select-Object -First 1 -ExpandProperty CurrentBrightness)";
        run_powershell(script, POWERSHELL_QUERY_TIMEOUT)?
            .parse::<u8>()
            .ok()
            .map(|value| value.min(100))
    }

    fn reserve_wmi_probe() -> bool {
        let gate = WMI_PROBE_GATE.get_or_init(|| Mutex::new(None));
        let mut last_probe = gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if last_probe
            .is_some_and(|previous| previous.elapsed() < WMI_PROBE_MIN_INTERVAL)
        {
            return false;
        }
        *last_probe = Some(Instant::now());
        true
    }

    fn bound_device() -> &'static Mutex<String> {
        WMI_BOUND_DEVICE.get_or_init(|| Mutex::new(String::new()))
    }

    fn bind_wmi_brightness(displays: &mut Vec<DisplayInfo>) {
        if displays.is_empty() {
            WMI_BRIGHTNESS_INDEX.store(0, Ordering::Release);
            *bound_device()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = String::new();
            let cached = WMI_LAST_BRIGHTNESS.load(Ordering::Acquire);
            let current = if WMI_BRIGHTNESS_READY.load(Ordering::Acquire)
                && cached != INVALID_BRIGHTNESS
            {
                Some(cached)
            } else if reserve_wmi_probe() {
                query_wmi_brightness()
            } else {
                None
            };
            if let Some(current) = current {
                WMI_BRIGHTNESS_READY.store(true, Ordering::Release);
                WMI_LAST_BRIGHTNESS.store(current, Ordering::Release);
                displays.push(DisplayInfo {
                    index: 0,
                    name: "Internal display".into(),
                    device_name: String::new(),
                    physical_name: "WMI".into(),
                    width: 0,
                    height: 0,
                    primary: true,
                    supports_brightness: true,
                    wmi_brightness_capable: true,
                    current_brightness: Some(current),
                });
            } else {
                WMI_BRIGHTNESS_READY.store(false, Ordering::Release);
            }
            return;
        }

        let unsupported: Vec<usize> = displays
            .iter()
            .filter(|display| !display.supports_brightness)
            .map(|display| display.index)
            .collect();
        let candidate_index = if unsupported.len() == 1 {
            Some(unsupported[0])
        } else {
            displays
                .iter()
                .find(|display| display.primary && !display.supports_brightness)
                .map(|display| display.index)
        };
        let Some(candidate_index) = candidate_index else {
            WMI_BRIGHTNESS_INDEX.store(NO_WMI_INDEX, Ordering::Release);
            WMI_BRIGHTNESS_READY.store(false, Ordering::Release);
            *bound_device()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = String::new();
            return;
        };
        let Some(candidate) = displays
            .iter_mut()
            .find(|display| display.index == candidate_index)
        else {
            return;
        };
        let device_name = candidate.device_name.clone();
        let cache_matches = WMI_BRIGHTNESS_READY.load(Ordering::Acquire)
            && WMI_BRIGHTNESS_INDEX.load(Ordering::Acquire) == candidate_index
            && *bound_device()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                == device_name
            && WMI_LAST_BRIGHTNESS.load(Ordering::Acquire) != INVALID_BRIGHTNESS;
        WMI_BRIGHTNESS_INDEX.store(candidate_index, Ordering::Release);
        *bound_device()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = device_name;
        if !cache_matches {
            WMI_LAST_BRIGHTNESS.store(INVALID_BRIGHTNESS, Ordering::Release);
        }
        candidate.wmi_brightness_capable = true;
        let current = if cache_matches {
            Some(WMI_LAST_BRIGHTNESS.load(Ordering::Acquire))
        } else if reserve_wmi_probe() {
            query_wmi_brightness()
        } else {
            None
        };
        if let Some(current) = current {
            WMI_BRIGHTNESS_READY.store(true, Ordering::Release);
            WMI_LAST_BRIGHTNESS.store(current, Ordering::Release);
            candidate.supports_brightness = true;
            candidate.current_brightness = Some(current);
        } else if !cache_matches {
            WMI_BRIGHTNESS_READY.store(false, Ordering::Release);
        }
    }

    fn throttle_wmi_write() {
        let gate = WMI_WRITE_GATE.get_or_init(|| Mutex::new(None));
        let mut last_write = gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = *last_write {
            let elapsed = previous.elapsed();
            if elapsed < WMI_WRITE_MIN_INTERVAL {
                std::thread::sleep(WMI_WRITE_MIN_INTERVAL - elapsed);
            }
        }
        *last_write = Some(Instant::now());
    }

    fn wmi_set_brightness(value: u8, force_in_recovery: bool) -> bool {
        if !force_in_recovery && !WMI_BRIGHTNESS_READY.load(Ordering::Acquire) {
            debug!("硬件探测未确认 WMI 亮度通道，跳过 PowerShell 写入");
            return false;
        }
        let safe_value = value.min(100);
        throttle_wmi_write();
        let script = format!(
            "$m = Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods \
             -ErrorAction Stop | Select-Object -First 1; \
             if ($null -eq $m) {{ exit 2 }}; \
             $r = Invoke-CimMethod -InputObject $m -MethodName WmiSetBrightness \
             -Arguments @{{ Timeout = [uint32]0; Brightness = [byte]{safe_value} }} \
             -ErrorAction Stop; \
             if ($r.ReturnValue -ne 0) {{ exit 3 }}"
        );
        let timeout = if force_in_recovery {
            POWERSHELL_RECOVERY_TIMEOUT
        } else {
            POWERSHELL_QUERY_TIMEOUT
        };
        let succeeded = run_powershell(&script, timeout).is_some();
        if succeeded {
            WMI_BRIGHTNESS_READY.store(true, Ordering::Release);
            WMI_LAST_BRIGHTNESS.store(safe_value, Ordering::Release);
        }
        succeeded
    }

    pub fn enumerate_displays() -> Vec<DisplayInfo> {
        let groups = collect_groups();
        let (mut displays, _) = describe_groups(&groups);
        bind_wmi_brightness(&mut displays);
        displays
    }

    pub fn get_display_brightness(index: usize) -> Option<u8> {
        let groups = collect_groups();
        let mut physical_index = 0usize;
        for group in &groups {
            for monitor in &group.monitors {
                if physical_index == index {
                    if let Some(value) = monitor_current_brightness(monitor.hPhysicalMonitor) {
                        return Some(value);
                    }
                }
                physical_index = physical_index.saturating_add(1);
            }
        }
        enumerate_displays()
            .into_iter()
            .find(|display| display.index == index && display.wmi_brightness_capable)
            .and_then(|display| display.current_brightness)
    }

    pub fn set_display_brightness(index: usize, value: u8) -> bool {
        let clamped = value.min(100);
        let groups = collect_groups();
        let mut physical_index = 0usize;
        for group in &groups {
            for monitor in &group.monitors {
                if physical_index == index {
                    let ok = unsafe {
                        SetMonitorBrightness(monitor.hPhysicalMonitor, clamped as u32) != 0
                    };
                    if ok {
                        return true;
                    }
                }
                physical_index = physical_index.saturating_add(1);
            }
        }
        if WMI_BRIGHTNESS_INDEX.load(Ordering::Acquire) == index
            && wmi_set_brightness(clamped, false)
        {
            return true;
        }
        warn!(display = index, "目标显示器不提供可用物理亮度通道");
        false
    }

    pub fn restore_monitors_brightness_dxva2(
        targets: &BTreeMap<usize, u8>,
        succeeded_indices: &mut HashSet<usize>,
    ) -> bool {
        let mut succeeded_keys = HashSet::new();
        restore_monitors_brightness_by_identity(
            targets,
            &BTreeMap::new(),
            &[],
            &mut succeeded_keys,
            succeeded_indices,
        )
    }

    pub fn restore_monitors_brightness_by_identity(
        index_targets: &BTreeMap<usize, u8>,
        device_targets: &BTreeMap<String, u8>,
        display_names: &[String],
        succeeded_keys: &mut HashSet<String>,
        succeeded_indices: &mut HashSet<usize>,
    ) -> bool {
        let groups = collect_groups();
        let (mut displays, locations) = describe_groups(&groups);
        bind_wmi_brightness(&mut displays);
        if displays.is_empty() {
            let target_values: Vec<u8> = index_targets
                .values()
                .chain(device_targets.values())
                .copied()
                .collect();
            let unique_target = target_values.first().copied().filter(|first| {
                target_values.iter().all(|value| value == first)
            });
            let Some(target) = unique_target else {
                return true;
            };
            let key = "wmi:only".to_string();
            if !succeeded_keys.contains(&key) {
                if wmi_set_brightness(target.min(100), true) {
                    succeeded_keys.insert(key);
                    succeeded_indices.insert(0);
                }
            }
            return succeeded_keys.contains("wmi:only");
        }

        let has_device_identity = !device_targets.is_empty();
        let mut device_counts: HashMap<&str, usize> = HashMap::new();
        for display in &displays {
            if !display.device_name.trim().is_empty() {
                *device_counts.entry(display.device_name.as_str()).or_insert(0) += 1;
            }
        }
        let mut device_ordinals: HashMap<String, usize> = HashMap::new();
        let mut all_resolved = true;
        for (position, display) in displays.iter().enumerate() {
            let ordinal = device_ordinals
                .entry(display.device_name.clone())
                .or_insert(0);
            let current_ordinal = *ordinal;
            *ordinal = ordinal.saturating_add(1);

            let device_target = if display.device_name.trim().is_empty()
                || device_counts
                    .get(display.device_name.as_str())
                    .copied()
                    .unwrap_or(0)
                    != 1
            {
                None
            } else {
                device_targets
                    .get(&display.device_name)
                    .copied()
                    .map(|value| {
                        (
                            format!(
                                "device:{}|{}|{}",
                                display.device_name,
                                display.physical_name.trim(),
                                current_ordinal
                            ),
                            value.min(100),
                        )
                    })
            };
            let target = if let Some(device_target) = device_target {
                Some(device_target)
            } else {
                index_targets.get(&display.index).copied().and_then(|value| {
                    let can_fallback = if !has_device_identity {
                        true
                    } else {
                        display_names
                            .get(display.index)
                            .map(|name| name.trim())
                            .filter(|name| !name.is_empty())
                            .is_some_and(|expected| {
                                expected.eq_ignore_ascii_case(display.physical_name.trim())
                                    || expected.eq_ignore_ascii_case(display.name.trim())
                            })
                    };
                    can_fallback.then(|| {
                        (
                            format!(
                                "index:{}|{}",
                                display.index,
                                display.physical_name.trim()
                            ),
                            value.min(100),
                        )
                    })
                })
            };
            let Some((key, target)) = target else {
                continue;
            };
            if succeeded_keys.contains(&key) {
                continue;
            }

            let (group_index, monitor_index) = locations[position];
            let monitor = &groups[group_index].monitors[monitor_index];
            let mut succeeded = unsafe {
                SetMonitorBrightness(monitor.hPhysicalMonitor, target as u32) != 0
            };
            if !succeeded && display.wmi_brightness_capable {
                succeeded = wmi_set_brightness(target, true);
            }
            if succeeded {
                succeeded_keys.insert(key);
                succeeded_indices.insert(display.index);
            } else {
                all_resolved = false;
            }
        }
        all_resolved
    }

}

#[cfg(not(windows))]
mod native {
    use super::DisplayInfo;
    use std::collections::{BTreeMap, HashSet};

    pub fn enumerate_displays() -> Vec<DisplayInfo> {
        Vec::new()
    }

    pub fn get_display_brightness(_index: usize) -> Option<u8> {
        None
    }

    pub fn set_display_brightness(_index: usize, _value: u8) -> bool {
        false
    }

    pub fn restore_monitors_brightness_dxva2(
        _targets: &BTreeMap<usize, u8>,
        _succeeded_indices: &mut HashSet<usize>,
    ) -> bool {
        false
    }

    pub fn restore_monitors_brightness_by_identity(
        _index_targets: &BTreeMap<usize, u8>,
        _device_targets: &BTreeMap<String, u8>,
        _display_names: &[String],
        _succeeded_keys: &mut HashSet<String>,
        _succeeded_indices: &mut HashSet<usize>,
    ) -> bool {
        false
    }
}

pub use native::{
    enumerate_displays, get_display_brightness, restore_monitors_brightness_by_identity,
    restore_monitors_brightness_dxva2, set_display_brightness,
};

/// 逐屏恢复的便捷入口：仅把实际写入成功的物理索引交给调用方。
pub fn restore_monitors_brightness(
    targets: &BTreeMap<usize, u8>,
) -> (bool, HashSet<usize>) {
    let mut succeeded = HashSet::new();
    let any = restore_monitors_brightness_dxva2(targets, &mut succeeded);
    (any, succeeded)
}
