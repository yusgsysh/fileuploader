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
    for table in ["settings", "s3_configs", "tasks", "task_history"] {
        copy_table(connection, table).await?;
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

/// Copy the columns that exist in both schemas. `SELECT *` breaks as soon as
/// either side gains a column, and silently mis-maps if column order differs.
async fn copy_table(connection: &mut sqlx::SqliteConnection, table: &str) -> laravel::Result<()> {
    let legacy_columns: Vec<String> = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(
        format!("SELECT name FROM pragma_table_info('{table}', 'legacy') ORDER BY cid"),
    ))
    .fetch_all(&mut *connection)
    .await?;
    let main_columns: Vec<String> = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
        "SELECT name FROM pragma_table_info('{table}', 'main') ORDER BY cid"
    )))
    .fetch_all(&mut *connection)
    .await?;
    let columns: Vec<String> = legacy_columns
        .into_iter()
        .filter(|column| main_columns.contains(column))
        .collect();
    if columns.is_empty() {
        return Ok(());
    }
    let list = columns
        .iter()
        .map(|column| format!("\"{}\"", column.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(", ");
    let sql =
        format!("INSERT OR IGNORE INTO main.{table} ({list}) SELECT {list} FROM legacy.{table}");
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(&mut *connection)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{Connection, SqliteConnection};

    #[tokio::test]
    async fn copies_only_columns_present_in_both_schemas() {
        let temp = tempfile::tempdir().expect("temp dir");
        let legacy_path = temp.path().join("legacy.db");

        let mut legacy =
            SqliteConnection::connect(&format!("sqlite://{}?mode=rwc", legacy_path.display()))
                .await
                .expect("legacy db");
        sqlx::query("CREATE TABLE tasks (id TEXT, url TEXT, extra TEXT)")
            .execute(&mut legacy)
            .await
            .expect("legacy schema");
        sqlx::query("INSERT INTO tasks VALUES ('1', 'https://example.com/a', 'ignored')")
            .execute(&mut legacy)
            .await
            .expect("legacy row");
        legacy.close().await.expect("close legacy");

        let mut main = SqliteConnection::connect("sqlite::memory:")
            .await
            .expect("main db");
        sqlx::query("CREATE TABLE tasks (id TEXT, url TEXT)")
            .execute(&mut main)
            .await
            .expect("main schema");
        sqlx::query("ATTACH DATABASE ? AS legacy")
            .bind(format!("file:{}?mode=ro", legacy_path.display()))
            .execute(&mut main)
            .await
            .expect("attach");

        copy_table(&mut main, "tasks").await.expect("copy");

        let (id, url): (String, String) = sqlx::query_as("SELECT id, url FROM main.tasks")
            .fetch_one(&mut main)
            .await
            .expect("copied row");
        assert_eq!(id, "1");
        assert_eq!(url, "https://example.com/a");
    }
}
