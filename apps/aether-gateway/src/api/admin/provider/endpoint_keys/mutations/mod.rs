use crate::api::admin::AdminContext;
use crate::AppState;
mod batch;
mod create;
mod delete;
mod update;

use crate::GatewayError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(super) async fn maybe_handle(
    state: &AppState,
    request_context: &AdminContext,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    if let Some(response) = update::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }
    if let Some(response) = delete::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }
    if let Some(response) = batch::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }
    if let Some(response) = create::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    Ok(None)
}
