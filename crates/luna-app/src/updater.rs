//! 五源并发更新探测、流式下载、SHA-256 强校验与按 PID 的安全重启脚本。

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::warn;

pub const CURRENT_VERSION: &str = "1.0.2";
const RELEASE_NOTES_FALLBACK: &str = "";
const UPDATE_SOURCES: [&str; 7] = [
    "https://github.com/Fugui-Dai/LunaDimmer/releases/latest/download/version.json",
    "https://gh-proxy.com/https://github.com/Fugui-Dai/LunaDimmer/releases/latest/download/version.json",
    "https://lunadimmer.pages.dev/version.json",
    "https://raw.githubusercontent.com/Fugui-Dai/LunaDimmer/main/version.json",
    "https://github.com/Fugui-Dai/LunaDimmer/releases/latest",
    "https://gh-proxy.com/https://github.com/Fugui-Dai/LunaDimmer/releases/latest",
    "https://api.github.com/repos/Fugui-Dai/LunaDimmer/releases/latest",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSnapshot {
    pub status: String,
    pub current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_critical: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_per_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl UpdateSnapshot {
    pub fn idle() -> Self {
        Self {
            status: "idle".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: None,
            release_notes: None,
            release_date: None,
            file_size: None,
            is_critical: None,
            download_url: None,
            progress: None,
            downloaded_bytes: None,
            total_bytes: None,
            bytes_per_sec: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
struct ReleaseMetadata {
    version: Version,
    notes: String,
    release_date: Option<String>,
    file_size: Option<String>,
    is_critical: Option<bool>,
    download_url: String,
    sha256: Option<String>,
    source_priority: u8,
}

pub struct Updater {
    client: reqwest::blocking::Client,
    snapshot: Mutex<UpdateSnapshot>,
    cancel: Arc<AtomicBool>,
    download_gate: Mutex<()>,
    downloaded: Mutex<Option<PathBuf>>,
    metadata_sha256: Mutex<Option<String>>,
    data_dir: PathBuf,
}

impl Updater {
    pub fn new(data_dir: impl Into<PathBuf>) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|error| format!("初始化更新客户端失败: {error}"))?;
        Ok(Self {
            client,
            snapshot: Mutex::new(UpdateSnapshot::idle()),
            cancel: Arc::new(AtomicBool::new(false)),
            download_gate: Mutex::new(()),
            downloaded: Mutex::new(None),
            metadata_sha256: Mutex::new(None),
            data_dir: data_dir.into(),
        })
    }

    pub fn snapshot(&self) -> UpdateSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn check(&self, preferred_locale: &str) -> UpdateSnapshot {
        let current = self.snapshot();
        if current.status == "checking" || current.status == "downloading" {
            return current;
        }
        self.set_snapshot(UpdateSnapshot {
            status: "checking".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: current.latest_version,
            release_notes: current.release_notes,
            release_date: current.release_date,
            file_size: current.file_size,
            is_critical: current.is_critical,
            download_url: current.download_url,
            ..UpdateSnapshot::idle()
        });
        *self
            .downloaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        *self
            .metadata_sha256
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;

        let current_version = match Version::parse(CURRENT_VERSION) {
            Ok(version) => version,
            Err(error) => {
                return self.fail(format!("当前版本号非法: {error}"));
            }
        };
        let releases = fetch_all_sources(&self.client, preferred_locale);
        let latest_version = releases
            .iter()
            .filter(|metadata| metadata.version > current_version)
            .map(|metadata| metadata.version.clone())
            .max();

        if let Some(version) = latest_version {
            let metadata = releases
                .iter()
                .filter(|metadata| metadata.version == version)
                .max_by_key(|metadata| (metadata.sha256.is_some(), metadata.source_priority))
                .ok_or_else(|| "新版本候选在筛选阶段丢失".to_string());
            let metadata = match metadata {
                Ok(value) => value,
                Err(error) => return self.fail(error),
            };
            *self
                .metadata_sha256
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                metadata.sha256.clone();
            let snapshot = UpdateSnapshot {
                status: "available".into(),
                current_version: CURRENT_VERSION.into(),
                latest_version: Some(metadata.version.to_string()),
                release_notes: Some(if metadata.notes.is_empty() {
                    RELEASE_NOTES_FALLBACK.into()
                } else {
                    metadata.notes.clone()
                }),
                release_date: metadata.release_date.clone(),
                file_size: metadata.file_size.clone(),
                is_critical: metadata.is_critical,
                download_url: Some(metadata.download_url.clone()),
                ..UpdateSnapshot::idle()
            };
            self.set_snapshot(snapshot.clone());
            return snapshot;
        }

        if releases.is_empty() {
            return self.fail("全部更新源均不可用或返回了无效清单".into());
        }
        *self
            .metadata_sha256
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        let snapshot = UpdateSnapshot {
            status: "latest".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: Some(CURRENT_VERSION.into()),
            ..UpdateSnapshot::idle()
        };
        self.set_snapshot(snapshot.clone());
        snapshot
    }

    pub fn download(&self, preferred_locale: &str) -> Result<UpdateSnapshot, String> {
        let _download_guard = self
            .download_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let available = self.snapshot();
        if available.status != "available" {
            return Err("当前没有可下载的新版本".into());
        }
        let url = available
            .download_url
            .clone()
            .ok_or_else(|| "更新清单缺少下载地址".to_string())?;
        if !is_safe_http_url(&url) {
            return Err("更新下载地址不是安全的 HTTP(S) URL".into());
        }
        let expected_sha256 = self.expected_sha256()?;
        *self
            .downloaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.cancel.store(false, Ordering::SeqCst);
        self.set_snapshot(UpdateSnapshot {
            status: "downloading".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: available.latest_version.clone(),
            release_notes: available.release_notes.clone(),
            release_date: available.release_date.clone(),
            file_size: available.file_size.clone(),
            is_critical: available.is_critical,
            download_url: Some(url.clone()),
            progress: Some(0),
            downloaded_bytes: Some(0),
            total_bytes: None,
            bytes_per_sec: Some(0),
            ..UpdateSnapshot::idle()
        });

        let updates_dir = self.data_dir.join("updates");
        if let Err(error) = fs::create_dir_all(&updates_dir) {
            return Err(self.record_download_error(format!("创建更新目录失败: {error}")));
        }
        let version = available
            .latest_version
            .as_deref()
            .unwrap_or(CURRENT_VERSION);
        let final_path = updates_dir.join(format!("LunaDimmer_{version}_update.exe"));
        let temporary = final_path.with_extension("exe.part");
        let result = self.stream_download(
            &url,
            &temporary,
            &expected_sha256,
            preferred_locale,
        );
        match result {
            Ok(()) => {
                if self.cancel.load(Ordering::SeqCst) {
                    if let Err(error) = fs::remove_file(&temporary) {
                        if error.kind() != std::io::ErrorKind::NotFound {
                            warn!(%error, "清理已取消更新包失败");
                        }
                    }
                    return Err(self.record_download_error("下载已取消".into()));
                }
                if let Err(error) = replace_file(&temporary, &final_path) {
                    if let Err(cleanup_error) = fs::remove_file(&temporary) {
                        if cleanup_error.kind() != std::io::ErrorKind::NotFound {
                            warn!(%cleanup_error, "清理更新包临时文件失败");
                        }
                    }
                    return Err(self.record_download_error(format!(
                        "保存更新包失败: {error}"
                    )));
                }
                *self
                    .downloaded
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(final_path);
                let live = self.snapshot();
                let snapshot = UpdateSnapshot {
                    status: "ready".into(),
                    current_version: CURRENT_VERSION.into(),
                    latest_version: available.latest_version,
                    release_notes: available.release_notes,
                    release_date: available.release_date,
                    file_size: available.file_size,
                    is_critical: available.is_critical,
                    download_url: Some(url),
                    progress: Some(100),
                    downloaded_bytes: live.downloaded_bytes,
                    total_bytes: live.total_bytes,
                    bytes_per_sec: live.bytes_per_sec,
                    ..UpdateSnapshot::idle()
                };
                self.set_snapshot(snapshot.clone());
                Ok(snapshot)
            }
            Err(error) => {
                if let Err(cleanup_error) = fs::remove_file(&temporary) {
                    if cleanup_error.kind() != std::io::ErrorKind::NotFound {
                        warn!(%cleanup_error, "清理失败下载的临时文件失败");
                    }
                }
                Err(self.record_download_error(error))
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let mut snapshot = self.snapshot();
        if snapshot.status == "downloading" {
            snapshot.status = "idle".into();
            snapshot.progress = None;
            snapshot.downloaded_bytes = None;
            snapshot.total_bytes = None;
            snapshot.bytes_per_sec = None;
            snapshot.error = None;
            self.set_snapshot(snapshot);
        }
    }

    pub fn downloaded_path(&self) -> Option<PathBuf> {
        self.downloaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .filter(|path| path.is_file())
    }

    fn expected_sha256(&self) -> Result<String, String> {
        let value = self
            .last_metadata_sha256()
            .ok_or_else(|| "更新清单缺少可验证的 SHA-256 摘要".to_string())?;
        let value = value.trim();
        let clean = value
            .strip_prefix("sha256:")
            .or_else(|| value.strip_prefix("SHA256:"))
            .unwrap_or(value)
            .to_ascii_lowercase();
        if clean.len() != 64 || !clean.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("更新清单的 SHA-256 不是 64 位十六进制".into());
        }
        Ok(clean)
    }

    fn last_metadata_sha256(&self) -> Option<String> {
        self.metadata_sha256
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn stream_download(
        &self,
        url: &str,
        temporary: &Path,
        expected_sha256: &str,
        preferred_locale: &str,
    ) -> Result<(), String> {
        let candidates = build_download_candidates(url, preferred_locale);
        if candidates.is_empty() {
            return Err("更新下载地址无法构造候选节点".into());
        }
        let mut last_error = String::new();
        for candidate in candidates {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("下载已取消".into());
            }
            match self.stream_download_candidate(&candidate, temporary, expected_sha256) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    if self.cancel.load(Ordering::SeqCst) {
                        return Err("下载已取消".into());
                    }
                    last_error = error;
                }
            }
        }
        Err(if last_error.is_empty() {
            "所有更新下载节点均不可用".into()
        } else {
            format!("所有更新下载节点均失败: {last_error}")
        })
    }

    fn stream_download_candidate(
        &self,
        url: &str,
        temporary: &Path,
        expected_sha256: &str,
    ) -> Result<(), String> {
        let mut response = self
            .client
            .get(url)
            .header(
                "User-Agent",
                format!("LunaDimmer/{CURRENT_VERSION} (Windows)"),
            )
            .send()
            .map_err(|error| format!("连接更新下载源失败: {error}"))?;
        if !response.status().is_success() {
            return Err(format!("更新下载源返回 HTTP {}", response.status()));
        }
        let total = response.content_length().unwrap_or(0);
        self.publish_download_progress(0, total, 0);
        let mut file = File::create(temporary)
            .map_err(|error| format!("创建更新临时文件失败: {error}"))?;
        let mut hash = Sha256::new();
        let mut downloaded = 0u64;
        let started = Instant::now();
        let mut last_report = Instant::now();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("下载已取消".into());
            }
            let read = response
                .read(&mut buffer)
                .map_err(|error| format!("读取更新数据流失败: {error}"))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])
                .map_err(|error| format!("写入更新临时文件失败: {error}"))?;
            hash.update(&buffer[..read]);
            downloaded = downloaded.saturating_add(read as u64);
            if last_report.elapsed() >= Duration::from_millis(100) {
                let speed = download_speed(downloaded, started);
                self.publish_download_progress(downloaded, total, speed);
                last_report = Instant::now();
            }
        }
        file.sync_all()
            .map_err(|error| format!("刷新更新包到磁盘失败: {error}"))?;
        self.publish_download_progress(downloaded, total, download_speed(downloaded, started));
        if total > 0 && downloaded != total {
            return Err(format!(
                "更新包长度不完整: 期望 {total} 字节，实际 {downloaded} 字节"
            ));
        }
        let actual = hex::encode(hash.finalize());
        if actual != expected_sha256 {
            return Err(format!(
                "SHA-256 校验失败: 期望 {expected_sha256}，实际 {actual}"
            ));
        }
        Ok(())
    }

    fn publish_download_progress(&self, downloaded: u64, total: u64, speed: u64) {
        let mut snapshot = self.snapshot();
        snapshot.downloaded_bytes = Some(downloaded);
        snapshot.total_bytes = if total > 0 { Some(total) } else { None };
        snapshot.bytes_per_sec = Some(speed);
        if total > 0 {
            snapshot.progress = Some(((downloaded.min(total) * 100) / total) as u8);
        }
        self.set_snapshot(snapshot);
    }

    fn record_download_error(&self, message: String) -> String {
        let mut snapshot = self.snapshot();
        if self.cancel.load(Ordering::SeqCst) {
            snapshot.status = "idle".into();
            snapshot.progress = None;
            snapshot.downloaded_bytes = None;
            snapshot.total_bytes = None;
            snapshot.bytes_per_sec = None;
            snapshot.error = None;
            self.set_snapshot(snapshot);
        } else {
            snapshot.status = "error".into();
            snapshot.progress = None;
            snapshot.downloaded_bytes = None;
            snapshot.total_bytes = None;
            snapshot.bytes_per_sec = None;
            snapshot.error = Some(message.clone());
            self.set_snapshot(snapshot);
            self.append_error_log(&message);
        }
        message
    }

    fn fail(&self, message: String) -> UpdateSnapshot {
        let snapshot = UpdateSnapshot {
            status: "error".into(),
            current_version: CURRENT_VERSION.into(),
            error: Some(message),
            ..UpdateSnapshot::idle()
        };
        self.set_snapshot(snapshot.clone());
        snapshot
    }

    fn set_snapshot(&self, snapshot: UpdateSnapshot) {
        *self
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = snapshot;
    }

    fn append_error_log(&self, message: &str) {
        let log = self.data_dir.join("update_error.log");
        if let Some(parent) = log.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                warn!(%error, "创建更新错误日志目录失败");
            }
        }
        let redacted = crate::diagnostics::redact_text(message);
        match fs::OpenOptions::new().create(true).append(true).open(log) {
            Ok(mut file) => {
                if let Err(error) = writeln!(
                file,
                "{} {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                redacted
            ) {
                    warn!(%error, "写入更新错误日志失败");
                }
            }
            Err(error) => warn!(%error, "打开更新错误日志失败"),
        }
    }
}

