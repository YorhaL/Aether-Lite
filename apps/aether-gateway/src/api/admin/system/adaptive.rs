//! `/api/admin/adaptive`: adaptive RPM limit learning per provider key.

use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
    StoredProviderCatalogKey,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};

use super::super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::handlers::shared::{build_proxy_error_response, unix_secs_to_rfc3339};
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

/// All adaptive endpoints read the provider catalog; mutations also write it.
/// Without it they answer the proxy-style `data_unavailable` error.
fn require_catalog(state: &AppState, write: bool) -> Result<(), Response> {
    if state.has_provider_catalog_data_reader()
        && (!write || state.has_provider_catalog_data_writer())
    {
        return Ok(());
    }
    const DETAIL: &str = "Admin adaptive data unavailable";
    let extra = Some(json!({ "error": DETAIL }));
    Err(build_proxy_error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "data_unavailable",
        DETAIL,
        extra,
    ))
}

async fn find_key(state: &AppState, key_id: &str) -> ApiResult<StoredProviderCatalogKey> {
    let keys = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_owned()])
        .await?;
    keys.into_iter()
        .next()
        .ok_or_else(|| ApiError::not_found(format!("Key {key_id} 不存在")))
}

/// Keys of one provider, or of every provider.
async fn candidate_keys(
    state: &AppState,
    provider_id: Option<String>,
) -> Result<Vec<StoredProviderCatalogKey>, GatewayError> {
    let provider_ids = match provider_id {
        Some(provider_id) => vec![provider_id],
        None => state
            .list_provider_catalog_providers(false)
            .await?
            .into_iter()
            .map(|provider| provider.id)
            .collect(),
    };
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

fn adjustments(key: &StoredProviderCatalogKey) -> Vec<Map<String, Value>> {
    let history = key.adjustment_history.as_ref().and_then(Value::as_array);
    history
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .cloned()
        .collect()
}

#[derive(Deserialize)]
struct ProviderQuery {
    provider_id: Option<String>,
}

async fn list_keys(
    State(state): State<AppState>,
    Query(query): Query<ProviderQuery>,
) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, false) {
        return Ok(response);
    }
    let keys = candidate_keys(&state, query.provider_id).await?;
    let items = keys
        .iter()
        .filter(|key| key.rpm_limit.is_none())
        .map(|key| {
            let api_formats = key.api_formats.as_ref().and_then(Value::as_array);
            let api_formats = api_formats
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            json!({
                "id": key.id,
                "name": key.name,
                "provider_id": key.provider_id,
                "api_formats": api_formats,
                "is_adaptive": true,
                "rpm_limit": key.rpm_limit,
                "effective_limit": effective_limit(key),
                "learned_rpm_limit": key.learned_rpm_limit,
                "concurrent_429_count": key.concurrent_429_count.unwrap_or(0),
                "rpm_429_count": key.rpm_429_count.unwrap_or(0),
            })
        });
    Ok(Json(items.collect::<Vec<_>>()).into_response())
}

async fn summary(State(state): State<AppState>) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, false) {
        return Ok(response);
    }
    let keys = candidate_keys(&state, None).await?;
    let adaptive = keys
        .iter()
        .filter(|key| key.rpm_limit.is_none())
        .collect::<Vec<_>>();
    let count = |field: fn(&StoredProviderCatalogKey) -> Option<u32>| {
        adaptive
            .iter()
            .map(|key| u64::from(field(key).unwrap_or(0)))
            .sum::<u64>()
    };
    let mut recent = Vec::new();
    let mut total_adjustments = 0;
    for key in &adaptive {
        let history = adjustments(key);
        total_adjustments += history.len();
        for mut adjustment in history.into_iter().rev().take(3) {
            adjustment.insert("key_id".into(), json!(key.id));
            adjustment.insert("key_name".into(), json!(key.name));
            recent.push(Value::Object(adjustment));
        }
    }
    let timestamp = |value: &Value| {
        value
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    recent.sort_by_key(|adjustment| std::cmp::Reverse(timestamp(adjustment)));
    recent.truncate(10);
    Ok(Json(json!({
        "total_adaptive_keys": adaptive.len(),
        "total_concurrent_429_errors": count(|key| key.concurrent_429_count),
        "total_rpm_429_errors": count(|key| key.rpm_429_count),
        "total_adjustments": total_adjustments,
        "recent_adjustments": recent,
    }))
    .into_response())
}

