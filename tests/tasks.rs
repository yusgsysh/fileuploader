use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

async fn authenticated(app: &Application) -> TestResponse {
    app.post("/api/auth/setup")
        .json(json!({ "username": "admin", "password": "supersecret" }))
        .await
}

fn s3_config(secret: bool) -> serde_json::Value {
    let mut value = json!({
        "name": "Test S3",
        "endpoint": "http://127.0.0.1:9",
        "region": "us-east-1",
        "access_key": "test-access-key",
        "bucket": "downloads",
        "default_prefix": "",
        "path_style": true,
        "use_tls": false,
        "metadata": {},
    });
    if secret {
        value["secret_key"] = json!("test-secret-key");
    }
    value
}

#[laravel::test]
async fn anonymous_requests_are_rejected(app: Application) {
    app.get("/api/tasks").await.assert_unauthorized();
    app.get("/api/tasks/example/download")
        .await
        .assert_unauthorized();
    app.post("/api/tasks")
        .json(json!({ "url": "https://example.com/file.bin" }))
        .await
        .assert_unauthorized();
    app.get("/api/s3/configs").await.assert_unauthorized();
    app.put("/api/settings")
        .json(json!({}))
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn tasks_require_a_valid_public_url(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    for url in [
        "not a url",
        "ftp://example.com/file.bin",
        "http://127.0.0.1:9/file.bin",
        "http://localhost/file.bin",
        "http://169.254.169.254/latest/meta-data",
        "http://10.0.0.5/file.bin",
    ] {
        app.post("/api/tasks")
            .with_cookies_from(&session)
            .json(json!({ "url": url }))
            .await
            .assert_bad_request();
    }

    app.post("/api/tasks")
        .with_cookies_from(&session)
        .json(json!({ "url": "https://mega.nz/file/not-a-valid-link" }))
        .await
        .assert_bad_request();
}

#[laravel::test]
async fn task_creation_requires_an_s3_configuration(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    app.post("/api/tasks")
        .with_cookies_from(&session)
        .json(json!({
            "url": "https://example.com/file.bin",
            "source_type": "http",
        }))
        .await
        .assert_bad_request();
}

#[laravel::test]
async fn s3_configurations_are_validated_and_never_reveal_the_secret(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    app.post("/api/s3/configs")
        .with_cookies_from(&session)
        .json(s3_config(false))
        .await
        .assert_bad_request();

    let mut tls_with_http = s3_config(true);
    tls_with_http["use_tls"] = json!(true);
    app.post("/api/s3/configs")
        .with_cookies_from(&session)
        .json(tls_with_http)
        .await
        .assert_bad_request();

    let mut bad_bucket = s3_config(true);
    bad_bucket["bucket"] = json!("bad/bucket");
    app.post("/api/s3/configs")
        .with_cookies_from(&session)
        .json(bad_bucket)
        .await
        .assert_bad_request();

    for public_base_url in [
        "ftp://cdn.example.com",
        "https://cdn.example.com/file?token=1",
        "not a url",
    ] {
        let mut bad_public_url = s3_config(true);
        bad_public_url["public_base_url"] = json!(public_base_url);
        app.post("/api/s3/configs")
            .with_cookies_from(&session)
            .json(bad_public_url)
            .await
            .assert_bad_request();
    }

    let mut valid = s3_config(true);
    valid["public_base_url"] = json!("https://cdn.example.com/downloads/");
    let created = app
        .post("/api/s3/configs")
        .with_cookies_from(&session)
        .json(valid)
        .await;
    created
        .assert_created()
        .assert_json_path("secret_set", true)
        .assert_json_path("public_base_url", "https://cdn.example.com/downloads")
        .assert_json_missing_path("secret_key");

    app.get("/api/s3/configs")
        .with_cookies_from(&session)
        .await
        .assert_ok()
        .assert_json_missing_path("0.secret_key");
}

#[laravel::test]
async fn settings_are_validated_and_persisted(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    let current = app.get("/api/settings").with_cookies_from(&session).await;
    current.assert_ok();
    let mut settings = current.json();

    settings["part_size_bytes"] = json!(1024);
    app.put("/api/settings")
        .with_cookies_from(&session)
        .json(settings)
        .await
        .assert_bad_request();

    let mut settings = current.json();
    settings["part_size_bytes"] = json!(10 * 1024 * 1024);
    settings["upload_concurrency"] = json!(4);
    app.put("/api/settings")
        .with_cookies_from(&session)
        .json(settings)
        .await
        .assert_ok()
        .assert_json_path("part_size_bytes", 10 * 1024 * 1024)
        .assert_json_path("upload_concurrency", 4);
}

#[laravel::test]
async fn missing_tasks_are_not_found(app: Application) {
    let session = authenticated(&app).await;
    session.assert_ok();

    app.get("/api/tasks/does-not-exist")
        .with_cookies_from(&session)
        .await
        .assert_not_found()
        .assert_json_path("error.code", "not_found");
}

#[laravel::test]
async fn api_errors_use_the_stable_error_envelope(app: Application) {
    app.get("/api/not-a-real-endpoint")
        .await
        .assert_not_found()
        .assert_json_path("error.code", "not_found")
        .assert_json_path("error.message", "API endpoint not found");
}
