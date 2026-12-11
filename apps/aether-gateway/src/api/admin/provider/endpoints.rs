//! `/api/admin/endpoints`: provider endpoints and their header/body rules.

use std::collections::BTreeMap;

use aether_ai::formats::{api_format_permission_covers, normalize_api_format_alias};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use chrono::{TimeZone, Utc};
use serde_json::{json, Value};

use super::redaction::{
    admin_secret_safe_body_rules, admin_secret_safe_header_rules, admin_secret_safe_json,
    admin_secret_safe_url,
};
use super::write::{
    build_admin_update_provider_endpoint_record, now_unix_secs, AdminProviderEndpointCreateRequest,
    AdminProviderEndpointUpdatePatch,
};
use super::{find_endpoint, find_provider, Db, Paging};
use crate::api::ai::admin_default_body_rules_for_signature;
use crate::api::http::{ApiError, ApiResult, Json, Path, Query};
use crate::handlers::shared::{
    attach_admin_audit_response, mark_sensitive_admin_response_no_store,
};
use crate::AppState;

/// Counts, per endpoint format, the keys allowed to serve it (all and active).
pub(crate) fn endpoint_key_counts_by_format(
    endpoints: &[StoredProviderCatalogEndpoint],
    keys: &[StoredProviderCatalogKey],
) -> (BTreeMap<String, usize>, BTreeMap<String, usize>) {
    let mut formats = Vec::new();
    for endpoint in endpoints {
        let format = normalize_api_format_alias(&endpoint.api_format);
        if !formats.contains(&format) {
            formats.push(format);
        }
    }
    let (mut total, mut active) = (BTreeMap::new(), BTreeMap::new());
    for key in keys {
        let unrestricted = key.api_formats.as_ref().is_none_or(Value::is_null);
        let allowed = key
            .api_formats
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(normalize_api_format_alias)
            .collect::<Vec<_>>();
        for format in formats.iter().filter(|format| {
            unrestricted
                || allowed
                    .iter()
                    .any(|allowed| api_format_permission_covers(allowed, format))
        }) {
            *total.entry(format.clone()).or_insert(0) += 1;
            if key.is_active {
                *active.entry(format.clone()).or_insert(0) += 1;
            }
        }
    }
    (total, active)
}

fn endpoint_view(
    endpoint: &StoredProviderCatalogEndpoint,
    provider_name: &str,
    keys: &[StoredProviderCatalogKey],
    now: u64,
) -> Value {
    let (total, active) = endpoint_key_counts_by_format(std::slice::from_ref(endpoint), keys);
    let format = normalize_api_format_alias(&endpoint.api_format);
    let timestamp = |value: Option<u64>| {
        Utc.timestamp_opt(value.unwrap_or(now) as i64, 0)
            .single()
            .map(|time| Value::String(time.to_rfc3339()))
            .unwrap_or(Value::Null)
    };
    json!({
        "id": endpoint.id,
        "provider_id": endpoint.provider_id,
        "provider_name": provider_name,
        "api_format": endpoint.api_format,
        "base_url": admin_secret_safe_url(Some(&endpoint.base_url)),
        "custom_path": endpoint.custom_path,
        "header_rules": admin_secret_safe_header_rules(endpoint.header_rules.as_ref()),
        "body_rules": admin_secret_safe_body_rules(endpoint.body_rules.as_ref()),
        "max_retries": endpoint.max_retries.unwrap_or(2),
        "is_active": endpoint.is_active,
        "config": endpoint.config.as_ref().map(|value| admin_secret_safe_json(Some(value))),
        "total_keys": total.get(&format).copied().unwrap_or(0),
        "active_keys": active.get(&format).copied().unwrap_or(0),
        "created_at": timestamp(endpoint.created_at_unix_ms),
        "updated_at": timestamp(endpoint.updated_at_unix_secs),
    })
}

async fn provider_keys(state: &AppState, provider_id: &str) -> Vec<StoredProviderCatalogKey> {
    state
        .list_provider_catalog_keys_by_provider_ids(&[provider_id.to_string()])
        .await
        .unwrap_or_default()
}

pub(super) async fn list(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let mut endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .unwrap_or_default();
    endpoints.sort_by(|a, b| {
        b.created_at_unix_ms
            .unwrap_or_default()
            .cmp(&a.created_at_unix_ms.unwrap_or_default())
            .then_with(|| a.id.cmp(&b.id))
    });
    let keys = provider_keys(&state, &provider.id).await;
    let now = now_unix_secs();
    let limit = paging.limit.filter(|limit| *limit > 0).unwrap_or(100);
    let items = endpoints
        .iter()
        .skip(paging.skip())
        .take(limit)
        .map(|endpoint| endpoint_view(endpoint, &provider.name, &keys, now))
        .collect();
    Ok(Json(Value::Array(items)))
}

