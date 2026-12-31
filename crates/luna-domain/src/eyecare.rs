//! 键鼠活跃感知 20-20-20 护眼休息状态机（离席归零 + 全屏免打扰 + Snooze）。

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EyeCareStats {
    pub breaks_reminded: u32,
    pub active_minutes: u32,
    pub remaining_seconds: u32,
}

pub struct EyeCareGuardian {
    pub enabled: bool,
    pub interval_minutes: u32,
    pub idle_reset_seconds: f64,
    active_seconds: f64,
    last_tick: Instant,
    breaks_reminded: u32,
    snoozed_until: Option<Instant>,
}

impl EyeCareGuardian {
    pub fn new(enabled: bool, interval_minutes: u32, idle_reset_seconds: f64) -> Self {
        Self {
            enabled,
            interval_minutes: interval_minutes.clamp(5, 120),
            idle_reset_seconds: idle_reset_seconds.max(30.0),
            active_seconds: 0.0,
            last_tick: Instant::now(),
            breaks_reminded: 0,
            snoozed_until: None,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.reset_timer();
    }

    pub fn set_interval_minutes(&mut self, minutes: u32) {
        self.interval_minutes = minutes.clamp(5, 120);
    }

    pub fn reset_timer(&mut self) {
        self.active_seconds = 0.0;
        self.snoozed_until = None;
        self.last_tick = Instant::now();
    }

    pub fn snooze(&mut self, minutes: u32) {
        let delay = minutes.clamp(1, 60);
        let target = Instant::now() + Duration::from_secs((delay as u64) * 60);
        self.snoozed_until = Some(match self.snoozed_until {
            Some(prev) if prev > target => prev,
            _ => target,
        });
        let floor = (self.interval_minutes as f64) * 60.0;
        if self.active_seconds < floor {
            self.active_seconds = floor;
        }
    }

    pub fn stats(&self) -> EyeCareStats {
        let now = Instant::now();
        let remaining = if let Some(until) = self.snoozed_until {
            if until > now {
                until.duration_since(now).as_secs().max(1) as u32
            } else {
                0
            }
        } else {
            let target = (self.interval_minutes as f64) * 60.0;
            (target - self.active_seconds).max(0.0).round() as u32
        };

        EyeCareStats {
            breaks_reminded: self.breaks_reminded,
            active_minutes: (self.active_seconds / 60.0).floor() as u32,
            remaining_seconds: remaining,
        }
    }

    /// 定时推进护眼状态机；触发提醒时返回已连续用屏分钟数。
    pub fn tick(&mut self, idle_seconds: f64, is_fullscreen: bool, is_stealth: bool) -> Option<u32> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(60.0);
        self.last_tick = now;

        if !self.enabled || is_stealth {
            return None;
        }

        if idle_seconds >= self.idle_reset_seconds {
            self.active_seconds = 0.0;
            self.snoozed_until = None;
            return None;
        }

        self.active_seconds += dt;
        let threshold = (self.interval_minutes as f64) * 60.0;

        if is_fullscreen {
            return None;
        }

        if let Some(until) = self.snoozed_until {
            if now < until {
                return None;
            }
            self.snoozed_until = None;
        }

        if self.active_seconds >= threshold {
            let mins = (self.active_seconds / 60.0).round().max(1.0) as u32;
            self.breaks_reminded = self.breaks_reminded.saturating_add(1);
            self.active_seconds = 0.0;
            return Some(mins);
        }

        None
    }
}
