use std::net::IpAddr;

use aether_db::management_tokens::ManagementToken;
use aether_db::repository::users::StoredUserAuthRecord;
use axum::http::{self, HeaderMap};
use sha2::{Digest, Sha256};

use crate::AppState;

const MANAGEMENT_TOKEN_MAX_LEN: usize = 512;

#[derive(Debug, Clone)]
pub(crate) struct AuthenticatedManagementToken {
    pub(crate) token: ManagementToken,
    pub(crate) user: StoredUserAuthRecord,
    pub(crate) permissions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManagementTokenAuthError {
    Missing,
    Invalid,
    Unavailable,
}

pub(crate) async fn authenticate_management_token(
    state: &AppState,
    headers: &HeaderMap,
    remote_ip: IpAddr,
) -> Result<AuthenticatedManagementToken, ManagementTokenAuthError> {
    use ManagementTokenAuthError::{Invalid, Unavailable};

    let bearer = extract_unique_management_token_bearer(headers)?;
    let Some(db) = state.pg() else {
        return Err(Invalid);
    };
    let token = db
        .management_tokens()
        .find_by_hash(&hash_management_token(bearer))
        .await
        .map_err(|_| Unavailable)?
        .ok_or(Invalid)?;
    let now = chrono::Utc::now();
    if !token.is_active
        || token.expires_at.is_some_and(|expires_at| expires_at <= now)
        || !crate::handlers::shared::json_ip_rules_allow(token.allowed_ips.as_ref(), remote_ip)
    {
        return Err(Invalid);
    }

    let user = state
        .find_user_auth_by_id(&token.user_id)
        .await
        .map_err(|_| Unavailable)?
        .ok_or(Invalid)?;
    if !user.is_active || user.is_deleted || !crate::roles::can_access_admin_console(&user.role) {
        return Err(Invalid);
    }

    let permissions =
        crate::control::management_token_permission_keys_from_value(token.permissions.as_ref())
            .map_err(|_| Invalid)?
            .unwrap_or_else(crate::control::legacy_full_management_token_permissions);

    Ok(AuthenticatedManagementToken {
        token,
        user,
        permissions,
    })
}

fn extract_unique_management_token_bearer(
    headers: &HeaderMap,
) -> Result<&str, ManagementTokenAuthError> {
    let mut values = headers.get_all(http::header::AUTHORIZATION).iter();
    let value = values.next().ok_or(ManagementTokenAuthError::Missing)?;
    if values.next().is_some() {
        return Err(ManagementTokenAuthError::Invalid);
    }
    let value = value
        .to_str()
        .map_err(|_| ManagementTokenAuthError::Invalid)?;
    let (scheme, token) = value
        .split_once(' ')
        .ok_or(ManagementTokenAuthError::Invalid)?;
    let token = token.trim();
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.len() > MANAGEMENT_TOKEN_MAX_LEN
        || (!token.starts_with("ae-") && !token.starts_with("ae_"))
        || token.chars().any(char::is_whitespace)
    {
        return Err(ManagementTokenAuthError::Invalid);
    }
    Ok(token)
}

fn hash_management_token(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::{extract_unique_management_token_bearer, ManagementTokenAuthError};
    use axum::http::{header, HeaderMap, HeaderValue};

    #[test]
    fn extracts_one_case_insensitive_bearer_value() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bEaReR ae-valid-token"),
        );
        assert_eq!(
            extract_unique_management_token_bearer(&headers),
            Ok("ae-valid-token")
        );
    }

    #[test]
    fn rejects_duplicate_or_ambiguous_authorization() {
        let mut headers = HeaderMap::new();
        headers.append(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer ae-first"),
        );
        headers.append(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer ae-second"),
        );
        assert_eq!(
            extract_unique_management_token_bearer(&headers),
            Err(ManagementTokenAuthError::Invalid)
        );

        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer ae-valid extra"),
        );
        assert_eq!(
            extract_unique_management_token_bearer(&headers),
            Err(ManagementTokenAuthError::Invalid)
        );
    }
}
