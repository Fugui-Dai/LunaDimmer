//! Luna Dimmer v1.0 原生 Win32 系统适配层。
//!
//! 所有硬件资源均封装在 RAII 类型中；非 Windows 目标返回可预测的降级值，
//! 不在硬件 I/O 路径使用 panic 或 `unwrap()`。

pub mod display;
pub mod gamma;
pub mod hotkeys;
pub mod system;
