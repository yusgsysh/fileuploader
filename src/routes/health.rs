use laravel::prelude::*;

use crate::http::handlers::system;

/// Liveness/readiness endpoint outside the session and CSRF middleware groups,
/// so probes do not create sessions.
pub fn routes(route: &mut Router) {
    route.get("/healthz", system::healthz);
}
