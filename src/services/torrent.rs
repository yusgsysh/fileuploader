use std::{
    collections::HashSet,
    net::SocketAddr,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerMode,
    ListenerOptions, ManagedTorrent, Session, SessionOptions, TorrentStatsState,
    api::TorrentIdOrHash, limits::LimitsConfig,
};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::{models::AppSettings, support::config::create_private_dir};

#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    #[error("BitTorrent operation cancelled")]
    Cancelled,
    #[error("BitTorrent session failed: {0}")]
    Session(String),
    #[error("BitTorrent metadata resolution timed out")]
    MetadataTimeout,
    #[error("Failed to add torrent: {0}")]
    Add(String),
    #[error("BitTorrent filesystem error: {0}")]
    Io(String),
}

impl TorrentError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

#[derive(Debug, Clone)]
pub struct TorrentFileMeta {
    pub path: String,
    pub size: i64,
}

#[derive(Debug, Clone)]
pub struct TorrentSnapshot {
    pub state: String,
    pub progress_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub download_speed_bps: f64,
    pub upload_speed_bps: f64,
    pub peers: u32,
    pub seeders: u32,
    pub finished: bool,
    pub paused: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub enum TorrentSource<'a> {
    Magnet(&'a str),
    Bytes(&'a [u8]),
}

pub fn validate_torrent_bytes(bytes: &[u8]) -> Result<(), TorrentError> {
    if bytes.is_empty() {
        return Err(TorrentError::Add("torrent file is empty".into()));
    }
    librqbit::torrent_from_bytes(bytes)
        .map(|_| ())
        .map_err(|error| TorrentError::Add(format!("invalid .torrent file: {error:#}")))
}

#[derive(Clone)]
pub struct TorrentHandle {
    inner: Arc<ManagedTorrent>,
}

impl TorrentHandle {
    fn new(inner: Arc<ManagedTorrent>) -> Self {
        Self { inner }
    }

    pub fn id(&self) -> i64 {
        self.inner.id() as i64
    }

    pub fn info_hash(&self) -> String {
        self.inner.info_hash().as_string()
    }

    pub fn name(&self) -> Option<String> {
        self.inner.name()
    }

    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }

    pub fn torrent_bytes(&self) -> Option<Vec<u8>> {
        self.inner
            .with_metadata(|metadata| metadata.torrent_bytes.to_vec())
            .ok()
    }

    pub fn files(&self) -> Result<Vec<TorrentFileMeta>, TorrentError> {
        self.inner
            .with_metadata(|metadata| {
                metadata
                    .file_infos
                    .iter()
                    .map(|file| TorrentFileMeta {
                        path: file.relative_filename.to_string_lossy().to_string(),
                        size: file.len.min(i64::MAX as u64) as i64,
                    })
                    .collect()
            })
            .map_err(|error| TorrentError::Add(format!("{error:#}")))
    }

    pub fn snapshot(&self) -> TorrentSnapshot {
        let stats = self.inner.stats();
        let (state, error) = match &stats.state {
            TorrentStatsState::Initializing { .. } => ("initializing".to_string(), None),
            TorrentStatsState::Live if stats.finished => ("completed".to_string(), None),
            TorrentStatsState::Live => ("downloading".to_string(), None),
            TorrentStatsState::Paused => ("paused".to_string(), None),
            TorrentStatsState::Error => ("error".to_string(), stats.error.clone()),
        };
        let paused = match &stats.state {
            TorrentStatsState::Paused => true,
            TorrentStatsState::Initializing { paused } => *paused,
            TorrentStatsState::Live => false,
            TorrentStatsState::Error => false,
        } || self.inner.is_paused();
        let (peers, seeders, download_speed_bps, upload_speed_bps) = match stats.live.as_ref() {
            Some(live) => (
                live.snapshot.peer_stats.live,
                live.snapshot.peer_stats.live_seeders,
                live.download_speed.as_bytes() as f64,
                live.upload_speed.as_bytes() as f64,
            ),
            None => (0, 0, 0.0, 0.0),
        };
        TorrentSnapshot {
            state,
            progress_bytes: stats.progress_bytes,
            uploaded_bytes: stats.uploaded_bytes,
            total_bytes: stats.total_bytes,
            download_speed_bps,
            upload_speed_bps,
            peers,
            seeders,
            finished: stats.finished,
            paused,
            error,
        }
    }
}

#[derive(Clone, Default)]
pub struct TorrentService {
    inner: Arc<TorrentInner>,
}

#[derive(Default)]
struct TorrentInner {
    session: RwLock<Option<Arc<Session>>>,
    init: Mutex<()>,
}

impl TorrentService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn task_dir(&self, settings: &AppSettings, task_id: &str) -> Result<PathBuf, TorrentError> {
        if !task_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(TorrentError::Io("invalid task id".into()));
        }
        let base = PathBuf::from(&settings.torrent_temp_dir);
        create_private_dir(&base).map_err(|error| TorrentError::Io(error.to_string()))?;
        Ok(base.join(task_id))
    }

    async fn current_session(&self) -> Option<Arc<Session>> {
        self.inner.session.read().await.as_ref().cloned()
    }

    async fn ensure_session(&self, settings: &AppSettings) -> Result<Arc<Session>, TorrentError> {
        if let Some(session) = self.current_session().await {
            return Ok(session);
        }
        let _guard = self.inner.init.lock().await;
        if let Some(session) = self.current_session().await {
            return Ok(session);
        }
        let output = PathBuf::from(&settings.torrent_temp_dir);
        create_private_dir(&output).map_err(|error| TorrentError::Io(error.to_string()))?;
        let listen_port = settings.torrent_listen_port.clamp(0, 65535) as u16;
        let dht_port = settings.torrent_dht_port.clamp(0, 65535) as u16;
        let listen_addr: SocketAddr = ([0, 0, 0, 0], listen_port).into();
        let options = SessionOptions {
            dht: Some(DhtSessionConfig {
                bootstrap_addrs: None,
                port: (dht_port > 0).then_some(dht_port),
                persistence: None,
            }),
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr,
                announce_port: (listen_port > 0).then_some(listen_port),
                ipv4_only: true,
                ..Default::default()
            }),
            ratelimits: limits_config(settings),
            peer_limit: peer_limit(settings),
            concurrent_init_limit: Some(settings.torrent_max_tasks.max(1) as usize),
            runtime_worker_threads: Some(2),
            ipv4_only: true,
            ..Default::default()
        };
        let session = Session::new_with_opts(output, options)
            .await
            .map_err(|error| TorrentError::Session(format!("{error:#}")))?;
        info!(
            listen = ?session.listen_addr(),
            "BitTorrent session started"
        );
        *self.inner.session.write().await = Some(session.clone());
        Ok(session)
    }

    pub async fn apply_settings(&self, settings: &AppSettings) {
        if let Some(session) = self.current_session().await {
            session
                .ratelimits
                .set_download_bps(nonzero_u32(settings.torrent_download_bps));
            session
                .ratelimits
                .set_upload_bps(nonzero_u32(settings.torrent_upload_bps));
        }
    }

    pub async fn shutdown(&self) {
        let session = self.inner.session.write().await.take();
        if let Some(session) = session {
            session.stop().await;
            info!("BitTorrent session stopped");
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add(
        &self,
        settings: &AppSettings,
        source: TorrentSource<'_>,
        output_dir: &Path,
        only_files: Option<Vec<usize>>,
        paused: bool,
        cancel: &CancellationToken,
    ) -> Result<TorrentHandle, TorrentError> {
        let session = self.ensure_session(settings).await?;
        let options = AddTorrentOptions {
            paused: false,
            only_files,
            overwrite: true,
            output_folder: Some(output_dir.to_string_lossy().into_owned()),
            ratelimits: limits_config(settings),
            peer_limit: peer_limit(settings),
            force_tracker_interval: (settings.torrent_tracker_interval_secs > 0)
                .then(|| Duration::from_secs(settings.torrent_tracker_interval_secs as u64)),
            ..Default::default()
        };
        let timeout_secs = settings.torrent_metadata_timeout_secs.max(30) as u64;
        let add = match source {
            TorrentSource::Magnet(magnet) => {
                session.add_torrent(AddTorrent::from_url(magnet.to_owned()), Some(options))
            }
            TorrentSource::Bytes(bytes) => {
                session.add_torrent(AddTorrent::from_bytes(bytes.to_vec()), Some(options))
            }
        };
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(TorrentError::Cancelled),
            result = tokio::time::timeout(Duration::from_secs(timeout_secs), add) => {
                match result {
                    Ok(result) => result.map_err(|error| TorrentError::Add(format!("{error:#}")))?,
                    Err(_) => return Err(TorrentError::MetadataTimeout),
                }
            }
        };
        let handle = match response {
            AddTorrentResponse::Added(_, handle)
            | AddTorrentResponse::AlreadyManaged(_, handle) => handle,
            AddTorrentResponse::ListOnly(_) => {
                return Err(TorrentError::Add(
                    "torrent metadata was listed but not added".into(),
                ));
            }
        };
        if paused
            && !handle.is_paused()
            && let Err(error) = session.pause(&handle).await
        {
            warn!(error = %error, "failed to pause newly added torrent");
        }
        Ok(TorrentHandle::new(handle))
    }

    pub async fn pause(&self, torrent_id: i64) -> Result<bool, TorrentError> {
        let Some(session) = self.current_session().await else {
            return Ok(false);
        };
        let Some(handle) = session.get(TorrentIdOrHash::Id(torrent_id.max(0) as usize)) else {
            return Ok(false);
        };
        if handle.is_paused() {
            return Ok(true);
        }
        session
            .pause(&handle)
            .await
            .map_err(|error| TorrentError::Session(format!("{error:#}")))?;
        Ok(true)
    }

    pub async fn resume(&self, torrent_id: i64) -> Result<bool, TorrentError> {
        let Some(session) = self.current_session().await else {
            return Ok(false);
        };
        let Some(handle) = session.get(TorrentIdOrHash::Id(torrent_id.max(0) as usize)) else {
            return Ok(false);
        };
        if !handle.is_paused() {
            return Ok(true);
        }
        session
            .unpause(&handle)
            .await
            .map_err(|error| TorrentError::Session(format!("{error:#}")))?;
        Ok(true)
    }

    pub async fn update_only_files(
        &self,
        torrent_id: i64,
        indices: &HashSet<usize>,
    ) -> Result<bool, TorrentError> {
        let Some(session) = self.current_session().await else {
            return Ok(false);
        };
        let Some(handle) = session.get(TorrentIdOrHash::Id(torrent_id.max(0) as usize)) else {
            return Ok(false);
        };
        let _ =
            tokio::time::timeout(Duration::from_secs(30), handle.wait_until_initialized()).await;
        session
            .update_only_files(&handle, indices)
            .await
            .map_err(|error| TorrentError::Session(format!("{error:#}")))?;
        Ok(true)
    }

    pub async fn remove(&self, torrent_id: i64, delete_files: bool) -> Result<bool, TorrentError> {
        let Some(session) = self.current_session().await else {
            return Ok(false);
        };
        let idx = TorrentIdOrHash::Id(torrent_id.max(0) as usize);
        if session.get(idx).is_none() {
            return Ok(false);
        }
        session
            .delete(idx, delete_files)
            .await
            .map_err(|error| TorrentError::Session(format!("{error:#}")))?;
        Ok(true)
    }
}

