pub mod handlers;
pub mod middleware;

use serde::de::DeserializeOwned;

use crate::error::AppError;

/// Deserialize a JSON request body into a domain type.
///
/// Laravel's `Request::parse` only accepts `#[laravel::input]` structs. Domain
/// settings and storage configuration already have their own exhaustive
/// validation, so the API reads them as plain JSON and then validates them in
/// the application layer.
pub fn json<T: DeserializeOwned>(request: &laravel::http::Request) -> laravel::Result<T> {
    let body = request
        .content()
        .map(|body| body.as_ref())
        .unwrap_or_default();
    serde_json::from_slice(body)
        .map_err(|error| AppError::bad_request(format!("Invalid JSON body: {error}")).into())
}