fn download_speed(downloaded: u64, started: Instant) -> u64 {
    let elapsed = started.elapsed().as_secs_f64();
    if elapsed <= f64::EPSILON {
        0
    } else {
        (downloaded as f64 / elapsed).round() as u64
    }
}

fn unwrap_github_mirror_url(value: &str) -> String {
    let mut current = value.trim();
    while let Some(rest) = current.strip_prefix("https://gh-proxy.com/") {
        current = rest;
    }
    current.to_string()
}

fn build_download_candidates(value: &str, preferred_locale: &str) -> Vec<String> {
    let raw = unwrap_github_mirror_url(value);
    if !raw.starts_with("https://github.com/") {
        return if raw.is_empty() { Vec::new() } else { vec![raw] };
    }
    let mirror = format!("https://gh-proxy.com/{raw}");
    if preferred_locale.to_ascii_lowercase().starts_with("zh") {
        vec![mirror, raw]
    } else {
        vec![raw, mirror]
    }
}

fn fetch_all_sources(
    client: &reqwest::blocking::Client,
    preferred_locale: &str,
) -> Vec<ReleaseMetadata> {
    let (sender, receiver) = mpsc::channel::<Result<ReleaseMetadata, String>>();
    std::thread::scope(|scope| {
        for url in UPDATE_SOURCES {
            let sender = sender.clone();
            let client = client.clone();
            let preferred_locale = preferred_locale.to_string();
            scope.spawn(move || {
                let result = fetch_metadata(&client, url, &preferred_locale);
                if let Err(error) = &result {
                    warn!(%error, source = url, "更新源探测失败");
                }
                let _ = sender.send(result);
            });
        }
        drop(sender);
    });
    receiver
        .into_iter()
        .filter_map(|result| result.ok())
        .collect()
}

