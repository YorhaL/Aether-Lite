//! Endpoint health monitoring (`/api/admin/endpoints/health/*`) and per-key
//! RPM counters (`/api/admin/endpoints/rpm/key/*`).

use aether_db::repository::provider_catalog::StoredProviderCatalogKey;
use aether_scheduler_core::{
    count_recent_rpm_requests_for_provider_key_since,
    provider_key_circuit_payload_is_active_open_at,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::Method;
use axum::response::Response;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, Path, Query};
use crate::clock::current_unix_secs;
use crate::handlers::shared::health_monitor::{
    build_health_v2_response, build_publication_response, HealthAudience,
};
use crate::provider_key_auth::provider_key_effective_api_formats;
use crate::AppState;

const fn health(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("endpoints_health", kind, "admin:endpoints_health")
}

const fn rpm(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("endpoints_rpm", kind, "admin:endpoints_rpm")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const PUBLICATION: &str = "/api/admin/endpoints/health/v2/publication";
    const KEY_RPM: &str = "/api/admin/endpoints/rpm/key/{key_id}";
    let routes = [
        "/api/admin/endpoints/health/v2/summary",
        "/api/admin/endpoints/health/v2/objects",
        "/api/admin/endpoints/health/v2/objects/{object_id}",
        "/api/admin/endpoints/health/v2/probe",
    ]
    .into_iter()
    .fold(routes, |routes, path| {
        routes.get(path, health("health_v2"), health_v2)
    });
    routes
        .get(PUBLICATION, health("health_v2_publication"), publication)
        .put(PUBLICATION, health("health_v2_publication"), publication)
        .get(
            "/api/admin/endpoints/health/key/{key_id}",
            health("key_health"),
            key_health,
        )
        .patch(
            "/api/admin/endpoints/health/keys/{key_id}",
            health("recover_key_health"),
            recover_key_health,
        )
        .patch(
            "/api/admin/endpoints/health/keys",
            health("recover_all_keys_health"),
            recover_all_keys_health,
        )
        .get(KEY_RPM, rpm("key_rpm"), key_rpm)
        .delete(KEY_RPM, rpm("reset_key_rpm"), reset_key_rpm)
}

async fn health_v2(State(state): State<AppState>, admin: AdminContext) -> Response {
    build_health_v2_response(
        &state,
        admin.path(),
        admin.query_string(),
        HealthAudience::Admin,
    )
    .await
}

async fn publication(State(state): State<AppState>, admin: AdminContext, body: Bytes) -> Response {
    let body = (admin.method() == Method::PUT).then_some(body.as_ref());
    build_publication_response(&state, body).await
}

fn require_catalog(state: &AppState, write: bool) -> ApiResult<()> {
    let available = state.has_provider_catalog_data_reader()
        && (!write || state.has_provider_catalog_data_writer());
    match available {
        true => Ok(()),
        false => Err(ApiError::unavailable(
            "Admin endpoint health data unavailable",
        )),
    }
}

fn key_not_found(key_id: &str) -> ApiError {
    ApiError::not_found(format!("Key {key_id} 不存在"))
}

async fn find_key(state: &AppState, key_id: &str) -> ApiResult<StoredProviderCatalogKey> {
    state
        .read_provider_catalog_keys_by_ids(&[key_id.to_owned()])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| key_not_found(key_id))
}

#[derive(Deserialize)]
struct FormatQuery {
    api_format: Option<String>,
}

/// One format's entries in the key's `health_by_format` / `circuit_breaker_by_format`.
struct FormatState<'a> {
    health: Option<&'a Value>,
    circuit: Option<&'a Value>,
    open: bool,
}

impl<'a> FormatState<'a> {
    fn of(key: &'a StoredProviderCatalogKey, format: &str, now: u64) -> Self {
        let circuit = key
            .circuit_breaker_by_format
            .as_ref()
            .and_then(|map| map.get(format));
        Self {
            health: key
                .health_by_format
                .as_ref()
                .and_then(|map| map.get(format)),
            circuit,
            open: circuit
                .is_some_and(|value| provider_key_circuit_payload_is_active_open_at(value, now)),
        }
    }

