//! Verification helpers for accounts imported from the pre-rewrite store.
//!
//! Those accounts used PBKDF2-HMAC-SHA256. New accounts use Laravel's Bcrypt
//! hasher. The login handler upgrades a legacy hash to Bcrypt on first use.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use subtle::ConstantTimeEq;

const HASH_LEN: usize = 32;
const PASSWORD_MIN_LEN: usize = 8;
const PASSWORD_MAX_LEN: usize = 128;
const USERNAME_MAX_LEN: usize = 64;

pub const PASSWORD_ITERATIONS: u32 = 210_000;

pub fn new_salt() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

pub fn hash_password(password: &str, salt: &str, iterations: u32) -> String {
    let mut output = [0u8; HASH_LEN];
    pbkdf2_hmac::<Sha256>(
        password.as_bytes(),
        salt.as_bytes(),
        iterations.max(1),
        &mut output,
    );
    STANDARD.encode(output)
}

pub fn verify_password(password: &str, salt: &str, iterations: u32, expected: &str) -> bool {
    let Ok(expected) = STANDARD.decode(expected) else {
        return false;
    };
    let mut output = [0u8; HASH_LEN];
    pbkdf2_hmac::<Sha256>(
        password.as_bytes(),
        salt.as_bytes(),
        iterations.max(1),
        &mut output,
    );
    constant_time_eq(&output, &expected)
}

pub fn validate_credentials(username: &str, password: &str) -> Result<(), &'static str> {
    let username = username.trim();
    if username.is_empty() {
        return Err("用户名不能为空");
    }
    if username.len() > USERNAME_MAX_LEN {
        return Err("用户名过长");
    }
    if username.contains(':') || username.contains(char::is_whitespace) {
        return Err("用户名不能包含空格或冒号");
    }
    if password.len() < PASSWORD_MIN_LEN {
        return Err("密码至少需要 8 个字符");
    }
    if password.len() > PASSWORD_MAX_LEN {
        return Err("密码过长");
    }
    Ok(())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.ct_eq(right).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_hash_roundtrip() {
        let salt = new_salt();
        let hash = hash_password("correct horse battery staple", &salt, 1_000);
        assert!(verify_password(
            "correct horse battery staple",
            &salt,
            1_000,
            &hash
        ));
        assert!(!verify_password("wrong password", &salt, 1_000, &hash));
    }

    #[test]
    fn rejects_invalid_credentials() {
        assert!(validate_credentials("admin", "long-enough").is_ok());
        assert!(validate_credentials("", "long-enough").is_err());
        assert!(validate_credentials("ad min", "long-enough").is_err());
        assert!(validate_credentials("admin", "short").is_err());
    }
}
