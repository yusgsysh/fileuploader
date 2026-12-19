use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, RwLock as StdRwLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use axum::http::header::{HeaderName, HeaderValue};
use bytes::BytesMut;
use futures_util::FutureExt;
use tokio::{
    fs::File,
    io::AsyncReadExt,
    sync::{RwLock, mpsc},
};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use url::Url;
use uuid::Uuid;

use crate::{
    db::{Store, now},
    error::AppError,
    models::{
        AppSettings, CreateTaskRequest, CreateTorrentRequest, DownloadLinkDto, DownloadMode,
        MAX_TORRENT_FILE_BYTES, MegaProgress, ResolvedSource, S3ConfigRecord, SourceType,
        TaskDetailDto, TaskDto, TaskRecord, TaskStage, TaskStatus, TorrentDetailDto,
        TorrentFileDto, TorrentFileRecord, TorrentProgress, TorrentTaskDto, TorrentTaskRecord,
    },
    progress::{ProgressHandle, ProgressRegistry},
    security::{
        detect_source, magnet_info_hash, mega_link_kind, normalize_object_key, sanitize_filename,
        validate_magnet_uri, validate_mega_share_url, validate_public_url,
    },
    services::{
        http::{HttpDownloader, HttpSourceSpec},
        mega::{self, MegaFile, MegaService},
        s3::{S3Service, StreamPart, UploadRequest, public_object_url},
        torrent::{self, TorrentHandle, TorrentService, TorrentSource},
    },
    support::config::create_private_dir,
};

#[derive(Clone)]
struct RunningTask {
    token: CancellationToken,
    run_id: Uuid,
}

/// The stale MEGA temp scan used to run every 7,200 progress ticks (one hour at
/// the old fixed 500 ms cadence). Keep the same cadence on its own timer.
const STALE_TEMP_INTERVAL: Duration = Duration::from_secs(3600);

/// S3 accepts at most 10,000 parts per multipart upload. Leave a small margin
/// so a configured part size still covers the default maximum file.
const S3_MAX_PARTS: i64 = 9_950;
const MIN_PART_BYTES: i64 = 5 * 1024 * 1024;
const TORRENT_COMPLETE_MARKER: &str = ".fileuploader-torrent-complete";

/// Grow the configured part size only when a file is large enough to exceed the
/// S3 part-count limit. Transfer memory is
/// `part_size × (pending + in-flight + assembler)` per task, so this only lets
/// already-large files grow further.
fn effective_part_size(configured: i64, total_bytes: Option<i64>) -> i64 {
    let configured = configured.max(MIN_PART_BYTES);
    match total_bytes.filter(|total| *total > 0) {
        Some(total) => configured.max(ceil_div(total, S3_MAX_PARTS)),
        None => configured,
    }
}

// `i64::div_ceil` is still behind `int_roundings` on the CI toolchain.
#[allow(clippy::manual_div_ceil)]
fn ceil_div(value: i64, divisor: i64) -> i64 {
    value / divisor + if value % divisor == 0 { 0 } else { 1 }
}

/// Idle process, SQLite, TLS and allocator headroom kept outside the transfer
/// buffers. The 256 MiB container measured ~32 MiB idle; this leaves room for
/// request traffic and fragmentation.
const MEMORY_RESERVE_BYTES: i64 = 64 * 1024 * 1024;
/// HTTP chunk, TLS and request bookkeeping per active task.
const TASK_OVERHEAD_BYTES: i64 = 8 * 1024 * 1024;

/// Effective transfer concurrency derived from the configured pipeline and the
/// container memory limit. A 16 MiB part needs three parts in memory per task
/// (forming, queued, in flight), so a 256 MiB container runs three transfers
/// with a single pending and single in-flight part each instead of being
/// OOM-killed.
#[derive(Clone, Copy, Debug)]
struct TransferBudget {
    total_tasks: usize,
    pending_parts: usize,
    upload_concurrency: usize,
    limited: bool,
}

impl TransferBudget {
    fn new(settings: &AppSettings, memory_limit: Option<i64>) -> Self {
        let configured_total =
            (settings.max_http_tasks + settings.max_mega_tasks + settings.torrent_max_tasks).max(1)
                as usize;
        let configured_pending = settings.max_pending_parts.max(1) as usize;
        let configured_upload = settings.upload_concurrency.max(1) as usize;
        // The largest file the deployment accepts may need a bigger part to stay
        // below the S3 part limit; budget for that size, not only the setting.
        let largest_file = settings.max_file_bytes.max(settings.mega_max_task_bytes);
        let part_size = if largest_file > 0 {
            effective_part_size(settings.part_size_bytes, Some(largest_file))
        } else {
            settings.part_size_bytes.max(1)
        };
        let Some(limit) = memory_limit else {
            return Self {
                total_tasks: configured_total,
                pending_parts: configured_pending,
                upload_concurrency: configured_upload,
                limited: false,
            };
        };

        // Keep at least one minimal task even if the limit is below the reserve
        // (a 64 MiB part cannot be made smaller without changing the setting).
        let available = (limit - MEMORY_RESERVE_BYTES).max(part_size * 3);
        let slots = (available / (part_size * 3 + TASK_OVERHEAD_BYTES)).max(1) as usize;
        let total_tasks = configured_total.min(slots).max(1);
        let per_task = available / total_tasks as i64;
        let max_parts = ((per_task - TASK_OVERHEAD_BYTES) / part_size).max(3) as usize;
        let pipeline = max_parts.saturating_sub(1);
        let pending_parts = configured_pending.min(pipeline.saturating_sub(1).max(1));
        let upload_concurrency =
            configured_upload.min(pipeline.saturating_sub(pending_parts).max(1));
        Self {
            total_tasks,
            pending_parts,
            upload_concurrency,
            limited: total_tasks < configured_total
                || pending_parts < configured_pending
                || upload_concurrency < configured_upload,
        }
    }
}

/// The container's hard memory limit, when one is set. cgroup v2 is the normal
/// Docker/Podman path; the v1 file is a fallback for older hosts.
fn container_memory_limit() -> Option<i64> {
    for path in [
        "/sys/fs/cgroup/memory.max",
        "/sys/fs/cgroup/memory/memory.limit_in_bytes",
    ] {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("max") {
            return None;
        }
        if let Ok(value) = raw.parse::<i64>()
            && value > 0
            && value < (1i64 << 50)
        {
            return Some(value);
        }
    }
    None
}

#[derive(Clone)]
pub struct TaskManager {
    inner: Arc<Inner>,
}

struct Inner {
    db: Store,
    settings: Arc<RwLock<AppSettings>>,
    s3: Arc<S3Service>,
    mega: Arc<MegaService>,
    torrent: Arc<TorrentService>,
    progress: ProgressRegistry,
    tokens: StdRwLock<HashMap<String, RunningTask>>,
    gates: Gates,
    transfer: StdRwLock<TransferBudget>,
    events: tokio::sync::broadcast::Sender<crate::models::ServerEvent>,
    started_at: std::time::Instant,
}

#[derive(Clone)]
struct Gates {
    total: Arc<DynamicGate>,
    http: Arc<DynamicGate>,
    mega: Arc<DynamicGate>,
    torrent: Arc<DynamicGate>,
}

struct DynamicGate {
    limit: AtomicUsize,
    active: AtomicUsize,
    notify: tokio::sync::Notify,
}

struct GatePermit {
    gate: Arc<DynamicGate>,
}

impl Drop for GatePermit {
    fn drop(&mut self) {
        self.gate.active.fetch_sub(1, Ordering::AcqRel);
        self.gate.notify.notify_waiters();
    }
}

impl DynamicGate {
    fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            limit: AtomicUsize::new(limit.max(1)),
            active: AtomicUsize::new(0),
            notify: tokio::sync::Notify::new(),
        })
    }

    fn set_limit(&self, limit: usize) {
        self.limit.store(limit.max(1), Ordering::Release);
        self.notify.notify_waiters();
    }

    fn try_acquire(self: &Arc<Self>) -> Option<GatePermit> {
        loop {
            let limit = self.limit.load(Ordering::Acquire);
            let active = self.active.load(Ordering::Acquire);
            if active >= limit {
                return None;
            }
            if self
                .active
                .compare_exchange_weak(active, active + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Some(GatePermit { gate: self.clone() });
            }
        }
    }

    async fn acquire(self: Arc<Self>, cancel: &CancellationToken) -> Option<GatePermit> {
        loop {
            if let Some(permit) = self.try_acquire() {
                return Some(permit);
            }
            let notified = self.notify.notified();
            if let Some(permit) = self.try_acquire() {
                return Some(permit);
            }
            tokio::select! {
                _ = cancel.cancelled() => return None,
                _ = notified => {}
            }
        }
    }
}

#[derive(Debug)]
struct TaskFailure {
    message: String,
    cancelled: bool,
}

impl TaskFailure {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cancelled: false,
        }
    }

    fn cancelled() -> Self {
        Self {
            message: "Cancelled by user".into(),
            cancelled: true,
        }
    }
}

impl TaskManager {
    pub async fn new(
        db: Store,
        settings: Arc<RwLock<AppSettings>>,
        s3: Arc<S3Service>,
        mega: Arc<MegaService>,
        torrent: Arc<TorrentService>,
        events: tokio::sync::broadcast::Sender<crate::models::ServerEvent>,
    ) -> Self {
        let snapshot = settings.read().await.clone();
        let transfer = TransferBudget::new(&snapshot, container_memory_limit());
        if transfer.limited {
            warn!(
                total_tasks = transfer.total_tasks,
                pending_parts = transfer.pending_parts,
                upload_concurrency = transfer.upload_concurrency,
                "reduced transfer concurrency to fit the container memory limit"
            );
        }
        let total = transfer.total_tasks;
        let progress = ProgressRegistry::new(db.clone(), events.clone());
        Self {
            inner: Arc::new(Inner {
                db,
                settings,
                s3,
                mega,
                torrent,
                progress,
                tokens: StdRwLock::new(HashMap::new()),
                gates: Gates {
                    total: DynamicGate::new(total),
                    http: DynamicGate::new(snapshot.max_http_tasks.max(1) as usize),
                    mega: DynamicGate::new(snapshot.max_mega_tasks.max(1) as usize),
                    torrent: DynamicGate::new(snapshot.torrent_max_tasks.max(1) as usize),
                },
                transfer: StdRwLock::new(transfer),
                events,
                started_at: std::time::Instant::now(),
            }),
        }
    }

    pub fn settings(&self) -> Arc<RwLock<AppSettings>> {
        self.inner.settings.clone()
    }

