use std::collections::HashMap;

use laravel::http::NoContent;
use laravel::prelude::*;

use crate::{
    error::AppError,
    models::{
        CreateTaskRequest, DownloadLinkDto, DownloadMode, SourceType, TaskDetailDto, TaskDto,
    },
    services::task_manager::TaskManager,
};

#[laravel::input]
#[validate(authenticated)]
pub struct CreateTaskInput {
    #[validate(required, max_length(8192))]
    pub url: String,
    #[serde(default)]
    pub source_type: SourceType,
    #[serde(default)]
    #[validate(max_length(255))]
    pub s3_config_id: Option<String>,
    #[serde(default)]
    #[validate(max_length(255))]
    pub bucket: Option<String>,
    #[serde(default)]
    #[validate(max_length(4096))]
    pub object_key: Option<String>,
    #[serde(default)]
    #[validate(max_length(512))]
    pub filename: Option<String>,
    #[serde(default)]
    #[validate(max_length(1024))]
    pub user_agent: Option<String>,
    #[serde(default)]
    #[validate(max_length(8192))]
    pub referer: Option<String>,
    #[serde(default)]
    #[validate(max_length(16384))]
    pub cookie: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    #[validate(max_length(256))]
    pub auth_username: Option<String>,
    #[serde(default)]
    #[validate(max_length(1024))]
    pub auth_password: Option<String>,
    #[serde(default)]
    pub allow_overwrite: bool,
}

impl From<CreateTaskInput> for CreateTaskRequest {
    fn from(input: CreateTaskInput) -> Self {
        Self {
            url: input.url,
            source_type: input.source_type,
            s3_config_id: input.s3_config_id,
            bucket: input.bucket,
            object_key: input.object_key,
            filename: input.filename,
            user_agent: input.user_agent,
            referer: input.referer,
            cookie: input.cookie,
            headers: input.headers,
            auth_username: input.auth_username,
            auth_password: input.auth_password,
            allow_overwrite: input.allow_overwrite,
        }
    }
}

#[laravel::query]
pub struct ListQuery {
    pub limit: Option<i64>,
}

#[laravel::query]
pub struct DownloadQuery {
    pub mode: Option<String>,
    pub expires: Option<i64>,
}

pub async fn index(
    manager: Inject<TaskManager>,
    Query(query): Query<ListQuery>,
) -> laravel::Result<Json<Vec<TaskDto>>> {
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);

    Ok(Json(manager.list_tasks(limit).await?))
}

pub async fn store(
    manager: Inject<TaskManager>,
    Valid(input): Valid<CreateTaskInput>,
) -> laravel::Result<(StatusCode, Json<TaskDto>)> {
    let record = manager.create_task(input.into()).await?;
    let dto = manager.task_dto(&record).await;

    Ok((StatusCode::CREATED, Json(dto)))
}

pub async fn show(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TaskDetailDto>> {
    Ok(Json(manager.task_detail(task_id(&id)?).await?))
}

/// Return a link that a browser can use without S3 credentials. Presigned URLs
/// are temporary and signed on demand; public URLs need `public_base_url` on the
/// task's S3 configuration.
pub async fn download(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
    Query(query): Query<DownloadQuery>,
) -> laravel::Result<Json<DownloadLinkDto>> {
    let mode = query
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("presign");
    let mode = DownloadMode::parse(mode)
        .ok_or_else(|| AppError::bad_request("Download mode must be presign or public"))?;
    let seconds = query.expires.unwrap_or(3600).clamp(60, 7 * 24 * 60 * 60) as u64;
    let link = manager
        .download_link(task_id(&id)?, mode, std::time::Duration::from_secs(seconds))
        .await?;

    Ok(Json(link))
}

pub async fn cancel(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TaskDto>> {
    Ok(Json(manager.cancel_task(task_id(&id)?).await?))
}

pub async fn retry(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TaskDto>> {
    let record = manager.retry_task(task_id(&id)?).await?;

    Ok(Json(manager.task_dto(&record).await))
}

pub async fn destroy(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<NoContent> {
    manager.delete_task(task_id(&id)?).await?;

    Ok(NoContent)
}

fn task_id(id: &str) -> laravel::Result<&str> {
    if id.is_empty() || id.len() > 128 {
        return Err(crate::error::AppError::not_found("Task not found").into());
    }

    Ok(id)
}
