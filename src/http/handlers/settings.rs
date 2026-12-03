use laravel::prelude::*;

use crate::{
    models::AppSettings, services::settings::SettingsState, services::task_manager::TaskManager,
};

pub async fn show(settings: Inject<SettingsState>) -> Json<AppSettings> {
    Json(settings.snapshot().await)
}

/// The transfer settings form has always posted the full settings object.
/// Domain validation in `AppSettings::validate` is the single source of truth
/// for every limit, so the handler parses the typed body and lets the task
/// manager reject impossible values.
pub async fn update(
    manager: Inject<TaskManager>,
    request: Request,
) -> laravel::Result<Json<AppSettings>> {
    let settings: AppSettings = crate::http::json(&request)?;

    Ok(Json(manager.apply_settings(settings).await?))
}
