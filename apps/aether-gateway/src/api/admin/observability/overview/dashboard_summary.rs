use crate::api::admin::core::observability::analytics::{
    dashboard_summary_value, parse_dashboard_query,
};
use crate::api::admin::AdminContext;
use crate::AppState;
use crate::GatewayError;
use axum::{
    body::Body,
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};

pub(super) async fn response(
    state: &AppState,
    context: &AdminContext,
) -> Result<Response<Body>, GatewayError> {
    let query = match parse_dashboard_query(context.query_string()) {
        Ok(query) => query,
        Err(detail) => return Ok(super::error(StatusCode::BAD_REQUEST, &detail)),
    };
    if !state.has_usage_data_reader() {
        return Ok(super::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "dashboard statistics are unavailable",
        ));
    }
    let snapshot = match tokio::time::timeout(
        std::time::Duration::from_secs(15),
        state.data.query_dashboard_summary(&query),
    )
    .await
    {
        Ok(Ok(snapshot)) => snapshot,
        Ok(Err(error)) => return Err(GatewayError::Internal(error.to_string())),
        Err(_) => {
            return Ok(super::error(
                StatusCode::GATEWAY_TIMEOUT,
                "dashboard statistics exceeded their time budget",
            ))
        }
    };
    let mut value = dashboard_summary_value(&snapshot);
    value["concurrency"] = state
        .today_concurrency(&query.timezone)
        .map_err(GatewayError::Internal)?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(value)).into_response())
}
