use std::collections::HashMap;

use laravel::prelude::Enum;
use serde::{Deserialize, Serialize};

pub mod user;

pub use user::User;

// ---------------------------------------------------------------------------
// Task enums
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    #[default]
    Auto,
    Http,
    Mega,
    Torrent,
}

impl SourceType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Http => "http",
            Self::Mega => "mega",
            Self::Torrent => "torrent",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "http" => Self::Http,
            "mega" => Self::Mega,
            "torrent" => Self::Torrent,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedSource {
    Http,
    Mega,
    Torrent,
}

impl ResolvedSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Mega => "mega",
            Self::Torrent => "torrent",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "http" => Some(Self::Http),
            "mega" => Some(Self::Mega),
            "torrent" => Some(Self::Torrent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Pending,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }

    pub fn is_terminal(self) -> bool {
        !self.is_active()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskStage {
    #[default]
    Pending,
    Downloading,
    Seeding,
    PreparingUpload,
    Uploading,
    Finalizing,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Downloading => "downloading",
            Self::Seeding => "seeding",
            Self::PreparingUpload => "preparing_upload",
            Self::Uploading => "uploading",
            Self::Finalizing => "finalizing",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "downloading" => Self::Downloading,
            "seeding" => Self::Seeding,
            "preparing_upload" => Self::PreparingUpload,
            "uploading" => Self::Uploading,
            "finalizing" => Self::Finalizing,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Pending,
        }
    }
}

// ---------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AuthAccount {
    pub username: String,
    pub password_hash: String,
    pub salt: String,
    pub iterations: i64,
    pub created_at: String,
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // Multipart / transfer
    pub part_size_bytes: i64,
    pub upload_concurrency: i64,
    pub http_buffer_bytes: i64,
    pub max_pending_parts: i64,
    pub max_http_tasks: i64,
    pub max_mega_tasks: i64,
    pub max_queued_tasks: i64,
    pub max_retries: i64,
    pub http_timeout_secs: i64,
    pub max_redirects: i64,
    pub max_file_bytes: i64,
    pub task_timeout_secs: i64,

    // MEGA
    pub mega_get_path: String,
    pub mega_server_path: String,
    pub mega_whoami_path: String,
    pub mega_home: String,
    pub mega_temp_dir: String,
    pub mega_max_task_bytes: i64,
    pub mega_temp_max_bytes: i64,
    pub mega_retention_secs: i64,
    pub mega_max_downloads: i64,
    pub mega_auto_start_server: bool,
    pub mega_download_timeout_secs: i64,

    // BitTorrent
    pub torrent_temp_dir: String,
    pub torrent_cleanup_after_upload: bool,
    pub torrent_max_tasks: i64,
    pub torrent_peer_limit: i64,
    pub torrent_download_bps: i64,
    pub torrent_upload_bps: i64,
    pub torrent_listen_port: i64,
    pub torrent_dht_port: i64,
    pub torrent_metadata_timeout_secs: i64,
    pub torrent_share_ratio: f64,
    pub torrent_seed_timeout_secs: i64,
    pub torrent_tracker_interval_secs: i64,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            part_size_bytes: 16 * 1024 * 1024,
            upload_concurrency: 1,
            http_buffer_bytes: 1024 * 1024,
            max_pending_parts: 1,
            max_http_tasks: 2,
            max_mega_tasks: 1,
            max_queued_tasks: 50,
            max_retries: 3,
            http_timeout_secs: 30,
            max_redirects: 10,
            max_file_bytes: 100 * 1024 * 1024 * 1024,
            task_timeout_secs: 24 * 60 * 60,

            mega_get_path: "mega-get".into(),
            mega_server_path: "mega-cmd-server".into(),
            mega_whoami_path: "mega-whoami".into(),
            mega_home: "./data/mega-home".into(),
            mega_temp_dir: "./tmp/mega".into(),
            mega_max_task_bytes: 50 * 1024 * 1024 * 1024,
            mega_temp_max_bytes: 200 * 1024 * 1024 * 1024,
            mega_retention_secs: 24 * 60 * 60,
            mega_max_downloads: 1,
            mega_auto_start_server: true,
            mega_download_timeout_secs: 6 * 60 * 60,

            torrent_temp_dir: "./tmp/torrent".into(),
            torrent_cleanup_after_upload: true,
            torrent_max_tasks: 1,
            torrent_peer_limit: 50,
            torrent_download_bps: 0,
            torrent_upload_bps: 0,
            torrent_listen_port: 6881,
            torrent_dht_port: 6881,
            torrent_metadata_timeout_secs: 600,
            torrent_share_ratio: 0.0,
            torrent_seed_timeout_secs: 3600,
            torrent_tracker_interval_secs: 60,
        }
    }
}