pub(super) async fn detail(
    State(state): State<AppState>,
    _: Db,
    Path(endpoint_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let endpoint = find_endpoint(&state, &endpoint_id).await?;
    let provider = find_provider(&state, &endpoint.provider_id)
        .await
        .map_err(|_| ApiError::not_found(format!("Endpoint {endpoint_id} 不存在")))?;
    let keys = provider_keys(&state, &provider.id).await;
    Ok(Json(endpoint_view(
        &endpoint,
        &provider.name,
        &keys,
        now_unix_secs(),
    )))
}

pub(super) async fn create(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(payload): Json<AdminProviderEndpointCreateRequest>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let record = state
        .build_admin_create_provider_endpoint_record(&provider, payload)
        .await
        .map_err(ApiError::bad_request)?;
    let created = state
        .create_provider_catalog_endpoint(&record)
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin endpoint data unavailable"))?;
    Ok(Json(endpoint_view(
        &created,
        &provider.name,
        &[],
        now_unix_secs(),
    )))
}

pub(super) async fn update(
    State(state): State<AppState>,
    _: Db,
    Path(endpoint_id): Path<String>,
    Json(patch): Json<AdminProviderEndpointUpdatePatch>,
) -> ApiResult<Json<Value>> {
    let existing = find_endpoint(&state, &endpoint_id).await?;
    let provider = find_provider(&state, &existing.provider_id).await?;
    let record = build_admin_update_provider_endpoint_record(&existing, patch)
        .map_err(ApiError::bad_request)?;
    let updated = state
        .update_provider_catalog_endpoint(&record)
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin endpoint data unavailable"))?;
    let keys = provider_keys(&state, &provider.id).await;
    Ok(Json(endpoint_view(
        &updated,
        &provider.name,
        &keys,
        now_unix_secs(),
    )))
}

/// Deletes the endpoint and drops its format from the provider's keys.
pub(super) async fn delete(
    State(state): State<AppState>,
    _: Db,
    Path(endpoint_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let endpoint = find_endpoint(&state, &endpoint_id).await?;
    let now = now_unix_secs();
    let mut affected_keys_count = 0usize;
    for mut key in provider_keys(&state, &endpoint.provider_id).await {
        let Some(formats) = key.api_formats.as_ref().and_then(Value::as_array) else {
            continue;
        };
        let formats = formats.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        if !formats.contains(&endpoint.api_format.as_str()) {
            continue;
        }
        let remaining = formats
            .into_iter()
            .filter(|format| *format != endpoint.api_format)
            .map(|format| Value::String(format.to_string()))
            .collect();
        key.api_formats = Some(Value::Array(remaining));
        key.updated_at_unix_secs = Some(now);
        state
            .update_provider_catalog_key(&key)
            .await?
            .ok_or_else(|| ApiError::unavailable("Admin endpoint data unavailable"))?;
        affected_keys_count += 1;
    }
    if !state.delete_provider_catalog_endpoint(&endpoint_id).await? {
        return Err(ApiError::not_found(format!(
            "Endpoint {endpoint_id} 不存在"
        )));
    }
    Ok(Json(json!({
        "message": format!("Endpoint {endpoint_id} 已删除"),
        "affected_keys_count": affected_keys_count,
    })))
}

/// Plaintext header/body/response-header rules (an `admin`-level permission).
pub(super) async fn reveal_rules(
    State(state): State<AppState>,
    _: Db,
    Path(endpoint_id): Path<String>,
) -> ApiResult<Response> {
    let endpoint = find_endpoint(&state, &endpoint_id)
        .await
        .map_err(|_| ApiError::not_found("Endpoint 不存在"))?;
    let rules =
        |value: Option<&Value>| value.and_then(Value::as_array).cloned().unwrap_or_default();
    let response_rules = endpoint
        .config
        .as_ref()
        .and_then(|c| c.get("response_header_rules"));
    let payload = json!({
        "header_rules": rules(endpoint.header_rules.as_ref()),
        "body_rules": rules(endpoint.body_rules.as_ref()),
        "response_header_rules": rules(response_rules),
    });
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(payload).into_response(),
            "admin_endpoint_rules_revealed",
            "reveal_endpoint_rules",
            "provider_endpoint",
            &endpoint_id,
        ),
    ))
}

pub(super) async fn default_body_rules(Path(api_format): Path<String>) -> ApiResult<Json<Value>> {
    let api_format = api_format.trim();
    let (api_format, body_rules) = admin_default_body_rules_for_signature(api_format)
        .ok_or_else(|| ApiError::bad_request(format!("无效的 api_format: {api_format}")))?;
    Ok(Json(
        json!({ "api_format": api_format, "body_rules": body_rules }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(api_format: &str, is_active: bool) -> StoredProviderCatalogEndpoint {
        let mut endpoint = StoredProviderCatalogEndpoint::new(
            api_format.into(),
            "provider-1".into(),
            api_format.into(),
            None,
            None,
            true,
        )
        .expect("endpoint should build");
        endpoint.is_active = is_active;
        endpoint
    }

    fn key(id: &str, api_formats: Option<Value>) -> StoredProviderCatalogKey {
        let mut key = StoredProviderCatalogKey::new(
            id.into(),
            "provider-1".into(),
            id.into(),
            "api_key".into(),
            None,
            true,
        )
        .expect("key should build");
        key.api_formats = api_formats;
        key
    }

    #[test]
    fn key_counts_follow_one_way_format_permissions() {
        let keys = [
            key("responses", Some(json!(["openai:responses"]))),
            key("search", Some(json!(["openai:search"]))),
            key("unrestricted", None),
            key("empty-scope", Some(json!([]))),
        ];
        let endpoints = [
            endpoint("openai:responses", true),
            endpoint("openai:search", true),
        ];
        let (total, active) = endpoint_key_counts_by_format(&endpoints, &keys);
        assert_eq!(total.get("openai:responses"), Some(&2));
        assert_eq!(total.get("openai:search"), Some(&3));
        assert_eq!(active, total);

        // Inactive endpoints still count the keys scoped to them.
        let (total, _) =
            endpoint_key_counts_by_format(&[endpoint("openai:chat", false)], &keys[2..]);
        assert_eq!(total.get("openai:chat"), Some(&1));
    }
}
