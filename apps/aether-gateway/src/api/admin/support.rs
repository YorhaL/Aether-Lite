//! Small building blocks shared by native admin handlers.

use axum::extract::{FromRequestParts, Path};
use axum::http::{request::Parts, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::GatewayError;

/// Result type of native admin handlers. Domain errors are plain responses;
/// infrastructure failures surface as [`GatewayError`].
pub(crate) type AdminResult = Result<Response, GatewayError>;

/// `{"detail": ...}` error response, the admin API's error envelope.
pub(crate) fn detail_response(status: StatusCode, detail: impl Into<String>) -> Response {
    (status, Json(json!({ "detail": detail.into() }))).into_response()
}

pub(crate) fn bad_request(detail: impl Into<String>) -> Response {
    detail_response(StatusCode::BAD_REQUEST, detail)
}

pub(crate) fn not_found(detail: impl Into<String>) -> Response {
    detail_response(StatusCode::NOT_FOUND, detail)
}

pub(crate) fn service_unavailable(detail: impl Into<String>) -> Response {
    detail_response(StatusCode::SERVICE_UNAVAILABLE, detail)
}

/// Parses a JSON request body; `Err` carries the ready-made 400 response.
pub(crate) fn parse_json<T: DeserializeOwned>(
    body: &[u8],
    invalid_detail: &str,
) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|_| bad_request(invalid_detail))
}

/// Like [`axum::extract::Path`], but rejects with the admin `{"detail"}` envelope.
pub(crate) struct AdminPath<T>(pub(crate) T);

impl<T, S> FromRequestParts<S> for AdminPath<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Path::<T>::from_request_parts(parts, state)
            .await
            .map(|Path(value)| Self(value))
            .map_err(|rejection| bad_request(rejection.body_text()))
    }
}
