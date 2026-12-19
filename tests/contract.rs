//! Executable contracts for the prose in `README.md`, `AGENTS.md`, and `docs/`.
//!
//! These tests replace claims that used to be maintained by hand: the public
//! route list, environment variables, error codes, SSE event names, settings
//! ranges, source paths, header policy, and the rule that the S3 SDK stays in
//! its adapter. When one fails, fix the code or the document; do not delete the
//! test to silence it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use app::models::AppSettings;
use laravel::testing::prelude::*;

fn repo_file(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::read_to_string(root.join(path)).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn rust_sources() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect()
}

/// Routes declared in the routers, with the Laravel mount prefix applied.
fn source_routes() -> BTreeSet<String> {
    let mut routes = BTreeSet::new();
    for (file, prefix) in [
        ("src/routes/web.rs", ""),
        ("src/routes/api.rs", "/api"),
        ("src/routes/health.rs", ""),
    ] {
        for line in repo_file(file).lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("route.") else {
                continue;
            };
            let Some((method, arguments)) = rest.split_once('(') else {
                continue;
            };
            if !matches!(method, "get" | "post" | "put" | "delete" | "patch") {
                continue;
            }
            let Some(path) = arguments.trim_start().strip_prefix('"') else {
                continue;
            };
            let Some(end) = path.find('"') else {
                continue;
            };
            let path = &path[..end];
            if path.contains("{*") {
                continue;
            }
            routes.insert(format!("{} {prefix}{path}", method.to_uppercase()));
        }
    }
    // Laravel's built-in liveness route.
    routes.insert("GET /up".to_string());
    routes
}

/// Markdown table in `docs/API.md`: `| \`GET\` | \`/path\` | ... |`.
fn documented_routes() -> BTreeSet<String> {
    let mut routes = BTreeSet::new();
    for line in repo_file("docs/API.md").lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 4 {
            continue;
        }
        let method = cells[1].trim_matches('`');
        let path = cells[2].trim_matches('`');
        let path = path.split('?').next().unwrap_or(path);
        if matches!(method, "GET" | "POST" | "PUT" | "DELETE" | "PATCH") && path.starts_with('/') {
            routes.insert(format!("{method} {path}"));
        }
    }
    routes
}

#[test]
fn documented_routes_match_the_router() {
    let source = source_routes();
    let documented = documented_routes();
    assert_eq!(
        source, documented,
        "the route table in docs/API.md drifted from src/routes"
    );
}

fn env_example_keys() -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for line in repo_file(".env.example").lines() {
        let line = line.trim().trim_start_matches('#').trim();
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        if !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            keys.insert(key.to_string());
        }
    }
    keys
}