    /// Subscribe to the same task events the task manager publishes.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<crate::models::ServerEvent> {
        self.inner.events.subscribe()
    }

    pub fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    pub fn started_at(&self) -> std::time::Instant {
        self.inner.started_at
    }

    pub async fn create_task(&self, request: CreateTaskRequest) -> Result<TaskRecord, AppError> {
        let settings = self.inner.settings.read().await.clone();
        let queued = self.inner.db.count_nonterminal().await?;
        let hard_limit = settings.max_queued_tasks
            + settings.max_http_tasks
            + settings.max_mega_tasks
            + settings.torrent_max_tasks;
        if queued >= hard_limit {
            return Err(AppError::TooManyRequests(format!(
                "Task queue is full ({queued} pending/running tasks). Wait for tasks to finish or raise the queue limit."
            )));
        }

        let url_text = request.url.trim().to_string();
        if url_text.is_empty() {
            return Err(AppError::bad_request("URL is required"));
        }
        if url_text.len() > crate::security::MAX_URL_CHARS {
            return Err(AppError::bad_request("URL is too long"));
        }
        let parsed_url = Url::parse(&url_text).map_err(|_| AppError::bad_request("Invalid URL"))?;
        let selected_source =
            detect_source(&parsed_url, request.source_type).map_err(AppError::bad_request)?;
        if selected_source == SourceType::Torrent {
            validate_magnet_uri(&url_text).map_err(AppError::bad_request)?;
            return self
                .create_torrent_task(CreateTorrentRequest {
                    url: url_text,
                    s3_config_id: request.s3_config_id,
                    bucket: request.bucket,
                    object_key: request.object_key,
                    filename: request.filename,
                    allow_overwrite: request.allow_overwrite,
                    paused: false,
                    selected_files: None,
                    torrent_bytes: None,
                })
                .await;
        }
        let resolved = match selected_source {
            SourceType::Mega => {
                validate_mega_share_url(&url_text).map_err(AppError::bad_request)?;
                ResolvedSource::Mega
            }
            SourceType::Http => {
                validate_public_url(&url_text)
                    .await
                    .map_err(AppError::bad_request)?;
                ResolvedSource::Http
            }
            SourceType::Auto | SourceType::Torrent => unreachable!("torrent handled above"),
        };

        let config = self
            .resolve_s3_config(request.s3_config_id.as_deref())
            .await?;
        let bucket = request
            .bucket
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| config.bucket.clone());
        validate_bucket(&bucket)?;
        let object_key = normalize_input_key(request.object_key.as_deref())?;
        let filename = request
            .filename
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(sanitize_filename);
        let headers = validate_headers(&request.headers)?;

        if let Some(password) = request.auth_password.as_deref() {
            if request.auth_username.as_deref().unwrap_or("").is_empty() {
                return Err(AppError::bad_request(
                    "Basic authentication password requires a username",
                ));
            }
            if password.len() > 4096 {
                return Err(AppError::bad_request(
                    "Basic authentication password is too long",
                ));
            }
        }
        if let Some(username) = request.auth_username.as_deref()
            && username.len() > 512
        {
            return Err(AppError::bad_request(
                "Basic authentication username is too long",
            ));
        }
        if let Some(user_agent) = request.user_agent.as_deref()
            && user_agent.len() > 2048
        {
            return Err(AppError::bad_request("User-Agent is too long"));
        }
        if let Some(cookie) = request.cookie.as_deref()
            && cookie.len() > 16_384
        {
            return Err(AppError::bad_request("Cookie header is too long"));
        }
        if let Some(referer) = request.referer.as_deref()
            && referer.len() > crate::security::MAX_URL_CHARS
        {
            return Err(AppError::bad_request("Referer is too long"));
        }

        let id = Uuid::new_v4().to_string();
        let timestamp = now();
        let task = TaskRecord {
            id: id.clone(),
            url: url_text,
            source_type: request.source_type.as_str().to_string(),
            resolved_source: Some(resolved.as_str().to_string()),
            s3_config_id: config.id.clone(),
            bucket,
            object_key,
            filename,
            resolved_filename: None,
            content_type: None,
            total_bytes: None,
            downloaded_bytes: 0,
            uploaded_bytes: 0,
            status: TaskStatus::Pending.as_str().to_string(),
            stage: TaskStage::Pending.as_str().to_string(),
            error: None,
            s3_upload_id: None,
            s3_key: None,
            temp_dir: None,
            temp_complete: false,
            user_agent: request.user_agent.clone().filter(|v| !v.trim().is_empty()),
            referer: request.referer.clone().filter(|v| !v.trim().is_empty()),
            cookie: request.cookie.clone().filter(|v| !v.trim().is_empty()),
            headers_json: serde_json::to_string(&headers)
                .map_err(|_| AppError::internal("failed to encode headers"))?,
            auth_username: request
                .auth_username
                .clone()
                .filter(|v| !v.trim().is_empty()),
            auth_password: request.auth_password.clone().filter(|v| !v.is_empty()),
            allow_overwrite: request.allow_overwrite,
            attempt: 1,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            started_at: None,
            finished_at: None,
            range_supported: None,
            temp_bytes: 0,
        };
        self.inner.db.insert_task(&task).await?;
        let progress = self.inner.progress.create(task.clone());
        self.spawn_runner(id.clone());
        info!(
            task_id = %id,
            source = resolved.as_str(),
            bucket = %task.bucket,
            "task created"
        );
        let _ = progress;
        Ok(task)
    }

    pub async fn create_torrent_task(
        &self,
        request: CreateTorrentRequest,
    ) -> Result<TaskRecord, AppError> {
        let settings = self.inner.settings.read().await.clone();
        let queued = self.inner.db.count_nonterminal().await?;
        let hard_limit = settings.max_queued_tasks
            + settings.max_http_tasks
            + settings.max_mega_tasks
            + settings.torrent_max_tasks;
        if queued >= hard_limit {
            return Err(AppError::TooManyRequests(format!(
                "Task queue is full ({queued} pending/running tasks). Wait for tasks to finish or raise the queue limit."
            )));
        }

        let mut url_text = request.url.trim().to_string();
        let torrent_data = request.torrent_bytes;
        if let Some(data) = torrent_data.as_deref() {
            if data.is_empty() {
                return Err(AppError::bad_request("Torrent file is empty"));
            }
            if data.len() > MAX_TORRENT_FILE_BYTES {
                return Err(AppError::bad_request(
                    "Torrent file exceeds the 10 MiB upload limit",
                ));
            }
            torrent::validate_torrent_bytes(data)
                .map_err(|error| AppError::bad_request(error.to_string()))?;
            if url_text.is_empty() {
                url_text = "torrent://uploaded/torrent".to_string();
            }
        } else {
            validate_magnet_uri(&url_text).map_err(AppError::bad_request)?;
        }
        let config = self
            .resolve_s3_config(request.s3_config_id.as_deref())
            .await?;
        let bucket = request
            .bucket
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| config.bucket.clone());
        validate_bucket(&bucket)?;
        let object_key = normalize_input_key(request.object_key.as_deref())?;
        let filename = request
            .filename
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(sanitize_filename);
        let selected = match request.selected_files {
            Some(mut indices) => {
                indices.sort_unstable();
                indices.dedup();
                if indices.is_empty() {
                    return Err(AppError::bad_request("Select at least one torrent file"));
                }
                Some(indices)
            }
            None => None,
        };
        let requested_files_json = selected
            .as_ref()
            .map(|indices| {
                serde_json::to_string(indices)
                    .map_err(|_| AppError::internal("failed to encode torrent file selection"))
            })
            .transpose()?;

        let id = Uuid::new_v4().to_string();
        let timestamp = now();
        let task = TaskRecord {
            id: id.clone(),
            url: url_text.clone(),
            source_type: SourceType::Torrent.as_str().to_string(),
            resolved_source: Some(ResolvedSource::Torrent.as_str().to_string()),
            s3_config_id: config.id.clone(),
            bucket,
            object_key,
            filename,
            resolved_filename: None,
            content_type: None,
            total_bytes: None,
            downloaded_bytes: 0,
            uploaded_bytes: 0,
            status: TaskStatus::Pending.as_str().to_string(),
            stage: TaskStage::Pending.as_str().to_string(),
            error: None,
            s3_upload_id: None,
            s3_key: None,
            temp_dir: None,
            temp_complete: false,
            user_agent: None,
            referer: None,
            cookie: None,
            headers_json: "{}".to_string(),
            auth_username: None,
            auth_password: None,
            allow_overwrite: request.allow_overwrite,
            attempt: 1,
            created_at: timestamp.clone(),
            updated_at: timestamp.clone(),
            started_at: None,
            finished_at: None,
            range_supported: None,
            temp_bytes: 0,
        };
        self.inner.db.insert_task(&task).await?;
        let torrent_task = TorrentTaskRecord {
            task_id: id.clone(),
            info_hash: magnet_info_hash(&url_text),
            torrent_name: None,
            torrent_id: None,
            paused: request.paused,
            metadata_resolved: false,
            total_bytes: 0,
            selected_bytes: 0,
            requested_files_json,
            torrent_data,
            seed_uploaded_bytes: 0,
            seed_started_at: None,
            created_at: timestamp.clone(),
            updated_at: timestamp,
        };
        self.inner.db.insert_torrent_task(&torrent_task).await?;
        let progress = self.inner.progress.create(task.clone());
        self.spawn_runner(id.clone());
        info!(
            task_id = %id,
            source = "torrent",
            bucket = %task.bucket,
            "task created"
        );
        let _ = progress;
        Ok(task)
    }

    pub async fn torrent_task_dto(&self, record: &TaskRecord) -> Result<TorrentTaskDto, AppError> {
        let torrent = self
            .inner
            .db
            .get_torrent_task(&record.id)
            .await?
            .ok_or_else(|| AppError::not_found("Torrent task not found"))?;
        let files = self.inner.db.list_torrent_files(&record.id).await?;
        Ok(self.build_torrent_dto(record, &torrent, &files))
    }

    fn build_torrent_dto(
        &self,
        record: &TaskRecord,
        torrent: &TorrentTaskRecord,
        files: &[TorrentFileRecord],
    ) -> TorrentTaskDto {
        let selected_files = files.iter().filter(|file| file.selected).count();
        TorrentTaskDto {
            task: self.inner.progress.dto_or_record(record),
            info_hash: torrent.info_hash.clone(),
            torrent_name: torrent.torrent_name.clone(),
            paused: torrent.paused,
            metadata_resolved: torrent.metadata_resolved,
            total_files: files.len(),
            selected_files,
            torrent_total_bytes: torrent.total_bytes,
            selected_bytes: torrent.selected_bytes,
        }
    }

    pub async fn list_torrent_tasks(&self, limit: i64) -> Result<Vec<TorrentTaskDto>, AppError> {
        let records = self.inner.db.list_torrent_tasks(limit).await?;
        let mut out = Vec::with_capacity(records.len());
        for record in &records {
            if let Some(torrent) = self.inner.db.get_torrent_task(&record.id).await? {
                let files = self.inner.db.list_torrent_files(&record.id).await?;
                out.push(self.build_torrent_dto(record, &torrent, &files));
            }
        }
        Ok(out)
    }

    pub async fn torrent_detail(&self, id: &str) -> Result<TorrentDetailDto, AppError> {
        let record = self.get_task(id).await?;
        if record.resolved() != Some(ResolvedSource::Torrent) {
            return Err(AppError::not_found("Torrent task not found"));
        }
        let torrent = self
            .inner
            .db
            .get_torrent_task(id)
            .await?
            .ok_or_else(|| AppError::not_found("Torrent task not found"))?;
        let files = self.inner.db.list_torrent_files(id).await?;
        let history = self.inner.db.list_history(id).await?;
        Ok(TorrentDetailDto {
            torrent: self.build_torrent_dto(&record, &torrent, &files),
            files: files.iter().map(TorrentFileDto::from).collect(),
            history,
        })
    }

    async fn require_torrent_task(
        &self,
        id: &str,
    ) -> Result<(TaskRecord, TorrentTaskRecord), AppError> {
        let record = self.get_task(id).await?;
        if record.resolved() != Some(ResolvedSource::Torrent) {
            return Err(AppError::not_found("Torrent task not found"));
        }
        let torrent = self
            .inner
            .db
            .get_torrent_task(id)
            .await?
            .ok_or_else(|| AppError::not_found("Torrent task not found"))?;
        Ok((record, torrent))
    }

    pub async fn torrent_files(&self, id: &str) -> Result<Vec<TorrentFileDto>, AppError> {
        self.require_torrent_task(id).await?;
        let files = self.inner.db.list_torrent_files(id).await?;
        Ok(files.iter().map(TorrentFileDto::from).collect())
    }

    pub async fn pause_torrent(&self, id: &str) -> Result<TorrentTaskDto, AppError> {
        let (record, torrent) = self.require_torrent_task(id).await?;
        if record.status_enum().is_terminal() {
            return Err(AppError::conflict("Torrent task is not active"));
        }
        if matches!(
            record.stage_enum(),
            TaskStage::Uploading | TaskStage::Finalizing
        ) {
            return Err(AppError::conflict(
                "Torrent is already uploading to S3 and cannot be paused",
            ));
        }
        self.inner.db.update_torrent_paused(id, true).await?;
        let torrent_id = torrent.torrent_id;
        if let Some(torrent_id) = torrent_id {
            match self.inner.torrent.pause(torrent_id).await {
                Ok(done) => {
                    if !done {
                        warn!(task_id = %id, torrent_id, "torrent handle was not active while pausing");
                    }
                }
                Err(error) => {
                    warn!(task_id = %id, error = %error, "failed to pause torrent");
                }
            }
        }
        if let Some(progress) = self.inner.progress.get(id) {
            if let Some(mut current) = progress.torrent() {
                current.paused = true;
                current.state = "paused".into();
                progress.set_torrent(Some(current));
            }
            progress.emit_now();
        }
        self.torrent_task_dto(&record).await
    }

    pub async fn resume_torrent(&self, id: &str) -> Result<TorrentTaskDto, AppError> {
        let (record, torrent) = self.require_torrent_task(id).await?;
        if record.status_enum().is_terminal() {
            return Err(AppError::conflict("Torrent task is not active"));
        }
        self.inner.db.update_torrent_paused(id, false).await?;
        let torrent_id = torrent.torrent_id;
        if let Some(torrent_id) = torrent_id {
            match self.inner.torrent.resume(torrent_id).await {
                Ok(done) => {
                    if !done {
                        warn!(task_id = %id, torrent_id, "torrent handle was not active while resuming");
                    }
                }
                Err(error) => {
                    warn!(task_id = %id, error = %error, "failed to resume torrent");
                }
            }
        }
        if let Some(progress) = self.inner.progress.get(id) {
            if let Some(mut current) = progress.torrent() {
                current.paused = false;
                progress.set_torrent(Some(current));
            }
            progress.emit_now();
        }
        self.torrent_task_dto(&record).await
    }

    pub async fn cancel_torrent(&self, id: &str) -> Result<TorrentTaskDto, AppError> {
        let record = self.get_task(id).await?;
        if record.resolved() != Some(ResolvedSource::Torrent) {
            return Err(AppError::not_found("Torrent task not found"));
        }
        self.cancel_task(id).await?;
        let record = self.get_task(id).await?;
        self.torrent_task_dto(&record).await
    }

    pub async fn update_torrent_files(
        &self,
        id: &str,
        mut indices: Vec<usize>,
    ) -> Result<Vec<TorrentFileDto>, AppError> {
        let (record, torrent) = self.require_torrent_task(id).await?;
        if record.status_enum() == TaskStatus::Completed
            || matches!(
                record.stage_enum(),
                TaskStage::Uploading | TaskStage::Finalizing | TaskStage::Completed
            )
        {
            return Err(AppError::conflict(
                "Cannot change file selection after uploading has started",
            ));
        }
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return Err(AppError::bad_request("Select at least one torrent file"));
        }
        let files = self.inner.db.list_torrent_files(id).await?;
        if files.is_empty() {
            return Err(AppError::conflict(
                "Torrent metadata is not available yet; try again shortly",
            ));
        }
        let max_index = files.len();
        if indices.iter().any(|index| *index >= max_index) {
            return Err(AppError::bad_request("Torrent file index is out of range"));
        }
        let selected_bytes = self
            .inner
            .db
            .set_torrent_file_selection(id, &indices)
            .await?;
        if let Some(torrent_id) = torrent.torrent_id {
            let set = indices.iter().copied().collect::<HashSet<_>>();
            match self.inner.torrent.update_only_files(torrent_id, &set).await {
                Ok(done) => {
                    if !done {
                        warn!(task_id = %id, torrent_id, "torrent handle was not active while updating files");
                    }
                }
                Err(error) => {
                    warn!(task_id = %id, error = %error, "failed to update torrent file selection");
                }
            }
        }
        if let Some(progress) = self.inner.progress.get(id) {
            progress.set_total(Some(selected_bytes));
            progress.set_torrent_metadata(selected_bytes, files.len(), indices.len());
            progress.emit_now();
        }
        let files = self.inner.db.list_torrent_files(id).await?;
        Ok(files.iter().map(TorrentFileDto::from).collect())
    }

    pub async fn torrent_dto_by_id(&self, id: &str) -> Result<TorrentTaskDto, AppError> {
        let record = self.get_task(id).await?;
        if record.resolved() != Some(ResolvedSource::Torrent) {
            return Err(AppError::not_found("Torrent task not found"));
        }
        self.torrent_task_dto(&record).await
    }

    pub async fn get_task(&self, id: &str) -> Result<TaskRecord, AppError> {
        self.inner
            .db
            .get_task(id)
            .await?
            .ok_or_else(|| AppError::not_found("Task not found"))
    }

    pub async fn task_dto(&self, record: &TaskRecord) -> TaskDto {
        self.inner.progress.dto_or_record(record)
    }

    pub async fn list_tasks(&self, limit: i64) -> Result<Vec<TaskDto>, AppError> {
        let records = self.inner.db.list_tasks(limit).await?;
        Ok(records
            .iter()
            .map(|record| self.inner.progress.summary_or_record(record))
            .collect())
    }

    pub async fn task_detail(&self, id: &str) -> Result<TaskDetailDto, AppError> {
        let record = self.get_task(id).await?;
        let task = self.inner.progress.dto_or_record(&record);
        let history = self.inner.db.list_history(id).await?;
        Ok(TaskDetailDto { task, history })
    }

    /// Resolve a downloadable link for a completed task. Presigned links are
    /// signed locally and expire; public links are permanent but require an
    /// operator-configured base URL.
    pub async fn download_link(
        &self,
        id: &str,
        mode: DownloadMode,
        expires: Duration,
    ) -> Result<DownloadLinkDto, AppError> {
        let record = self.get_task(id).await?;
        if record.status_enum() != TaskStatus::Completed {
            return Err(AppError::conflict("Task has not completed yet"));
        }
        let key = record
            .s3_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| AppError::conflict("Task has no uploaded object key"))?;
        let config = self
            .inner
            .db
            .get_s3_config(&record.s3_config_id)
            .await?
            .ok_or_else(|| {
                AppError::conflict("The S3 configuration used by this task no longer exists")
            })?;
        let filename = record
            .resolved_filename
            .clone()
            .or_else(|| record.filename.clone())
            .or_else(|| {
                record
                    .object_key
                    .as_deref()
                    .and_then(|key| key.rsplit('/').next())
                    .map(ToOwned::to_owned)
            })
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "download".to_string());

        let (url, expires_at) = match mode {
            DownloadMode::Presign => {
                if key.ends_with('/') {
                    return Err(AppError::conflict(
                        "This task uploaded multiple objects; presigned links are per object",
                    ));
                }
                let url = self
                    .inner
                    .s3
                    .presign_get(&config, &record.bucket, key, expires, Some(&filename))
                    .await
                    .map_err(|error| {
                        AppError::Upstream(crate::services::s3::describe_error(&error, &config))
                    })?;
                let expires_at = chrono::Utc::now()
                    + chrono::Duration::from_std(expires)
                        .map_err(|_| AppError::bad_request("Invalid link expiry"))?;
                (
                    url,
                    Some(expires_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
                )
            }
            DownloadMode::Public => {
                let url = public_object_url(&config, key).ok_or_else(|| {
                    AppError::bad_request(
                        "This S3 configuration has no public base URL. Set one in Settings.",
                    )
                })?;
                (url, None)
            }
        };

        Ok(DownloadLinkDto {
            url,
            mode,
            filename,
            expires_at,
        })
    }

    pub async fn cancel_task(&self, id: &str) -> Result<TaskDto, AppError> {
        let record = self.get_task(id).await?;
        if record.status_enum().is_terminal() {
            return Ok(self.inner.progress.dto_or_record(&record));
        }
        let running = self.inner.tokens.read().unwrap().get(id).cloned();
        if let Some(running) = running {
            running.token.cancel();
            info!(task_id = %id, "task cancellation requested");
            if let Some(progress) = self.inner.progress.get(id) {
                progress.set_error("Cancelling...");
            }
        } else if let Some(progress) = self.inner.progress.get(id) {
            progress
                .set_status_awaited(
                    TaskStatus::Cancelled,
                    TaskStage::Cancelled,
                    Some("Cancelled by user".into()),
                )
                .await;
            self.inner.progress.remove(id);
        } else {
            self.inner
                .db
                .update_task_status(
                    id,
                    TaskStatus::Cancelled,
                    TaskStage::Cancelled,
                    Some("Cancelled by user"),
                    true,
                )
                .await?;
        }
        let record = self.get_task(id).await?;
        Ok(self.inner.progress.dto_or_record(&record))
    }

    pub async fn retry_task(&self, id: &str) -> Result<TaskRecord, AppError> {
        let mut record = self.get_task(id).await?;
        if record.status_enum().is_active() {
            return Err(AppError::conflict("Task is still active"));
        }
        let settings = self.inner.settings.read().await.clone();
        let queued = self.inner.db.count_nonterminal().await?;
        let hard_limit = settings.max_queued_tasks
            + settings.max_http_tasks
            + settings.max_mega_tasks
            + settings.torrent_max_tasks;
        if queued >= hard_limit {
            return Err(AppError::TooManyRequests(format!(
                "Task queue is full ({queued} pending/running tasks). Wait for tasks to finish or raise the queue limit."
            )));
        }
        if let Some(upload_id) = record.s3_upload_id.clone()
            && let Some(config) = self.inner.db.get_s3_config(&record.s3_config_id).await?
            && let Err(err) = self
                .inner
                .s3
                .abort(
                    &config,
                    &record.bucket,
                    record.s3_key.as_deref().unwrap_or_default(),
                    &upload_id,
                    settings.max_retries as u32,
                )
                .await
        {
            return Err(AppError::Upstream(format!(
                "Cannot retry until the previous multipart upload is aborted: {err}"
            )));
        }
        self.inner
            .db
            .reset_task_for_retry(
                id,
                record.resolved_source.as_deref(),
                &record.s3_config_id,
                &record.bucket,
                record.object_key.as_deref(),
            )
            .await?;
        record = self.get_task(id).await?;
        self.inner.progress.remove(id);
        self.inner.progress.create(record.clone());
        self.spawn_runner(id.to_string());
        info!(task_id = %id, attempt = record.attempt, "task retry queued");
        Ok(record)
    }

    pub async fn delete_task(&self, id: &str) -> Result<(), AppError> {
        let record = self.get_task(id).await?;
        if record.status_enum().is_active() {
            return Err(AppError::conflict(
                "Cancel the running task before deleting it",
            ));
        }
        let settings = self.inner.settings.read().await.clone();
        if let (Some(upload_id), Ok(Some(config))) = (
            record.s3_upload_id.as_deref(),
            self.inner.db.get_s3_config(&record.s3_config_id).await,
        ) && let Err(err) = self
            .inner
            .s3
            .abort(
                &config,
                &record.bucket,
                record.s3_key.as_deref().unwrap_or_default(),
                upload_id,
                settings.max_retries as u32,
            )
            .await
        {
            warn!(task_id = %id, error = %err, "failed to abort multipart upload while deleting task");
        }
        if let Ok(task_dir) = self.inner.mega.task_dir(&settings, id) {
            let _ = mega::cleanup_task_dir(&task_dir).await;
        }
        if record.resolved() == Some(ResolvedSource::Torrent) {
            if let Ok(Some(torrent_task)) = self.inner.db.get_torrent_task(id).await
                && let Some(torrent_id) = torrent_task.torrent_id
            {
                let _ = self.inner.torrent.remove(torrent_id, false).await;
            }
            if let Ok(task_dir) = self.inner.torrent.task_dir(&settings, id) {
                let _ = torrent::cleanup_task_dir(&task_dir).await;
            }
        }
        self.inner.db.delete_task(id).await?;
        self.inner.progress.remove(id);
        self.inner.tokens.write().unwrap().remove(id);
        let _ = self
            .inner
            .events
            .send(crate::models::ServerEvent::TaskDeleted {
                task_id: id.to_string(),
            });
        Ok(())
    }

    pub async fn apply_settings(&self, mut settings: AppSettings) -> Result<AppSettings, AppError> {
        settings.normalize_paths();
        settings.validate().map_err(AppError::bad_request)?;
        create_private_dir(std::path::Path::new(&settings.mega_home))
            .map_err(|e| AppError::internal(e.to_string()))?;
        create_private_dir(std::path::Path::new(&settings.mega_temp_dir))
            .map_err(|e| AppError::internal(e.to_string()))?;
        create_private_dir(std::path::Path::new(&settings.torrent_temp_dir))
            .map_err(|e| AppError::internal(e.to_string()))?;
        self.inner.db.save_settings(&settings).await?;
        *self.inner.settings.write().await = settings.clone();
        let transfer = TransferBudget::new(&settings, container_memory_limit());
        if transfer.limited {
            warn!(
                total_tasks = transfer.total_tasks,
                pending_parts = transfer.pending_parts,
                upload_concurrency = transfer.upload_concurrency,
                "reduced transfer concurrency to fit the container memory limit"
            );
        }
        self.inner.gates.total.set_limit(transfer.total_tasks);
        self.inner
            .gates
            .http
            .set_limit(settings.max_http_tasks.max(1) as usize);
        self.inner
            .gates
            .mega
            .set_limit(settings.max_mega_tasks.max(1) as usize);
        self.inner
            .gates
            .torrent
            .set_limit(settings.torrent_max_tasks.max(1) as usize);
        *self.inner.transfer.write().unwrap() = transfer;
        self.inner.torrent.apply_settings(&settings).await;
        info!("settings updated");
        Ok(settings)
    }

    pub async fn startup(&self) -> anyhow::Result<()> {
        let settings = self.inner.settings.read().await.clone();
        let active_torrents = self
            .inner
            .db
            .list_active_tasks()
            .await?
            .into_iter()
            .filter(|task| task.resolved() == Some(ResolvedSource::Torrent))
            .map(|task| task.id)
            .collect::<Vec<_>>();
        let interrupted = self.inner.db.mark_interrupted_tasks().await?;
        if interrupted > 0 {
            warn!(count = interrupted, "marked interrupted tasks as failed");
        }
        for id in active_torrents {
            let Ok(Some(record)) = self.inner.db.get_task(&id).await else {
                continue;
            };
            let recover_seeding = record.stage_enum() == TaskStage::Seeding
                && self
                    .inner
                    .torrent
                    .task_dir(&settings, &id)
                    .map(|dir| dir.join(TORRENT_COMPLETE_MARKER).is_file())
                    .unwrap_or(false);
            if let Some(upload_id) = record.s3_upload_id.clone()
                && let Ok(Some(config)) = self.inner.db.get_s3_config(&record.s3_config_id).await
            {
                let _ = self
                    .inner
                    .s3
                    .abort(
                        &config,
                        &record.bucket,
                        record.s3_key.as_deref().unwrap_or_default(),
                        &upload_id,
                        settings.max_retries as u32,
                    )
                    .await;
            }
            if recover_seeding {
                self.inner
                    .db
                    .reset_task_for_seeding_recovery(
                        &id,
                        record.resolved_source.as_deref(),
                        &record.s3_config_id,
                        &record.bucket,
                        record.object_key.as_deref(),
                    )
                    .await?;
            } else {
                self.inner
                    .db
                    .reset_task_for_retry(
                        &id,
                        record.resolved_source.as_deref(),
                        &record.s3_config_id,
                        &record.bucket,
                        record.object_key.as_deref(),
                    )
                    .await?;
            }
            if let Some(record) = self.inner.db.get_task(&id).await? {
                self.inner.progress.remove(&id);
                self.inner.progress.create(record);
                self.spawn_runner(id.clone());
                info!(
                    task_id = %id,
                    recover_seeding,
                    "torrent task queued for recovery"
                );
            }
        }
        let manager = self.clone();
        if settings.mega_auto_start_server {
            let mega = self.inner.mega.clone();
            let temp_root = std::fs::canonicalize(&settings.mega_temp_dir)
                .unwrap_or_else(|_| std::path::PathBuf::from(&settings.mega_temp_dir));
            tokio::spawn(async move {
                match mega.cancel_orphan_downloads(&settings, &temp_root).await {
                    Ok(0) => {}
                    Ok(count) => warn!(
                        count,
                        "cancelled orphan MEGA transfers left by a previous run"
                    ),
                    Err(err) => {
                        warn!(error = %err, "could not cancel orphan MEGA transfers at startup")
                    }
                }
            });
        }
        // Readiness only depends on the interrupted-task update above. Both
        // scans are idempotent and skip live tasks, so they can run after the
        // server starts answering instead of delaying boot on a large temp tree.
        tokio::spawn(async move {
            manager.cleanup_stale_temp().await;
        });
        let manager = self.clone();
        tokio::spawn(async move {
            manager.cleanup_orphan_multipart().await;
        });
        Ok(())
    }

    pub fn start_background(&self) {
        let manager = self.clone();
        tokio::spawn(async move {
            // Two loops keep the timers independent: progress stays at 2 Hz
            // only while a task needs it, stale-temp cleanup keeps its hourly
            // cadence even when nothing is transferring.
            loop {
                manager.inner.progress.tick();
                if manager.inner.progress.has_active() {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                        _ = manager.inner.progress.wait_for_work() => {}
                    }
                } else {
                    manager.inner.progress.wait_for_work().await;
                }
            }
        });

        let manager = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval_at(
                tokio::time::Instant::now() + STALE_TEMP_INTERVAL,
                STALE_TEMP_INTERVAL,
            );
            loop {
                ticker.tick().await;
                manager.cleanup_stale_temp().await;
            }
        });
    }

    pub fn cancel_all(&self) {
        for running in self.inner.tokens.read().unwrap().values() {
            running.token.cancel();
        }
    }

    pub async fn shutdown(&self) {
        self.inner.torrent.shutdown().await;
    }

    pub fn active_count(&self) -> usize {
        self.inner.progress.active_count()
    }

    fn spawn_runner(&self, id: String) {
        let token = CancellationToken::new();
        let run_id = Uuid::new_v4();
        self.inner.tokens.write().unwrap().insert(
            id.clone(),
            RunningTask {
                token: token.clone(),
                run_id,
            },
        );
        let manager = self.clone();
        tokio::spawn(async move {
            let result = std::panic::AssertUnwindSafe(manager.run_task(id.clone(), token, run_id))
                .catch_unwind()
                .await;
            if result.is_err() {
                warn!(task_id = %id, "task runner panicked; releasing its slot");
            }
            // Always release the token slot, including early returns and
            // panics inside a task pipeline. The run id keeps a retry that
            // started in the meantime from being removed.
            manager.remove_runner(&id, run_id);
        });
    }

    async fn run_task(&self, id: String, token: CancellationToken, run_id: Uuid) {
        let total_permit = match self.inner.gates.total.clone().acquire(&token).await {
            Some(permit) => permit,
            None => {
                self.finalize_without_run(&id, run_id, "Cancelled while queued")
                    .await;
                return;
            }
        };
        let record = match self.inner.db.get_task(&id).await {
            Ok(Some(record)) => record,
            Ok(None) => {
                self.inner.progress.remove(&id);
                return;
            }
            Err(err) => {
                warn!(task_id = %id, error = %err, "failed to load queued task");
                self.inner.progress.remove(&id);
                return;
            }
        };
        if record.status_enum().is_terminal() {
            self.inner.progress.remove(&id);
            return;
        }
        let source = record.resolved().unwrap_or_else(|| {
            if record.source_type.eq_ignore_ascii_case("mega") {
                ResolvedSource::Mega
            } else if record.source_type.eq_ignore_ascii_case("torrent") {
                ResolvedSource::Torrent
            } else {
                ResolvedSource::Http
            }
        });
        let source_gate = match source {
            ResolvedSource::Http => self.inner.gates.http.clone(),
            ResolvedSource::Mega => self.inner.gates.mega.clone(),
            ResolvedSource::Torrent => self.inner.gates.torrent.clone(),
        };
        let source_permit = match source_gate.acquire(&token).await {
            Some(permit) => permit,
            None => {
                self.finalize_without_run(&id, run_id, "Cancelled while queued")
                    .await;
                return;
            }
        };
        if token.is_cancelled() {
            self.finalize_without_run(&id, run_id, "Cancelled while queued")
                .await;
            return;
        }

        let settings = self.inner.settings.read().await.clone();
        let progress = self
            .inner
            .progress
            .get(&id)
            .unwrap_or_else(|| self.inner.progress.create(record.clone()));
        let initial_stage = match (source, record.stage_enum()) {
            (ResolvedSource::Torrent, TaskStage::Seeding) => TaskStage::Seeding,
            (ResolvedSource::Http, _) => TaskStage::PreparingUpload,
            (ResolvedSource::Mega | ResolvedSource::Torrent, _) => TaskStage::Downloading,
        };
        if let Err(err) = self.inner.db.mark_started(&id).await {
            warn!(task_id = %id, error = %err, "failed to mark task started");
        }
        progress.mark_started();
        progress.set_status(TaskStatus::Running, initial_stage, None);
        if let Err(err) = self
            .inner
            .db
            .insert_history_start(&id, record.attempt, "running", initial_stage.as_str())
            .await
        {
            warn!(task_id = %id, error = %err, "failed to write task history");
        }
        info!(task_id = %id, source = source.as_str(), "task started");

        let result = match source {
            ResolvedSource::Http => self.run_http(&record, &settings, &progress, &token).await,
            ResolvedSource::Mega => self.run_mega(&record, &settings, &progress, &token).await,
            ResolvedSource::Torrent => {
                self.run_torrent(&record, &settings, &progress, &token)
                    .await
            }
        };
        let cancelled =
            token.is_cancelled() || result.as_ref().err().map(|e| e.cancelled).unwrap_or(false);
        if cancelled {
            self.finish_task(
                &record,
                &settings,
                &progress,
                Err(TaskFailure::cancelled()),
                true,
            )
            .await;
        } else {
            self.finish_task(&record, &settings, &progress, result, false)
                .await;
        }
        self.remove_runner(&id, run_id);
        drop(source_permit);
        drop(total_permit);
    }

    fn remove_runner(&self, id: &str, run_id: Uuid) {
        let mut tokens = self.inner.tokens.write().unwrap();
        if tokens
            .get(id)
            .map(|running| running.run_id == run_id)
            .unwrap_or(false)
        {
            tokens.remove(id);
        }
    }

    async fn finalize_without_run(&self, id: &str, run_id: Uuid, message: &str) {
        if let Some(progress) = self.inner.progress.get(id) {
            progress
                .set_status_awaited(
                    TaskStatus::Cancelled,
                    TaskStage::Cancelled,
                    Some(message.to_string()),
                )
                .await;
            self.inner.progress.remove(id);
        } else {
            let _ = self
                .inner
                .db
                .update_task_status(
                    id,
                    TaskStatus::Cancelled,
                    TaskStage::Cancelled,
                    Some(message),
                    true,
                )
                .await;
        }
        self.remove_runner(id, run_id);
    }

    async fn finish_task(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        result: Result<(), TaskFailure>,
        cancelled: bool,
    ) {
        let succeeded = result.is_ok() && !cancelled;
        let mut cleanup_warning = None;
        let cleanup_dir = match record.resolved() {
            Some(ResolvedSource::Mega) => self.inner.mega.task_dir(settings, &record.id).ok(),
            Some(ResolvedSource::Torrent) if settings.torrent_cleanup_after_upload => {
                self.inner.torrent.task_dir(settings, &record.id).ok()
            }
            _ => None,
        };
        if succeeded && let Some(task_dir) = cleanup_dir {
            progress.set_stage(TaskStage::Finalizing);
            match torrent::cleanup_task_dir(&task_dir).await {
                Ok(()) => progress.clear_temp(),
                Err(err) => {
                    cleanup_warning = Some(format!(
                        "Upload succeeded, but temporary files could not be removed: {err}"
                    ));
                    warn!(task_id = %record.id, error = %err, "temporary file cleanup failed");
                }
            }
        }

        let (status, stage, error) = if succeeded {
            (TaskStatus::Completed, TaskStage::Completed, cleanup_warning)
        } else if cancelled {
            (
                TaskStatus::Cancelled,
                TaskStage::Cancelled,
                Some("Cancelled by user".into()),
            )
        } else {
            let message = result
                .err()
                .map(|failure| failure.message)
                .unwrap_or_else(|| "Task failed".into());
            let message = truncate_error(&message, 4000);
            (TaskStatus::Failed, TaskStage::Failed, Some(message))
        };

        if succeeded {
            progress.set_upload(None, None);
        }
        progress.persist_counters();
        progress
            .set_status_awaited(status, stage, error.clone())
            .await;
        // The final state is now durable. Drop the in-memory state and its
        // per-task writer so completed tasks do not accumulate for the life of
        // the process; detail/list requests fall back to the database row.
        self.inner.progress.remove(&record.id);
        if let Err(err) = self
            .inner
            .db
            .finish_history(
                &record.id,
                record.attempt,
                status.as_str(),
                stage.as_str(),
                error.as_deref(),
            )
            .await
        {
            warn!(task_id = %record.id, error = %err, "failed to finish task history");
        }
        if succeeded {
            info!(task_id = %record.id, "task completed");
        } else if cancelled {
            info!(task_id = %record.id, "task cancelled");
        } else {
            warn!(
                task_id = %record.id,
                error = %error.clone().unwrap_or_default(),
                "task failed"
            );
        }
    }

    async fn run_http(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
    ) -> Result<(), TaskFailure> {
        progress.set_stage(TaskStage::PreparingUpload);
        let downloader =
            HttpDownloader::new(settings).map_err(|e| TaskFailure::failed(e.to_string()))?;
        let spec = HttpSourceSpec {
            url: record.url.clone(),
            user_agent: record.user_agent.clone(),
            referer: record.referer.clone(),
            cookie: record.cookie.clone(),
            headers: record.headers(),
            auth_username: record.auth_username.clone(),
            auth_password: record.auth_password.clone(),
        };
        let prepared = downloader
            .prepare(&spec, record.filename.as_deref(), token)
            .await
            .map_err(|e| {
                if e.is_cancelled() {
                    TaskFailure::cancelled()
                } else {
                    TaskFailure::failed(e.to_string())
                }
            })?;
        let info = prepared.info.clone();
        if let Some(total) = info.total_bytes
            && settings.max_file_bytes > 0
            && total > settings.max_file_bytes
        {
            return Err(TaskFailure::failed(format!(
                "Source file is larger than the configured limit of {} bytes",
                settings.max_file_bytes
            )));
        }
        progress.set_source(
            ResolvedSource::Http,
            Some(info.filename.clone()),
            info.content_type.clone(),
            info.total_bytes,
            info.range_supported,
        );
        let config = self
            .inner
            .db
            .get_s3_config(&record.s3_config_id)
            .await
            .map_err(|e| TaskFailure::failed(e.to_string()))?
            .ok_or_else(|| TaskFailure::failed("S3 configuration no longer exists"))?;
        let key =
            single_object_key(&config, record, &info.filename).map_err(TaskFailure::failed)?;
        progress.set_upload(None, Some(key.clone()));

        // Without Content-Length the size is unknown, so size the parts for the
        // largest file this deployment accepts. That keeps an allowed file
        // below S3's 10,000-part limit instead of failing near 80 GiB.
        let sizing_total = info
            .total_bytes
            .or_else(|| (settings.max_file_bytes > 0).then_some(settings.max_file_bytes));
        let part_size = effective_part_size(settings.part_size_bytes, sizing_total);
        let transfer = *self.inner.transfer.read().unwrap();
        let (tx, rx) = mpsc::channel(transfer.pending_parts);
        let pipeline_cancel = token.child_token();
        let downloader_cancel = pipeline_cancel.clone();
        let http_progress = progress.clone();
        let downloader_task = tokio::spawn(async move {
            downloader
                .stream(
                    prepared,
                    spec,
                    part_size as usize,
                    tx,
                    http_progress,
                    downloader_cancel,
                )
                .await
        });
        progress.set_stage(TaskStage::Downloading);
        let upload_request = UploadRequest {
            bucket: record.bucket.clone(),
            key,
            content_type: info.content_type,
            expected_size: info.total_bytes,
            allow_overwrite: record.allow_overwrite,
            metadata: HashMap::new(),
            task_id: record.id.clone(),
        };
        let upload = self
            .inner
            .s3
            .upload_stream(
                &config,
                upload_request,
                rx,
                pipeline_cancel.clone(),
                progress.clone(),
                transfer.upload_concurrency,
                settings.max_retries as u32,
                part_size,
            )
            .await;
        if upload.is_err() {
            pipeline_cancel.cancel();
        }
        let download = downloader_task.await;
        if token.is_cancelled() {
            return Err(TaskFailure::cancelled());
        }
        match upload {
            Ok(outcome) => {
                progress.set_uploaded(outcome.uploaded_bytes.max(0) as u64);
                match download {
                    Ok(Ok(())) => {
                        progress.set_stage(TaskStage::Finalizing);
                        Ok(())
                    }
                    Ok(Err(err)) => Err(TaskFailure::failed(err.to_string())),
                    Err(err) => Err(TaskFailure::failed(format!(
                        "download worker failed: {err}"
                    ))),
                }
            }
            Err(err) => {
                let _ = download;
                Err(TaskFailure::failed(crate::services::s3::describe_error(
                    &err, &config,
                )))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn upload_local_file(
        &self,
        config: &S3ConfigRecord,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
        path: &Path,
        expected_size: i64,
        key: String,
        content_type: Option<String>,
        transfer: TransferBudget,
    ) -> Result<i64, TaskFailure> {
        if token.is_cancelled() {
            return Err(TaskFailure::cancelled());
        }
        progress.reset_parts();
        let file_part_size = effective_part_size(settings.part_size_bytes, Some(expected_size));
        let expected_parts = Some(ceil_div(expected_size, file_part_size) as usize);
        progress.set_parts_total(expected_parts);
        let (tx, rx) = mpsc::channel(transfer.pending_parts);
        let file_cancel = token.child_token();
        let sender_cancel = file_cancel.clone();
        let sender_path = path.to_path_buf();
        let sender_part_size = file_part_size as usize;
        let sender = tokio::spawn(async move {
            stream_local_file(
                &sender_path,
                expected_size,
                sender_part_size,
                tx,
                sender_cancel,
            )
            .await
        });
        let request = UploadRequest {
            bucket: record.bucket.clone(),
            key,
            content_type,
            expected_size: Some(expected_size),
            allow_overwrite: record.allow_overwrite,
            metadata: HashMap::new(),
            task_id: record.id.clone(),
        };
        let upload = self
            .inner
            .s3
            .upload_stream(
                config,
                request,
                rx,
                file_cancel.clone(),
                progress.clone(),
                transfer.upload_concurrency,
                settings.max_retries as u32,
                file_part_size,
            )
            .await;
        if upload.is_err() {
            file_cancel.cancel();
        }
        let sender_result = sender.await;
        if token.is_cancelled() {
            return Err(TaskFailure::cancelled());
        }
        match upload {
            Ok(outcome) => match sender_result {
                Ok(Ok(())) => Ok(outcome.uploaded_bytes),
                Ok(Err(err)) => Err(TaskFailure::failed(err)),
                Err(err) => Err(TaskFailure::failed(format!("file reader failed: {err}"))),
            },
            Err(err) => {
                let _ = sender_result;
                Err(TaskFailure::failed(crate::services::s3::describe_error(
                    &err, config,
                )))
            }
        }
    }

    async fn upload_torrent_files(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
        files: &[TorrentLocalFile],
    ) -> Result<(), TaskFailure> {
        if files.is_empty() {
            return Err(TaskFailure::failed("No torrent files selected for upload"));
        }
        let config = self
            .inner
            .db
            .get_s3_config(&record.s3_config_id)
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?
            .ok_or_else(|| TaskFailure::failed("S3 configuration no longer exists"))?;
        let single = files.len() == 1;
        let mut keys = Vec::with_capacity(files.len());
        let mut unique = HashSet::new();
        for file in files {
            let key =
                torrent_object_key(&config, record, single, file).map_err(TaskFailure::failed)?;
            if !unique.insert(key.clone()) {
                return Err(TaskFailure::failed(format!(
                    "Multiple torrent files map to the same object key: {key}"
                )));
            }
            keys.push(key);
        }
        if single {
            progress.set_upload(None, Some(keys[0].clone()));
        }
        progress.set_stage(TaskStage::Uploading);
        let transfer = *self.inner.transfer.read().unwrap();
        let mut uploaded_total = 0i64;
        for (index, (file, key)) in files.iter().zip(keys.iter()).enumerate() {
            if token.is_cancelled() {
                return Err(TaskFailure::cancelled());
            }
            progress.set_upload(None, Some(key.clone()));
            if let Some(mut current) = progress.torrent() {
                current.state = format!("uploading {}/{}", index + 1, files.len());
                progress.set_torrent(Some(current));
            }
            let uploaded = self
                .upload_local_file(
                    &config,
                    record,
                    settings,
                    progress,
                    token,
                    &file.local_path,
                    file.size,
                    key.clone(),
                    file.content_type.clone(),
                    transfer,
                )
                .await?;
            uploaded_total = uploaded_total.saturating_add(uploaded);
            progress.set_uploaded(uploaded_total.max(0) as u64);
        }
        if !single
            && let Some(prefix) = keys
                .first()
                .and_then(|key| key.rsplit_once('/').map(|(parent, _)| format!("{parent}/")))
        {
            progress.set_s3_key(Some(prefix));
        }
        progress.set_stage(TaskStage::Finalizing);
        Ok(())
    }

    async fn prepare_seeding_plan(
        &self,
        id: &str,
        torrent_task: &TorrentTaskRecord,
        total_bytes: i64,
        settings: &AppSettings,
    ) -> Option<SeedingPlan> {
        let target_ratio = settings.torrent_share_ratio.max(0.0);
        let base_uploaded_bytes = torrent_task.seed_uploaded_bytes.max(0) as u64;
        let task_timeout = Duration::from_secs(settings.task_timeout_secs.max(60) as u64);
        let limit = if settings.torrent_seed_timeout_secs > 0 {
            Duration::from_secs(settings.torrent_seed_timeout_secs as u64)
        } else {
            task_timeout
        };
        let mut elapsed = Duration::ZERO;
        if let Some(timestamp) = torrent_task.seed_started_at.as_deref() {
            elapsed = seed_elapsed_since(timestamp);
        }
        if seed_plan_for(
            target_ratio,
            base_uploaded_bytes,
            total_bytes.max(0) as u64,
            elapsed,
            limit,
        )
        .is_none()
        {
            return None;
        }
        if torrent_task.seed_started_at.is_none() {
            let timestamp = crate::db::now();
            if let Err(error) = self
                .inner
                .db
                .ensure_torrent_seed_started(id, &timestamp)
                .await
            {
                warn!(task_id = %id, error = %error, "failed to persist BitTorrent seeding start");
            }
            elapsed = seed_elapsed_since(&timestamp);
        }
        seed_plan_for(
            target_ratio,
            base_uploaded_bytes,
            total_bytes.max(0) as u64,
            elapsed,
            limit,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_seeding_monitor(
        &self,
        task_id: String,
        handle: TorrentHandle,
        progress: ProgressHandle,
        stop: CancellationToken,
        task_cancel: CancellationToken,
        plan: SeedingPlan,
    ) -> tokio::task::JoinHandle<()> {
        let torrent_service = self.inner.torrent.clone();
        let db = self.inner.db.clone();
        tokio::spawn(async move {
            let seed_started = std::time::Instant::now();
            let mut ticker = tokio::time::interval(Duration::from_millis(500));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_uploaded = plan.base_uploaded_bytes;
            let mut saved_uploaded = plan.base_uploaded_bytes;
            let mut ticks = 0u64;
            loop {
                if stop.is_cancelled() || task_cancel.is_cancelled() {
                    break;
                }
                let snapshot = handle.snapshot();
                if snapshot.state == "error" {
                    break;
                }
                let uploaded = plan
                    .base_uploaded_bytes
                    .saturating_add(snapshot.uploaded_bytes);
                last_uploaded = uploaded;
                let ratio = torrent_ratio(uploaded, snapshot.total_bytes);
                progress.update_torrent_transfer(
                    ratio,
                    uploaded,
                    plan.target_ratio,
                    snapshot.peers,
                    snapshot.seeders,
                    snapshot.download_speed_bps,
                    snapshot.upload_speed_bps,
                );
                if ticks % 2 == 0 && uploaded != saved_uploaded {
                    saved_uploaded = uploaded;
                    let _ = db
                        .update_torrent_seed_uploaded(
                            &task_id,
                            uploaded.min(i64::MAX as u64) as i64,
                        )
                        .await;
                }
                ticks = ticks.wrapping_add(1);
                if ratio >= plan.target_ratio {
                    info!(task_id = %task_id, ratio, "BitTorrent share ratio reached; stopping seeding");
                    break;
                }
                if plan.elapsed + seed_started.elapsed() >= plan.limit {
                    info!(task_id = %task_id, ratio, "BitTorrent seeding stopped after timeout");
                    break;
                }
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = task_cancel.cancelled() => break,
                    _ = ticker.tick() => {}
                }
            }
            if last_uploaded != saved_uploaded {
                let _ = db
                    .update_torrent_seed_uploaded(
                        &task_id,
                        last_uploaded.min(i64::MAX as u64) as i64,
                    )
                    .await;
            }
            let _ = torrent_service.remove(handle.id(), false).await;
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_torrent_handle(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        torrent_task: &TorrentTaskRecord,
        task_dir: &Path,
        selection: Option<Vec<usize>>,
        paused: bool,
        token: &CancellationToken,
    ) -> Result<TorrentHandle, TaskFailure> {
        let id = record.id.as_str();
        let source = match torrent_task.torrent_data.as_deref() {
            Some(bytes) => TorrentSource::Bytes(bytes),
            None => TorrentSource::Magnet(&record.url),
        };
        let handle = self
            .inner
            .torrent
            .add(settings, source, task_dir, selection, paused, token)
            .await
            .map_err(|error| {
                if error.is_cancelled() || token.is_cancelled() {
                    TaskFailure::cancelled()
                } else {
                    TaskFailure::failed(error.to_string())
                }
            })?;
        let current_paused = self
            .inner
            .db
            .get_torrent_task(id)
            .await
            .ok()
            .flatten()
            .map(|task| task.paused)
            .unwrap_or(paused);
        if current_paused && !handle.is_paused() {
            let _ = self.inner.torrent.pause(handle.id()).await;
        } else if !current_paused && handle.is_paused() {
            let _ = self.inner.torrent.resume(handle.id()).await;
        }
        Ok(handle)
    }

    async fn record_resumed_torrent_handle(
        &self,
        id: &str,
        handle: &TorrentHandle,
        torrent_task: &TorrentTaskRecord,
    ) -> Result<(), TaskFailure> {
        let info_hash = handle.info_hash();
        let display_name = handle
            .name()
            .or_else(|| torrent_task.torrent_name.clone())
            .unwrap_or_else(|| "BitTorrent download".into());
        self.inner
            .db
            .update_torrent_handle(id, &info_hash, Some(display_name.as_str()), handle.id())
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        if torrent_task.torrent_data.is_none()
            && let Some(bytes) = handle.torrent_bytes()
        {
            let _ = self.inner.db.update_torrent_data(id, &bytes).await;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish_torrent_transfer(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
        local_files: &[TorrentLocalFile],
        handle: Option<TorrentHandle>,
        plan: Option<SeedingPlan>,
        upload_done: bool,
    ) -> Result<(), TaskFailure> {
        let id = record.id.as_str();
        if upload_done {
            if let (Some(handle), Some(plan)) = (handle, plan) {
                progress.set_stage(TaskStage::Seeding);
                if let Some(mut current) = progress.torrent() {
                    current.state = "seeding".into();
                    current.share_ratio_target = plan.target_ratio;
                    progress.set_torrent(Some(current));
                }
                let stop = CancellationToken::new();
                let monitor = self.spawn_seeding_monitor(
                    id.to_string(),
                    handle.clone(),
                    progress.clone(),
                    stop,
                    token.clone(),
                    plan,
                );
                let _ = monitor.await;
                let _ = self.inner.torrent.remove(handle.id(), false).await;
            }
            if token.is_cancelled() {
                return Err(TaskFailure::cancelled());
            }
            return Ok(());
        }

        progress.set_stage(TaskStage::Uploading);
        let seeding_stop = CancellationToken::new();
        let seeding_task = match (handle.clone(), plan) {
            (Some(handle), Some(plan)) => {
                if let Some(mut current) = progress.torrent() {
                    current.state = "uploading + seeding".into();
                    current.share_ratio_target = plan.target_ratio;
                    progress.set_torrent(Some(current));
                }
                Some(self.spawn_seeding_monitor(
                    id.to_string(),
                    handle,
                    progress.clone(),
                    seeding_stop.clone(),
                    token.clone(),
                    plan,
                ))
            }
            _ => {
                if let Some(handle) = handle.as_ref() {
                    let _ = self.inner.torrent.remove(handle.id(), false).await;
                }
                None
            }
        };
        let result = self
            .upload_torrent_files(record, settings, progress, token, local_files)
            .await;
        if result.is_ok() {
            let waiting = seeding_task
                .as_ref()
                .is_some_and(|task| !task.is_finished());
            if waiting {
                progress.set_stage(TaskStage::Seeding);
                if let Some(mut current) = progress.torrent() {
                    current.state = "seeding".into();
                    progress.set_torrent(Some(current));
                }
            }
            // S3 upload is complete; keep seeding until the share ratio target,
            // the seeding timeout, or task cancellation ends the monitor.
            if let Some(task) = seeding_task {
                let _ = task.await;
            }
        } else {
            seeding_stop.cancel();
            if let Some(task) = seeding_task {
                let _ = task.await;
            }
        }
        if let Some(handle) = handle {
            let _ = self.inner.torrent.remove(handle.id(), false).await;
        }
        result
    }

    async fn run_torrent(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
    ) -> Result<(), TaskFailure> {
        let id = record.id.as_str();
        let mut torrent_task = self
            .inner
            .db
            .get_torrent_task(id)
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?
            .ok_or_else(|| TaskFailure::failed("Torrent task record is missing"))?;
        let task_dir = self
            .inner
            .torrent
            .task_dir(settings, id)
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        let marker = task_dir.join(TORRENT_COMPLETE_MARKER);
        let existing_files = self
            .inner
            .db
            .list_torrent_files(id)
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        let selected_entries = existing_files
            .iter()
            .filter(|file| file.selected)
            .cloned()
            .collect::<Vec<_>>();
        let empty_selection = existing_files.is_empty()
            && torrent_task
                .requested_files()
                .is_some_and(|files| files.is_empty());
        let no_selected_files = !existing_files.is_empty() && selected_entries.is_empty();
        if empty_selection || no_selected_files {
            return Err(TaskFailure::failed("Select at least one torrent file"));
        }

        let completed_local = if !existing_files.is_empty() && marker.is_file() {
            collect_torrent_files(&task_dir, &selected_entries)
                .await
                .ok()
        } else {
            None
        };
        if let Some(local_files) = completed_local {
            let total_selected = local_files
                .iter()
                .fold(0i64, |sum, file| sum.saturating_add(file.size.max(0)));
            let upload_done = record.stage_enum() == TaskStage::Seeding;
            let base_uploaded = torrent_task.seed_uploaded_bytes.max(0) as u64;
            let target_ratio = settings.torrent_share_ratio.max(0.0);
            let display_name = torrent_task
                .torrent_name
                .clone()
                .or_else(|| record.filename.clone())
                .unwrap_or_else(|| "BitTorrent download".into());
            progress.set_temp(
                Some(task_dir.to_string_lossy().to_string()),
                true,
                total_selected,
            );
            progress.set_downloaded(total_selected.max(0) as u64);
            progress.set_total(Some(total_selected));
            let _ = self
                .inner
                .db
                .update_torrent_selected_bytes(id, total_selected)
                .await;
            progress.set_source(
                ResolvedSource::Torrent,
                Some(display_name),
                None,
                Some(total_selected),
                None,
            );
            progress.set_torrent(Some(TorrentProgress {
                info_hash: torrent_task.info_hash.clone(),
                state: if upload_done {
                    "seeding".into()
                } else {
                    "uploading + seeding".into()
                },
                downloaded_bytes: total_selected.max(0) as u64,
                uploaded_bytes: base_uploaded,
                total_bytes: total_selected.max(0) as u64,
                selected_bytes: total_selected,
                total_files: existing_files.len(),
                selected_files: selected_entries.len(),
                metadata_resolved: true,
                paused: torrent_task.paused,
                share_ratio: torrent_ratio(base_uploaded, total_selected.max(0) as u64),
                share_ratio_target: target_ratio,
                ..Default::default()
            }));
            let plan = self
                .prepare_seeding_plan(id, &torrent_task, total_selected, settings)
                .await;
            let handle = if plan.is_some() {
                let selection = Some(
                    selected_entries
                        .iter()
                        .map(|file| file.file_index.max(0) as usize)
                        .collect::<Vec<_>>(),
                );
                let handle = self
                    .add_torrent_handle(
                        record,
                        settings,
                        &torrent_task,
                        &task_dir,
                        selection,
                        torrent_task.paused,
                        token,
                    )
                    .await?;
                self.record_resumed_torrent_handle(id, &handle, &torrent_task)
                    .await?;
                Some(handle)
            } else {
                None
            };
            let result = self
                .finish_torrent_transfer(
                    record,
                    settings,
                    progress,
                    token,
                    &local_files,
                    handle,
                    plan,
                    upload_done,
                )
                .await;
            if result
                .as_ref()
                .err()
                .is_some_and(|failure| failure.cancelled)
                || token.is_cancelled()
            {
                let _ = torrent::cleanup_task_dir(&task_dir).await;
            }
            return result;
        }

        progress.set_stage(TaskStage::Downloading);
        create_private_dir(&task_dir).map_err(|error| TaskFailure::failed(error.to_string()))?;
        progress.set_temp(Some(task_dir.to_string_lossy().to_string()), false, 0);
        if let Err(error) = self.inner.db.reset_torrent_seeding_state(id).await {
            warn!(task_id = %id, error = %error, "failed to reset BitTorrent seeding state");
        }
        torrent_task.seed_uploaded_bytes = 0;
        torrent_task.seed_started_at = None;
        let selection = if existing_files.is_empty() {
            torrent_task.requested_files()
        } else {
            Some(
                selected_entries
                    .iter()
                    .map(|file| file.file_index.max(0) as usize)
                    .collect(),
            )
        };
        if selection.as_ref().is_some_and(|files| files.is_empty()) {
            return Err(TaskFailure::failed("Select at least one torrent file"));
        }
        let paused = torrent_task.paused;
        let handle = self
            .add_torrent_handle(
                record,
                settings,
                &torrent_task,
                &task_dir,
                selection,
                paused,
                token,
            )
            .await?;
        let current_paused = self
            .inner
            .db
            .get_torrent_task(id)
            .await
            .ok()
            .flatten()
            .map(|task| task.paused)
            .unwrap_or(paused);

        let metadata_files = handle
            .files()
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        if metadata_files.is_empty() {
            let _ = self.inner.torrent.remove(handle.id(), false).await;
            return Err(TaskFailure::failed("Torrent contains no files"));
        }
        let total_bytes = metadata_files
            .iter()
            .fold(0i64, |sum, file| sum.saturating_add(file.size.max(0)));
        let existing_selected = existing_files
            .iter()
            .map(|file| (file.file_index, file.selected))
            .collect::<HashMap<_, _>>();
        let requested = torrent_task.requested_files();
        if let Some(ref requested) = requested
            && requested.iter().any(|index| *index >= metadata_files.len())
        {
            let _ = self.inner.torrent.remove(handle.id(), false).await;
            return Err(TaskFailure::failed(
                "Selected torrent file index is out of range",
            ));
        }
        let files_to_upsert = metadata_files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let selected = existing_selected
                    .get(&(index as i64))
                    .copied()
                    .unwrap_or_else(|| requested.as_ref().is_none_or(|set| set.contains(&index)));
                let content_type = mime_guess::from_path(Path::new(&file.path))
                    .first_raw()
                    .map(ToOwned::to_owned);
                TorrentFileRecord {
                    task_id: id.to_string(),
                    file_index: index as i64,
                    path: file.path.clone(),
                    size: file.size,
                    content_type,
                    selected,
                }
            })
            .collect::<Vec<_>>();
        let selected_bytes = files_to_upsert
            .iter()
            .filter(|file| file.selected)
            .fold(0i64, |sum, file| sum.saturating_add(file.size.max(0)));
        let selected_count = files_to_upsert.iter().filter(|file| file.selected).count();
        self.inner
            .db
            .upsert_torrent_files(&files_to_upsert)
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        let info_hash = handle.info_hash();
        let display_name = handle
            .name()
            .or_else(|| record.filename.clone())
            .unwrap_or_else(|| "BitTorrent download".into());
        self.inner
            .db
            .update_torrent_metadata(
                id,
                &info_hash,
                Some(&display_name),
                handle.id(),
                total_bytes,
                selected_bytes,
            )
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        if torrent_task.torrent_data.is_none()
            && let Some(bytes) = handle.torrent_bytes()
        {
            let _ = self.inner.db.update_torrent_data(id, &bytes).await;
        }
        progress.set_source(
            ResolvedSource::Torrent,
            Some(display_name),
            None,
            Some(selected_bytes),
            None,
        );
        progress.set_total(Some(selected_bytes));
        progress.set_torrent(Some(TorrentProgress {
            info_hash: Some(info_hash.clone()),
            state: "initializing".into(),
            total_bytes: total_bytes.max(0) as u64,
            selected_bytes,
            total_files: files_to_upsert.len(),
            selected_files: selected_count,
            metadata_resolved: true,
            paused: current_paused,
            share_ratio_target: settings.torrent_share_ratio.max(0.0),
            ..Default::default()
        }));

        let mut ticker = tokio::time::interval(Duration::from_millis(500));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let started = std::time::Instant::now();
        let timeout = Duration::from_secs(settings.task_timeout_secs.max(60) as u64);
        let mut last_selected_total = selected_bytes;
        loop {
            if token.is_cancelled() {
                let _ = self.inner.torrent.remove(handle.id(), false).await;
                let _ = torrent::cleanup_task_dir(&task_dir).await;
                progress.set_torrent(None);
                return Err(TaskFailure::cancelled());
            }
            let snapshot = handle.snapshot();
            if snapshot.state == "error" && !snapshot.finished {
                let _ = self.inner.torrent.remove(handle.id(), false).await;
                return Err(TaskFailure::failed(
                    snapshot
                        .error
                        .unwrap_or_else(|| "BitTorrent download failed".into()),
                ));
            }
            let selected_total = snapshot.total_bytes.min(i64::MAX as u64) as i64;
            if selected_total > 0 && selected_total != last_selected_total {
                last_selected_total = selected_total;
                progress.set_total(Some(selected_total));
            }
            let current = progress.torrent().unwrap_or_default();
            progress.set_downloaded(snapshot.progress_bytes);
            progress.set_temp_bytes(snapshot.progress_bytes.min(i64::MAX as u64) as i64);
            progress.set_torrent(Some(TorrentProgress {
                info_hash: Some(info_hash.clone()),
                state: snapshot.state.clone(),
                peers: snapshot.peers,
                seeders: snapshot.seeders,
                download_speed_bps: snapshot.download_speed_bps,
                upload_speed_bps: snapshot.upload_speed_bps,
                downloaded_bytes: snapshot.progress_bytes,
                uploaded_bytes: snapshot.uploaded_bytes,
                total_bytes: snapshot.total_bytes,
                selected_bytes: selected_total,
                total_files: files_to_upsert.len(),
                selected_files: current.selected_files.max(selected_count),
                metadata_resolved: true,
                paused: snapshot.paused,
                share_ratio: torrent_ratio(snapshot.uploaded_bytes, snapshot.total_bytes),
                share_ratio_target: settings.torrent_share_ratio.max(0.0),
            }));
            if snapshot.finished {
                break;
            }
            if started.elapsed() > timeout {
                let _ = self.inner.torrent.remove(handle.id(), false).await;
                return Err(TaskFailure::failed("Torrent download timed out"));
            }
            tokio::select! {
                _ = token.cancelled() => {
                    let _ = self.inner.torrent.remove(handle.id(), false).await;
                    let _ = torrent::cleanup_task_dir(&task_dir).await;
                    progress.set_torrent(None);
                    return Err(TaskFailure::cancelled());
                }
                _ = ticker.tick() => {}
            }
        }
        let files = self
            .inner
            .db
            .list_torrent_files(id)
            .await
            .map_err(|error| TaskFailure::failed(error.to_string()))?;
        let selected_entries = files
            .into_iter()
            .filter(|file| file.selected)
            .collect::<Vec<_>>();
        let local_files = collect_torrent_files(&task_dir, &selected_entries)
            .await
            .map_err(TaskFailure::failed)?;
        let total_selected = local_files
            .iter()
            .fold(0i64, |sum, file| sum.saturating_add(file.size.max(0)));
        let _ = self
            .inner
            .db
            .update_torrent_selected_bytes(id, total_selected)
            .await;
        tokio::fs::write(
            &marker,
            format!(
                "completed_at={}\nfiles={}\nbytes={}\n",
                chrono::Utc::now().to_rfc3339(),
                local_files.len(),
                total_selected
            ),
        )
        .await
        .map_err(|error| TaskFailure::failed(format!("cannot write torrent marker: {error}")))?;
        progress.set_temp(
            Some(task_dir.to_string_lossy().to_string()),
            true,
            total_selected,
        );
        progress.set_downloaded(total_selected.max(0) as u64);
        progress.set_total(Some(total_selected));
        let plan = self
            .prepare_seeding_plan(id, &torrent_task, total_selected, settings)
            .await;
        let result = self
            .finish_torrent_transfer(
                record,
                settings,
                progress,
                token,
                &local_files,
                Some(handle),
                plan,
                false,
            )
            .await;
        if token.is_cancelled() {
            let _ = torrent::cleanup_task_dir(&task_dir).await;
            return Err(TaskFailure::cancelled());
        }
        if result
            .as_ref()
            .err()
            .is_some_and(|failure| failure.cancelled)
        {
            let _ = torrent::cleanup_task_dir(&task_dir).await;
        }
        result
    }

    async fn run_mega(
        &self,
        record: &TaskRecord,
        settings: &AppSettings,
        progress: &ProgressHandle,
        token: &CancellationToken,
    ) -> Result<(), TaskFailure> {
        progress.set_stage(TaskStage::Downloading);
        let parsed =
            Url::parse(&record.url).map_err(|_| TaskFailure::failed("Invalid MEGA URL"))?;
        let kind = mega_link_kind(&parsed);
        let download = match self
            .inner
            .mega
            .load_completed(settings, &record.id, progress)
            .map_err(|e| TaskFailure::failed(e.to_string()))?
        {
            Some(download) => download,
            None => self
                .inner
                .mega
                .download(
                    settings,
                    &record.url,
                    &record.id,
                    progress.clone(),
                    token.child_token(),
                )
                .await
                .map_err(|e| {
                    if e.is_cancelled() || token.is_cancelled() {
                        TaskFailure::cancelled()
                    } else {
                        TaskFailure::failed(e.to_string())
                    }
                })?,
        };
        let display_name = if download.files.len() == 1 {
            download.files[0]
                .relative_path
                .file_name()
                .map(|v| v.to_string_lossy().to_string())
                .unwrap_or_else(|| "MEGA file".into())
        } else {
            download
                .files
                .first()
                .and_then(|f| f.relative_path.components().next())
                .map(|c| format!("MEGA folder ({})", c.as_os_str().to_string_lossy()))
                .unwrap_or_else(|| "MEGA folder".into())
        };
        progress.set_source(
            ResolvedSource::Mega,
            Some(display_name),
            None,
            Some(download.total_bytes),
            None,
        );
        progress.set_total(Some(download.total_bytes));

        let config = self
            .inner
            .db
            .get_s3_config(&record.s3_config_id)
            .await
            .map_err(|e| TaskFailure::failed(e.to_string()))?
            .ok_or_else(|| TaskFailure::failed("S3 configuration no longer exists"))?;
        let mut keys = Vec::with_capacity(download.files.len());
        let mut unique = HashSet::new();
        for file in &download.files {
            let key = mega_object_key(&config, record, kind, file).map_err(TaskFailure::failed)?;
            if !unique.insert(key.clone()) {
                return Err(TaskFailure::failed(format!(
                    "Multiple MEGA files map to the same object key: {key}"
                )));
            }
            keys.push(key);
        }
        let total_files = download.files.len();
        progress.set_stage(TaskStage::Uploading);
        let transfer = *self.inner.transfer.read().unwrap();
        let mut uploaded_total = 0i64;
        for (index, (file, key)) in download.files.iter().zip(keys.iter()).enumerate() {
            if token.is_cancelled() {
                return Err(TaskFailure::cancelled());
            }
            progress.set_mega(Some(MegaProgress {
                process_state: "uploading".into(),
                temp_bytes: mega::dir_size(&download.temp_dir),
                temp_dir: Some(download.temp_dir.to_string_lossy().to_string()),
                files_total: total_files,
                files_done: index,
                current_file: Some(file.relative_path.to_string_lossy().to_string()),
                percentage: Some(100.0),
            }));
            let uploaded = self
                .upload_local_file(
                    &config,
                    record,
                    settings,
                    progress,
                    token,
                    &file.local_path,
                    file.size,
                    key.clone(),
                    file.content_type.clone(),
                    transfer,
                )
                .await?;
            uploaded_total = uploaded_total.saturating_add(uploaded);
            progress.set_uploaded(uploaded_total.max(0) as u64);
        }
        if kind == "folder"
            && let Some(prefix) = mega_folder_prefix(&config, record, &download.files)
        {
            progress.set_s3_key(Some(format!("{prefix}/")));
        }
        progress.set_mega(Some(MegaProgress {
            process_state: "completed".into(),
            temp_bytes: mega::dir_size(&download.temp_dir),
            temp_dir: Some(download.temp_dir.to_string_lossy().to_string()),
            files_total: total_files,
            files_done: total_files,
            current_file: None,
            percentage: Some(100.0),
        }));
        progress.set_stage(TaskStage::Finalizing);
        Ok(())
    }

    async fn cleanup_stale_temp(&self) {
        let settings = self.inner.settings.read().await.clone();
        let retention = settings.mega_retention_secs.max(0) as u64;
        for raw_root in [&settings.mega_temp_dir, &settings.torrent_temp_dir] {
            let base = std::fs::canonicalize(raw_root).unwrap_or_else(|_| PathBuf::from(raw_root));
            if !base.exists() {
                continue;
            }
            let entries = match std::fs::read_dir(&base) {
                Ok(entries) => entries,
                Err(err) => {
                    warn!(error = %err, "failed to scan temp directory");
                    continue;
                }
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if Uuid::parse_str(&name).is_err() {
                    continue;
                }
                if let Some(running) = self.inner.tokens.read().unwrap().get(&name)
                    && !running.token.is_cancelled()
                {
                    continue;
                }
                if let Ok(Some(record)) = self.inner.db.get_task(&name).await
                    && record.status_enum().is_active()
                {
                    continue;
                }
                let age = entry
                    .metadata()
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                    .map(|duration| duration.as_secs())
                    .unwrap_or(u64::MAX);
                if age < retention {
                    continue;
                }
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => {
                        info!(task_id = %name, "removed stale temporary directory");
                        if let Ok(Some(record)) = self.inner.db.get_task(&name).await
                            && record.temp_dir.is_some()
                        {
                            if let Some(progress) = self.inner.progress.get(&name) {
                                progress.clear_temp();
                            }
                            let _ = self.inner.db.clear_task_temp(&name).await;
                        }
                    }
                    Err(err) => {
                        warn!(task_id = %name, error = %err, "failed to remove stale temporary directory")
                    }
                }
            }
        }
    }

    async fn cleanup_orphan_multipart(&self) {
        let settings = self.inner.settings.read().await.clone();
        let tasks = match self.inner.db.list_tasks_with_pending_upload().await {
            Ok(tasks) => tasks,
            Err(err) => {
                warn!(error = %err, "could not scan tasks for orphan multipart uploads");
                return;
            }
        };
        for task in tasks {
            let Some(upload_id) = task.s3_upload_id.as_deref() else {
                continue;
            };
            let Ok(Some(config)) = self.inner.db.get_s3_config(&task.s3_config_id).await else {
                continue;
            };
            match self
                .inner
                .s3
                .abort(
                    &config,
                    &task.bucket,
                    task.s3_key.as_deref().unwrap_or_default(),
                    upload_id,
                    settings.max_retries as u32,
                )
                .await
            {
                Ok(()) => {
                    let _ = self.inner.db.update_task_upload(&task.id, None, None).await;
                }
                Err(err) => {
                    warn!(task_id = %task.id, error = %err, "could not abort orphan multipart upload")
                }
            }
        }
    }

    async fn resolve_s3_config(&self, requested: Option<&str>) -> Result<S3ConfigRecord, AppError> {
        match requested.map(str::trim).filter(|v| !v.is_empty()) {
            Some(id) => self
                .inner
                .db
                .get_s3_config(id)
                .await?
                .ok_or_else(|| AppError::bad_request("Selected S3 configuration was not found")),
            None => self.inner.db.get_default_s3_config().await?.ok_or_else(|| {
                AppError::bad_request("No S3 configuration exists. Add one in Settings first.")
            }),
        }
    }
}

fn normalize_input_key(input: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(input) = input.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let trailing = input.ends_with('/');
    let normalized = normalize_object_key(input).map_err(AppError::bad_request)?;
    Ok(Some(if trailing {
        format!("{normalized}/")
    } else {
        normalized
    }))
}

fn validate_bucket(bucket: &str) -> Result<(), AppError> {
    if bucket.is_empty() || bucket.len() > 255 {
        return Err(AppError::bad_request("Bucket name is required"));
    }
    if bucket
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\')
    {
        return Err(AppError::bad_request(
            "Bucket name contains invalid characters",
        ));
    }
    Ok(())
}

fn validate_headers(
    headers: &HashMap<String, String>,
) -> Result<HashMap<String, String>, AppError> {
    if headers.len() > 40 {
        return Err(AppError::bad_request("Too many custom headers"));
    }
    let mut out = HashMap::new();
    let mut total = 0usize;
    for (name, value) in headers {
        let lower = name.trim().to_ascii_lowercase();
        let header = HeaderName::from_bytes(lower.as_bytes())
            .map_err(|_| AppError::bad_request(format!("Invalid header name: {name}")))?;
        if matches!(
            header.as_str(),
            "host"
                | "content-length"
                | "transfer-encoding"
                | "connection"
                | "range"
                | "accept-encoding"
                | "upgrade"
                | "te"
                | "trailer"
        ) {
            return Err(AppError::bad_request(format!(
                "Header {name} is managed by the downloader and cannot be overridden"
            )));
        }
        if value.len() > 8192 {
            return Err(AppError::bad_request(format!("Header {name} is too long")));
        }
        HeaderValue::from_str(value)
            .map_err(|_| AppError::bad_request(format!("Invalid value for header {name}")))?;
        total += name.len() + value.len();
        out.insert(header.as_str().to_string(), value.clone());
    }
    if total > 32 * 1024 {
        return Err(AppError::bad_request("Custom headers are too large"));
    }
    Ok(out)
}

fn single_object_key(
    config: &S3ConfigRecord,
    record: &TaskRecord,
    filename: &str,
) -> Result<String, String> {
    let filename = sanitize_filename(filename);
    if let Some(raw) = record.object_key.as_deref() {
        if raw.ends_with('/') {
            let base = normalize_object_key(raw)?;
            return Ok(format!("{base}/{filename}"));
        }
        return normalize_object_key(raw);
    }
    let prefix = optional_prefix(&config.default_prefix)?;
    Ok(match prefix {
        Some(prefix) => format!("{prefix}/{filename}"),
        None => filename,
    })
}

fn mega_object_key(
    config: &S3ConfigRecord,
    record: &TaskRecord,
    kind: &str,
    file: &MegaFile,
) -> Result<String, String> {
    let relative = file.safe_relative_path.to_string_lossy().replace('\\', "/");
    if kind == "folder" {
        let prefix = match record.object_key.as_deref() {
            Some(raw) => Some(normalize_object_key(raw)?),
            None => optional_prefix(&config.default_prefix)?,
        };
        let key = match prefix {
            Some(prefix) => format!("{prefix}/{relative}"),
            None => relative,
        };
        return check_key_length(key);
    }
    if let Some(raw) = record.object_key.as_deref() {
        if raw.ends_with('/') {
            let base = normalize_object_key(raw)?;
            return check_key_length(format!("{base}/{relative}"));
        }
        return normalize_object_key(raw);
    }
    let prefix = optional_prefix(&config.default_prefix)?;
    Ok(match prefix {
        Some(prefix) => format!("{prefix}/{relative}"),
        None => relative,
    })
}

fn mega_folder_prefix(
    config: &S3ConfigRecord,
    record: &TaskRecord,
    files: &[MegaFile],
) -> Option<String> {
    if let Some(raw) = record.object_key.as_deref() {
        return normalize_object_key(raw).ok();
    }
    if let Ok(Some(prefix)) = optional_prefix(&config.default_prefix) {
        return Some(prefix);
    }
    files
        .first()
        .and_then(|file| file.safe_relative_path.components().next())
        .map(|component| component.as_os_str().to_string_lossy().to_string())
}

struct TorrentLocalFile {
    safe_relative_path: PathBuf,
    local_path: PathBuf,
    size: i64,
    content_type: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct SeedingPlan {
    target_ratio: f64,
    base_uploaded_bytes: u64,
    elapsed: Duration,
    limit: Duration,
}

fn torrent_ratio(uploaded: u64, downloaded: u64) -> f64 {
    if downloaded == 0 {
        0.0
    } else {
        uploaded as f64 / downloaded as f64
    }
}

fn seed_plan_for(
    target_ratio: f64,
    base_uploaded_bytes: u64,
    total_bytes: u64,
    elapsed: Duration,
    limit: Duration,
) -> Option<SeedingPlan> {
    if target_ratio <= 0.0
        || elapsed >= limit
        || torrent_ratio(base_uploaded_bytes, total_bytes) >= target_ratio
    {
        return None;
    }
    Some(SeedingPlan {
        target_ratio,
        base_uploaded_bytes,
        elapsed,
        limit,
    })
}

fn seed_elapsed_since(timestamp: &str) -> Duration {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .ok()
        .and_then(|started| {
            chrono::Utc::now()
                .signed_duration_since(started.with_timezone(&chrono::Utc))
                .to_std()
                .ok()
        })
        .unwrap_or_default()
}

fn torrent_safe_relative(raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err("Torrent file has an empty path".into());
    }
    let relative = Path::new(raw);
    let mut safe = PathBuf::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                let name = sanitize_filename(&part.to_string_lossy());
                if name.is_empty() || name == "." || name == ".." {
                    return Err("Could not sanitize torrent file name".into());
                }
                safe.push(name);
            }
            _ => return Err("Torrent download has an unsafe relative path".into()),
        }
    }
    if safe.as_os_str().is_empty() {
        return Err("Torrent file has an empty path".into());
    }
    Ok(safe)
}

async fn collect_torrent_files(
    task_dir: &Path,
    entries: &[TorrentFileRecord],
) -> Result<Vec<TorrentLocalFile>, String> {
    if entries.is_empty() {
        return Err("No torrent files selected".into());
    }
    let mut files = Vec::with_capacity(entries.len());
    let mut seen = HashSet::new();
    for entry in entries {
        let relative = PathBuf::from(&entry.path);
        let safe_relative = torrent_safe_relative(&entry.path)?;
        let local_path = task_dir.join(&relative);
        if !local_path.starts_with(task_dir) {
            return Err("Torrent file escaped its task directory".into());
        }
        let metadata = tokio::fs::symlink_metadata(&local_path)
            .await
            .map_err(|error| {
                format!(
                    "Downloaded torrent file {} is unavailable: {error}",
                    entry.path
                )
            })?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "Torrent download contains an unsupported symbolic link: {}",
                entry.path
            ));
        }
        if !metadata.is_file() {
            return Err(format!(
                "Torrent download entry is not a regular file: {}",
                entry.path
            ));
        }
        let size = metadata.len().min(i64::MAX as u64) as i64;
        if entry.size >= 0 && size != entry.size {
            return Err(format!(
                "Downloaded torrent file {} has size {} but expected {}",
                entry.path, size, entry.size
            ));
        }
        let key = safe_relative.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) {
            return Err("Two torrent files map to the same S3 object name".into());
        }
        let content_type = entry.content_type.clone().or_else(|| {
            mime_guess::from_path(&relative)
                .first_raw()
                .map(ToOwned::to_owned)
        });
        files.push(TorrentLocalFile {
            safe_relative_path: safe_relative,
            local_path,
            size,
            content_type,
        });
    }
    Ok(files)
}

