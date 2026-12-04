use super::extractors::{admin_health_key_id, admin_recover_key_id};
use crate::handlers::admin::request::{AdminAppState, AdminRequestContext};
use crate::handlers::admin::shared::query_param_value;
use crate::GatewayError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

const ADMIN_ENDPOINT_HEALTH_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin endpoint health data unavailable";

fn build_admin_endpoint_health_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_ENDPOINT_HEALTH_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

pub(super) async fn maybe_build_local_admin_endpoints_health_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("endpoints_health") {
        if decision.route_kind.as_deref() == Some("health_v2") {
            return Ok(Some(
                crate::handlers::shared::health_monitor::build_health_v2_response(
                    state.app(),
                    request_context.path(),
                    request_context.query_string(),
                    crate::handlers::shared::health_monitor::HealthAudience::Admin,
                )
                .await,
            ));
        }
        if decision.route_kind.as_deref() == Some("health_v2_publication") {
            return Ok(Some(
                crate::handlers::shared::health_monitor::build_publication_response(
                    state.app(),
                    if request_context.method() == http::Method::PUT {
                        Some(request_body.map_or(&[][..], |body| body.as_ref()))
                    } else {
                        None
                    },
                )
                .await,
            ));
        }
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_summary")
        && request_context.path() == "/api/admin/endpoints/health/summary"
    {
        if !state.has_provider_catalog_data_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(payload) = state.build_admin_health_summary_payload().await else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("key_health")
        && request_context
            .request_path
            .starts_with("/api/admin/endpoints/health/key/")
    {
        if !state.has_provider_catalog_data_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(key_id) = admin_health_key_id(request_context.path()) else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": "Key 不存在" })),
                )
                    .into_response(),
            ));
        };
        let api_format = query_param_value(request_context.query_string(), "api_format");
        return Ok(Some(
            match state
                .build_admin_key_health_payload(&key_id, api_format.as_deref())
                .await
            {
                Some(payload) => Json(payload).into_response(),
                None => (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Key {key_id} 不存在") })),
                )
                    .into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("recover_key_health")
        && request_context
            .request_path
            .starts_with("/api/admin/endpoints/health/keys/")
    {
        if !state.has_provider_catalog_data_reader() || !state.has_provider_catalog_data_writer() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(key_id) = admin_recover_key_id(request_context.path()) else {
            return Ok(Some(
                (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": "Key 不存在" })),
                )
                    .into_response(),
            ));
        };
        let api_format = query_param_value(request_context.query_string(), "api_format");
        return Ok(Some(
            match state
                .recover_admin_key_health(&key_id, api_format.as_deref())
                .await
            {
                Some(payload) => Json(payload).into_response(),
                None => (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Key {key_id} 不存在") })),
                )
                    .into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("recover_all_keys_health")
        && request_context.path() == "/api/admin/endpoints/health/keys"
    {
        if !state.has_provider_catalog_data_reader() || !state.has_provider_catalog_data_writer() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(payload) = state.recover_all_admin_key_health().await else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    Ok(None)
}
