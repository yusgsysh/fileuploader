use app::db::Store;
use app::models::{TaskRecord, TorrentFileRecord, TorrentTaskRecord};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

async fn authenticated(app: &Application) -> TestResponse {
    app.post("/api/auth/setup")
        .json(json!({ "username": "admin", "password": "supersecret" }))
        .await
}

#[laravel::test]
async fn torrent_routes_require_authentication(app: Application) {
    app.get("/api/torrents").await.assert_unauthorized();
    app.post("/api/torrents")
        .json(json!({ "url": "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862" }))
        .await
        .assert_unauthorized();
    app.get("/api/torrents/example").await.assert_unauthorized();
    app.post("/api/torrents/example/pause")
        .await
        .assert_unauthorized();
    app.post("/api/torrents/example/resume")
        .await
        .assert_unauthorized();
    app.post("/api/torrents/example/cancel")
        .await
        .assert_unauthorized();
    app.delete("/api/torrents/example")
        .await
        .assert_unauthorized();
    app.get("/api/torrents/example/files")
        .await
        .assert_unauthorized();
    app.put("/api/torrents/example/files")
        .json(json!({ "files": [0] }))
        .await
        .assert_unauthorized();
    app.post("/api/torrents/upload")
        .attach(
            "torrent",
            laravel::http::client::Attachment::from_data(&b"invalid"[..], "sample.torrent"),
        )
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn torrent_upload_validates_file_bytes(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    app.post("/api/torrents/upload")
        .with_cookies_from(&session)
        .attach(
            "torrent",
            laravel::http::client::Attachment::from_data(&b"not a torrent"[..], "sample.torrent"),
        )
        .form([("s3_config_id", "default")])
        .await
        .assert_bad_request()
        .assert_json_path("error.code", "bad_request");
}

#[laravel::test]
async fn torrent_creation_validates_magnets_before_touching_storage(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    for url in [
        "not a magnet",
        "https://example.com/file.torrent",
        "magnet:?dn=file",
        "magnet:?xt=urn:btih:not-a-valid-hash",
    ] {
        app.post("/api/torrents")
            .with_cookies_from(&session)
            .json(json!({ "url": url }))
            .await
            .assert_bad_request();
    }

    let magnet = "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862";
    app.post("/api/torrents")
        .with_cookies_from(&session)
        .json(json!({ "url": magnet }))
        .await
        .assert_bad_request()
        .assert_json_path(
            "error.message",
            "No S3 configuration exists. Add one in Settings first.",
        );

    app.get("/api/torrents")
        .with_cookies_from(&session)
        .await
        .assert_ok()
        .assert_json(json!([]));
}

#[laravel::test]
async fn missing_torrent_tasks_return_the_standard_not_found_envelope(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    app.get("/api/torrents/does-not-exist")
        .with_cookies_from(&session)
        .await
        .assert_not_found()
        .assert_json_path("error.code", "not_found");
    app.get("/api/torrents/does-not-exist/files")
        .with_cookies_from(&session)
        .await
        .assert_not_found()
        .assert_json_path("error.message", "Task not found");
}

fn sample_task(id: &str, status: &str) -> TaskRecord {
    TaskRecord {
        id: id.into(),
        url: "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862".into(),
        source_type: "torrent".into(),
        resolved_source: Some("torrent".into()),
        s3_config_id: "default".into(),
        bucket: "downloads".into(),
        object_key: None,
        filename: None,
        resolved_filename: None,
        content_type: None,
        total_bytes: None,
        downloaded_bytes: 0,
        uploaded_bytes: 0,
        status: status.into(),
        stage: if status == "running" {
            "downloading"
        } else {
            "pending"
        }
        .into(),
        error: None,
        s3_upload_id: None,
        s3_key: None,
        temp_dir: None,
        temp_complete: false,
        user_agent: None,
        referer: None,
        cookie: None,
        headers_json: "{}".into(),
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

#[tokio::test]
async fn torrent_tasks_files_and_selection_persist_and_can_be_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("torrent-recovery.sqlite");
    let url = format!("sqlite://{}?mode=rwc", db_path.display());
    let store = Store::connect(&url).await.unwrap();
    let id = "11111111-1111-4111-8111-111111111111";
    let task = sample_task(id, "running");
    store.insert_task(&task).await.unwrap();
    let torrent = TorrentTaskRecord {
        task_id: id.into(),
        info_hash: None,
        torrent_name: None,
        torrent_id: None,
        paused: false,
        metadata_resolved: false,
        total_bytes: 0,
        selected_bytes: 0,
        requested_files_json: Some("[1]".into()),
        torrent_data: Some(b"torrent-bytes".to_vec()),
        seed_uploaded_bytes: 0,
        seed_started_at: None,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    };
    store.insert_torrent_task(&torrent).await.unwrap();
    store
        .update_torrent_metadata(
            id,
            "cab507494d02ebb1178b38f2e9d7be299c86b862",
            Some("sample"),
            7,
            300,
            200,
        )
        .await
        .unwrap();
    let files = vec![
        TorrentFileRecord {
            task_id: id.into(),
            file_index: 0,
            path: "a.bin".into(),
            size: 100,
            content_type: Some("application/octet-stream".into()),
            selected: false,
        },
        TorrentFileRecord {
            task_id: id.into(),
            file_index: 1,
            path: "b.bin".into(),
            size: 200,
            content_type: Some("application/octet-stream".into()),
            selected: true,
        },
    ];
    store.upsert_torrent_files(&files).await.unwrap();
    assert_eq!(
        store.set_torrent_file_selection(id, &[0]).await.unwrap(),
        100
    );
    store.update_torrent_paused(id, true).await.unwrap();

    // Simulate a restart: active tasks are marked failed, then torrent tasks
    // are reset for recovery and the SQLite rows survive a fresh connection.
    assert_eq!(store.mark_interrupted_tasks().await.unwrap(), 1);
    let interrupted = store.get_task(id).await.unwrap().unwrap();
    assert_eq!(interrupted.status, "failed");
    store
        .reset_task_for_retry(
            id,
            interrupted.resolved_source.as_deref(),
            &interrupted.s3_config_id,
            &interrupted.bucket,
            interrupted.object_key.as_deref(),
        )
        .await
        .unwrap();
    store.pool.close().await;
    drop(store);

    let reopened = Store::connect(&url).await.unwrap();
    let task = reopened.get_task(id).await.unwrap().unwrap();
    assert_eq!(task.status, "pending");
    assert_eq!(task.attempt, 2);
    let torrent = reopened.get_torrent_task(id).await.unwrap().unwrap();
    assert_eq!(torrent.torrent_id, Some(7));
    assert!(torrent.metadata_resolved);
    assert!(torrent.paused);
    assert_eq!(torrent.torrent_data.as_deref(), Some(&b"torrent-bytes"[..]));
    assert_eq!(torrent.selected_bytes, 100);
    let files = reopened.list_torrent_files(id).await.unwrap();
    assert_eq!(files.len(), 2);
    let selected = files
        .iter()
        .filter(|file| file.selected)
        .map(|file| file.file_index)
        .collect::<Vec<_>>();
    assert_eq!(selected, vec![0]);
    let listed = reopened.list_torrent_tasks(10).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
}

#[tokio::test]
async fn torrent_seeding_recovery_keeps_upload_state_and_seed_progress() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("torrent-seeding-recovery.sqlite");
    let url = format!("sqlite://{}?mode=rwc", db_path.display());
    let store = Store::connect(&url).await.unwrap();
    let id = "22222222-2222-4222-8222-222222222222";
    let mut task = sample_task(id, "running");
    task.stage = "seeding".into();
    task.uploaded_bytes = 200;
    task.s3_key = Some("downloads/sample.bin".into());
    store.insert_task(&task).await.unwrap();
    let torrent = TorrentTaskRecord {
        task_id: id.into(),
        info_hash: Some("cab507494d02ebb1178b38f2e9d7be299c86b862".into()),
        torrent_name: Some("sample".into()),
        torrent_id: Some(7),
        paused: false,
        metadata_resolved: true,
        total_bytes: 200,
        selected_bytes: 200,
        requested_files_json: None,
        torrent_data: Some(b"torrent-bytes".to_vec()),
        seed_uploaded_bytes: 0,
        seed_started_at: None,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    };
    store.insert_torrent_task(&torrent).await.unwrap();
    store
        .ensure_torrent_seed_started(id, "2026-01-01T00:00:00.000Z")
        .await
        .unwrap();
    store.update_torrent_seed_uploaded(id, 75).await.unwrap();

    // Simulate a restart while the task is seeding below its share ratio target.
    assert_eq!(store.mark_interrupted_tasks().await.unwrap(), 1);
    let interrupted = store.get_task(id).await.unwrap().unwrap();
    store
        .reset_task_for_seeding_recovery(
            id,
            interrupted.resolved_source.as_deref(),
            &interrupted.s3_config_id,
            &interrupted.bucket,
            interrupted.object_key.as_deref(),
        )
        .await
        .unwrap();
    store.pool.close().await;
    drop(store);

    let reopened = Store::connect(&url).await.unwrap();
    let task = reopened.get_task(id).await.unwrap().unwrap();
    assert_eq!(task.status, "pending");
    assert_eq!(task.stage, "seeding");
    assert_eq!(task.attempt, 2);
    assert_eq!(task.uploaded_bytes, 200);
    assert_eq!(task.s3_key.as_deref(), Some("downloads/sample.bin"));
    let torrent = reopened.get_torrent_task(id).await.unwrap().unwrap();
    assert_eq!(torrent.seed_uploaded_bytes, 75);
    assert_eq!(
        torrent.seed_started_at.as_deref(),
        Some("2026-01-01T00:00:00.000Z")
    );

    reopened.reset_torrent_seeding_state(id).await.unwrap();
    let reset = reopened.get_torrent_task(id).await.unwrap().unwrap();
    assert_eq!(reset.seed_uploaded_bytes, 0);
    assert!(reset.seed_started_at.is_none());
}
