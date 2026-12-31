//! 昼夜节律自适应光学曲线引擎（11 锚点余弦插值 + 跨午夜作息 + 60 分钟手动让权）。

use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use serde::{Deserialize, Serialize};

use crate::gamma::warmth_to_display_kelvin;

pub const DEFAULT_WAKE_HOUR: f64 = 7.5;
pub const DEFAULT_SLEEP_HOUR: f64 = 23.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircadianMode {
    Both,
    WarmthOnly,
}

impl Default for CircadianMode {
    fn default() -> Self {
        Self::Both
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CircadianTarget {
    pub brightness: u8,
    pub warmth: u8,
    pub enhanced_2x: bool,
    pub kelvin: u16,
    pub phase: String,
}

const KEYFRAMES: [(f64, f64, f64, &str); 11] = [
    (0.0, 12.0, 72.0, "midnight"),
    (2.5, 8.0, 78.0, "midnight"),
    (5.5, 18.0, 58.0, "dawn"),
    (7.5, 58.0, 22.0, "morning"),
    (9.5, 85.0, 5.0, "day"),
    (12.5, 92.0, 0.0, "noon"),
    (15.5, 84.0, 8.0, "afternoon"),
    (18.0, 62.0, 26.0, "dusk"),
    (20.0, 40.0, 46.0, "evening"),
    (22.0, 22.0, 64.0, "night"),
    (24.0, 12.0, 72.0, "midnight"),
];

fn cosine_lerp(a: f64, b: f64, t: f64) -> f64 {
    let clamped = t.clamp(0.0, 1.0);
    let mu = (1.0 - (clamped * std::f64::consts::PI).cos()) * 0.5;
    a * (1.0 - mu) + b * mu
}

pub fn normalize_schedule(wake_hour: f64, sleep_hour: f64) -> (f64, f64) {
    let w = if wake_hour.is_finite() {
        wake_hour.rem_euclid(24.0)
    } else {
        DEFAULT_WAKE_HOUR
    };
    let s = if sleep_hour.is_finite() {
        sleep_hour.rem_euclid(24.0)
    } else {
        DEFAULT_SLEEP_HOUR
    };
    if (s - w).rem_euclid(24.0) < 0.5 {
        (DEFAULT_WAKE_HOUR, DEFAULT_SLEEP_HOUR)
    } else {
        (w, s)
    }
}

fn map_to_reference_hour(hour: f64, wake_hour: f64, sleep_hour: f64) -> f64 {
    let ref_day = DEFAULT_SLEEP_HOUR - DEFAULT_WAKE_HOUR;
    let ref_night = 24.0 - ref_day;
    let day_len = (sleep_hour - wake_hour).rem_euclid(24.0);
    let night_len = 24.0 - day_len;
    let relative = (hour - wake_hour).rem_euclid(24.0);
    let ref_rel = if relative <= day_len {
        (relative / day_len) * ref_day
    } else {
        ref_day + ((relative - day_len) / night_len) * ref_night
    };
    (DEFAULT_WAKE_HOUR + ref_rel).rem_euclid(24.0)
}

pub fn compute_circadian_target_at(hour: f64, wake_hour: f64, sleep_hour: f64) -> CircadianTarget {
    let (wake, sleep) = normalize_schedule(wake_hour, sleep_hour);
    let ref_hour = map_to_reference_hour(hour.rem_euclid(24.0), wake, sleep);

    let mut left = KEYFRAMES[0];
    let mut right = KEYFRAMES[KEYFRAMES.len() - 1];
    for window in KEYFRAMES.windows(2) {
        if window[0].0 <= ref_hour && ref_hour <= window[1].0 {
            left = window[0];
            right = window[1];
            break;
        }
    }

    let span = (right.0 - left.0).max(1e-6);
    let t = (ref_hour - left.0) / span;
    let brightness = cosine_lerp(left.1, right.1, t).round().clamp(1.0, 100.0) as u8;
    let warmth = cosine_lerp(left.2, right.2, t).round().clamp(0.0, 100.0) as u8;
    let enhanced_2x = brightness <= 10 && warmth >= 65;
    let phase = if t < 0.5 { left.3 } else { right.3 }.to_string();

    CircadianTarget {
        brightness,
        warmth,
        enhanced_2x,
        kelvin: warmth_to_display_kelvin(warmth),
        phase,
    }
}

pub fn preview_24h_curve(wake_hour: f64, sleep_hour: f64) -> Vec<(u8, CircadianTarget)> {
    (0..24)
        .map(|h| (h, compute_circadian_target_at(h as f64, wake_hour, sleep_hour)))
        .collect()
}

pub struct CircadianScheduler {
    pub enabled: bool,
    pub mode: CircadianMode,
    pub wake_hour: f64,
    pub sleep_hour: f64,
    pub override_minutes: u32,
    paused_until: Option<Instant>,
}

impl CircadianScheduler {
    pub fn new(
        enabled: bool,
        mode: CircadianMode,
        wake_hour: f64,
        sleep_hour: f64,
        override_minutes: u32,
    ) -> Self {
        let (w, s) = normalize_schedule(wake_hour, sleep_hour);
        Self {
            enabled,
            mode,
            wake_hour: w,
            sleep_hour: s,
            override_minutes: override_minutes.clamp(5, 240),
            paused_until: None,
        }
    }

    pub fn notify_manual_adjustment(&mut self) {
        if self.enabled {
            self.paused_until =
                Some(Instant::now() + Duration::from_secs((self.override_minutes as u64) * 60));
        }
    }

    pub fn clear_override(&mut self) {
        self.paused_until = None;
    }

    pub fn poll(&mut self, current_brightness: u8, current_warmth: u8, force: bool) -> Option<CircadianTarget> {
        if !self.enabled {
            return None;
        }
        if !force {
            if let Some(until) = self.paused_until {
                if Instant::now() < until {
                    return None;
                }
                self.paused_until = None;
            }
        } else {
            self.paused_until = None;
        }

        let now = Local::now();
        let hour = now.hour() as f64 + now.minute() as f64 / 60.0 + now.second() as f64 / 3600.0;
        let target = compute_circadian_target_at(hour, self.wake_hour, self.sleep_hour);

        if !force {
            let changed = match self.mode {
                CircadianMode::WarmthOnly => target.warmth.abs_diff(current_warmth) >= 2,
                CircadianMode::Both => {
                    target.brightness.abs_diff(current_brightness) >= 2
                        || target.warmth.abs_diff(current_warmth) >= 2
                }
            };
            if !changed {
                return None;
            }
        }

        Some(target)
    }
}
