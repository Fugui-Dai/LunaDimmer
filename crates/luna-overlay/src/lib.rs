//! 纯原生 Win32 分层穿透遮罩：不经过 WebView，支持 99.5% 黑屏与 100px 聚光灯。

mod window;

pub use window::{
    OverlayCommand, OverlayController, MAX_OVERLAY_OPACITY,
    STEALTH_FADE_MILLIS, WAKE_ANIMATION_MILLIS,
};
