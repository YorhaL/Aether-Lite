//! Endpoint health monitoring (`/api/admin/endpoints/health/*`) and per-key
//! RPM counters (`/api/admin/endpoints/rpm/key/*`).

mod key_health;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::support::{not_found, service_unavailable, AdminPath, AdminResult};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::health_monitor::{
    build_health_v2_response, build_publication_response, HealthAudience,
};
use crate::handlers::shared::query_param_value;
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
        .get(
            PUBLICATION,
            health("health_v2_publication"),
            health_publication,
        )
        .put(
            PUBLICATION,
            health("health_v2_publication"),
            health_publication,
        )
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

fn health_data_unavailable() -> Response {
    service_unavailable("Admin endpoint health data unavailable")
}

fn key_not_found(key_id: &str) -> Response {
    not_found(format!("Key {key_id} 不存在"))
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

async fn health_publication(
    State(state): State<AppState>,
    admin: AdminContext,
    body: Bytes,
) -> Response {
    let body = (admin.method() == Method::PUT).then_some(body.as_ref());
    build_publication_response(&state, body).await
}

async fn key_health(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(key_id): AdminPath<String>,
) -> Response {
    if !state.has_provider_catalog_data_reader() {
        return health_data_unavailable();
    }
    let api_format = query_param_value(admin.query_string(), "api_format");
    match key_health::build_admin_key_health_payload(&state, &key_id, api_format.as_deref()).await {
        Some(payload) => Json(payload).into_response(),
        None => key_not_found(&key_id),
    }
}

fn provider_catalog_writable(state: &AppState) -> bool {
    state.has_provider_catalog_data_reader() && state.has_provider_catalog_data_writer()
}

async fn recover_key_health(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(key_id): AdminPath<String>,
) -> Response {
    if !provider_catalog_writable(&state) {
        return health_data_unavailable();
    }
    let api_format = query_param_value(admin.query_string(), "api_format");
    match key_health::recover_admin_key_health(&state, &key_id, api_format.as_deref()).await {
        Some(payload) => Json(payload).into_response(),
        None => key_not_found(&key_id),
    }
}

async fn recover_all_keys_health(State(state): State<AppState>) -> Response {
    if !provider_catalog_writable(&state) {
        return health_data_unavailable();
    }
    match key_health::recover_all_admin_key_health(&state).await {
        Some(payload) => Json(payload).into_response(),
        None => health_data_unavailable(),
    }
}

async fn key_rpm(State(state): State<AppState>, AdminPath(key_id): AdminPath<String>) -> Response {
    match key_health::build_admin_key_rpm_payload(&state, &key_id).await {
        Some(payload) => Json(payload).into_response(),
        None => key_not_found(&key_id),
    }
}

async fn reset_key_rpm(
    State(state): State<AppState>,
    AdminPath(key_id): AdminPath<String>,
) -> AdminResult {
    if state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
        .await?
        .is_empty()
    {
        return Ok(key_not_found(&key_id));
    }
    state.mark_provider_key_rpm_reset(&key_id, crate::clock::current_unix_secs());
    Ok(Json(json!({ "message": "RPM 计数已重置" })).into_response())
}
