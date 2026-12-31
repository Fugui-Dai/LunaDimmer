//! Tauri IPC 强类型命令：与 apps/desktop/src/tauriBridge.ts 一一对应。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use luna_win32::system::get_windows_version_name;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State, WebviewWindow};

use crate::diagnostics::build_redacted_diagnostics;
use crate::state::{
    hide_window, show_action_window, show_window, toggle_main_window, AppState, DisplaySnapshot,
    HotkeyTestResult, ScenePresetInput, ScenePresetView, SettingsPatch,
};
use crate::updater::{launch_replace_and_restart, UpdateSnapshot, CURRENT_VERSION};

const FEEDBACK_ENDPOINT: &str =
    "https://lunadimmer-feedback.daifg1015.workers.dev/api/feedback";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackProofOfWork {
    pub challenge: String,
    pub nonce: String,
    pub difficulty: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackDiagnostics {
    pub version: String,
    pub os_name: String,
    pub screen_count: usize,
    pub hardware_channel: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSubmission {
    #[serde(rename = "type")]
    pub feedback_type: String,
    pub description: String,
    pub contact: String,
    pub diagnostics: Option<FeedbackDiagnostics>,
    pub pow: FeedbackProofOfWork,
}

#[derive(Debug, Clone, Serialize)]
struct WorkerFeedbackDiagnostics {
    version: String,
    os_name: String,
    screen_count: usize,
    hardware_channel: String,
    timestamp: String,
}

#[derive(Debug, Clone, Serialize)]
struct WorkerFeedbackPayload {
    #[serde(rename = "type")]
    feedback_type: String,
    description: String,
    contact: String,
    diagnostics: Option<WorkerFeedbackDiagnostics>,
    pow: FeedbackProofOfWork,
}

fn clean_feedback_text(value: &str) -> Result<String, String> {
    let markup = regex::Regex::new(r"<[^>]*>")
        .map_err(|error| format!("初始化反馈文本清洗规则失败: {error}"))?;
    Ok(markup.replace_all(value.trim(), "").trim().to_string())
}

fn has_repeated_character_run(value: &str, threshold: usize) -> bool {
    let mut previous = None;
    let mut run = 0usize;
    for character in value.chars() {
        if previous == Some(character) {
            run = run.saturating_add(1);
        } else {
            previous = Some(character);
            run = 1;
        }
        if run >= threshold {
            return true;
        }
    }
    false
}

fn append_feedback_failure_log(
    data_dir: &Path,
    message: &str,
    archive: &str,
) -> Result<(), String> {
    let path = data_dir.join("feedback_archive.log");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("打开反馈失败归档日志失败: {error}"))?;
    writeln!(
        file,
        "[{}]\nerror={}\n{}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        crate::diagnostics::redact_text(message),
        crate::diagnostics::redact_text(archive)
    )
    .map_err(|error| format!("写入反馈失败归档日志失败: {error}"))
}

fn publish(app: &AppHandle, state: &AppState) {
    state.publish(app);
}

#[tauri::command(rename_all = "snake_case")]
pub fn get_snapshot(state: State<'_, AppState>) -> DisplaySnapshot {
    state.snapshot()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_brightness(
    app: AppHandle,
    state: State<'_, AppState>,
    value: u8,
    source: Option<String>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_brightness(value, source.as_deref().unwrap_or("manual"));
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_warmth(
    app: AppHandle,
    state: State<'_, AppState>,
    value: u8,
    source: Option<String>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_warmth(value, source.as_deref().unwrap_or("manual"));
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_enhanced_2x(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_enhanced_2x(enabled);
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_display_scope(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: String,
    secondary_index: Option<usize>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_display_scope(&scope, secondary_index)?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reset_to_system_default(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.reset_to_system_default();
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_theme(
    app: AppHandle,
    state: State<'_, AppState>,
    theme: String,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.apply_settings(SettingsPatch {
        theme: Some(theme),
        ..SettingsPatch::default()
    })?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_locale(
    app: AppHandle,
    state: State<'_, AppState>,
    locale: String,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.apply_settings(SettingsPatch {
        language: Some(locale),
        ..SettingsPatch::default()
    })?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_stealth(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_stealth(enabled);
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_spotlight(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.set_spotlight(enabled);
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.apply_settings(patch)?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn apply_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.apply_preset_key(&key)?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn preview_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    draft: ScenePresetInput,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.preview_preset(&key, &draft)?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_preset_preview(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.cancel_preset_preview();
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    preset: ScenePresetInput,
    apply: bool,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.save_preset(preset, apply)?;
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reset_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<ScenePresetView, String> {
    let preset = state.reset_preset(&key)?;
    publish(&app, &state);
    Ok(preset)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn capture_current(
    app: AppHandle,
    state: State<'_, AppState>,
    brightness: u8,
    warmth: u8,
) -> Result<(), String> {
    state.capture_current(brightness, warmth);
    publish(&app, &state);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn import_legacy_v1_config(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let imported = state.import_legacy();
    if imported {
        publish(&app, &state);
    }
    Ok(imported)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reset_factory_defaults(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DisplaySnapshot, String> {
    let snapshot = state.reset_factory_defaults();
    publish(&app, &state);
    Ok(snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_hotkey(
    app: AppHandle,
    state: State<'_, AppState>,
    action: String,
    accelerator: String,
) -> Result<bool, String> {
    let updated = state.set_hotkey(&action, &accelerator)?;
    if updated {
        publish(&app, &state);
    }
    Ok(updated)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn test_hotkey(
    state: State<'_, AppState>,
    accelerator: String,
    current_accelerator: Option<String>,
) -> Result<HotkeyTestResult, String> {
    Ok(state.test_hotkey(&accelerator, current_accelerator.as_deref()))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reset_hotkeys(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.reset_hotkeys()?;
    publish(&app, &state);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn check_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<UpdateSnapshot, String> {
    let updater = state.updater();
    let preferred_locale = state.snapshot().locale;
    let result = tauri::async_runtime::spawn_blocking(move || updater.check(&preferred_locale))
        .await
        .map_err(|error| format!("更新检查任务异常结束: {error}"))?;
    let live = app.state::<AppState>();
    publish(&app, &live);
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn download_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<UpdateSnapshot, String> {
    let updater = state.updater();
    let preferred_locale = state.snapshot().locale;
    let result =
        tauri::async_runtime::spawn_blocking(move || updater.download(&preferred_locale))
        .await
        .map_err(|error| format!("更新下载任务异常结束: {error}"))??;
    let live = app.state::<AppState>();
    publish(&app, &live);
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let updater = state.updater();
    updater.cancel();
    publish(&app, &state);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn apply_update_and_restart(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let updater = state.updater();
    if updater.snapshot().status != "ready" {
        return Err("更新包尚未下载完成或版本状态已失效".into());
    }
    let downloaded = updater
        .downloaded_path()
        .ok_or_else(|| "尚未下载经过校验的更新包".to_string())?;
    if !state.restore_for_update() {
        return Err("屏幕还原未完全成功，已中止更新以保留恢复会话".into());
    }
    launch_replace_and_restart(&downloaded, &state.data_dir, state.crash_guard_pid())?;
    state.allow_exit();
    app.exit(0);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_update_download(
    state: State<'_, AppState>,
    url: Option<String>,
) -> Result<(), String> {
    let target = match url {
        Some(value) => value,
        None => state
            .snapshot()
            .update
            .download_url
            .unwrap_or_else(|| "https://github.com/Fugui-Dai/LunaDimmer/releases/latest".into()),
    };
    open_safe_url(&target)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_external(url: String) -> Result<(), String> {
    open_safe_url(&url)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn copy_text(text: String, sensitive: Option<bool>) -> Result<(), String> {
    let sensitive = sensitive.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|error| format!("打开系统剪贴板失败: {error}"))?;
        clipboard
            .set_text(text)
            .map_err(|error| format!("写入系统剪贴板失败: {error}"))?;
        drop(clipboard);
        if sensitive {
            tracing::debug!("敏感文本已写入系统剪贴板且不记录内容");
        }
        Ok(())
    })
    .await
    .map_err(|error| format!("剪贴板任务异常结束: {error}"))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn copy_diagnostics(state: State<'_, AppState>) -> Result<String, String> {
    let report = build_redacted_diagnostics(&state.data_dir, &state.diagnostic_context());
    let clipboard_text = report.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|error| format!("打开系统剪贴板失败: {error}"))?;
        clipboard
            .set_text(clipboard_text)
            .map_err(|error| format!("写入诊断报告失败: {error}"))?;
        Ok::<(), String>(())
    })
    .await
    .map_err(|error| format!("剪贴板任务异常结束: {error}"))??;
    Ok(report)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_feedback(
    state: State<'_, AppState>,
    payload: FeedbackSubmission,
) -> Result<(), String> {
    let description = clean_feedback_text(&payload.description)?;
    let contact = clean_feedback_text(&payload.contact)?;
    let char_count = description.chars().count();
    if !(10..=500).contains(&char_count) {
        return Err("反馈内容长度必须在 10 到 500 字之间".into());
    }
    if has_repeated_character_run(&description, 8) {
        return Err("检测到连续重复字符，请修改后再提交".into());
    }
    if payload.pow.challenge.trim().is_empty() || payload.pow.nonce.trim().is_empty() {
        return Err("安全验证凭证不完整".into());
    }
    let data_dir = state.data_dir.clone();
    let mut worker_payload = WorkerFeedbackPayload {
        feedback_type: clean_feedback_text(&payload.feedback_type)?,
        description,
        contact,
        diagnostics: payload.diagnostics.map(|diagnostics| WorkerFeedbackDiagnostics {
            version: format!("V{CURRENT_VERSION}"),
            os_name: get_windows_version_name(),
            screen_count: diagnostics.screen_count,
            hardware_channel: diagnostics.hardware_channel,
            timestamp: chrono::Local::now()
                .format("%Y-%m-%d %H:%M:%S")
                .to_string(),
        }),
        pow: payload.pow,
    };
    worker_payload.description = crate::diagnostics::redact_text(&worker_payload.description);
    worker_payload.contact = crate::diagnostics::redact_text(&worker_payload.contact);
    if let Some(diagnostics) = worker_payload.diagnostics.as_mut() {
        diagnostics.os_name = crate::diagnostics::redact_text(&diagnostics.os_name);
        diagnostics.hardware_channel =
            crate::diagnostics::redact_text(&diagnostics.hardware_channel);
    }
    let request_body = serde_json::to_vec(&worker_payload)
        .map_err(|error| format!("序列化反馈请求失败: {error}"))?;
    let archived_payload = serde_json::json!({
        "archived_at": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "status": "pending_delivery",
        "payload": worker_payload,
    });
    let archive_json = serde_json::to_string_pretty(&archived_payload)
        .map_err(|error| format!("序列化反馈归档失败: {error}"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let feedback_logs = data_dir.join("feedback_logs");
        fs::create_dir_all(&feedback_logs)
            .map_err(|error| format!("创建反馈日志目录失败: {error}"))?;
        let archive_path = feedback_logs.join(format!(
            "feedback_{}.json",
            chrono::Utc::now().timestamp()
        ));
        fs::write(&archive_path, archive_json.as_bytes())
            .map_err(|error| format!("写入反馈本地归档失败: {error}"))?;
        let result = (|| -> Result<(), String> {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
                .map_err(|error| format!("初始化反馈客户端失败: {error}"))?;
            let response = client
                .post(FEEDBACK_ENDPOINT)
                .header(
                    "User-Agent",
                    format!("LunaDimmer/{CURRENT_VERSION} (Windows)"),
                )
                .header("Content-Type", "application/json; charset=utf-8")
                .body(request_body)
                .send()
                .map_err(|error| format!("提交反馈失败: {error}"))?;
            if !response.status().is_success() {
                return Err(format!("反馈服务返回 HTTP {}", response.status()));
            }
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(log_error) =
                append_feedback_failure_log(&data_dir, &error, &archive_json)
            {
                return Err(format!("{error}; {log_error}"));
            }
            return Err(error);
        }
        Ok(())
    })
    .await
    .map_err(|error| format!("反馈提交任务异常结束: {error}"))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn archive_feedback(
    state: State<'_, AppState>,
    text: String,
    prior_error: String,
) -> Result<(), String> {
    let path = state.data_dir.join("feedback_archive.log");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建反馈归档目录失败: {error}"))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("打开反馈归档失败: {error}"))?;
    writeln!(
        file,
        "[{}]\n{}\nprior_error={}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        crate::diagnostics::redact_text(&text),
        crate::diagnostics::redact_text(&prior_error)
    )
    .map_err(|error| format!("写入反馈归档失败: {error}"))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn minimize_window(window: WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        return window
            .hide()
            .map_err(|error| format!("隐藏主面板到系统托盘失败: {error}"));
    }
    window
        .minimize()
        .map_err(|error| format!("最小化窗口失败: {error}"))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn close_window(
    app: AppHandle,
    state: State<'_, AppState>,
    window: WebviewWindow,
) -> Result<(), String> {
    if window.label() == "main" {
        let restored = state.request_exit();
        if !restored {
            tracing::warn!(
                "退出前屏幕还原未完全成功，保留恢复会话并允许用户关闭主面板"
            );
        }
        state.allow_exit();
        app.exit(if restored { 0 } else { 1 });
        return Ok(());
    }
    window
        .hide()
        .map_err(|error| format!("隐藏窗口失败: {error}"))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn toggle_visibility(app: AppHandle) -> Result<(), String> {
    toggle_main_window(&app)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_settings_window(app: AppHandle) -> Result<(), String> {
    show_window(&app, "settings")
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_settings_dialog(app: AppHandle, action: String) -> Result<(), String> {
    let preset_action = action.strip_prefix("open-preset:").is_some_and(|key| {
        matches!(
            key,
            "work" | "night" | "sleep" | "noon" | "custom_1" | "custom_2"
        )
    });
    if !preset_action
        && !matches!(
            action.as_str(),
            "check-update" | "open-feedback" | "open-sponsor"
        )
    {
        return Err("不支持的弹窗动作".into());
    }
    show_action_window(&app, "settings", &action)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn hide_window_by_label(app: AppHandle, label: String) -> Result<(), String> {
    if !matches!(label.as_str(), "main" | "settings" | "hud") {
        return Err("未知窗口标签".into());
    }
    hide_window(&app, &label)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reveal_main_window(app: AppHandle) -> Result<(), String> {
    show_window(&app, "main")
}

fn open_safe_url(value: &str) -> Result<(), String> {
    let url = url::Url::parse(value.trim()).map_err(|error| format!("URL 无效: {error}"))?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("只允许打开不含凭据的 HTTP(S) 地址".into());
    }
    open::that_detached(url.as_str()).map_err(|error| format!("打开系统链接失败: {error}"))
}
