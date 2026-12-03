use std::path::Path;

use anyhow::{Context, Result};

/// The SQLite database used when `DATABASE_URL` is not set.
///
/// `mode=rwc` also tells Laravel's SQLite driver to create the file on first
/// use. The store creates the parent directory before either driver opens it.
pub const DEFAULT_DATABASE_URL: &str =
    "sqlite://storage/app/database.sqlite?mode=rwc&journal_mode=wal&synchronous=normal";

pub fn database_url() -> String {
    std::env::var("DATABASE_URL").unwrap_or_else(|_| DEFAULT_DATABASE_URL.to_string())
}

/// Whether a valid first-run S3 configuration should be copied from `S3_*`
/// environment variables. Seeding never overwrites an existing configuration.
pub fn seed_default_s3() -> bool {
    std::env::var("SEED_DEFAULT_S3")
        .map(|value| !matches!(value.as_str(), "0" | "false" | "no"))
        .unwrap_or(true)
}

/// Create a directory and restrict it to the current user on Unix.
pub fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .with_context(|| format!("failed to create directory {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to set permissions on {}", path.display()))?;
    }
    Ok(())
}

/// Return the filesystem path of a SQLite URL, so callers can create its
/// parent directory and restrict the file permissions.
pub fn sqlite_file_path(database_url: &str) -> Option<std::path::PathBuf> {
    let raw = database_url
        .strip_prefix("sqlite://")
        .or_else(|| database_url.strip_prefix("sqlite:"))?;
    if raw == ":memory:" || raw.is_empty() {
        return None;
    }
    Some(std::path::PathBuf::from(
        raw.split('?').next().unwrap_or(raw),
    ))
}