fn fetch_metadata(
    client: &reqwest::blocking::Client,
    url: &str,
    preferred_locale: &str,
) -> Result<ReleaseMetadata, String> {
    let response = client
        .get(url)
        .header(
            "User-Agent",
            format!("LunaDimmer/{CURRENT_VERSION} (Windows)"),
        )
        .header("Accept", "application/json, text/html;q=0.8")
        .send()
        .map_err(|error| format!("请求失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    if let Some(version) = version_from_release_url(response.url().as_str()) {
        let tag = format!("v{version}");
        return Ok(ReleaseMetadata {
            version,
            notes: String::new(),
            release_date: None,
            file_size: None,
            is_critical: None,
            download_url: format!(
                "https://github.com/Fugui-Dai/LunaDimmer/releases/download/{tag}/LunaDimmer.exe"
            ),
            sha256: None,
            source_priority: 0,
        });
    }
    let payload: serde_json::Value = response
        .json()
        .map_err(|error| format!("JSON 无效: {error}"))?;
    let mut metadata = parse_release_metadata(&payload, preferred_locale)?;
    metadata.source_priority = if url.contains("/releases/latest/download/version.json") {
        2
    } else if url.contains("api.github.com/") {
        1
    } else {
        0
    };
    Ok(metadata)
}

fn version_from_release_url(value: &str) -> Option<Version> {
    let url = url::Url::parse(value).ok()?;
    let (_, tail) = url.path().split_once("/releases/tag/")?;
    let tag = tail.split('/').next()?;
    Version::parse(
        tag.trim()
            .trim_start_matches('v')
            .trim_start_matches('V'),
    )
    .ok()
}

fn parse_release_metadata(
    payload: &serde_json::Value,
    preferred_locale: &str,
) -> Result<ReleaseMetadata, String> {
    let version_text = payload
        .get("version")
        .and_then(serde_json::Value::as_str)
        .or_else(|| payload.get("tag_name").and_then(serde_json::Value::as_str))
        .ok_or_else(|| "清单缺少 version 或 tag_name".to_string())?;
    let version = Version::parse(
        version_text
            .trim()
            .trim_start_matches('v')
            .trim_start_matches('V'),
    )
    .map_err(|error| format!("版本号不是合法 SemVer: {error}"))?;

    let notes = payload
        .get("release_notes")
        .or_else(|| payload.get("changelog"))
        .or_else(|| payload.get("body"))
        .map(|value| notes_text(value, preferred_locale))
        .unwrap_or_default();
    let release_date = payload
        .get("release_date")
        .or_else(|| payload.get("published_at"))
        .and_then(serde_json::Value::as_str)
        .map(|value| value.trim().chars().take(10).collect::<String>());
    let file_size = payload
        .get("file_size")
        .and_then(scalar_text);
    let is_critical = payload
        .get("is_critical")
        .and_then(serde_json::Value::as_bool);

    let mut download_url = payload
        .get("download_url")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let mut sha256 = payload
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);

    if let Some(assets) = payload.get("assets").and_then(serde_json::Value::as_array) {
        if let Some(asset) = assets.iter().find(|asset| {
            asset
                .get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(is_main_executable_asset)
        }) {
            if download_url.is_none() {
                download_url = asset
                    .get("browser_download_url")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
            }
            if sha256.is_none() {
                sha256 = asset
                    .get("digest")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
            }
        }
    }
    let download_url = download_url
        .filter(|url| is_safe_http_url(url))
        .ok_or_else(|| "清单缺少安全下载地址".to_string())?;
    Ok(ReleaseMetadata {
        version,
        notes,
        release_date,
        file_size,
        is_critical,
        download_url,
        sha256,
        source_priority: 0,
    })
}

