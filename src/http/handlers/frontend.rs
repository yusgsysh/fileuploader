use axum::http::{HeaderValue, header};
use laravel::prelude::*;
use laravel::view::Html;

const MISSING_BUILD: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>FileUploader</title></head>
<body style="font-family:system-ui;padding:3rem;max-width:46rem;margin:auto">
<h1>FileUploader</h1>
<p>The web interface has not been built yet.</p>
<pre><code>cd frontend
npm ci
npm run build
cp -r dist/* ../public/</code></pre>
<p>Then reload this page.</p>
</body></html>"#;

/// Serve the SPA shell for the root page and for client-side routes.
pub async fn index() -> Response {
    let path = laravel::config().app.public_path("index.html");

    match tokio::fs::read_to_string(&path).await {
        Ok(html) => {
            let mut response = Html::raw(html).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "frontend build is missing");
            let mut response = Html::raw(MISSING_BUILD).into_response();
            *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
            response
        }
    }
}
