use laravel::prelude::*;

use crate::http::handlers::system;

pub fn routes(route: &mut Router) {
    route.get("/version", system::version);
    route.fallback(async || laravel::abort(404));
}
