//! 隐私安全的诊断报告：严格按 home、用户目录正则、用户名整词顺序脱敏。

use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use chrono::Local;
use regex::{Regex, RegexBuilder};

use crate::updater::CURRENT_VERSION;

static USER_PATH_RE: OnceLock<Regex> = OnceLock::new();

fn user_path_pattern() -> &'static Regex {
    USER_PATH_RE.get_or_init(|| {
        Regex::new(r"(?i)([A-Za-z]:[\\/]Users[\\/])([^\\/\s]+)")
            .expect("内置 Windows 用户目录脱敏正则必须合法")
    })
}

fn home_directory() -> String {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default()
}

/// 顺序不可交换：home 先替换，再压缩盘符用户目录，最后只对长度 >= 3 的用户名做整词替换。
pub fn redact_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut output = text.to_string();
    let home = home_directory();
    if home.len() > 3 {
        output = output.replace(&home, "%USERPROFILE%");
    }
    output = user_path_pattern()
        .replace_all(&output, "%USERPROFILE%")
        .into_owned();

    let username = std::env::var("USERNAME").unwrap_or_default();
    if username.chars().count() >= 3 {
        let pattern = format!(r"\b{}\b", regex::escape(&username));
        if let Ok(regex) = RegexBuilder::new(&pattern).case_insensitive(true).build() {
            output = regex.replace_all(&output, "%USERNAME%").into_owned();
        }
    }
    output
}

fn read_tail(path: &Path, limit: usize) -> Vec<String> {
    match fs::read_to_string(path) {
        Ok(content) => {
            let mut lines: Vec<String> = content
                .lines()
                .map(|line| redact_text(line.trim_end_matches('\r')))
                .collect();
            if lines.len() > limit {
                lines.drain(..lines.len() - limit);
            }
            lines
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            vec!["(log file not found)".into()]
        }
        Err(error) => vec![format!(
            "(failed to read {}: {})",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("log"),
            redact_text(&error.to_string())
        )],
    }
}

fn block(lines: &[String]) -> String {
    if lines.is_empty() {
        "(empty)".into()
    } else {
        lines.join("\n")
    }
}

pub struct DiagnosticContext {
    pub screen_count: usize,
    pub hardware_channel: &'static str,
    pub brightness: u8,
    pub warmth: u8,
    pub enhanced_2x: bool,
    pub circadian_enabled: bool,
    pub eyecare_enabled: bool,
    pub registered_hotkeys: usize,
    pub hdr_active: bool,
}

pub fn build_redacted_diagnostics(data_dir: &Path, context: &DiagnosticContext) -> String {
    let runtime = read_tail(&data_dir.join("logs").join("luna_runtime.log"), 30);
    let crash_guard = read_tail(&data_dir.join("crash_guard.log"), 10);
    let update_error = read_tail(&data_dir.join("update_error.log"), 10);
    let gamma_backup_exists = data_dir.join("crash_gamma_backup.json").is_file();
    let session_exists = data_dir.join("active_session.json").is_file();
    let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    format!(
        "### Luna Dimmer Diagnostics (V{CURRENT_VERSION})\n\
         - Time: `{timestamp}`\n\
         - OS / Arch: `{}` / `{}-bit`\n\
         - Displays: `{}` (channel: `{}`, HDR: `{}`)\n\
         - State: brightness=`{}%`, warmth=`{}%`, 2x=`{}`\n\
         - Modules: circadian=`{}`, eyecare=`{}`, hotkeys=`{}`\n\
         - Recovery: gamma_backup_exists=`{}`, active_session_exists=`{}`\n\n\
         <details><summary>Recent Runtime Logs (redacted)</summary>\n\n\
         ```text\n{}\n```\n\
         </details>\n\
         <details><summary>Update Error Log Tail (redacted)</summary>\n\n\
         ```text\n{}\n```\n\
         </details>\n\
         <details><summary>Crash Guardian Log Tail (redacted)</summary>\n\n\
         ```text\n{}\n```\n\
         </details>\n",
        std::env::consts::OS,
        usize::BITS,
        context.screen_count,
        context.hardware_channel,
        context.hdr_active,
        context.brightness,
        context.warmth,
        context.enhanced_2x,
        context.circadian_enabled,
        context.eyecare_enabled,
        context.registered_hotkeys,
        gamma_backup_exists,
        session_exists,
        block(&runtime),
        block(&update_error),
        block(&crash_guard),
    )
}
