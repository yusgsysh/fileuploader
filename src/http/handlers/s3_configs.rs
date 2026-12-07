use std::collections::HashMap;

use laravel::http::NoContent;
use laravel::prelude::*;
use serde::Deserialize;
use url::Url;
use uuid::Uuid;

use crate::{
    db::now,
    error::AppError,
    models::{BucketInfo, S3ConfigDto, S3ConfigInput, S3ConfigRecord, S3TestResult},
    security::normalize_object_key,
    services::s3::S3Service,
};

#[laravel::query]
pub struct BucketQuery {
    #[serde(alias = "config_id", alias = "s3_config_id")]
    pub config_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TestRequest {
    #[serde(default, alias = "config_id", alias = "s3_config_id")]
    pub config_id: Option<String>,
    #[serde(default)]
    pub config: Option<S3ConfigInput>,
}

pub async fn index(store: Inject<crate::db::Store>) -> laravel::Result<Json<Vec<S3ConfigDto>>> {
    let configs = store.list_s3_configs().await?;

    Ok(Json(configs.iter().map(S3ConfigDto::from).collect()))
}

pub async fn store(
    store: Inject<crate::db::Store>,
    request: Request,
) -> laravel::Result<(StatusCode, Json<S3ConfigDto>)> {
    let input = crate::http::json::<S3ConfigInput>(&request)?;
    let record = build_config(input, None, None, true)?;
    store.insert_s3_config(&record).await?;

    Ok((StatusCode::CREATED, Json(S3ConfigDto::from(&record))))
}

pub async fn update(
    store: Inject<crate::db::Store>,
    s3: Inject<S3Service>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Json<S3ConfigDto>> {
    let existing = store
        .get_s3_config(&id)
        .await?
        .ok_or_else(|| AppError::not_found("S3 configuration not found"))?;
    let input = crate::http::json::<S3ConfigInput>(&request)?;
    let record = build_config(input, Some(&existing), Some(&id), false)?;
    store.update_s3_config(&record).await?;
    s3.invalidate(&id);

    Ok(Json(S3ConfigDto::from(&record)))
}

pub async fn destroy(
    store: Inject<crate::db::Store>,
    s3: Inject<S3Service>,
    Params(id): Params<String>,
) -> laravel::Result<NoContent> {
    store
        .get_s3_config(&id)
        .await?
        .ok_or_else(|| AppError::not_found("S3 configuration not found"))?;
    if store.s3_config_in_use(&id).await? {
        return Err(AppError::conflict(
            "This S3 configuration is referenced by existing tasks and cannot be deleted",
        )
        .into());
    }
    store.delete_s3_config(&id).await?;
    s3.invalidate(&id);

    Ok(NoContent)
}

pub async fn buckets(
    store: Inject<crate::db::Store>,
    s3: Inject<S3Service>,
    Query(query): Query<BucketQuery>,
) -> laravel::Result<Json<Vec<BucketInfo>>> {
    let config = match query.config_id.as_deref().filter(|value| !value.is_empty()) {
        Some(id) => store
            .get_s3_config(id)
            .await?
            .ok_or_else(|| AppError::bad_request("S3 configuration not found"))?,
        None => store
            .get_default_s3_config()
            .await?
            .ok_or_else(|| AppError::bad_request("No S3 configuration exists"))?,
    };

    let buckets = s3
        .list_buckets(&config)
        .await
        .map_err(|error| AppError::Upstream(error.to_string()))?;

    Ok(Json(
        buckets
            .into_iter()
            .map(|name| BucketInfo {
                name,
                creation_date: None,
            })
            .collect(),
    ))
}

pub async fn test(
    store: Inject<crate::db::Store>,
    s3: Inject<S3Service>,
    request: Request,
) -> laravel::Result<Json<S3TestResult>> {
    let request = crate::http::json::<TestRequest>(&request)?;
    let existing = match request
        .config_id
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        Some(id) => Some(
            store
                .get_s3_config(id)
                .await?
                .ok_or_else(|| AppError::bad_request("S3 configuration not found"))?,
        ),
        None => None,
    };
    let config = match request.config {
        Some(input) => build_config(
            input,
            existing.as_ref(),
            existing.as_ref().map(|config| config.id.as_str()),
            existing.is_none(),
        )?,
        None => existing.ok_or_else(|| {
            AppError::bad_request("Provide a saved config_id or a full S3 configuration")
        })?,
    };

    Ok(Json(match s3.test_connection(&config).await {
        Ok((count, latency)) => S3TestResult {
            ok: true,
            message: format!("Connected successfully. {count} bucket(s) visible."),
            bucket_count: Some(count),
            latency_ms: latency,
        },
        Err(error) => S3TestResult {
            ok: false,
            message: crate::services::s3::describe_error(&error, &config),
            bucket_count: None,
            latency_ms: 0,
        },
    }))
}

fn build_config(
    input: S3ConfigInput,
    existing: Option<&S3ConfigRecord>,
    id: Option<&str>,
    require_secret: bool,
) -> Result<S3ConfigRecord, AppError> {
    let endpoint = input.endpoint.trim().trim_end_matches('/').to_string();
    if !endpoint.is_empty() {
        let candidate = if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
            endpoint.clone()
        } else {
            format!(
                "{}://{}",
                if input.use_tls { "https" } else { "http" },
                endpoint
            )
        };
        let url = Url::parse(&candidate)
            .map_err(|_| AppError::bad_request("S3 endpoint is not a valid URL"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(AppError::bad_request("S3 endpoint must use HTTP or HTTPS"));
        }
        if input.use_tls && url.scheme() != "https" {
            return Err(AppError::bad_request(
                "TLS is enabled but the endpoint uses HTTP",
            ));
        }
    }
    let access_key = input.access_key.trim().to_string();
    if access_key.is_empty() {
        return Err(AppError::bad_request("S3 access key is required"));
    }
    let secret_key = input
        .secret_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| existing.map(|record| record.secret_key.clone()))
        .unwrap_or_default();
    if require_secret && secret_key.is_empty() {
        return Err(AppError::bad_request("S3 secret key is required"));
    }
    let bucket = input.bucket.trim().to_string();
    validate_bucket(&bucket)?;
    if input.region.trim().is_empty() {
        return Err(AppError::bad_request("S3 region is required"));
    }
    let default_prefix = if input.default_prefix.trim().is_empty() {
        String::new()
    } else {
        normalize_object_key(&input.default_prefix).map_err(|error| {
            AppError::bad_request(format!("Invalid default object path: {error}"))
        })?
    };
    let public_base_url = validate_public_base_url(&input.public_base_url)?;
    let metadata = validate_metadata(&input.metadata)?;
    let name = if input.name.trim().is_empty() {
        if !endpoint.is_empty() {
            endpoint
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_string()
        } else {
            "S3".to_string()
        }
    } else {
        input.name.trim().to_string()
    };
    let now = now();
    let id = id
        .map(ToOwned::to_owned)
        .or_else(|| existing.map(|record| record.id.clone()))
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    Ok(S3ConfigRecord {
        id,
        name,
        endpoint,
        region: input.region.trim().to_string(),
        access_key,
        secret_key,
        bucket,
        default_prefix,
        public_base_url,
        path_style: input.path_style,
        use_tls: input.use_tls,
        metadata_json: serde_json::to_string(&metadata)
            .map_err(|_| AppError::internal("failed to encode metadata"))?,
        created_at: existing
            .map(|record| record.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    })
}

fn validate_bucket(bucket: &str) -> Result<(), AppError> {
    if bucket.is_empty() {
        return Ok(());
    }
    if bucket.len() > 255
        || bucket.chars().any(|character| {
            character.is_whitespace()
                || character.is_control()
                || character == '/'
                || character == '\\'
        })
    {
        return Err(AppError::bad_request("Invalid bucket name"));
    }

    Ok(())
}

/// Public links are built by appending the object key, so the base must be an
/// absolute HTTP(S) URL without a query or fragment.
fn validate_public_base_url(value: &str) -> Result<String, AppError> {
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 2048 {
        return Err(AppError::bad_request("Public base URL is too long"));
    }
    let url = Url::parse(value)
        .map_err(|_| AppError::bad_request("Public base URL is not a valid URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::bad_request(
            "Public base URL must use HTTP or HTTPS",
        ));
    }
    if url.host_str().is_none() {
        return Err(AppError::bad_request("Public base URL has no host"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(AppError::bad_request(
            "Public base URL must not contain a query string or fragment",
        ));
    }

    Ok(value.to_string())
}

fn validate_metadata(
    metadata: &HashMap<String, String>,
) -> Result<HashMap<String, String>, AppError> {
    if metadata.len() > 32 {
        return Err(AppError::bad_request("Too many S3 metadata entries"));
    }

    let mut out = HashMap::new();
    for (key, value) in metadata {
        let key = key.trim().to_ascii_lowercase();
        if key.is_empty()
            || key.len() > 128
            || !key.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            })
        {
            return Err(AppError::bad_request(format!(
                "Invalid S3 metadata key: {key}"
            )));
        }
        if value.len() > 2048 || value.chars().any(char::is_control) {
            return Err(AppError::bad_request(format!(
                "Invalid S3 metadata value for {key}"
            )));
        }
        out.insert(key, value.clone());
    }

    Ok(out)
}
