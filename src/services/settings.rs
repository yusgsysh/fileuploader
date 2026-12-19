use std::{path::Path, sync::Arc};

use anyhow::{Context, Result};
use tokio::sync::RwLock;

use crate::{db::Store, models::AppSettings, support::config::create_private_dir};

/// The live transfer settings, shared by every handler and the task manager.
#[derive(Clone)]
pub struct SettingsState {
    inner: Arc<RwLock<AppSettings>>,
}

impl SettingsState {
    pub async fn load(store: &Store) -> Result<Self> {
        let defaults = AppSettings::with_env_defaults();
        let mut settings = store
            .load_settings(&defaults)
            .await
            .context("failed to load settings")?;
        settings.normalize_paths();
        settings
            .validate()
            .map_err(anyhow::Error::msg)
            .context("stored settings are invalid")?;

        create_private_dir(Path::new(&settings.mega_home))?;
        create_private_dir(Path::new(&settings.mega_temp_dir))?;
        create_private_dir(Path::new(&settings.torrent_temp_dir))?;

        Ok(Self {
            inner: Arc::new(RwLock::new(settings)),
        })
    }

    pub fn handle(&self) -> Arc<RwLock<AppSettings>> {
        self.inner.clone()
    }

    pub async fn snapshot(&self) -> AppSettings {
        self.inner.read().await.clone()
    }
}
