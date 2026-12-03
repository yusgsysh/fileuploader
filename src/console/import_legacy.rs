use std::path::Path;

use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::{db::Store, support::config::database_url};

/// Import settings, S3 configurations, tasks, history and the administrator
/// account from a pre-rewrite FileUploader SQLite database.
///
/// The import is idempotent: existing rows are left untouched, so it is safe to
/// run more than once. Stop the legacy process first so its WAL is settled.
#[command("fileuploader:import-legacy")]
pub async fn import_legacy(
    /// Path to the legacy SQLite file. Defaults to `LEGACY_DATABASE_URL`.
    #[arg(long)]
    legacy: Option<String>,
    console: &mut Console,
    store: Inject<Store>,
) -> laravel::Result<()> {
    let path = legacy
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("LEGACY_DATABASE_URL")
                .ok()
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_default();
    if path.is_empty() {
        console.error("Provide --legacy=/path/to/fileuploader.db or set LEGACY_DATABASE_URL.");

        return Ok(());
    }
    let path = path
        .strip_prefix("sqlite://")
        .or_else(|| path.strip_prefix("sqlite:"))
        .unwrap_or(&path)
        .split('?')
        .next()
        .unwrap_or_default();
    if !Path::new(path).is_file() {
        console.error(format!("Legacy database `{path}` does not exist."));

        return Ok(());
    }

    let destination = store
        .pool
        .connect_options()
        .get_filename()
        .to_string_lossy()
        .to_string();
    if std::fs::canonicalize(path).ok() == std::fs::canonicalize(&destination).ok() {
        if store.adopt_legacy_account().await? {
            console.success("Adopted the legacy administrator account from the active database.");
        } else {
            console.info("The active database already has an administrator; nothing was copied.");
        }

        return Ok(());
    }

    let mut connection = store.pool.acquire().await?;
    let attach = format!("file:{path}?mode=ro");
    sqlx::query("ATTACH DATABASE ? AS legacy")
        .bind(attach)
        .execute(&mut *connection)
        .await?;

    let result = copy_tables(&mut connection).await;
    let detach = sqlx::query("DETACH DATABASE legacy")
        .execute(&mut *connection)
        .await;

    result?;
    detach?;

    console.success("Legacy data imported.");
    console.info(format!("Destination: {}", database_url()));

    Ok(())
}

async fn copy_tables(connection: &mut sqlx::SqliteConnection) -> laravel::Result<()> {
    for statement in [
        "INSERT OR IGNORE INTO main.settings SELECT * FROM legacy.settings",
        "INSERT OR IGNORE INTO main.s3_configs SELECT * FROM legacy.s3_configs",
        "INSERT OR IGNORE INTO main.tasks SELECT * FROM legacy.tasks",
        "INSERT OR IGNORE INTO main.task_history SELECT * FROM legacy.task_history",
    ] {
        sqlx::query(statement).execute(&mut *connection).await?;
    }

    let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM main.users")
        .fetch_one(&mut *connection)
        .await?;
    if existing == 0 {
        sqlx::query(
            "INSERT INTO main.users
                (name, username, email, password, legacy_hash, legacy_salt,
                 legacy_iterations, remember_token, created_at, updated_at)
             SELECT username, username, NULL, password_hash, password_hash, salt,
                    iterations, NULL, created_at, updated_at
             FROM legacy.auth_account
             LIMIT 1",
        )
        .execute(&mut *connection)
        .await?;
    }

    Ok(())
}
