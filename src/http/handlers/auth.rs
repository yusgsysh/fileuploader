use laravel::auth::Auth;
use laravel::hash::{self, Password};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::validation::ValidRequest;
use serde::Serialize;

use crate::{error::AppError, models::User, services::legacy_auth};

#[derive(Debug, Serialize)]
pub struct AuthStatus {
    /// True when no account exists yet; the UI shows the initial setup form.
    pub setup_required: bool,
    pub authenticated: bool,
    pub username: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
pub struct Credentials {
    pub username: String,
    pub password: Password,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ChangeYrigpnbn {
    pub current_password: Password,
    pub new_password: Password,
}

pub async fn status(auth: Auth<User>) -> laravel::Result<Json<AuthStatus>> {
    let setup_required = User::query().count().await? == 0;
    let username = auth.user().await?.map(|user| user.username);

    Ok(Json(AuthStatus {
        setup_required,
        authenticated: username.is_some(),
        username,
    }))
}

pub async fn setup(
    auth: Auth<User>,
    request: ValidRequest<Credentials>,
) -> laravel::Result<Json<AuthStatus>> {
    if User::query().count().await? > 0 {
        return Err(AppError::conflict("管理员账号已存在，请直接登录").into());
    }

    let username = request.username.trim().to_string();
    legacy_auth::validate_credentials(&username, request.password.as_str())
        .map_err(|message| AppError::bad_request(message.to_string()))?;

    let password = hash::make(&request.password).await?;
    let user = match create!(User {
        name: username.clone(),
        username: username.clone(),
        email: None::<String>,
        password,
    })
    .await
    {
        Ok(user) => user,
        Err(err) => {
            // Another request may have won the setup race between the count
            // above and this insert (the username column is unique).
            if User::query().count().await.unwrap_or(0) > 0 {
                return Err(AppError::conflict("管理员账号已存在，请直接登录").into());
            }
            return Err(err);
        }
    };

    auth.login(&user).await?;

    Ok(Json(AuthStatus {
        setup_required: false,
        authenticated: true,
        username: Some(username),
    }))
}

pub async fn login(
    auth: Auth<User>,
    request: ValidRequest<Credentials>,
) -> laravel::Result<Json<AuthStatus>> {
    let limit = Limit::per_minute(10);
    let key = format!(
        "login:{}|{}",
        request.username.to_lowercase(),
        request.request().ip()
    );
    rate_limit::check(&key, limit).await??;

    let Some(mut user) = User::query()
        .filter(User::username.eq(request.username.trim()))
        .first()
        .await?
    else {
        rate_limit::hit(&key, limit).await?;
        return Err(AppError::Unauthorized("用户名或密码错误".into()).into());
    };

    let valid = verify_credentials(&user, &request.password).await;
    if !valid {
        rate_limit::hit(&key, limit).await?;
        return Err(AppError::Unauthorized("用户名或密码错误".into()).into());
    }

    if user.legacy_hash.is_some() {
        let password = hash::make(&request.password).await?;
        update!(user {
            password,
            legacy_hash: None::<String>,
            legacy_salt: None::<String>,
            legacy_iterations: None::<i64>,
        })
        .await?;
    }

    auth.login(&user).await?;
    rate_limit::clear(&key).await?;

    Ok(Json(AuthStatus {
        setup_required: false,
        authenticated: true,
        username: Some(user.username),
    }))
}

pub async fn logout(auth: Auth<User>) -> laravel::Result<Json<AuthStatus>> {
    auth.logout().await?;

    Ok(Json(AuthStatus {
        setup_required: false,
        authenticated: false,
        username: None,
    }))
}

pub async fn update_password(
    auth: Auth<User>,
    request: Valid<ChangeYrigpnbn>,
) -> laravel::Result<Json<AuthStatus>> {
    let Some(mut user) = auth.user().await? else {
        return Err(AppError::Unauthorized("请先登录".into()).into());
    };

    let limit = Limit::per_minute(5);
    let limit_key = format!("password:{}", user.id);
    rate_limit::check(&limit_key, limit).await??;
    if !verify_credentials(&user, &request.current_password).await {
        rate_limit::hit(&limit_key, limit).await?;
        return Err(AppError::Unauthorized("当前密码不正确".into()).into());
    }
    rate_limit::clear(&limit_key).await?;

    legacy_auth::validate_credentials(&user.username, request.new_password.as_str())
        .map_err(|message| AppError::bad_request(message.to_string()))?;

    auth.update_password(&request.new_password).await?;

    if user.legacy_hash.is_some() {
        update!(user {
            legacy_hash: None::<String>,
            legacy_salt: None::<String>,
            legacy_iterations: None::<i64>,
        })
        .await?;
    }

    Ok(Json(AuthStatus {
        setup_required: false,
        authenticated: true,
        username: Some(user.username),
    }))
}

async fn verify_credentials(user: &User, password: &Password) -> bool {
    match (&user.legacy_hash, &user.legacy_salt) {
        (Some(hash), Some(salt)) => {
            let iterations = user
                .legacy_iterations
                .unwrap_or(legacy_auth::PASSWORD_ITERATIONS as i64)
                .clamp(1, 10_000_000) as u32;

            legacy_auth::verify_password(password.as_str(), salt, iterations, hash)
        }
        _ => hash::check(password, &user.password).await,
    }
}
