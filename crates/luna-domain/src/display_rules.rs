//! 多屏与色准应用豁免纯规则层。

pub const DEFAULT_EXCLUDED_APPS: &[&str] = &[
    "photoshop.exe",
    "lightroom.exe",
    "premiere.exe",
    "adobe premiere pro.exe",
    "resolve.exe",
    "afterfx.exe",
    "blender.exe",
];

fn normalize_process_name(raw: &str) -> String {
    raw.trim()
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// 判断前台进程是否命中色准豁免名单（忽略大小写与完整路径前缀）。
pub fn is_app_excluded(process_name: Option<&str>, excluded_apps: &[String]) -> bool {
    let Some(proc_name) = process_name else {
        return false;
    };
    let normalized = normalize_process_name(proc_name);
    if normalized.is_empty() {
        return false;
    }
    excluded_apps
        .iter()
        .any(|item| normalize_process_name(item) == normalized)
}
