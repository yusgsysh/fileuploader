use laravel::testing::prelude::*;

#[laravel::test]
async fn health_check_reports_ok(app: Application) {
    app.get("/healthz")
        .await
        .assert_ok()
        .assert_json_path("status", "ok");
}

#[laravel::test]
async fn the_spa_shell_is_served(app: Application) {
    app.get("/").await.assert_ok();
}