fn scalar_text(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .or_else(|| value.as_u64().map(|number| number.to_string()))
}

fn notes_text(value: &serde_json::Value, preferred_locale: &str) -> String {
    if let Some(text) = value.as_str() {
        return text.to_string();
    }
    if let Some(object) = value.as_object() {
        if let Some(text) = object
            .get(preferred_locale)
            .and_then(serde_json::Value::as_str)
        {
            return text.to_string();
        }
        let fallback = if preferred_locale.starts_with("zh") {
            "en-US"
        } else {
            "zh-CN"
        };
        if let Some(text) = object.get(fallback).and_then(serde_json::Value::as_str) {
            return text.to_string();
        }
        return object
            .values()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
    }
    String::new()
}

fn is_safe_http_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value.trim()) else {
        return false;
    };
    matches!(url.scheme(), "https" | "http")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

fn is_main_executable_asset(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "lunadimmer.exe"
        || (lower.starts_with("lunadimmer")
            && lower.ends_with(".exe")
            && !lower.contains("setup")
            && !lower.contains("installer"))
}

fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    if destination.exists() {
        fs::remove_file(destination)?;
    }
    fs::rename(source, destination)
}

pub fn launch_replace_and_restart(
    new_executable: &Path,
    data_dir: &Path,
    guard_pid: Option<u32>,
) -> Result<(), String> {
    if !new_executable.is_file() {
        return Err("下载的更新包不存在".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let current = std::env::current_exe()
            .map_err(|error| format!("读取当前程序路径失败: {error}"))?;
        let staged = stage_update_executable(&current, new_executable)?;
        let backup = current.with_extension("old.exe");
        let script = std::env::temp_dir().join(format!(
            "luna_v2_update_{}.cmd",
            std::process::id()
        ));
        let staged_path = batch_escape(&staged);
        let current_path = batch_escape(&current);
        let backup_path = batch_escape(&backup);
        let error_log_path = batch_escape(&data_dir.join("update_error.log"));
        let kill_guard = guard_pid
            .map(|pid| format!("taskkill /F /PID {pid} >nul 2>&1\r\n"))
            .unwrap_or_default();
        let body = format!(
            "@echo off\r\n\
             ping 127.0.0.1 -n 2 >nul\r\n\
             taskkill /F /PID {pid} >nul 2>&1\r\n\
             {kill_guard}\
             ping 127.0.0.1 -n 3 >nul\r\n\
             set \"STAGED={staged_path}\"\r\n\
             set \"CURRENT={current_path}\"\r\n\
             set \"BACKUP={backup_path}\"\r\n\
             set \"LOG={error_log_path}\"\r\n\
             set \"LAUNCH_TARGET=%CURRENT%\"\r\n\
             set \"RETRY=0\"\r\n\
             if not exist \"%STAGED%\" goto STAGE_MISSING\r\n\
             :RETRY_BACKUP\r\n\
             move /y \"%CURRENT%\" \"%BACKUP%\" >nul 2>&1\r\n\
             if not errorlevel 1 goto INSTALL_STAGED\r\n\
             set /a RETRY+=1\r\n\
             if %RETRY% GEQ 10 goto BACKUP_FAILED\r\n\
             ping 127.0.0.1 -n 2 >nul\r\n\
             goto RETRY_BACKUP\r\n\
             :INSTALL_STAGED\r\n\
             move /y \"%STAGED%\" \"%CURRENT%\" >nul 2>&1\r\n\
             if not errorlevel 1 goto LAUNCH\r\n\
             move /y \"%BACKUP%\" \"%CURRENT%\" >nul 2>&1\r\n\
             if not errorlevel 1 goto RESTORED_OLD\r\n\
             set \"LAUNCH_TARGET=%BACKUP%\"\r\n\
             echo %date% %time% Update failed after replacing current and restoring backup; launching backup >> \"%LOG%\"\r\n\
             goto LAUNCH\r\n\
             :RESTORED_OLD\r\n\
             echo %date% %time% Update failed to install staged executable; old executable restored >> \"%LOG%\"\r\n\
             goto LAUNCH\r\n\
             :BACKUP_FAILED\r\n\
             echo %date% %time% Update could not move current executable; old executable left unchanged >> \"%LOG%\"\r\n\
             goto LAUNCH\r\n\
             :STAGE_MISSING\r\n\
             echo %date% %time% Staged update executable missing; old executable left unchanged >> \"%LOG%\"\r\n\
             :LAUNCH\r\n\
             set \"_MEIPASS2=\"\r\n\
             set \"PYINSTALLER_RESET_ENVIRONMENT=1\"\r\n\
             start \"\" \"%LAUNCH_TARGET%\"\r\n\
             (goto) 2>nul & del \"%~f0\"\r\n",
            pid = std::process::id(),
        );
        if let Err(error) = fs::write(&script, body) {
            let _ = fs::remove_file(&staged);
            return Err(format!("写入更新脚本失败: {error}"));
        }
        match Command::new("cmd.exe")
            .arg("/C")
            .arg(&script)
            .creation_flags(0x0800_0000 | 0x0000_0200)
            .spawn()
        {
            Ok(_) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&staged);
                Err(format!("启动更新脚本失败: {error}"))
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (new_executable, data_dir, guard_pid);
        Err("更新替换仅支持 Windows".into())
    }
}

#[cfg(windows)]
fn stage_update_executable(current: &Path, new_executable: &Path) -> Result<PathBuf, String> {
    let target_dir = current
        .parent()
        .ok_or_else(|| "当前程序路径缺少目标目录".to_string())?;
    let mut source = File::open(new_executable)
        .map_err(|error| format!("打开已校验更新包失败: {error}"))?;
    let stamp = chrono::Local::now().timestamp_millis();
    let staged = target_dir.join(format!(
        ".luna-update-{}-{stamp}.exe",
        std::process::id()
    ));
    let mut destination = File::create_new(&staged)
        .map_err(|error| format!("更新目标目录不可写或暂存文件创建失败: {error}"))?;
    if let Err(error) = io::copy(&mut source, &mut destination) {
        drop(destination);
        let _ = fs::remove_file(&staged);
        return Err(format!("复制更新包到目标目录失败: {error}"));
    }
    if let Err(error) = destination.sync_all() {
        drop(destination);
        let _ = fs::remove_file(&staged);
        return Err(format!("同步暂存更新文件失败: {error}"));
    }
    drop(destination);
    Ok(staged)
}

#[cfg(windows)]
fn batch_escape(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%%")
}

