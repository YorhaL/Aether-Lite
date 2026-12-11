//! `/api/admin/adaptive`: adaptive RPM limit learning per provider key.

use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
    StoredProviderCatalogKey,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::super::support::{bad_request, not_found, AdminPath, AdminResult};
use super::super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::{
    build_proxy_error_response, query_param_value, unix_secs_to_rfc3339,
};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("adaptive_manage", kind, "admin:adaptive")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get("/api/admin/adaptive/keys/", spec("list_keys"), list_keys)
        .get("/api/admin/adaptive/summary/", spec("summary"), summary)
        .get(
            "/api/admin/adaptive/keys/{key_id}/stats",
            spec("get_stats"),
            key_stats,
        )
        .patch(
            "/api/admin/adaptive/keys/{key_id}/mode",
            spec("toggle_mode"),
            toggle_mode,
        )
        .patch(
            "/api/admin/adaptive/keys/{key_id}/limit",
            spec("set_limit"),
            set_limit,
        )
        .delete(
            "/api/admin/adaptive/keys/{key_id}/learning",
            spec("reset_learning"),
            reset_learning,
        )
}

const DATA_UNAVAILABLE_DETAIL: &str = "Admin adaptive data unavailable";

fn data_unavailable() -> Response {
    build_proxy_error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "data_unavailable",
        DATA_UNAVAILABLE_DETAIL,
        Some(json!({ "error": DATA_UNAVAILABLE_DETAIL })),
    )
}

/// All adaptive endpoints read the provider catalog; mutations also write it.
fn unavailable(state: &AppState, write: bool) -> Option<Response> {
    let available = state.has_provider_catalog_data_reader()
        && (!write || state.has_provider_catalog_data_writer());
    (!available).then(data_unavailable)
}

fn key_not_found(key_id: &str) -> Response {
    not_found(format!("Key {key_id} 不存在"))
}

async fn find_key(
    state: &AppState,
    key_id: &str,
) -> Result<Option<StoredProviderCatalogKey>, GatewayError> {
    Ok(state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await?
        .into_iter()
        .next())
}

async fn candidate_keys(
    state: &AppState,
    provider_id: Option<&str>,
) -> Result<Vec<StoredProviderCatalogKey>, GatewayError> {
    if let Some(provider_id) = provider_id.filter(|value| !value.trim().is_empty()) {
        return state
            .list_provider_catalog_keys_by_provider_ids(&[provider_id.to_string()])
            .await;
    }
    let provider_ids = state
        .list_provider_catalog_providers(false)
        .await?
        .into_iter()
        .map(|provider| provider.id)
        .collect::<Vec<_>>();
    if provider_ids.is_empty() {
        return Ok(Vec::new());
    }
    state
        .list_provider_catalog_keys_by_provider_ids(&provider_ids)
        .await
}

fn effective_limit(key: &StoredProviderCatalogKey) -> Option<u32> {
    key.rpm_limit.or(key.learned_rpm_limit)
}

fn adjustment_items(value: Option<&Value>) -> Vec<Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .cloned()
        .collect()
}

fn key_payload(key: &StoredProviderCatalogKey) -> Value {
    let api_formats = key
        .api_formats
        .as_ref()
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    json!({
        "id": key.id,
        "name": key.name,
        "provider_id": key.provider_id,
        "api_formats": api_formats,
        "is_adaptive": key.rpm_limit.is_none(),
        "rpm_limit": key.rpm_limit,
        "effective_limit": effective_limit(key),
        "learned_rpm_limit": key.learned_rpm_limit,
        "concurrent_429_count": key.concurrent_429_count.unwrap_or(0),
        "rpm_429_count": key.rpm_429_count.unwrap_or(0),
    })
}

async fn list_keys(State(state): State<AppState>, admin: AdminContext) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let provider_id = query_param_value(admin.query_string(), "provider_id");
    let keys = candidate_keys(&state, provider_id.as_deref())
        .await?
        .iter()
        .filter(|key| key.rpm_limit.is_none())
        .map(key_payload)
        .collect::<Vec<_>>();
    Ok(Json(keys).into_response())
}

async fn summary(State(state): State<AppState>) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let keys = candidate_keys(&state, None).await?;
    let adaptive_keys = keys
        .iter()
        .filter(|key| key.rpm_limit.is_none())
        .collect::<Vec<_>>();
    let total_concurrent_429 = adaptive_keys
        .iter()
        .map(|key| u64::from(key.concurrent_429_count.unwrap_or(0)))
        .sum::<u64>();
    let total_rpm_429 = adaptive_keys
        .iter()
        .map(|key| u64::from(key.rpm_429_count.unwrap_or(0)))
        .sum::<u64>();
    let mut recent_adjustments = Vec::new();
    let mut total_adjustments = 0usize;
    for key in &adaptive_keys {
        let history = adjustment_items(key.adjustment_history.as_ref());
        total_adjustments += history.len();
        for mut adjustment in history.into_iter().rev().take(3) {
            adjustment.insert("key_id".to_string(), json!(key.id));
            adjustment.insert("key_name".to_string(), json!(key.name));
            recent_adjustments.push(Value::Object(adjustment));
        }
    }
    let timestamp = |value: &Value| {
        value
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    recent_adjustments.sort_by_key(|adjustment| std::cmp::Reverse(timestamp(adjustment)));
    recent_adjustments.truncate(10);
    Ok(Json(json!({
        "total_adaptive_keys": adaptive_keys.len() as u64,
        "total_concurrent_429_errors": total_concurrent_429,
        "total_rpm_429_errors": total_rpm_429,
        "total_adjustments": total_adjustments,
        "recent_adjustments": recent_adjustments,
    }))
    .into_response())
}

