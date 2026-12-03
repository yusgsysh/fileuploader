use laravel::config;
use laravel::config::cors::Cors;

/// The SPA and the API are served from the same origin. Disable CORS entirely so
/// a browser on another site can never read a response that carries the session
/// cookie, and so `Access-Control-Allow-Origin: *` is never emitted.
#[config::section]
fn cors() -> Cors {
    Cors {
        paths: Vec::new(),
        ..Cors::default()
    }
}
