use crate::handlers::admin::request::AdminAppState;
use crate::handlers::shared::masked_secret_display;
use crate::handlers::shared::open_auth_api_key_secret;
use aether_crypto::decrypt_fernet_ciphertext;
#[cfg(test)]
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;

pub(super) fn admin_monitoring_masked_user_api_key_prefix(
    state: &AdminAppState<'_>,
    record: &aether_data::repository::auth::StoredAuthApiKeyExportRecord,
) -> Option<String> {
    let projection = open_auth_api_key_secret(state.app(), record).ok()?;
    Some(masked_secret_display(&projection.plaintext, 10, 4, "..."))
}

pub(super) fn admin_monitoring_masked_provider_key_prefix(
    state: &AdminAppState<'_>,
    key: &StoredProviderCatalogKey,
) -> Option<String> {
    let full_key = key
        .encrypted_api_key
        .as_deref()
        .and_then(|ciphertext| admin_monitoring_try_decrypt_secret(state, ciphertext))?;
    if full_key.len() <= 12 {
        Some(format!("{full_key}***"))
    } else {
        Some(format!(
            "{}***{}",
            &full_key[..8],
            &full_key[full_key.len().saturating_sub(4)..]
        ))
    }
}

fn admin_monitoring_try_decrypt_secret(
    state: &AdminAppState<'_>,
    ciphertext: &str,
) -> Option<String> {
    let ciphertext = ciphertext.trim();
    if ciphertext.is_empty() {
        return None;
    }
    let encryption_key = state.encryption_key().map(str::trim).unwrap_or("");
    if !encryption_key.is_empty() {
        if let Ok(value) = decrypt_fernet_ciphertext(encryption_key, ciphertext) {
            return Some(value);
        }
    }
    for env_key in ["AETHER_GATEWAY_DATA_ENCRYPTION_KEY", "ENCRYPTION_KEY"] {
        let Ok(candidate) = std::env::var(env_key) else {
            continue;
        };
        let candidate = candidate.trim();
        if candidate.is_empty() || candidate == encryption_key {
            continue;
        }
        if let Ok(value) = decrypt_fernet_ciphertext(candidate, ciphertext) {
            return Some(value);
        }
    }
    #[cfg(test)]
    if encryption_key != DEVELOPMENT_ENCRYPTION_KEY {
        if let Ok(value) = decrypt_fernet_ciphertext(DEVELOPMENT_ENCRYPTION_KEY, ciphertext) {
            return Some(value);
        }
    }
    None
}

pub(super) fn admin_monitoring_cache_affinity_sort_value(value: Option<&serde_json::Value>) -> f64 {
    let Some(value) = value else {
        return 0.0;
    };
    if let Some(number) = value.as_f64() {
        return number;
    }
    if let Some(number) = value.as_i64() {
        return number as f64;
    }
    if let Some(number) = value.as_u64() {
        return number as f64;
    }
    if let Some(text) = value.as_str() {
        if let Ok(number) = text.parse::<f64>() {
            return number;
        }
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text) {
            return parsed.timestamp() as f64;
        }
    }
    0.0
}
