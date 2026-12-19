use laravel::auth::Authenticate;
use laravel::prelude::*;
use serde_json::json;

use crate::http::handlers::{
    auth, events, frontend, s3_configs, settings, system, tasks, torrents,
};

pub fn routes(route: &mut Router) {
    route.get("/", frontend::index);

    route.get("/api/auth/status", auth::status);
    route.post("/api/auth/setup", auth::setup);
    route.post("/api/auth/login", auth::login);
    route.post("/api/auth/logout", auth::logout);

    route.middleware(Authenticate).group(|route| {
        route.post("/api/auth/password", auth::update_password);

        route.get("/api/tasks", tasks::index);
        route.post("/api/tasks", tasks::store);
        route.get("/api/tasks/{id}", tasks::show);
        route.get("/api/tasks/{id}/download", tasks::download);
        route.delete("/api/tasks/{id}", tasks::destroy);
        route.post("/api/tasks/{id}/cancel", tasks::cancel);
        route.post("/api/tasks/{id}/retry", tasks::retry);

        route.get("/api/torrents", torrents::index);
        route.post("/api/torrents", torrents::store);
        route.post("/api/torrents/upload", torrents::store_upload);
        route.get("/api/torrents/{id}", torrents::show);
        route.delete("/api/torrents/{id}", torrents::destroy);
        route.post("/api/torrents/{id}/pause", torrents::pause);
        route.post("/api/torrents/{id}/resume", torrents::resume);
        route.post("/api/torrents/{id}/cancel", torrents::cancel);
        route.get("/api/torrents/{id}/files", torrents::files);
        route.put("/api/torrents/{id}/files", torrents::update_files);

        route.get("/api/events", events::index);

        route.get("/api/settings", settings::show);
        route.put("/api/settings", settings::update);

        route.get("/api/s3/configs", s3_configs::index);
        route.post("/api/s3/configs", s3_configs::store);
        route.put("/api/s3/configs/{id}", s3_configs::update);
        route.delete("/api/s3/configs/{id}", s3_configs::destroy);
        route.get("/api/s3/buckets", s3_configs::buckets);
        route.post("/api/s3/test", s3_configs::test);

        route.get("/api/system/status", system::status);
        route.get("/api/system/mega/status", system::mega_status);
        route.post("/api/system/mega/test", system::mega_test);
    });

    route.get("/api/{*path}", api_not_found);
    route.fallback(frontend::index);
}

async fn api_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": { "code": "not_found", "message": "API endpoint not found" }
        })),
    )
        .into_response()
}
