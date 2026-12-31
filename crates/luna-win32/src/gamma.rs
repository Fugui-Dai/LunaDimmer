//! 逐屏 GDI Gamma：原始 ICC 基线备份、普朗克色温缩放、0.35 蓝通道保护与驱动拒绝回退。

use std::collections::BTreeMap;
use std::sync::Mutex;

use luna_domain::gamma::GammaLut;

/// 持有所有已备份显示器原始 LUT 的线程安全控制器。
#[derive(Default)]
pub struct GammaController {
    backups: Mutex<BTreeMap<String, GammaLut>>,
}

impl GammaController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn backup_all(&self) -> bool {
        native::backup_all().map_or(false, |snapshot| {
            if snapshot.is_empty() {
                false
            } else {
                let mut guard = self
                    .backups
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = snapshot;
                true
            }
        })
    }

    pub fn backup_missing(&self) -> bool {
        let existing = self.snapshot();
        let missing = native::backup_missing(&existing);
        if missing.is_empty() {
            return false;
        }
        let mut guard = self
            .backups
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (name, lut) in missing {
            guard.entry(name).or_insert(lut);
        }
        true
    }

    pub fn snapshot(&self) -> BTreeMap<String, GammaLut> {
        self.backups
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn install_snapshot(&self, snapshot: BTreeMap<String, GammaLut>) -> bool {
        if snapshot.is_empty() {
            return false;
        }
        let mut guard = self
            .backups
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = snapshot;
        true
    }

    /// 原始基线文件缺失时，只允许用中性 LUT 建立安全恢复基线。
    pub fn install_neutral_snapshot(&self) -> bool {
        self.install_snapshot(native::neutral_snapshot())
    }

    pub fn restore_system(&self) -> bool {
        if self.snapshot().is_empty() && !self.backup_all() {
            return false;
        }
        native::restore_snapshot(&self.snapshot())
    }

    pub fn apply_uniform(&self, warmth: u8, brightness_factor: f64) -> bool {
        if self.snapshot().is_empty() && !self.backup_all() {
            return false;
        }
        let snapshot = self.snapshot();
        native::apply_uniform(
            &snapshot,
            warmth.min(100),
            brightness_factor.clamp(0.05, 1.0),
        )
    }

    pub fn apply_independent(
        &self,
        targets: &BTreeMap<String, (u8, f64)>,
    ) -> bool {
        if self.snapshot().is_empty() && !self.backup_all() {
            return false;
        }
        native::apply_independent(&self.snapshot(), targets)
    }
}

