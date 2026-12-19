use std::time::Duration;

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use laravel::{Application, model};
use serde_json::json;

use crate::{
    db::Store,
    error::{AppError, code_for_status},
    http::middleware::security_headers::security_headers,
    models::User,
    routes,
    services::{
        mega::MegaService, s3::S3Service, settings::SettingsState, task_manager::TaskManager,
        torrent::TorrentService,
    },
};

fn migrations() -> laravel::db::Migrations {
    laravel::db::migrations!("database/migrations")
}

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .routes(routes::health::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _config| {
            // Self-hosted instances are opened by IP, LAN name, or a domain that
            // may differ from APP_URL. Trust any Host by default; deployments that
            // sit behind a known hostname may restrict this with TRUSTED_HOSTS.
            let hosts: Vec<String> = std::env::var("TRUSTED_HOSTS")
                .unwrap_or_else(|_| "*".to_string())
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(ToOwned::to_owned)
                .collect();

            if !hosts.is_empty() {
                middleware.trust_hosts(hosts);
            }

            // Forwarded headers are stripped unless the peer is trusted. The
            // default trusts loopback, which covers a reverse proxy on the same
            // host and the container health check. A proxy on another address
            // must be listed in TRUSTED_PROXIES.
            let proxies: Vec<String> = std::env::var("TRUSTED_PROXIES")
                .unwrap_or_else(|_| "127.0.0.1,::1".to_string())
                .split(',')
                .map(str::trim)
                .filter(|proxy| !proxy.is_empty())
                .map(ToOwned::to_owned)
                .collect();

            if !proxies.is_empty() {
                middleware.trust_proxies(proxies);
            }

            middleware.append(security_headers);
        })
        .with_errors(|errors, _| {
            errors.respond(|response, error, request| {
                if !request.path().starts_with("/api") {
                    return response;
                }

                let status = response.status();
                if !(status.is_client_error() || status.is_server_error()) {
                    return response;
                }

                let (code, message) = if let Some(error) = error.downcast_ref::<AppError>() {
                    (error.code(), error.public_message())
                } else if let Some(invalid) = error.downcast_ref::<InvalidInput>() {
                    let message = invalid
                        .errors()
                        .values()
                        .flatten()
                        .next()
                        .cloned()
                        .unwrap_or_else(|| "Invalid input".to_string());
                    ("validation_error", message)
                } else if status.is_server_error() {
                    ("internal_error", "Internal server error".to_string())
                } else {
                    (code_for_status(status), error.to_string())
                };

                (
                    status,
                    Json(json!({ "error": { "code": code, "message": message } })),
                )
                    .into_response()
            });
        })
        .with_services(|app| {
            app.singleton::<Store, _, _>(async |_app| {
                let connection = laravel::db::default_connection_for::<sqlx::Sqlite>()?;
                let pool = connection.native_pool().await?;
                let store = Store::from_pool(pool).await?;
                if crate::support::config::seed_default_s3() {
                    store.seed_s3_from_env().await?;
                }
                Ok(store)
            });

            app.singleton::<SettingsState, _, _>(async |app| {
                let store = app.resolve::<Store>().await?;
                Ok(SettingsState::load(&store).await?)
            });

            app.singleton::<S3Service, _, _>(async |_app| Ok(S3Service::new()));
            app.singleton::<MegaService, _, _>(async |_app| Ok(MegaService::new()));
            app.singleton::<TorrentService, _, _>(async |_app| Ok(TorrentService::new()));

            app.singleton::<TaskManager, _, _>(async |app| {
                let store = app.resolve::<Store>().await?;
                let settings = app.resolve::<SettingsState>().await?;
                let s3 = app.resolve::<S3Service>().await?;
                let mega = app.resolve::<MegaService>().await?;
                let torrent = app.resolve::<TorrentService>().await?;
                let (events, _) = tokio::sync::broadcast::channel(2048);

                Ok(TaskManager::new(
                    (*store).clone(),
                    settings.handle(),
                    s3,
                    mega,
                    torrent,
                    events,
                )
                .await)
            });
        })
        .booted(async |app| {
            if std::env::var("APP_ENV").as_deref() == Ok("testing") {
                return Ok(());
            }

            let serving = matches!(std::env::args().nth(1).as_deref(), None | Some("serve"));
            if !serving {
                return Ok(());
            }

            let manager = app.resolve::<TaskManager>().await?;
            manager.startup().await?;
            manager.start_background();
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "FileUploader is ready");

            Ok(())
        })
        .with_ticks(|ticks, _| {
            ticks
                .every(24.hours(), cancel_background_tasks)
                .name("cancel-background-tasks")
                .run_on_shutdown()
                .when(|host| host.is_server());
        })
}

pub fn create() -> Application {
    configure().create()
}

async fn cancel_background_tasks(manager: Inject<TaskManager>) -> laravel::Result<()> {
    manager.cancel_all();

    for _ in 0..150 {
        if manager.active_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    manager.shutdown().await;

    Ok(())
}
