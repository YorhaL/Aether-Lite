use crate::api::admin::AdminContext;
use crate::AppState;
use crate::GatewayError;
use axum::{
    body::{Body, Bytes},
    http::Response,
};

pub(super) async fn maybe_build_local_admin_provider_query_response(
    state: &AppState,
    request_context: &AdminContext,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    state
        .maybe_build_admin_provider_query_route_response(request_context, request_body)
        .await
}