async fn key_stats(
    State(state): State<AppState>,
    AdminPath(key_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let Some(key) = find_key(&state, &key_id).await? else {
        return Ok(key_not_found(&key_id));
    };
    let snapshot = key.status_snapshot.as_ref().and_then(Value::as_object);
    let snapshot_field = |name: &str| snapshot.and_then(|value| value.get(name));
    let adjustments = adjustment_items(key.adjustment_history.as_ref());
    let adjustment_count = adjustments.len();
    let recent_adjustments = adjustments
        .into_iter()
        .rev()
        .take(10)
        .map(Value::Object)
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "adaptive_mode": key.rpm_limit.is_none(),
        "rpm_limit": key.rpm_limit,
        "effective_limit": effective_limit(&key),
        "learned_limit": key.learned_rpm_limit,
        "concurrent_429_count": key.concurrent_429_count.unwrap_or(0),
        "rpm_429_count": key.rpm_429_count.unwrap_or(0),
        "last_429_at": key.last_429_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "last_429_type": key.last_429_type,
        "adjustment_count": adjustment_count,
        "recent_adjustments": recent_adjustments,
        "learning_confidence": snapshot_field("learning_confidence").cloned(),
        "enforcement_active": snapshot_field("enforcement_active").cloned(),
        "observation_count": snapshot_field("observation_count").and_then(Value::as_u64).unwrap_or(0),
        "header_observation_count": snapshot_field("header_observation_count")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        "latest_upstream_limit": snapshot_field("latest_upstream_limit").and_then(Value::as_u64),
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
struct ToggleModeRequest {
    enabled: bool,
    #[serde(default)]
    fixed_limit: Option<u32>,
}

async fn toggle_mode(
    State(state): State<AppState>,
    AdminPath(key_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let Ok(request) = serde_json::from_slice::<ToggleModeRequest>(&body) else {
        return Ok(build_proxy_error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "请求数据验证失败",
            None,
        ));
    };
    let Some(mut key) = find_key(&state, &key_id).await? else {
        return Ok(key_not_found(&key_id));
    };
    let message = if request.enabled {
        key.rpm_limit = None;
        "已切换为自适应模式，系统将自动学习并调整 RPM 限制".to_string()
    } else {
        let Some(fixed_limit) = request.fixed_limit else {
            return Ok(bad_request("禁用自适应模式时必须提供 fixed_limit 参数"));
        };
        if !(1..=100).contains(&fixed_limit) {
            return Ok(bad_request("fixed_limit 超出范围（1-100）"));
        }
        key.rpm_limit = Some(fixed_limit);
        format!("已切换为固定限制模式，RPM 限制设为 {fixed_limit}")
    };
    let Some(updated) = state.update_provider_catalog_key(&key).await? else {
        return Ok(key_not_found(&key_id));
    };
    Ok(Json(json!({
        "message": message,
        "key_id": updated.id,
        "is_adaptive": updated.rpm_limit.is_none(),
        "rpm_limit": updated.rpm_limit,
        "effective_limit": effective_limit(&updated),
    }))
    .into_response())
}

async fn set_limit(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(key_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let Some(limit) = query_param_value(admin.query_string(), "limit") else {
        return Ok(bad_request("缺少 limit 参数"));
    };
    let Ok(limit) = limit.parse::<u32>() else {
        return Ok(bad_request("limit 必须是数字"));
    };
    if !(1..=100).contains(&limit) {
        return Ok(bad_request("limit 超出范围（1-100）"));
    }
    let Some(mut key) = find_key(&state, &key_id).await? else {
        return Ok(key_not_found(&key_id));
    };
    let was_adaptive = key.rpm_limit.is_none();
    key.rpm_limit = Some(limit);
    let Some(updated) = state.update_provider_catalog_key(&key).await? else {
        return Ok(key_not_found(&key_id));
    };
    Ok(Json(json!({
        "message": format!("已设置为固定限制模式，RPM 限制为 {limit}"),
        "key_id": updated.id,
        "is_adaptive": false,
        "rpm_limit": updated.rpm_limit,
        "previous_mode": if was_adaptive { "adaptive" } else { "fixed" },
    }))
    .into_response())
}

/// Clears learned limits with optimistic concurrency against the live adaptive state.
async fn reset_learning(
    State(state): State<AppState>,
    AdminPath(key_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    for _ in 0..4 {
        let Some(key) = find_key(&state, &key_id).await? else {
            return Ok(key_not_found(&key_id));
        };
        let update = ProviderCatalogKeyAdaptiveStateUpdate {
            key_id: key.id.clone(),
            expected: ProviderCatalogKeyAdaptiveState::from(&key),
            next: ProviderCatalogKeyAdaptiveState {
                learned_rpm_limit: None,
                concurrent_429_count: Some(0),
                rpm_429_count: Some(0),
                last_429_at_unix_secs: None,
                last_429_type: None,
                adjustment_history: None,
                utilization_samples: None,
                last_probe_increase_at_unix_secs: None,
                last_rpm_peak: None,
            },
            status_snapshot_patch: json!({
                "observation_count": 0,
                "header_observation_count": 0,
                "latest_upstream_limit": null,
                "learning_confidence": 0.0,
                "enforcement_active": false,
                "known_boundary": null
            }),
            updated_at_unix_secs: None,
        };
        if state
            .compare_and_update_provider_catalog_key_adaptive_state(&update)
            .await?
        {
            return Ok(
                Json(json!({ "message": "学习状态已重置", "key_id": key.id })).into_response(),
            );
        }
    }
    Err(GatewayError::Internal(format!(
        "provider key {key_id} adaptive state changed repeatedly while resetting learning"
    )))
}
