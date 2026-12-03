use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// A fresh application for each test, with an isolated SQLite database that
/// Laravel rebuilds from the migrations.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("BCRYPT_ROUNDS", "4"),
            ("CACHE_STORE", "memory"),
            ("FEATURE_STORE", "memory"),
            ("MAIL_MAILER", "log"),
            ("QUEUE_CONNECTION", "sync"),
            ("SEED_DEFAULT_S3", "false"),
            ("SESSION_DRIVER", "database"),
            ("WORKFLOW_STORE", "memory"),
            ("MEGA_HOME", "storage/app/testing/mega-home"),
            ("MEGA_TEMP_DIR", "storage/app/testing/mega-tmp"),
        ])
        .refresh_database()
}
