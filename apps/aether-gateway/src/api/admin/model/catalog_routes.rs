use crate::api::admin::model::build_admin_model_catalog_payload;
use crate::api::admin::{admin_handler, AdminContext, AdminRouteSpec, AdminRoutes};
use crate::AppState;
use crate::GatewayError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

const ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL: &str = "Admin model catalog data unavailable";

fn build_admin_model_catalog_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

async fn catalog(state: &AppState) -> Result<Response<Body>, GatewayError> {
    if !state.has_global_model_data_reader() || !state.has_provider_catalog_data_reader() {
        return Ok(build_admin_model_catalog_data_unavailable_response());
    }
    Ok(match build_admin_model_catalog_payload(state).await {
        Some(payload) => Json(payload).into_response(),
        None => build_admin_model_catalog_data_unavailable_response(),
    })
}

async fn external_models(
    state: &AppState,
    request_context: &AdminContext,
) -> Result<Response<Body>, GatewayError> {
    Ok(
        match state
            .read_admin_external_models_cache(request_context.trace_id())
            .await?
        {
            Some(payload) => Json(payload).into_response(),
            None => (
                http::StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "detail": "External models catalog unavailable" })),
            )
                .into_response(),
        },
    )
}

async fn clear_external_cache(state: &AppState) -> Result<Response<Body>, GatewayError> {
    Ok(Json(state.clear_admin_external_models_cache().await?).into_response())
}

/// Native routes for the aggregated model catalog and the external catalog cache.
pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get(
            "/api/admin/models/catalog",
            AdminRouteSpec::new("model_catalog_manage", "catalog", "admin:models"),
            admin_handler!(|state, admin, body| catalog(state)),
        )
        .get(
            "/api/admin/models/external",
            AdminRouteSpec::new("model_external_manage", "external", "admin:models"),
            admin_handler!(|state, admin, body| external_models(state, admin)),
        )
        .delete(
            "/api/admin/models/external/cache",
            AdminRouteSpec::new(
                "model_external_manage",
                "clear_external_cache",
                "admin:models",
            ),
            admin_handler!(|state, admin, body| clear_external_cache(state)),
        )
}
