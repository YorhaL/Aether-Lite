//! System settings and key/value configuration: `/api/admin/system/{version,
//! aws-regions,stats,settings,configs,api-formats,smtp/test}`.

pub(crate) mod configs;
pub(crate) mod model;
mod payloads;
mod smtp;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::super::support::{AdminPath, AdminResult};
use super::super::{AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::attach_admin_audit_response;
use crate::AppState;

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const SETTINGS: &str = "/api/admin/system/settings";
    const CONFIG: &str = "/api/admin/system/configs/{config_key}";
    routes
        .get("/api/admin/system/version", spec("version"), version)
        .get(
            "/api/admin/system/aws-regions",
            spec("aws_regions"),
            aws_regions,
        )
        .get("/api/admin/system/stats", spec("stats"), stats)
        .get(
            "/api/admin/system/api-formats",
            spec("api_formats"),
            api_formats,
        )
        .get(SETTINGS, spec("settings_get"), get_settings)
        .put(SETTINGS, spec("settings_set"), set_settings)
        .get(
            "/api/admin/system/configs/",
            spec("configs_list"),
            list_configs,
        )
        .get(CONFIG, spec("config_get"), get_config)
        .put(CONFIG, spec("config_set"), set_config)
        .delete(CONFIG, spec("config_delete"), delete_config)
        .post("/api/admin/system/smtp/test", spec("smtp_test"), smtp_test)
}

const AWS_REGIONS: &[&str] = &[
    "af-south-1",
    "ap-east-1",
    "ap-northeast-1",
    "ap-northeast-2",
    "ap-northeast-3",
    "ap-south-1",
    "ap-south-2",
    "ap-southeast-1",
    "ap-southeast-2",
    "ap-southeast-3",
    "ap-southeast-4",
    "ca-central-1",
    "ca-west-1",
    "eu-central-1",
    "eu-central-2",
    "eu-north-1",
    "eu-south-1",
    "eu-south-2",
    "eu-west-1",
    "eu-west-2",
    "eu-west-3",
    "il-central-1",
    "me-central-1",
    "me-south-1",
    "sa-east-1",
    "us-east-1",
    "us-east-2",
    "us-west-1",
    "us-west-2",
];

/// Domain outcome used by the settings/config helpers: payload, or a status
/// with its JSON error body.
type Outcome = Result<Value, (StatusCode, Value)>;

fn outcome_response(outcome: Outcome) -> Response {
    match outcome {
        Ok(payload) => Json(payload).into_response(),
        Err((status, payload)) => (status, Json(payload)).into_response(),
    }
}

fn audited_outcome(
    outcome: Outcome,
    event: &'static str,
    action: &'static str,
    target_type: &'static str,
    target_id: &str,
) -> Response {
    match outcome {
        Ok(payload) => attach_admin_audit_response(
            Json(payload).into_response(),
            event,
            action,
            target_type,
            target_id,
        ),
        Err((status, payload)) => (status, Json(payload)).into_response(),
    }
}

async fn version() -> Response {
    Json(json!({ "version": payloads::current_aether_version() })).into_response()
}

async fn aws_regions() -> Response {
    Json(json!({ "regions": AWS_REGIONS })).into_response()
}

async fn stats(State(state): State<AppState>) -> AdminResult {
    Ok(Json(payloads::build_admin_system_stats_payload(&state).await?).into_response())
}

async fn api_formats() -> Response {
    Json(payloads::build_admin_api_formats_payload()).into_response()
}

async fn get_settings(State(state): State<AppState>) -> AdminResult {
    Ok(Json(payloads::build_admin_system_settings_payload(&state).await?).into_response())
}

async fn set_settings(State(state): State<AppState>, body: Bytes) -> AdminResult {
    Ok(audited_outcome(
        payloads::apply_admin_system_settings_update(&state, &body).await?,
        "admin_system_settings_updated",
        "update_system_settings",
        "system_settings",
        "global",
    ))
}

async fn list_configs(State(state): State<AppState>) -> AdminResult {
    let entries = state.list_system_config_entries().await?;
    Ok(Json(configs::build_admin_system_configs_payload(&state, &entries).await?).into_response())
}

async fn get_config(
    State(state): State<AppState>,
    AdminPath(config_key): AdminPath<String>,
) -> AdminResult {
    Ok(outcome_response(
        configs::build_admin_system_config_detail_payload(&state, &config_key).await?,
    ))
}

async fn set_config(
    State(state): State<AppState>,
    AdminPath(config_key): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    Ok(audited_outcome(
        configs::apply_admin_system_config_update(&state, &config_key, &body).await?,
        "admin_system_config_updated",
        "update_system_config",
        "system_config",
        &config_key,
    ))
}

async fn delete_config(
    State(state): State<AppState>,
    AdminPath(config_key): AdminPath<String>,
) -> AdminResult {
    Ok(audited_outcome(
        configs::delete_admin_system_config(&state, &config_key).await?,
        "admin_system_config_deleted",
        "delete_system_config",
        "system_config",
        &config_key,
    ))
}

async fn smtp_test(State(state): State<AppState>, body: Bytes) -> AdminResult {
    Ok(Json(smtp::build_admin_smtp_test_payload(&state, &body).await?).into_response())
}