    fn value(source: Option<&Value>, name: &str) -> Value {
        source
            .and_then(|value| value.get(name))
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn int(source: Option<&Value>, name: &str) -> i64 {
        source
            .and_then(|value| value.get(name)?.as_i64())
            .unwrap_or(0)
    }

    fn score(&self) -> f64 {
        self.health
            .and_then(|value| value.get("health_score")?.as_f64())
            .unwrap_or(1.0)
    }

    /// `open_at` is reported under `open_at_key`.
    fn circuit_fields(&self, open_at_key: &str) -> Map<String, Value> {
        let circuit = self.circuit;
        Map::from_iter([
            (open_at_key.into(), Self::value(circuit, "open_at")),
            (
                "next_probe_at".into(),
                Self::value(circuit, "next_probe_at"),
            ),
            (
                "half_open_until".into(),
                Self::value(circuit, "half_open_until"),
            ),
            (
                "half_open_successes".into(),
                json!(Self::int(circuit, "half_open_successes")),
            ),
            (
                "half_open_failures".into(),
                json!(Self::int(circuit, "half_open_failures")),
            ),
        ])
    }
}

async fn key_health(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
    Query(query): Query<FormatQuery>,
) -> ApiResult<Json<Value>> {
    require_catalog(&state, false)?;
    let key = find_key(&state, &key_id).await?;
    let now = current_unix_secs();
    let requests = key.request_count.unwrap_or(0);
    let successes = key.success_count.unwrap_or(0);
    let mut payload = Map::from_iter([
        ("key_id".into(), json!(key.id)),
        ("key_is_active".into(), json!(key.is_active)),
        (
            "key_statistics".into(),
            json!({
                "request_count": requests,
                "success_count": successes,
                "error_count": key.error_count.unwrap_or(requests.saturating_sub(successes)),
                "success_rate": if requests > 0 { successes as f64 / requests as f64 } else { 0.0 },
                "avg_response_time_ms": match key.total_response_time_ms {
                    Some(total) if successes > 0 => total as f64 / successes as f64,
                    _ => 0.0,
                },
            }),
        ),
    ]);
    if let Some(format) = query.api_format {
        let format_state = FormatState::of(&key, &format, now);
        payload.extend(format_state.circuit_fields("circuit_breaker_open_at"));
        payload.extend([
            ("api_format".into(), json!(format)),
            ("key_health_score".into(), json!(format_state.score())),
            (
                "key_consecutive_failures".into(),
                json!(FormatState::int(
                    format_state.health,
                    "consecutive_failures"
                )),
            ),
            (
                "key_last_failure_at".into(),
                FormatState::value(format_state.health, "last_failure_at"),
            ),
            ("circuit_breaker_open".into(), json!(format_state.open)),
        ]);
    } else {
        let mut formats = Map::new();
        let (mut any_open, mut min_score) = (false, None::<f64>);
        for format in provider_key_effective_api_formats(&key) {
            let format_state = FormatState::of(&key, &format, now);
            let score = format_state.score();
            any_open |= format_state.open;
            min_score = Some(min_score.map_or(score, |min| min.min(score)));
            let mut circuit = format_state.circuit_fields("open_at");
            circuit.insert(
                "state".into(),
                json!(if format_state.open { "open" } else { "closed" }),
            );
            circuit.insert("open".into(), json!(format_state.open));
            formats.insert(
                format,
                json!({
                    "health_score": score,
                    "error_rate": 0.0,
                    "window_size": 0,
                    "consecutive_failures": FormatState::int(format_state.health, "consecutive_failures"),
                    "last_failure_at": FormatState::value(format_state.health, "last_failure_at"),
                    "circuit_breaker": circuit,
                }),
            );
        }
        payload.extend([
            ("key_health_score".into(), json!(min_score.unwrap_or(1.0))),
            ("any_circuit_open".into(), json!(any_open)),
            ("health_by_format".into(), Value::Object(formats)),
        ]);
    }
    Ok(Json(Value::Object(payload)))
}

async fn recover_key_health(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
    Query(query): Query<FormatQuery>,
) -> ApiResult<Json<Value>> {
    require_catalog(&state, true)?;
    let key = find_key(&state, &key_id).await?;
    let (health, circuit, message, mut details) = match &query.api_format {
        Some(format) => {
            let reset = |map: &Option<Value>, value: Value| {
                let mut map = map
                    .as_ref()
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                map.insert(format.clone(), value);
                Value::Object(map)
            };
            (
                reset(
                    &key.health_by_format,
                    json!({"health_score": 1.0, "consecutive_failures": 0, "last_failure_at": null}),
                ),
                reset(
                    &key.circuit_breaker_by_format,
                    json!({
                        "open": false, "open_at": null, "next_probe_at": null,
                        "half_open_until": null, "half_open_successes": 0, "half_open_failures": 0,
                    }),
                ),
                format!("Key 的 {format} 格式已恢复"),
                json!({ "api_format": format }),
            )
        }
        None => (json!({}), json!({}), "Key 所有格式已恢复".into(), json!({})),
    };
    if !state
        .update_provider_catalog_key_health_state(&key_id, true, Some(&health), Some(&circuit))
        .await?
    {
        return Err(key_not_found(&key_id));
    }
    details["health_score"] = json!(1.0);
    details["circuit_breaker_open"] = json!(false);
    details["is_active"] = json!(true);
    Ok(Json(json!({ "message": message, "details": details })))
}

async fn recover_all_keys_health(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    require_catalog(&state, true)?;
    let provider_ids: Vec<String> = state
        .list_provider_catalog_providers(false)
        .await?
        .into_iter()
        .map(|provider| provider.id)
        .collect();
    let keys = match provider_ids.is_empty() {
        true => Vec::new(),
        false => {
            state
                .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
                .await?
        }
    };
    let empty = json!({});
    let mut recovered = Vec::new();
    for key in keys {
        let open = key
            .circuit_breaker_by_format
            .as_ref()
            .and_then(Value::as_object)
            .is_some_and(|formats| {
                formats
                    .values()
                    .any(|circuit| circuit.get("open").and_then(Value::as_bool) == Some(true))
            });
        if open
            && state
                .update_provider_catalog_key_health_state(&key.id, true, Some(&empty), Some(&empty))
                .await?
        {
            recovered.push(json!({
                "key_id": key.id,
                "key_name": key.name,
                "provider_id": key.provider_id,
                "api_formats": provider_key_effective_api_formats(&key),
            }));
        }
    }
    let message = match recovered.len() {
        0 => "没有需要恢复的 Key".to_owned(),
        count => format!("已恢复 {count} 个 Key"),
    };
    Ok(Json(json!({
        "message": message,
        "recovered_count": recovered.len(),
        "recovered_keys": recovered,
    })))
}

async fn key_rpm(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key = find_key(&state, &key_id).await?;
    let now = current_unix_secs();
    let recent = state.read_recent_request_candidates(256).await?;
    let reset_after = state.provider_key_rpm_reset_at(&key.id, now);
    let current_rpm =
        count_recent_rpm_requests_for_provider_key_since(&recent, &key.id, now, reset_after);
    Ok(Json(json!({
        "key_id": key.id,
        "current_rpm": current_rpm,
        "rpm_limit": key.rpm_limit,
    })))
}

async fn reset_key_rpm(
    State(state): State<AppState>,
    Path(key_id): Path<String>,
) -> ApiResult<Json<Value>> {
    find_key(&state, &key_id).await?;
    state.mark_provider_key_rpm_reset(&key_id, current_unix_secs());
    Ok(Json(json!({ "message": "RPM 计数已重置" })))
}