impl AppSettings {
    pub fn with_env_defaults() -> Self {
        let mut s = Self::default();
        macro_rules! env_str {
            ($field:ident, $name:literal) => {
                if let Ok(v) = std::env::var($name) {
                    if !v.is_empty() {
                        s.$field = v;
                    }
                }
            };
        }
        macro_rules! env_i64 {
            ($field:ident, $name:literal) => {
                if let Ok(v) = std::env::var($name) {
                    if let Ok(v) = v.parse::<i64>() {
                        s.$field = v;
                    }
                }
            };
        }
        env_i64!(part_size_bytes, "PART_SIZE_BYTES");
        env_i64!(upload_concurrency, "UPLOAD_CONCURRENCY");
        env_i64!(http_buffer_bytes, "HTTP_BUFFER_BYTES");
        env_i64!(max_pending_parts, "MAX_PENDING_PARTS");
        env_i64!(max_http_tasks, "MAX_HTTP_TASKS");
        env_i64!(max_mega_tasks, "MAX_MEGA_TASKS");
        env_i64!(max_queued_tasks, "MAX_QUEUED_TASKS");
        env_i64!(max_retries, "MAX_RETRIES");
        env_i64!(http_timeout_secs, "HTTP_TIMEOUT_SECS");
        env_i64!(max_redirects, "MAX_REDIRECTS");
        env_i64!(max_file_bytes, "MAX_FILE_BYTES");
        env_i64!(task_timeout_secs, "TASK_TIMEOUT_SECS");
        env_str!(mega_get_path, "MEGA_GET_PATH");
        env_str!(mega_server_path, "MEGA_SERVER_PATH");
        env_str!(mega_whoami_path, "MEGA_WHOAMI_PATH");
        env_str!(mega_home, "MEGA_HOME");
        env_str!(mega_temp_dir, "MEGA_TEMP_DIR");
        env_i64!(mega_max_task_bytes, "MEGA_MAX_TASK_BYTES");
        env_i64!(mega_temp_max_bytes, "MEGA_TEMP_MAX_BYTES");
        env_i64!(mega_retention_secs, "MEGA_RETENTION_SECS");
        env_i64!(mega_max_downloads, "MEGA_MAX_DOWNLOADS");
        env_i64!(mega_download_timeout_secs, "MEGA_DOWNLOAD_TIMEOUT_SECS");
        if let Ok(v) = std::env::var("MEGA_AUTO_START_SERVER") {
            s.mega_auto_start_server = !matches!(v.as_str(), "0" | "false" | "no");
        }
        env_str!(torrent_temp_dir, "TORRENT_TEMP_DIR");
        env_i64!(torrent_max_tasks, "TORRENT_MAX_TASKS");
        env_i64!(torrent_peer_limit, "TORRENT_PEER_LIMIT");
        env_i64!(torrent_download_bps, "TORRENT_DOWNLOAD_BPS");
        env_i64!(torrent_upload_bps, "TORRENT_UPLOAD_BPS");
        env_i64!(torrent_listen_port, "TORRENT_LISTEN_PORT");
        env_i64!(torrent_dht_port, "TORRENT_DHT_PORT");
        env_i64!(
            torrent_metadata_timeout_secs,
            "TORRENT_METADATA_TIMEOUT_SECS"
        );
        env_i64!(torrent_seed_timeout_secs, "TORRENT_SEED_TIMEOUT_SECS");
        env_i64!(
            torrent_tracker_interval_secs,
            "TORRENT_TRACKER_INTERVAL_SECS"
        );
        if let Ok(v) = std::env::var("TORRENT_CLEANUP_AFTER_UPLOAD") {
            s.torrent_cleanup_after_upload = !matches!(v.as_str(), "0" | "false" | "no");
        }
        if let Ok(v) = std::env::var("TORRENT_SHARE_RATIO")
            && let Ok(v) = v.parse::<f64>()
        {
            s.torrent_share_ratio = v;
        }
        s
    }

