use crate::handlers::admin::request::{AdminAppState, AdminRequestContext};
use crate::GatewayError;
use axum::{
    body::{Body, Bytes},
    http,
    response::Response,
};

pub(crate) async fn maybe_build_local_admin_core_response(
    state: &AdminAppState<'_>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    if let Some(response) =
        super::management_tokens::maybe_build_local_admin_management_tokens_response(
            state,
            request_context,
            request_body,
        )
        .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = crate::handlers::admin::auth::maybe_build_local_admin_oauth_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        crate::handlers::admin::model::maybe_build_local_admin_model_catalog_response(
            state,
            request_context,
            request_body,
        )
        .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