fn torrent_object_key(
    config: &S3ConfigRecord,
    record: &TaskRecord,
    single: bool,
    file: &TorrentLocalFile,
) -> Result<String, String> {
    if single {
        let filename = file
            .safe_relative_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "download".into());
        return check_key_length(single_object_key(config, record, &filename)?);
    }
    let relative = file.safe_relative_path.to_string_lossy().replace('\\', "/");
    let prefix = match record.object_key.as_deref() {
        Some(raw) => Some(normalize_object_key(raw)?),
        None => optional_prefix(&config.default_prefix)?,
    };
    let key = match prefix {
        Some(prefix) => format!("{prefix}/{relative}"),
        None => relative,
    };
    check_key_length(key)
}

fn optional_prefix(raw: &str) -> Result<Option<String>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    Ok(Some(normalize_object_key(raw)?))
}

fn check_key_length(key: String) -> Result<String, String> {
    if key.len() > 1024 {
        Err("Generated object key is too long".into())
    } else {
        Ok(key)
    }
}

fn truncate_error(message: &str, max: usize) -> String {
    if message.chars().count() <= max {
        message.to_string()
    } else {
        format!("{}...", message.chars().take(max).collect::<String>())
    }
}

async fn stream_local_file(
    path: &Path,
    expected_size: i64,
    part_size: usize,
    tx: mpsc::Sender<StreamPart>,
    cancel: CancellationToken,
) -> Result<(), String> {
    let mut file = File::open(path)
        .await
        .map_err(|e| format!("cannot open downloaded file {}: {e}", path.display()))?;
    let mut part = BytesMut::with_capacity(part_size);
    let mut number = 1i32;
    let mut total = 0i64;
    loop {
        if cancel.is_cancelled() {
            return Err("Upload cancelled".into());
        }
        let read = tokio::select! {
            _ = cancel.cancelled() => return Err("Upload cancelled".into()),
            result = file.read_buf(&mut part) => result.map_err(|e| format!("file read failed: {e}"))?,
        };
        if read == 0 {
            break;
        }
        total += read as i64;
        while part.len() >= part_size {
            let data = part.split_to(part_size).freeze();
            send_file_part(&tx, number, data, &cancel).await?;
            number += 1;
        }
    }
    if !part.is_empty() {
        let data = part.split().freeze();
        send_file_part(&tx, number, data, &cancel).await?;
    }
    if total != expected_size {
        let message = format!(
            "Downloaded file size changed during upload: expected {expected_size}, read {total}"
        );
        let _ = tx
            .send(StreamPart::Failed {
                message: message.clone(),
            })
            .await;
        return Err(message);
    }
    let _ = tx.send(StreamPart::Finish { total_bytes: total }).await;
    Ok(())
}