async fn key_stats(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, false) {
        return Ok(response);
    }
    let key = find_key(&state, &key_id).await?;
    let snapshot = key.status_snapshot.as_ref().and_then(Value::as_object);
    let field = |name: &str| snapshot.and_then(|value| value.get(name));
    let history = adjustments(&key);
    let adjustment_count = history.len();
    let recent = history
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
        "recent_adjustments": recent,
        "learning_confidence": field("learning_confidence"),
        "enforcement_active": field("enforcement_active"),
        "observation_count": field("observation_count").and_then(Value::as_u64).unwrap_or(0),
        "header_observation_count": field("header_observation_count").and_then(Value::as_u64).unwrap_or(0),
        "latest_upstream_limit": field("latest_upstream_limit").and_then(Value::as_u64),
    }))
    .into_response())
}

#[derive(Deserialize)]
struct ToggleMode {
    enabled: bool,
    #[serde(default)]
    fixed_limit: Option<u32>,
}

impl JsonBody for ToggleMode {
    const INVALID: &'static str = "请求数据验证失败";
}

async fn update_key(
    state: &AppState,
    key: &StoredProviderCatalogKey,
) -> ApiResult<StoredProviderCatalogKey> {
    let updated = state.update_provider_catalog_key(key).await?;
    updated.ok_or_else(|| ApiError::not_found(format!("Key {} 不存在", key.id)))
}

async fn toggle_mode(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, true) {
        return Ok(response);
    }
    let Ok(request) = serde_json::from_slice::<ToggleMode>(&body) else {
        let invalid = ToggleMode::INVALID;
        return Ok(build_proxy_error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            invalid,
            None,
        ));
    };
    let mut key = find_key(&state, &key_id).await?;
    let message = match (request.enabled, request.fixed_limit) {
        (true, _) => {
            key.rpm_limit = None;
            "已切换为自适应模式，系统将自动学习并调整 RPM 限制".to_owned()
        }
        (false, None) => {
            return Err(ApiError::bad_request(
                "禁用自适应模式时必须提供 fixed_limit 参数",
            ))
        }
        (false, Some(limit)) if !(1..=100).contains(&limit) => {
            return Err(ApiError::bad_request("fixed_limit 超出范围（1-100）"))
        }
        (false, Some(limit)) => {
            key.rpm_limit = Some(limit);
            format!("已切换为固定限制模式，RPM 限制设为 {limit}")
        }
    };
    let updated = update_key(&state, &key).await?;
    Ok(Json(json!({
        "message": message,
        "key_id": updated.id,
        "is_adaptive": updated.rpm_limit.is_none(),
        "rpm_limit": updated.rpm_limit,
        "effective_limit": effective_limit(&updated),
    }))
    .into_response())
}

#[derive(Deserialize)]
struct LimitQuery {
    #[serde(default, deserialize_with = "limit")]
    limit: Option<u32>,
}

fn limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    de::checked(deserializer, |_: &u32| true, "limit 必须是数字").map(Some)
}

async fn set_limit(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, true) {
        return Ok(response);
    }
    let limit = query
        .limit
        .ok_or_else(|| ApiError::bad_request("缺少 limit 参数"))?;
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad_request("limit 超出范围（1-100）"));
    }
    let mut key = find_key(&state, &key_id).await?;
    let previous_mode = if key.rpm_limit.is_none() {
        "adaptive"
    } else {
        "fixed"
    };
    key.rpm_limit = Some(limit);
    let updated = update_key(&state, &key).await?;
    Ok(Json(json!({
        "message": format!("已设置为固定限制模式，RPM 限制为 {limit}"),
        "key_id": updated.id,
        "is_adaptive": false,
        "rpm_limit": updated.rpm_limit,
        "previous_mode": previous_mode,
    }))
    .into_response())
}

/// Clears learned limits with optimistic concurrency against the live adaptive state.
async fn reset_learning(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
) -> ApiResult<Response> {
    if let Err(response) = require_catalog(&state, true) {
        return Ok(response);
    }
    for _ in 0..4 {
        let key = find_key(&state, &key_id).await?;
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
    ))
    .into())
}
