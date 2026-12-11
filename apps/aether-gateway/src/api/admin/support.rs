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

/// The legacy pipeline's 404 for an admin route whose backing store is not
/// configured (the old dispatcher fell through to "Route not found").
pub(crate) fn admin_route_not_found(admin: &super::AdminContext) -> Response {
    crate::handlers::shared::build_admin_route_not_found_response(admin.public())
}

/// Normalizes the return types of domain builders into an [`AdminResult`].
pub(crate) trait IntoAdminResult {
    fn into_admin(self, admin: &super::AdminContext) -> AdminResult;
}

impl IntoAdminResult for Result<Response, GatewayError> {
    fn into_admin(self, _admin: &super::AdminContext) -> AdminResult {
        self
    }
}

/// `None` means the builder declined the request; answer like the legacy router.
impl IntoAdminResult for Result<Option<Response>, GatewayError> {
    fn into_admin(self, admin: &super::AdminContext) -> AdminResult {
        self.map(|response| response.unwrap_or_else(|| admin_route_not_found(admin)))
    }
}

/// Builds a native handler around a domain builder call. The call sees
/// `state: &AppState`, `admin: &AdminContext` and `body: Option<&Bytes>`.
macro_rules! admin_handler {
    (|$state:ident, $admin:ident, $body:ident| $call:expr) => {
        |axum::extract::State($state): axum::extract::State<crate::AppState>,
         $admin: crate::api::admin::AdminContext,
         $body: axum::body::Bytes| async move {
            #[allow(unused_variables)]
            let ($state, $admin, $body) = (&$state, &$admin, Some(&$body));
            crate::api::admin::IntoAdminResult::into_admin($call.await, $admin)
        }
    };
}
pub(crate) use admin_handler;
