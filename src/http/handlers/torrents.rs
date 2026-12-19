use laravel::http::{NoContent, UploadedFile};
use laravel::prelude::*;

use crate::{
    error::AppError,
    models::{
        CreateTorrentRequest, MAX_TORRENT_FILE_BYTES, TorrentDetailDto, TorrentFileDto,
        TorrentTaskDto,
    },
    security::sanitize_filename,
    services::task_manager::TaskManager,
};

#[laravel::input]
#[validate(authenticated)]
pub struct CreateTorrentInput {
    #[serde(alias = "magnet")]
    #[validate(required, max_length(8192))]
    pub url: String,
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
    pub allow_overwrite: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, alias = "files")]
    pub selected_files: Option<Vec<usize>>,
}

impl From<CreateTorrentInput> for CreateTorrentRequest {
    fn from(input: CreateTorrentInput) -> Self {
        Self {
            url: input.url,
            s3_config_id: input.s3_config_id,
            bucket: input.bucket,
            object_key: input.object_key,
            filename: input.filename,
            allow_overwrite: input.allow_overwrite,
            paused: input.paused,
            selected_files: input.selected_files,
            torrent_bytes: None,
        }
    }
}

#[laravel::input]
#[validate(authenticated)]
pub struct UploadTorrentInput {
    #[validate(required, max_kilobytes(10240))]
    pub torrent: UploadedFile,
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
    pub allow_overwrite: Option<String>,
    #[serde(default)]
    pub paused: Option<String>,
}

fn parse_form_bool(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

#[laravel::query]
pub struct ListQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct UpdateFilesRequest {
    #[serde(default, alias = "indices", alias = "selected_files")]
    pub files: Vec<usize>,
}

pub async fn index(
    manager: Inject<TaskManager>,
    Query(query): Query<ListQuery>,
) -> laravel::Result<Json<Vec<TorrentTaskDto>>> {
    let limit = query.limit.unwrap_or(200).clamp(1, 1000);
    Ok(Json(manager.list_torrent_tasks(limit).await?))
}

pub async fn store(
    manager: Inject<TaskManager>,
    Valid(input): Valid<CreateTorrentInput>,
) -> laravel::Result<(StatusCode, Json<TorrentTaskDto>)> {
    let record = manager.create_torrent_task(input.into()).await?;
    let dto = manager.torrent_task_dto(&record).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

pub async fn store_upload(
    manager: Inject<TaskManager>,
    Valid(input): Valid<UploadTorrentInput>,
) -> laravel::Result<(StatusCode, Json<TorrentTaskDto>)> {
    if input.torrent.size() > MAX_TORRENT_FILE_BYTES as u64 {
        return Err(AppError::bad_request("Torrent file exceeds the 10 MiB upload limit").into());
    }
    let bytes = input.torrent.bytes().await.map_err(|error| {
        AppError::bad_request(format!("Cannot read uploaded torrent file: {error}"))
    })?;
    if bytes.is_empty() {
        return Err(AppError::bad_request("Torrent file is empty").into());
    }
    let client_name = sanitize_filename(input.torrent.client_name());
    let base_name = client_name
        .strip_suffix(".torrent")
        .or_else(|| client_name.strip_suffix(".TORRENT"))
        .unwrap_or(&client_name)
        .trim()
        .to_string();
    let filename = input
        .filename
        .filter(|value| !value.trim().is_empty())
        .or_else(|| (!base_name.is_empty()).then(|| base_name.clone()));
    let url = format!(
        "torrent://uploaded/{}",
        client_name.replace(' ', "_").replace('?', "_")
    );
    let record = manager
        .create_torrent_task(CreateTorrentRequest {
            url,
            s3_config_id: input.s3_config_id,
            bucket: input.bucket,
            object_key: input.object_key,
            filename,
            allow_overwrite: parse_form_bool(input.allow_overwrite.as_deref()),
            paused: parse_form_bool(input.paused.as_deref()),
            selected_files: None,
            torrent_bytes: Some(bytes),
        })
        .await?;
    let dto = manager.torrent_task_dto(&record).await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

pub async fn show(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TorrentDetailDto>> {
    Ok(Json(manager.torrent_detail(torrent_id(&id)?).await?))
}

pub async fn pause(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TorrentTaskDto>> {
    Ok(Json(manager.pause_torrent(torrent_id(&id)?).await?))
}

pub async fn resume(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TorrentTaskDto>> {
    Ok(Json(manager.resume_torrent(torrent_id(&id)?).await?))
}

pub async fn cancel(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<TorrentTaskDto>> {
    Ok(Json(manager.cancel_torrent(torrent_id(&id)?).await?))
}

pub async fn destroy(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<NoContent> {
    manager.delete_task(torrent_id(&id)?).await?;
    Ok(NoContent)
}

pub async fn files(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
) -> laravel::Result<Json<Vec<TorrentFileDto>>> {
    Ok(Json(manager.torrent_files(torrent_id(&id)?).await?))
}

pub async fn update_files(
    manager: Inject<TaskManager>,
    Params(id): Params<String>,
    request: Request,
) -> laravel::Result<Json<Vec<TorrentFileDto>>> {
    let input: UpdateFilesRequest = crate::http::json(&request)?;
    Ok(Json(
        manager
            .update_torrent_files(torrent_id(&id)?, input.files)
            .await?,
    ))
}

fn torrent_id(id: &str) -> laravel::Result<&str> {
    if id.is_empty() || id.len() > 128 {
        return Err(AppError::not_found("Torrent task not found").into());
    }
    Ok(id)
}
