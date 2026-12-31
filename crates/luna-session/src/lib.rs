//! 五层退出/崩溃必还原防线：会话快照、Gamma 基线与线程安全调光引擎。

pub mod engine;
pub mod journal;

pub use engine::{
    restore_displays_with_identity, restore_displays_with_retry,
    restore_gamma_with_retry, BrightnessEngine, EngineOptions, EngineSnapshot,
    RestoreTargets,
};
pub use journal::{
    reset_runtime_overrides, JournalStore, SessionJournal, ACTIVE_SESSION_FILE,
    CLEAN_EXIT_FILE, CRASH_GAMMA_FILE,
};