#[cfg(windows)]
mod native {
    use std::collections::BTreeMap;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use luna_domain::gamma::{
        blend_ramp_toward_base, identity_gamma_lut, scale_gamma_lut, GammaLut,
        GAMMA_FALLBACK_STRENGTHS, GAMMA_LUT_SIZE,
    };
    use tracing::{debug, warn};
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateDCW, DeleteDC, EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ACTIVE, HDC,
    };
    use windows::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};

    struct DisplayDc(HDC);

    impl Drop for DisplayDc {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }

    fn utf16_string(bytes: &[u16]) -> String {
        let end = bytes.iter().position(|value| *value == 0).unwrap_or(bytes.len());
        String::from_utf16_lossy(&bytes[..end])
    }

    fn active_device_names() -> Vec<String> {
        let mut devices = Vec::new();
        for index in 0u32..64 {
            let mut device = DISPLAY_DEVICEW::default();
            device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            let ok = unsafe {
                EnumDisplayDevicesW(
                    PCWSTR::null(),
                    index,
                    &mut device,
                    0,
                )
                .as_bool()
            };
            if !ok {
                break;
            }
            if device.StateFlags & DISPLAY_DEVICE_ACTIVE == 0 {
                continue;
            }
            let name = utf16_string(&device.DeviceName);
            if !name.is_empty() && !devices.contains(&name) {
                devices.push(name);
            }
        }
        devices
    }

    fn open_display_dc(name: &str) -> Option<DisplayDc> {
        let wide: Vec<u16> = OsStr::new(name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hdc = unsafe {
            CreateDCW(
                windows::core::w!("DISPLAY"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                None,
            )
        };
        if hdc.is_invalid() {
            None
        } else {
            Some(DisplayDc(hdc))
        }
    }

    fn read_device_ramp(name: &str) -> Option<GammaLut> {
        let dc = open_display_dc(name)?;
        let mut lut = [0u16; GAMMA_LUT_SIZE];
        let ok = unsafe {
            GetDeviceGammaRamp(
                dc.0,
                lut.as_mut_ptr() as *mut core::ffi::c_void,
            )
            .as_bool()
        };
        if ok {
            Some(lut)
        } else {
            None
        }
    }

    fn write_device_ramp(name: &str, lut: &GammaLut) -> bool {
        let Some(dc) = open_display_dc(name) else {
            return false;
        };
        unsafe {
            SetDeviceGammaRamp(
                dc.0,
                lut.as_ptr() as *const core::ffi::c_void,
            )
            .as_bool()
        }
    }

    pub fn backup_all() -> Option<BTreeMap<String, GammaLut>> {
        let names = active_device_names();
        if names.is_empty() {
            return None;
        }
        let mut snapshot = BTreeMap::new();
        let neutral = identity_gamma_lut();
        for name in names {
            let lut = match read_device_ramp(&name) {
                Some(value) => value,
                None => {
                    warn!(
                        display = %name,
                        "GetDeviceGammaRamp failed; neutral LUT is retained as a safe baseline"
                    );
                    neutral
                }
            };
            snapshot.insert(name, lut);
        }
        Some(snapshot)
    }

    pub fn neutral_snapshot() -> BTreeMap<String, GammaLut> {
        let neutral = identity_gamma_lut();
        active_device_names()
            .into_iter()
            .map(|name| (name, neutral))
            .collect()
    }

    pub fn backup_missing(
        existing: &BTreeMap<String, GammaLut>,
    ) -> BTreeMap<String, GammaLut> {
        let mut missing = BTreeMap::new();
        for name in active_device_names() {
            if existing.contains_key(&name) {
                continue;
            }
            if let Some(lut) = read_device_ramp(&name) {
                missing.insert(name, lut);
            } else {
                debug!(
                    display = %name,
                    "new display Gamma baseline unavailable during hot-plug refresh"
                );
            }
        }
        missing
    }

    pub fn restore_snapshot(snapshot: &BTreeMap<String, GammaLut>) -> bool {
        if snapshot.is_empty() {
            return false;
        }
        let mut all_ok = true;
        for (name, baseline) in snapshot {
            let restored = write_device_ramp(name, baseline);
            if !restored {
                all_ok = false;
                warn!(display = %name, "SetDeviceGammaRamp baseline restore failed");
            }
        }
        all_ok
    }

    fn apply_one(
        name: &str,
        baseline: &GammaLut,
        warmth: u8,
        brightness_factor: f64,
    ) -> bool {
        let target = scale_gamma_lut(
            baseline,
            warmth.min(100),
            brightness_factor.clamp(0.05, 1.0),
        );
        for strength in GAMMA_FALLBACK_STRENGTHS {
            let candidate = blend_ramp_toward_base(&target, baseline, strength);
            if write_device_ramp(name, &candidate) {
                return true;
            }
            debug!(
                display = %name,
                strength,
                "driver rejected Gamma ramp; retrying with a gentler strength"
            );
        }
        warn!(display = %name, "all Gamma fallback strengths were rejected by the driver");
        false
    }

    pub fn apply_uniform(
        snapshot: &BTreeMap<String, GammaLut>,
        warmth: u8,
        brightness_factor: f64,
    ) -> bool {
        let mut all_ok = !snapshot.is_empty();
        for (name, baseline) in snapshot {
            if !apply_one(name, baseline, warmth, brightness_factor) {
                all_ok = false;
            }
        }
        all_ok
    }

    pub fn apply_independent(
        snapshot: &BTreeMap<String, GammaLut>,
        targets: &BTreeMap<String, (u8, f64)>,
    ) -> bool {
        let mut applied = 0usize;
        let mut requested = 0usize;
        for (name, baseline) in snapshot {
            let Some((warmth, brightness_factor)) = targets.get(name) else {
                continue;
            };
            requested = requested.saturating_add(1);
            if apply_one(name, baseline, *warmth, *brightness_factor) {
                applied = applied.saturating_add(1);
            }
        }
        requested > 0 && applied == requested
    }
}

#[cfg(not(windows))]
mod native {
    use std::collections::BTreeMap;
    use luna_domain::gamma::GammaLut;

    pub fn backup_all() -> Option<BTreeMap<String, GammaLut>> {
        None
    }

    pub fn neutral_snapshot() -> BTreeMap<String, GammaLut> {
        BTreeMap::new()
    }

    pub fn backup_missing(
        _existing: &BTreeMap<String, GammaLut>,
    ) -> BTreeMap<String, GammaLut> {
        BTreeMap::new()
    }

    pub fn restore_snapshot(_snapshot: &BTreeMap<String, GammaLut>) -> bool {
        false
    }

    pub fn apply_uniform(
        _snapshot: &BTreeMap<String, GammaLut>,
        _warmth: u8,
        _brightness_factor: f64,
    ) -> bool {
        false
    }

    pub fn apply_independent(
        _snapshot: &BTreeMap<String, GammaLut>,
        _targets: &BTreeMap<String, (u8, f64)>,
    ) -> bool {
        false
    }
}
