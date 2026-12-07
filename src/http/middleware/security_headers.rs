use axum::http::{HeaderName, HeaderValue, header};
use laravel::http::{Next, middleware};
use laravel::prelude::*;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; connect-src 'self'; img-src 'self' data:; \
     style-src 'self' 'unsafe-inline'; script-src 'self'; font-src 'self'; \
     frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

/// Whether the effective request scheme is HTTPS.
///
/// `x-forwarded-proto` is only present when the deployment trusted the proxy
/// (see `middleware.trust_proxies`); Laravel strips it otherwise.
pub fn is_secure(scheme: Option<&str>, forwarded_proto: Option<&str>) -> bool {
    scheme == Some("https")
        || forwarded_proto.is_some_and(|value| {
            value
                .split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("https")
        })
}

#[middleware]
pub async fn security_headers(request: Request, next: Next) -> Response {
    let https = is_secure(
        request.uri().scheme_str(),
        request
            .headers()
            .get("x-forwarded-proto")
            .and_then(|value| value.to_str().ok()),
    );
    let mut response = next.run(request).await;
    let headers = response.headers_mut();

    if https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );

    response
}
