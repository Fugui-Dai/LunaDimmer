#![cfg_attr(windows, windows_subsystem = "windows")]

//! 独立无窗口守护二进制入口（保留兼容，主程序单文件发布时通过 `--crash-guard` 复用同一库逻辑）。

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    luna_crash_guard::run_guard_args(&args);
}