    /// MEGAcmd interprets HOME relative to its working directory. Persist and
    /// use absolute paths so task directories and transfer tags always match.
    pub fn normalize_paths(&mut self) {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let make_absolute = |value: &str| -> String {
            let path = std::path::PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            }
            .to_string_lossy()
            .to_string()
        };
        self.mega_home = make_absolute(&self.mega_home);
        self.mega_temp_dir = make_absolute(&self.mega_temp_dir);
        self.torrent_temp_dir = make_absolute(&self.torrent_temp_dir);
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(5 * 1024 * 1024..=5 * 1024 * 1024 * 1024).contains(&self.part_size_bytes) {
            return Err("Part size must be between 5 MiB and 5 GiB".into());
        }
        if !(1..=16).contains(&self.upload_concurrency) {
            return Err("Upload concurrency must be between 1 and 16".into());
        }
        if !(64 * 1024..=16 * 1024 * 1024).contains(&self.http_buffer_bytes) {
            return Err("HTTP buffer must be between 64 KiB and 16 MiB".into());
        }
        if !(1..=16).contains(&self.max_pending_parts) {
            return Err("Maximum pending parts must be between 1 and 16".into());
        }
        if !(1..=16).contains(&self.max_http_tasks) {
            return Err("HTTP concurrency must be between 1 and 16".into());
        }
        if !(1..=16).contains(&self.max_mega_tasks) {
            return Err("MEGA concurrency must be between 1 and 16".into());
        }
        if !(1..=1000).contains(&self.max_queued_tasks) {
            return Err("Queued task limit must be between 1 and 1000".into());
        }
        if !(0..=10).contains(&self.max_retries) {
            return Err("Retries must be between 0 and 10".into());
        }
        if !(1..=3600).contains(&self.http_timeout_secs) {
            return Err("HTTP timeout must be between 1 and 3600 seconds".into());
        }
        if !(0..=20).contains(&self.max_redirects) {
            return Err("Maximum redirects must be between 0 and 20".into());
        }
        if self.max_file_bytes < 0 {
            return Err("Maximum file size cannot be negative (0 means unlimited)".into());
        }
        if !(60..=30 * 24 * 60 * 60).contains(&self.task_timeout_secs) {
            return Err("Task timeout must be between 60 seconds and 30 days".into());
        }
        if self.mega_get_path.trim().is_empty()
            || self.mega_server_path.trim().is_empty()
            || self.mega_whoami_path.trim().is_empty()
        {
            return Err("MEGA executable paths cannot be empty".into());
        }
        if self.mega_home.trim().is_empty() || self.mega_temp_dir.trim().is_empty() {
            return Err("MEGA home and temporary directory cannot be empty".into());
        }
        if self.mega_max_task_bytes < 0 || self.mega_temp_max_bytes < 0 {
            return Err("MEGA disk limits cannot be negative (0 means unlimited)".into());
        }
        if !(0..=90 * 24 * 60 * 60).contains(&self.mega_retention_secs) {
            return Err("MEGA retention must be between 0 and 90 days".into());
        }
        if !(1..=16).contains(&self.mega_max_downloads) {
            return Err("MEGA download concurrency must be between 1 and 16".into());
        }
        if !(60..=7 * 24 * 60 * 60).contains(&self.mega_download_timeout_secs) {
            return Err("MEGA download timeout must be between 1 minute and 7 days".into());
        }
        if self.torrent_temp_dir.trim().is_empty() {
            return Err("BitTorrent temporary directory cannot be empty".into());
        }
        if !(1..=16).contains(&self.torrent_max_tasks) {
            return Err("BitTorrent task concurrency must be between 1 and 16".into());
        }
        if !(0..=1000).contains(&self.torrent_peer_limit) {
            return Err("BitTorrent peer limit must be between 0 and 1000".into());
        }
        if !(0..=4_294_967_295).contains(&self.torrent_download_bps)
            || !(0..=4_294_967_295).contains(&self.torrent_upload_bps)
        {
            return Err(
                "BitTorrent speed limits must be between 0 and 4294967295 bytes per second".into(),
            );
        }
        if !(0..=65535).contains(&self.torrent_listen_port)
            || !(0..=65535).contains(&self.torrent_dht_port)
        {
            return Err("BitTorrent ports must be between 0 and 65535".into());
        }
        if !(30..=86_400).contains(&self.torrent_metadata_timeout_secs) {
            return Err(
                "BitTorrent metadata timeout must be between 30 seconds and 24 hours".into(),
            );
        }
        if !self.torrent_share_ratio.is_finite()
            || !(0.0..=100.0).contains(&self.torrent_share_ratio)
        {
            return Err("BitTorrent share ratio must be between 0 and 100".into());
        }
        if !(0..=7 * 24 * 60 * 60).contains(&self.torrent_seed_timeout_secs) {
            return Err("BitTorrent seed timeout must be between 0 and 7 days".into());
        }
        if !(0..=86_400).contains(&self.torrent_tracker_interval_secs) {
            return Err("BitTorrent tracker interval must be between 0 and 86400 seconds".into());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// S3 configuration
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct S3ConfigRecord {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    pub bucket: String,
    pub default_prefix: String,
    pub public_base_url: String,
    pub path_style: bool,
    pub use_tls: bool,
    pub metadata_json: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct S3ConfigDto {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub access_key: String,
    pub bucket: String,
    pub default_prefix: String,
    pub public_base_url: String,
    pub path_style: bool,
    pub use_tls: bool,
    pub metadata: HashMap<String, String>,
    pub secret_set: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&S3ConfigRecord> for S3ConfigDto {
    fn from(value: &S3ConfigRecord) -> Self {
        Self {
            id: value.id.clone(),
            name: value.name.clone(),
            endpoint: value.endpoint.clone(),
            region: value.region.clone(),
            access_key: value.access_key.clone(),
            bucket: value.bucket.clone(),
            default_prefix: value.default_prefix.clone(),
            public_base_url: value.public_base_url.clone(),
            path_style: value.path_style,
            use_tls: value.use_tls,
            metadata: parse_metadata(&value.metadata_json),
            secret_set: !value.secret_key.is_empty(),
            created_at: value.created_at.clone(),
            updated_at: value.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct S3ConfigInput {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default = "default_region")]
    pub region: String,
    #[serde(default)]
    pub access_key: String,
    #[serde(default)]
    pub secret_key: Option<String>,
    #[serde(default)]
    pub bucket: String,
    #[serde(default)]
    pub default_prefix: String,
    #[serde(default)]
    pub public_base_url: String,
    #[serde(default)]
    pub path_style: bool,
    #[serde(default = "default_true")]
    pub use_tls: bool,
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

fn default_region() -> String {
    "us-east-1".into()
}

fn default_true() -> bool {
    true
}

pub fn parse_metadata(raw: &str) -> HashMap<String, String> {
    serde_json::from_str(raw).unwrap_or_default()
}

#[derive(Debug, Clone, Serialize)]
pub struct BucketInfo {
    pub name: String,
    pub creation_date: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct S3TestResult {
    pub ok: bool,
    pub message: String,
    pub bucket_count: Option<usize>,
    pub latency_ms: u128,
}

/// How a completed task's object should be exposed to the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DownloadMode {
    /// A time-limited S3 signed GET URL.
    #[default]
    Presign,
    /// A permanent URL built from the configuration's public base URL.
    Public,
}

impl DownloadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Presign => "presign",
            Self::Public => "public",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "presign" => Some(Self::Presign),
            "public" => Some(Self::Public),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadLinkDto {
    pub url: String,
    pub mode: DownloadMode,
    pub filename: String,
    /// RFC 3339 expiry for presigned links; absent for public links.
    pub expires_at: Option<String>,
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct CreateTaskRequest {
    pub url: String,
    #[serde(default)]
    pub source_type: SourceType,
    #[serde(default)]
    pub s3_config_id: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub object_key: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub auth_username: Option<String>,
    #[serde(default)]
    pub auth_password: Option<String>,
    #[serde(default)]
    pub allow_overwrite: bool,
}

#[derive(Debug, Clone)]
pub struct TaskRecord {
    pub id: String,
    pub url: String,
    pub source_type: String,
    pub resolved_source: Option<String>,
    pub s3_config_id: String,
    pub bucket: String,
    pub object_key: Option<String>,
    pub filename: Option<String>,
    pub resolved_filename: Option<String>,
    pub content_type: Option<String>,
    pub total_bytes: Option<i64>,
    pub downloaded_bytes: i64,
    pub uploaded_bytes: i64,
    pub status: String,
    pub stage: String,
    pub error: Option<String>,
    pub s3_upload_id: Option<String>,
    pub s3_key: Option<String>,
    pub temp_dir: Option<String>,
    pub temp_complete: bool,
    pub user_agent: Option<String>,
    pub referer: Option<String>,
    pub cookie: Option<String>,
    pub headers_json: String,
    pub auth_username: Option<String>,
    pub auth_password: Option<String>,
    pub allow_overwrite: bool,
    pub attempt: i64,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub range_supported: Option<bool>,
    pub temp_bytes: i64,
}

impl TaskRecord {
    pub fn status_enum(&self) -> TaskStatus {
        TaskStatus::parse(&self.status)
    }

    pub fn stage_enum(&self) -> TaskStage {
        TaskStage::parse(&self.stage)
    }

    pub fn resolved(&self) -> Option<ResolvedSource> {
        self.resolved_source
            .as_deref()
            .and_then(ResolvedSource::parse)
    }

    pub fn headers(&self) -> HashMap<String, String> {
        serde_json::from_str(&self.headers_json).unwrap_or_default()
    }

    /// Cheap emptiness check for DTOs. `headers()` parses the JSON, which is
    /// wasted work for the common task with no custom headers.
    pub fn has_custom_headers(&self) -> bool {
        let raw = self.headers_json.trim();
        if raw.is_empty() || raw == "{}" {
            return false;
        }
        !self.headers().is_empty()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateTorrentRequest {
    #[serde(alias = "magnet")]
    pub url: String,
    #[serde(default)]
    pub s3_config_id: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub object_key: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub allow_overwrite: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, alias = "files")]
    pub selected_files: Option<Vec<usize>>,
    #[serde(default, skip)]
    pub torrent_bytes: Option<Vec<u8>>,
}

pub const MAX_TORRENT_FILE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct TorrentTaskRecord {
    pub task_id: String,
    pub info_hash: Option<String>,
    pub torrent_name: Option<String>,
    pub torrent_id: Option<i64>,
    pub paused: bool,
    pub metadata_resolved: bool,
    pub total_bytes: i64,
    pub selected_bytes: i64,
    pub requested_files_json: Option<String>,
    pub torrent_data: Option<Vec<u8>>,
    pub seed_uploaded_bytes: i64,
    pub seed_started_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl TorrentTaskRecord {
    pub fn requested_files(&self) -> Option<Vec<usize>> {
        self.requested_files_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Vec<usize>>(raw).ok())
    }
}

#[derive(Debug, Clone)]
pub struct TorrentFileRecord {
    pub task_id: String,
    pub file_index: i64,
    pub path: String,
    pub size: i64,
    pub content_type: Option<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TorrentTaskDto {
    #[serde(flatten)]
    pub task: TaskDto,
    pub info_hash: Option<String>,
    pub torrent_name: Option<String>,
    pub paused: bool,
    pub metadata_resolved: bool,
    pub total_files: usize,
    pub selected_files: usize,
    pub torrent_total_bytes: i64,
    pub selected_bytes: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TorrentFileDto {
    pub index: usize,
    pub path: String,
    pub size: i64,
    pub content_type: Option<String>,
    pub selected: bool,
}

impl From<&TorrentFileRecord> for TorrentFileDto {
    fn from(file: &TorrentFileRecord) -> Self {
        Self {
            index: file.file_index.max(0) as usize,
            path: file.path.clone(),
            size: file.size,
            content_type: file.content_type.clone(),
            selected: file.selected,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TorrentDetailDto {
    #[serde(flatten)]
    pub torrent: TorrentTaskDto,
    pub files: Vec<TorrentFileDto>,
    pub history: Vec<TaskHistoryItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskDto {
    pub id: String,
    pub url: String,
    pub source_type: SourceType,
    pub resolved_source: Option<ResolvedSource>,
    pub s3_config_id: String,
    pub bucket: String,
    pub object_key: Option<String>,
    pub filename: String,
    pub content_type: Option<String>,
    pub total_bytes: Option<i64>,
    pub downloaded_bytes: i64,
    pub uploaded_bytes: i64,
    pub status: TaskStatus,
    pub stage: TaskStage,
    pub error: Option<String>,
    pub s3_upload_id: Option<String>,
    pub s3_key: Option<String>,
    pub temp_bytes: i64,
    pub temp_complete: bool,
    pub allow_overwrite: bool,
    pub attempt: i64,
    pub range_supported: Option<bool>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub has_custom_headers: bool,
    pub auth_username: Option<String>,
    pub progress: ProgressDto,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProgressDto {
    pub download_speed_bps: f64,
    pub upload_speed_bps: f64,
    pub download_progress: Option<f64>,
    pub upload_progress: Option<f64>,
    pub overall_progress: Option<f64>,
    pub eta_secs: Option<i64>,
    pub parts_completed: usize,
    pub parts_total: Option<usize>,
    pub parts: Vec<PartInfo>,
    pub mega: Option<MegaProgress>,
    pub torrent: Option<TorrentProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartInfo {
    pub part_number: i32,
    pub size: i64,
    pub etag: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MegaProgress {
    pub process_state: String,
    pub temp_bytes: i64,
    pub temp_dir: Option<String>,
    pub files_total: usize,
    pub files_done: usize,
    pub current_file: Option<String>,
    pub percentage: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TorrentProgress {
    pub info_hash: Option<String>,
    pub state: String,
    pub peers: u32,
    pub seeders: u32,
    pub download_speed_bps: f64,
    pub upload_speed_bps: f64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub selected_bytes: i64,
    pub total_files: usize,
    pub selected_files: usize,
    pub metadata_resolved: bool,
    pub paused: bool,
    pub share_ratio: f64,
    pub share_ratio_target: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskHistoryItem {
    pub id: i64,
    pub attempt: i64,
    pub status: String,
    pub stage: String,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskDetailDto {
    #[serde(flatten)]
    pub task: TaskDto,
    pub history: Vec<TaskHistoryItem>,
}

// ---------------------------------------------------------------------------
// System / MEGA status
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SystemStatus {
    pub version: String,
    pub uptime_secs: u64,
    pub database_ok: bool,
    pub tasks: TaskCounts,
    pub active_tasks: usize,
    pub queued_tasks: usize,
    pub mega_temp_bytes: i64,
    pub mega_temp_dirs: usize,
    pub torrent_temp_bytes: i64,
    pub torrent_temp_dirs: usize,
    pub settings: RuntimeSummary,
    pub mega: MegaStatus,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TaskCounts {
    pub total: i64,
    pub pending: i64,
    pub running: i64,
    pub completed: i64,
    pub failed: i64,
    pub cancelled: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeSummary {
    pub max_http_tasks: i64,
    pub max_mega_tasks: i64,
    pub torrent_max_tasks: i64,
    pub upload_concurrency: i64,
    pub part_size_bytes: i64,
    pub http_buffer_bytes: i64,
    pub max_pending_parts: i64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MegaStatus {
    pub installed: bool,
    pub server_running: bool,
    pub logged_in: bool,
    pub account: Option<String>,
    pub version: Option<String>,
    pub get_path: String,
    pub server_path: String,
    pub home: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct MegaTestRequest {
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MegaTestResult {
    pub ok: bool,
    pub checks: Vec<MegaCheck>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MegaCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

// ---------------------------------------------------------------------------
// SSE
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    Task { task: Box<TaskDto> },
    TaskDeleted { task_id: String },
    Hello { time: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_are_valid() {
        AppSettings::default().validate().unwrap();
    }

    #[test]
    fn status_roundtrip() {
        for status in [
            TaskStatus::Pending,
            TaskStatus::Running,
            TaskStatus::Completed,
            TaskStatus::Failed,
            TaskStatus::Cancelled,
        ] {
            assert_eq!(TaskStatus::parse(status.as_str()), status);
        }
    }

    fn task_with_headers(headers_json: &str) -> TaskRecord {
        TaskRecord {
            id: "task".into(),
            url: "https://example.com/file".into(),
            source_type: "http".into(),
            resolved_source: Some("http".into()),
            s3_config_id: "default".into(),
            bucket: "bucket".into(),
            object_key: None,
            filename: None,
            resolved_filename: None,
            content_type: None,
            total_bytes: None,
            downloaded_bytes: 0,
            uploaded_bytes: 0,
            status: "pending".into(),
            stage: "pending".into(),
            error: None,
            s3_upload_id: None,
            s3_key: None,
            temp_dir: None,
            temp_complete: false,
            user_agent: None,
            referer: None,
            cookie: None,
            headers_json: headers_json.into(),
            auth_username: None,
            auth_password: None,
            allow_overwrite: false,
            attempt: 1,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
            started_at: None,
            finished_at: None,
            range_supported: None,
            temp_bytes: 0,
        }
    }

    #[test]
    fn custom_header_check_keeps_the_parse_only_for_non_empty_json() {
        assert!(!task_with_headers("").has_custom_headers());
        assert!(!task_with_headers("{}").has_custom_headers());
        assert!(task_with_headers(r#"{"accept":"text/plain"}"#).has_custom_headers());
    }
}
