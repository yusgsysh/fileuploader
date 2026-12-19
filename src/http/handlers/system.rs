use std::path::Path;

use laravel::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::{
    db::Store,
    models::{MegaStatus, MegaTestResult, RuntimeSummary, SystemStatus},
    services::{
        mega::{self, MegaService},
        settings::SettingsState,
        task_manager::TaskManager,
    },
};

#[derive(Debug, Default, Deserialize)]
pub struct OptionalMegaTest {
    #[serde(default)]
    pub url: Option<String>,
}

pub async fn status(
    store: Inject<Store>,
    settings: Inject<SettingsState>,
    manager: Inject<TaskManager>,
    mega_service: Inject<MegaService>,
) -> laravel::Result<Json<SystemStatus>> {
    let settings = settings.snapshot().await;
    let counts = store.task_counts().await?;
    let database_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&store.pool)
        .await
        .is_ok();
    let mega_status = mega_service.status(&settings).await;
    // Walking a large per-task temp tree costs many stat calls. Keep it off
    // the async workers so status polls cannot stall request handling.
    let mega_temp_dir = settings.mega_temp_dir.clone();
    let torrent_temp_dir = settings.torrent_temp_dir.clone();
    let ((mega_temp_bytes, mega_temp_dirs), (torrent_temp_bytes, torrent_temp_dirs)) =
        tokio::task::spawn_blocking(move || {
            (
                mega::temp_usage(Path::new(&mega_temp_dir)),
                mega::temp_usage(Path::new(&torrent_temp_dir)),
            )
        })
        .await
        .unwrap_or(((0, 0), (0, 0)));

    Ok(Json(SystemStatus {
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_secs: manager.started_at().elapsed().as_secs(),
        database_ok,
        queued_tasks: counts.pending.max(0) as usize,
        active_tasks: manager.active_count(),
        tasks: counts,
        mega_temp_bytes,
        mega_temp_dirs,
        torrent_temp_bytes,
        torrent_temp_dirs,
        settings: RuntimeSummary {
            max_http_tasks: settings.max_http_tasks,
            max_mega_tasks: settings.max_mega_tasks,
            torrent_max_tasks: settings.torrent_max_tasks,
            upload_concurrency: settings.upload_concurrency,
            part_size_bytes: settings.part_size_bytes,
            http_buffer_bytes: settings.http_buffer_bytes,
            max_pending_parts: settings.max_pending_parts,
        },
        mega: mega_status,
    }))
}

pub async fn mega_status(
    settings: Inject<SettingsState>,
    mega_service: Inject<MegaService>,
) -> laravel::Result<Json<MegaStatus>> {
    let settings = settings.snapshot().await;

    Ok(Json(mega_service.status(&settings).await))
}

pub async fn mega_test(
    settings: Inject<SettingsState>,
    mega_service: Inject<MegaService>,
    request: Request,
) -> laravel::Result<Json<MegaTestResult>> {
    let settings = settings.snapshot().await;
    // The body is optional, but a non-empty malformed body should not be
    // silently treated as an empty test.
    let has_body = request
        .content()
        .map(|body| !body.as_ref().is_empty())
        .unwrap_or(false);
    let payload = if has_body {
        crate::http::json::<OptionalMegaTest>(&request)?
    } else {
        OptionalMegaTest::default()
    };

    Ok(Json(
        mega_service.test(&settings, payload.url.as_deref()).await,
    ))
}

pub async fn healthz(store: Inject<Store>) -> (StatusCode, Json<serde_json::Value>) {
    match sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&store.pool)
        .await
    {
        Ok(_) => (StatusCode::OK, Json(json!({ "status": "ok" }))),
        Err(error) => {
            tracing::warn!(%error, "health check database query failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "error", "detail": "database unavailable" })),
            )
        }
    }
}

pub async fn version() -> Json<serde_json::Value> {
    Json(json!({
        "name": "fileuploader",
        "version": env!("CARGO_PKG_VERSION"),
        "framework": "laravel-rust",
        "laravel": laravel::VERSION,
    }))
}
