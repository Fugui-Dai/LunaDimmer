//! 软硬双轨无缝调光曲线与安全底限（严格保持标准 0.80 / 2x 0.82 人机安全上限）。

/// 双轨计算结果：硬件物理背光百分比 (0..=100) 与软件遮罩不透明度 (0.0..=0.82)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualTrackLevels {
    pub hardware_brightness: u8,
    pub overlay_opacity: f32,
}

/// 根据滑块亮度 (1..=100) 与 2x 深度压暗开关计算双轨目标值。
///
/// 公式 1:1 对齐 `E:\LunaDimmer\src\core\brightness_engine.py::compute_levels`：
/// - 标准模式：`b >= 10` 仅硬件调光；`1..=9` 硬件 0 + 遮罩 `0.15..=0.80`。
/// - 2x 深度压暗：`b >= 40` 硬件线性下潜 `(b - 40) / 60 * 100`；`1..=39` 硬件 0 + 遮罩 `0.18..=0.82`。
pub fn compute_levels(brightness: u8, enhanced_2x: bool) -> DualTrackLevels {
    let b = brightness.clamp(1, 100) as f64;
    if enhanced_2x {
        if b >= 40.0 {
            let hw = (((b - 40.0) / 60.0) * 100.0).round().clamp(0.0, 100.0) as u8;
            DualTrackLevels {
                hardware_brightness: hw,
                overlay_opacity: 0.0,
            }
        } else {
            let raw = 0.18 + ((40.0 - b) / 39.0) * 0.64;
            let ov = ((raw * 10_000.0).round() / 10_000.0).min(0.82) as f32;
            DualTrackLevels {
                hardware_brightness: 0,
                overlay_opacity: ov,
            }
        }
    } else if b >= 10.0 {
        DualTrackLevels {
            hardware_brightness: b as u8,
            overlay_opacity: 0.0,
        }
    } else {
        let raw = 0.15 + ((10.0 - b) / 9.0) * 0.65;
        let ov = ((raw * 10_000.0).round() / 10_000.0).min(0.80) as f32;
        DualTrackLevels {
            hardware_brightness: 0,
            overlay_opacity: ov,
        }
    }
}

/// 按相对偏移计算同步屏亮度，严格夹逼至 1..=100。
pub fn compute_synced_brightness(anchor_value: i32, display_offset: i32) -> u8 {
    (anchor_value + display_offset).clamp(1, 100) as u8
}