fn source_env_keys() -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for file in rust_sources() {
        let source = fs::read_to_string(&file).expect("read rust source");
        for line in source.lines() {
            let mut rest = line;
            while let Some(start) = rest.find("env::var(\"") {
                rest = &rest[start + "env::var(\"".len()..];
                if let Some(end) = rest.find('"') {
                    keys.insert(rest[..end].to_string());
                    rest = &rest[end..];
                }
            }
            if let Some(start) = line.find("env_") {
                let tail = &line[start..];
                if let Some(open) = tail.find("!(") {
                    let tail = &tail[open + 2..];
                    if let Some(start) = tail.find('"') {
                        let tail = &tail[start + 1..];
                        if let Some(end) = tail.find('"') {
                            let key = &tail[..end];
                            if key
                                .chars()
                                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                            {
                                keys.insert(key.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    keys
}

#[test]
fn every_env_var_read_by_the_app_is_documented_in_env_example() {
    let documented = env_example_keys();
    let missing: Vec<_> = source_env_keys()
        .into_iter()
        .filter(|key| !documented.contains(key))
        .collect();
    assert!(
        missing.is_empty(),
        "environment variables read by src/ but missing from .env.example: {missing:?}"
    );
}

/// Inline code paths in the docs must exist. Line suffixes such as
/// `src/progress.rs:515` are ignored.
#[test]
fn documented_source_paths_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let prefixes = [
        "src/",
        "tests/",
        "docs/",
        "deploy/",
        "frontend/",
        ".github/",
    ];
    let mut missing = Vec::new();
    for doc in [
        "README.md",
        "AGENTS.md",
        "docs/API.md",
        "docs/ARCHITECTURE.md",
        "docs/DEPLOYMENT.md",
    ] {
        let source = repo_file(doc);
        for (index, span) in source.split('`').enumerate() {
            if index % 2 == 0 {
                continue;
            }
            let span = span.split(':').next().unwrap_or(span).trim_end_matches('/');
            if !prefixes.iter().any(|prefix| span.starts_with(prefix))
                || span.contains('*')
                || span.contains('{')
                || span.contains('<')
                || span.contains("...")
            {
                continue;
            }
            if !root.join(span).exists() {
                missing.push(format!("{doc}: `{span}`"));
            }
        }
    }
    assert!(missing.is_empty(), "missing paths: {missing:?}");
}

#[test]
fn every_error_code_is_in_the_api_contract() {
    use app::error::AppError;

    let api = repo_file("docs/API.md");
    let codes = [
        AppError::BadRequest(String::new()).code(),
        AppError::Unauthorized(String::new()).code(),
        AppError::NotFound(String::new()).code(),
        AppError::Conflict(String::new()).code(),
        AppError::TooManyRequests(String::new()).code(),
        AppError::ServiceUnavailable(String::new()).code(),
        AppError::Upstream("upstream".to_string()).code(),
        AppError::Internal(anyhow::anyhow!("internal")).code(),
        AppError::Sqlx(sqlx::Error::RowNotFound).code(),
    ];
    for code in codes {
        assert!(api.contains(code), "docs/API.md omits error code `{code}`");
    }

    for (status, code) in [
        (400, "bad_request"),
        (401, "unauthorized"),
        (403, "forbidden"),
        (404, "not_found"),
        (405, "method_not_allowed"),
        (409, "conflict"),
        (419, "page_expired"),
        (422, "validation_error"),
        (429, "too_many_requests"),
        (502, "upstream_error"),
        (503, "service_unavailable"),
    ] {
        let status = axum::http::StatusCode::from_u16(status).unwrap();
        assert_eq!(app::error::code_for_status(status), code);
        assert!(api.contains(code), "docs/API.md omits error code `{code}`");
    }
}

#[test]
fn sse_event_names_match_the_contract() {
    let events = repo_file("src/http/handlers/events.rs");
    let api = repo_file("docs/API.md");
    for name in ["hello", "task", "deleted", "resync"] {
        assert!(
            events.contains(&format!("\"{name}\"")),
            "SSE event `{name}` is not defined in src/http/handlers/events.rs"
        );
        assert!(
            api.contains(&format!("`{name}`")),
            "docs/API.md omits SSE event `{name}`"
        );
    }
}

#[test]
fn settings_validation_boundaries_are_enforced() {
    let cases: [(&str, i64, i64); 23] = [
        ("part_size_bytes", 5 * 1024 * 1024, 5 * 1024 * 1024 * 1024),
        ("upload_concurrency", 1, 16),
        ("http_buffer_bytes", 64 * 1024, 16 * 1024 * 1024),
        ("max_pending_parts", 1, 32),
        ("max_http_tasks", 1, 32),
        ("max_mega_tasks", 1, 16),
        ("max_queued_tasks", 1, 1000),
        ("max_retries", 0, 10),
        ("http_timeout_secs", 1, 3600),
        ("max_redirects", 0, 20),
        ("task_timeout_secs", 60, 30 * 24 * 60 * 60),
        ("mega_retention_secs", 0, 90 * 24 * 60 * 60),
        ("mega_max_downloads", 1, 16),
        ("mega_download_timeout_secs", 60, 7 * 24 * 60 * 60),
        ("torrent_max_tasks", 1, 16),
        ("torrent_peer_limit", 0, 1000),
        ("torrent_download_bps", 0, 4_294_967_295),
        ("torrent_upload_bps", 0, 4_294_967_295),
        ("torrent_listen_port", 0, 65535),
        ("torrent_dht_port", 0, 65535),
        ("torrent_metadata_timeout_secs", 30, 86_400),
        ("torrent_seed_timeout_secs", 0, 7 * 24 * 60 * 60),
        ("torrent_tracker_interval_secs", 0, 86_400),
    ];

    for (field, min, max) in cases {
        for (value, should_pass) in [(min, true), (min - 1, false), (max, true), (max + 1, false)] {
            let mut json = serde_json::to_value(AppSettings::default()).unwrap();
            json[field] = serde_json::json!(value);
            let settings: AppSettings = serde_json::from_value(json).unwrap();
            assert_eq!(
                settings.validate().is_ok(),
                should_pass,
                "{field}={value} (valid range {min}..={max})"
            );
        }
    }

    let mut json = serde_json::to_value(AppSettings::default()).unwrap();
    json["max_file_bytes"] = serde_json::json!(-1);
    let settings: AppSettings = serde_json::from_value(json).unwrap();
    assert!(
        settings.validate().is_err(),
        "negative max_file_bytes must fail"
    );

    let mut json = serde_json::to_value(AppSettings::default()).unwrap();
    json["mega_max_task_bytes"] = serde_json::json!(-1);
    let settings: AppSettings = serde_json::from_value(json).unwrap();
    assert!(
        settings.validate().is_err(),
        "negative mega_max_task_bytes must fail"
    );

    for (value, should_pass) in [
        (0.0, true),
        (1.5, true),
        (100.0, true),
        (-0.1, false),
        (100.1, false),
    ] {
        let mut json = serde_json::to_value(AppSettings::default()).unwrap();
        json["torrent_share_ratio"] = serde_json::json!(value);
        let settings: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(
            settings.validate().is_ok(),
            should_pass,
            "torrent_share_ratio={value} must validate as {should_pass}"
        );
    }
}

#[test]
fn mega_commands_are_not_shell_wrapped() {
    let source = repo_file("src/services/mega.rs");
    for shell in [
        "Command::new(\"sh\")",
        "Command::new(\"bash\")",
        "Command::new(\"/bin/sh\")",
        "Command::new(\"/bin/bash\")",
    ] {
        assert!(
            !source.contains(shell),
            "MEGA commands must be passed as an argument array, not through {shell}"
        );
    }
}

#[test]
fn the_s3_sdk_stays_in_its_adapter() {
    for file in rust_sources() {
        if file.ends_with("src/services/s3.rs") {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read rust source");
        assert!(
            !source.contains("aws_sdk_s3"),
            "{} imports the S3 SDK outside src/services/s3.rs",
            file.display()
        );
    }
}

#[test]
fn dependencies_come_from_crates_io_only() {
    let lock = repo_file("Cargo.lock");
    let sources: Vec<&str> = lock
        .lines()
        .filter_map(|line| line.strip_prefix("source = "))
        .collect();
    assert!(!sources.is_empty(), "Cargo.lock has no package sources");
    for source in sources {
        assert_eq!(
            source, "\"registry+https://github.com/rust-lang/crates.io-index\"",
            "only crates.io sources are allowed; found {source}"
        );
    }

    let manifest = repo_file("Cargo.toml");
    assert!(
        !manifest.contains("git ="),
        "Cargo.toml must not depend on git sources"
    );
    assert!(
        !manifest.contains("[patch."),
        "Cargo.toml must not patch dependencies"
    );
}

#[test]
fn unsafe_code_is_confined_to_mega_process_signals() {
    for file in rust_sources() {
        let source = fs::read_to_string(&file).expect("read rust source");
        let blocks = source.match_indices("unsafe {").count();
        if blocks == 0 {
            continue;
        }
        assert!(
            file.ends_with("src/services/mega.rs"),
            "{} contains unsafe code; only the MEGA process-group kill may use it",
            file.display()
        );
        assert_eq!(
            blocks, 1,
            "src/services/mega.rs must keep exactly one unsafe block"
        );
    }
}

#[test]
fn secrets_are_not_logged() {
    let markers = ["tracing::", "println!", "eprintln!", "dbg!"];
    let secret_words = [
        "secret",
        "password",
        "access_key",
        "authorization",
        "cookie",
        "token",
        "share_key",
    ];
    let mut found = Vec::new();
    for file in rust_sources() {
        let source = fs::read_to_string(&file).expect("read rust source");
        for (number, line) in source.lines().enumerate() {
            let lower = line.to_lowercase();
            if markers.iter().any(|marker| line.contains(marker))
                && secret_words.iter().any(|word| lower.contains(word))
            {
                found.push(format!(
                    "{}:{}: {}",
                    file.display(),
                    number + 1,
                    line.trim()
                ));
            }
        }
    }
    assert!(found.is_empty(), "possible secret in logs: {found:?}");
}

#[laravel::test]
async fn api_responses_do_not_enable_cors(app: Application) {
    let response = app
        .get("/api/auth/status")
        .header("origin", "https://evil.example")
        .await;
    response.assert_ok();
    assert!(
        response.header("access-control-allow-origin").is_none(),
        "the API must stay same-origin"
    );
}

#[laravel::test]
async fn security_headers_are_present_on_every_response(app: Application) {
    let response = app.get("/healthz").await;
    response.assert_ok();
    assert_eq!(response.header("x-frame-options"), Some("DENY"));
    assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(response.header("referrer-policy"), Some("no-referrer"));
    assert!(response.header("permissions-policy").is_some());
    let csp = response
        .header("content-security-policy")
        .unwrap_or_default();
    assert!(
        csp.contains("frame-ancestors 'none'"),
        "unexpected CSP: {csp}"
    );
    assert!(
        response.header("strict-transport-security").is_none(),
        "HSTS must not be sent over plain HTTP"
    );

    // The test peer is loopback, which is trusted by default, so the forwarded
    // scheme survives Laravel's proxy filter.
    let https = app
        .get("/healthz")
        .header("x-forwarded-proto", "https")
        .await;
    assert_eq!(
        https.header("strict-transport-security"),
        Some("max-age=31536000"),
        "HSTS must be sent behind a trusted TLS-terminating proxy"
    );
}

#[test]
fn hsts_is_enabled_for_https_and_trusted_proxy_requests() {
    use app::http::middleware::security_headers::is_secure;

    assert!(is_secure(Some("https"), None));
    assert!(is_secure(None, Some("https")));
    assert!(is_secure(None, Some("https, http")));
    assert!(!is_secure(Some("http"), None));
    assert!(!is_secure(None, Some("http")));
    assert!(!is_secure(None, None));
}
