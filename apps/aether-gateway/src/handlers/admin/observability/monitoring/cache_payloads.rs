use crate::handlers::admin::request::AdminAppState;
use crate::handlers::shared::masked_secret_display;
use crate::handlers::shared::open_auth_api_key_secret;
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
    let full_key = state
        .app()
        .decrypt_provider_catalog_key_api_key(key)
        .ok()
        .flatten()?;
    Some(masked_secret_display(&full_key, 8, 4, "***"))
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
