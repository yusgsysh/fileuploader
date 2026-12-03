use laravel::testing::prelude::*;

fn credentials(username: &str, password: &str) -> serde_json::Value {
    json!({ "username": username, "password": password })
}

#[laravel::test]
async fn first_run_setup_creates_the_account(app: Application) {
    app.get("/api/auth/status")
        .await
        .assert_ok()
        .assert_json_path("setup_required", true)
        .assert_json_path("authenticated", false);

    let setup = app
        .post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await;
    setup
        .assert_ok()
        .assert_json_path("authenticated", true)
        .assert_json_path("username", "admin");

    app.get("/api/auth/status")
        .with_cookies_from(&setup)
        .await
        .assert_ok()
        .assert_json_path("setup_required", false)
        .assert_json_path("authenticated", true);
}

#[laravel::test]
async fn setup_can_only_run_once(app: Application) {
    app.post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await
        .assert_ok();

    app.post("/api/auth/setup")
        .json(credentials("other", "supersecret"))
        .await
        .assert_status(409);
}

#[laravel::test]
async fn setup_rejects_short_credentials(app: Application) {
    app.post("/api/auth/setup")
        .json(credentials("admin", "short"))
        .await
        .assert_bad_request();
}

#[laravel::test]
async fn login_rejects_a_wrong_password(app: Application) {
    app.post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await
        .assert_ok();

    app.post("/api/auth/login")
        .json(credentials("admin", "wrong-password"))
        .await
        .assert_unauthorized()
        .assert_json_path("error.message", "用户名或密码错误");
}

#[laravel::test]
async fn protected_endpoints_require_a_session(app: Application) {
    app.get("/api/tasks")
        .await
        .assert_unauthorized()
        .assert_json_path("error.code", "unauthorized");

    let setup = app
        .post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await;
    setup.assert_ok();

    app.get("/api/tasks")
        .with_cookies_from(&setup)
        .await
        .assert_ok();
}

#[laravel::test]
async fn logout_ends_the_session(app: Application) {
    let setup = app
        .post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await;
    setup.assert_ok();

    let logout = app.post("/api/auth/logout").with_cookies_from(&setup).await;
    logout.assert_ok();

    app.get("/api/tasks")
        .with_cookies_from(&logout)
        .await
        .assert_unauthorized();
}

#[laravel::test]
async fn password_change_rotates_the_credential(app: Application) {
    let setup = app
        .post("/api/auth/setup")
        .json(credentials("admin", "supersecret"))
        .await;
    setup.assert_ok();

    let changed = app
        .post("/api/auth/password")
        .with_cookies_from(&setup)
        .json(json!({
            "current_password": "supersecret",
            "new_password": "even-better-secret",
        }))
        .await;
    changed.assert_ok();

    app.post("/api/auth/logout")
        .with_cookies_from(&changed)
        .await
        .assert_ok();

    app.post("/api/auth/login")
        .json(credentials("admin", "supersecret"))
        .await
        .assert_unauthorized();

    app.post("/api/auth/login")
        .json(credentials("admin", "even-better-secret"))
        .await
        .assert_ok();
}
