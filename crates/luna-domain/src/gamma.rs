//! Tanner Helland 普朗克黑体色温曲线、GDI 稳定区间保护与逐屏 ICC 基线 LUT 乘性缩放。

pub const GAMMA_CHANNEL_LEN: usize = 256;
pub const GAMMA_LUT_SIZE: usize = GAMMA_CHANNEL_LEN * 3;
pub const GDI_MIN_BLUE_FACTOR: f64 = 0.35;
pub const GDI_MIN_GREEN_FACTOR: f64 = 0.65;
pub const GAMMA_FALLBACK_STRENGTHS: [f64; 3] = [1.0, 0.72, 0.50];

pub type GammaLut = [u16; GAMMA_LUT_SIZE];

/// 生成恒等线性 Gamma 查找表 (0..=65535)。
pub fn identity_gamma_lut() -> GammaLut {
    let mut lut = [0u16; GAMMA_LUT_SIZE];
    for i in 0..GAMMA_CHANNEL_LEN {
        let v = (((i as f64) / 255.0) * 65535.0) as u16;
        lut[i] = v;
        lut[GAMMA_CHANNEL_LEN + i] = v;
        lut[GAMMA_CHANNEL_LEN * 2 + i] = v;
    }
    lut
}

/// 将 0..=100 色温滑块线性映射至 6500K..=1800K。
pub fn warmth_to_kelvin_linear(warmth: u8) -> f64 {
    let clamped = (warmth.min(100)) as f64;
    6500.0 - (clamped / 100.0) * (6500.0 - 1800.0)
}

/// 将 0..=100 色温滑块映射为感知相关色温 (CCT, 用于界面显示)。
pub fn warmth_to_display_kelvin(warmth: u8) -> u16 {
    let w = (warmth.min(100) as f64) / 100.0;
    (6500.0 - (6500.0 - 1800.0) * w.powf(0.88)).round() as u16
}

/// Tanner Helland 普朗克黑体辐射 RGB 增益系数 (1000K..=40000K)。
pub fn kelvin_to_rgb_factors(kelvin: f64) -> (f64, f64, f64) {
    let temp = kelvin.clamp(1000.0, 40000.0) / 100.0;

    let r = if temp <= 66.0 {
        255.0
    } else {
        (329.698727446 * (temp - 60.0).powf(-0.1332047592)).clamp(0.0, 255.0)
    };

    let g = if temp <= 66.0 {
        (99.4708025861 * temp.ln() - 161.1195681661).clamp(0.0, 255.0)
    } else {
        (288.1221695283 * (temp - 60.0).powf(-0.0755148492)).clamp(0.0, 255.0)
    };

    let b = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        (138.5177312231 * (temp - 10.0).ln() - 305.0447927307).clamp(0.0, 255.0)
    };

    (r / 255.0, g / 255.0, b / 255.0)
}

/// 平滑映射到 Windows GDI `SetDeviceGammaRamp` 稳定区间，
/// 彻底避免 98%–100%（1800K–1894K）蓝通道归零被驱动静默拒绝。
pub fn gdi_safe_rgb_factors(warmth: u8, brightness_factor: f64) -> (f64, f64, f64) {
    let bf = brightness_factor.clamp(0.05, 1.0);
    let (r_raw, g_raw, b_raw) = kelvin_to_rgb_factors(warmth_to_kelvin_linear(warmth));
    let g_safe = GDI_MIN_GREEN_FACTOR + (1.0 - GDI_MIN_GREEN_FACTOR) * g_raw;
    let b_safe = GDI_MIN_BLUE_FACTOR + (1.0 - GDI_MIN_BLUE_FACTOR) * b_raw;
    (
        (r_raw * bf).clamp(0.05, 1.0),
        (g_safe * bf).clamp(0.05, 1.0),
        (b_safe * bf).clamp(0.05, 1.0),
    )
}

/// 基于标准线性基线计算完整 768-WORD Gamma LUT。
pub fn calculate_gamma_ramp(warmth: u8, brightness_factor: f64) -> GammaLut {
    let (rf, gf, bf) = gdi_safe_rgb_factors(warmth, brightness_factor);
    let mut lut = [0u16; GAMMA_LUT_SIZE];
    for i in 0..GAMMA_CHANNEL_LEN {
        let base = (i as f64 / 255.0) * 65535.0;
        lut[i] = (base * rf).min(65535.0) as u16;
        lut[GAMMA_CHANNEL_LEN + i] = (base * gf).min(65535.0) as u16;
        lut[GAMMA_CHANNEL_LEN * 2 + i] = (base * bf).min(65535.0) as u16;
    }
    lut
}

/// 按每块屏幕原始 ICC 校色基线 LUT 逐点乘性缩放，保护专业校色曲线。
pub fn scale_gamma_lut(base_lut: &GammaLut, warmth: u8, brightness_factor: f64) -> GammaLut {
    let (rf, gf, bf) = gdi_safe_rgb_factors(warmth, brightness_factor);
    let factors = [rf, gf, bf];
    let mut out = [0u16; GAMMA_LUT_SIZE];
    for (ch, factor) in factors.iter().enumerate() {
        let offset = ch * GAMMA_CHANNEL_LEN;
        for i in 0..GAMMA_CHANNEL_LEN {
            let scaled = (base_lut[offset + i] as f64 * factor).round().clamp(0.0, 65535.0);
            out[offset + i] = scaled as u16;
        }
    }
    out
}

/// 当显卡驱动拒绝过陡曲线时，按比例向基线平滑收拢。
pub fn blend_ramp_toward_base(target: &GammaLut, base: &GammaLut, strength: f64) -> GammaLut {
    let s = strength.clamp(0.0, 1.0);
    let mut out = [0u16; GAMMA_LUT_SIZE];
    for i in 0..GAMMA_LUT_SIZE {
        let b = base[i] as f64;
        let t = target[i] as f64;
        out[i] = (b + (t - b) * s).round().clamp(0.0, 65535.0) as u16;
    }
    out
}