fn nonzero_u32(value: i64) -> Option<NonZeroU32> {
    u32::try_from(value).ok().and_then(NonZeroU32::new)
}

fn limits_config(settings: &AppSettings) -> LimitsConfig {
    LimitsConfig {
        upload_bps: nonzero_u32(settings.torrent_upload_bps),
        download_bps: nonzero_u32(settings.torrent_download_bps),
    }
}

fn peer_limit(settings: &AppSettings) -> Option<usize> {
    (settings.torrent_peer_limit > 0).then_some(settings.torrent_peer_limit as usize)
}

pub async fn cleanup_task_dir(task_dir: &Path) -> Result<(), String> {
    match tokio::fs::remove_dir_all(task_dir).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonzero_limits_accept_only_positive_u32() {
        assert!(nonzero_u32(0).is_none());
        assert!(nonzero_u32(-1).is_none());
        assert_eq!(nonzero_u32(1024).map(NonZeroU32::get), Some(1024));
        assert!(nonzero_u32(u32::MAX as i64 + 1).is_none());
    }

    #[tokio::test]
    async fn task_directories_are_private_and_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let settings = AppSettings {
            torrent_temp_dir: dir.path().join("torrents").to_string_lossy().to_string(),
            ..Default::default()
        };
        let service = TorrentService::new();
        let task_dir = service.task_dir(&settings, "task-1").unwrap();
        assert!(task_dir.ends_with("task-1"));
        assert!(task_dir.parent().unwrap().is_dir());
        assert!(service.task_dir(&settings, "../escape").is_err());
    }
}