async fn send_file_part(
    tx: &mpsc::Sender<StreamPart>,
    number: i32,
    data: bytes::Bytes,
    cancel: &CancellationToken,
) -> Result<(), String> {
    tokio::select! {
        _ = cancel.cancelled() => Err("Upload cancelled".into()),
        result = tx.send(StreamPart::Part { number, data }) => {
            result.map_err(|_| "Upload stream closed".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: i64 = 1024 * 1024;
    const GIB: i64 = 1024 * MIB;

    #[test]
    fn part_size_stays_configured_for_normal_files() {
        assert_eq!(effective_part_size(16 * MIB, None), 16 * MIB);
        assert_eq!(effective_part_size(16 * MIB, Some(50 * GIB)), 16 * MIB);
        assert_eq!(effective_part_size(16 * MIB, Some(0)), 16 * MIB);
        assert_eq!(effective_part_size(MIB, None), MIN_PART_BYTES);
    }

    #[test]
    fn part_size_grows_to_keep_s3_parts_bounded() {
        let total = 1024 * GIB;
        let part = effective_part_size(16 * MIB, Some(total));
        assert!(part > 16 * MIB);
        assert!(
            ceil_div(total, part) <= S3_MAX_PARTS,
            "1 TiB must stay below the S3 part-count limit"
        );
    }

    #[test]
    fn torrent_share_ratio_is_relative_to_downloaded_bytes() {
        assert!(torrent_ratio(0, 0).abs() < 1e-9);
        assert!((torrent_ratio(100, 200) - 0.5).abs() < 1e-9);
        assert!((torrent_ratio(300, 200) - 1.5).abs() < 1e-9);
        assert!(torrent_ratio(1, 0).is_finite());
    }

    #[test]
    fn seeding_plan_skips_completed_expired_or_disabled_seeding() {
        let limit = Duration::from_secs(60);
        assert!(
            seed_plan_for(0.0, 0, 200, Duration::ZERO, limit).is_none(),
            "share ratio target 0 disables seeding"
        );
        assert!(
            seed_plan_for(1.0, 200, 200, Duration::ZERO, limit).is_none(),
            "reached share ratio needs no further seeding"
        );
        assert!(
            seed_plan_for(1.0, 0, 200, limit, limit).is_none(),
            "expired seeding timeout must not resume"
        );
        let plan = seed_plan_for(1.0, 50, 200, Duration::from_secs(10), limit).unwrap();
        assert_eq!(plan.base_uploaded_bytes, 50);
        assert_eq!(plan.elapsed, Duration::from_secs(10));
        assert_eq!(plan.limit, limit);
        assert!((plan.target_ratio - 1.0).abs() < 1e-9);
    }

    #[test]
    fn seeding_elapsed_since_parses_timestamps() {
        let now = chrono::Utc::now();
        let timestamp = now.to_rfc3339();
        assert!(seed_elapsed_since(&timestamp) < Duration::from_secs(1));
        assert_eq!(seed_elapsed_since("not-a-timestamp"), Duration::ZERO);
    }

    #[test]
    fn torrent_paths_are_sanitized_before_storage_mapping() {
        assert_eq!(
            torrent_safe_relative("folder/file.bin").unwrap(),
            PathBuf::from("folder").join("file.bin")
        );
        assert!(torrent_safe_relative("../escape.bin").is_err());
        assert!(torrent_safe_relative("/absolute.bin").is_err());
        assert!(torrent_safe_relative("").is_err());
    }

    #[test]
    fn default_budget_fits_the_256_mib_container() {
        let settings = AppSettings::default();
        let budget = TransferBudget::new(&settings, Some(256 * MIB));
        assert_eq!(budget.total_tasks, 3);
        assert_eq!((budget.pending_parts, budget.upload_concurrency), (1, 1));
        // The default configuration has 4 task slots (2 HTTP + 1 MEGA + 1
        // torrent), so the 256 MiB memory budget clamps the total to 3.
        assert!(budget.limited);

        let largest = settings.max_file_bytes.max(settings.mega_max_task_bytes);
        let part = effective_part_size(settings.part_size_bytes, Some(largest));
        let per_task = (budget.pending_parts + budget.upload_concurrency + 1) as i64 * part
            + TASK_OVERHEAD_BYTES;
        let buffers = per_task * budget.total_tasks as i64;
        assert!(
            buffers + MEMORY_RESERVE_BYTES <= 256 * MIB,
            "transfer buffers ({buffers} B) plus reserve must fit 256 MiB"
        );
    }

    #[test]
    fn a_64_mib_part_serializes_transfers_in_a_256_mib_container() {
        let settings = AppSettings {
            part_size_bytes: 64 * MIB,
            ..Default::default()
        };
        let budget = TransferBudget::new(&settings, Some(256 * MIB));
        assert_eq!(budget.total_tasks, 1);
        assert_eq!((budget.pending_parts, budget.upload_concurrency), (1, 1));
        assert!(budget.limited);
    }

    #[test]
    fn without_a_memory_limit_the_configured_concurrency_is_used() {
        let settings = AppSettings::default();
        let budget = TransferBudget::new(&settings, None);
        assert_eq!(budget.total_tasks, 4);
        assert_eq!((budget.pending_parts, budget.upload_concurrency), (1, 1));
        assert!(!budget.limited);
    }
}
