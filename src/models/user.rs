use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::model;
use laravel::time::Timestamp;

/// The single administrator account that may use the application.
///
/// Authentication is Laravel's session guard. The `legacy_*` columns let an
/// account imported from the pre-rewrite PBKDF2 store sign in once; the handler
/// verifies the old hash, writes a Bcrypt hash, and clears those columns.
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    #[auth(username)]
    pub username: String,
    pub email: Option<String>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub legacy_hash: Option<String>,
    #[serde(skip)]
    pub legacy_salt: Option<String>,
    #[serde(skip)]
    pub legacy_iterations: Option<i64>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
