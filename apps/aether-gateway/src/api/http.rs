//! Building blocks shared by native handlers: the `{"detail": ...}` error
//! envelope, extractors that reject with it, and database access.

use std::borrow::Cow;
use std::collections::HashSet;

use aether_db::{DataLayerError, PostgresBackend};
use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::{request::Parts, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::json;

use crate::{AppState, GatewayError};

pub(crate) type ApiResult<T> = Result<T, ApiError>;

/// Handler error. Client errors render as `{"detail": ...}`; infrastructure
/// failures render through [`GatewayError`] (logged, details hidden).
#[derive(Debug)]
pub(crate) enum ApiError {
    Detail(StatusCode, Cow<'static, str>),
    Gateway(GatewayError),
    /// A complete response, e.g. a `{"detail"}` body carrying extra fields.
    Response(Response),
}

impl ApiError {
    pub(crate) fn bad_request(detail: impl Into<Cow<'static, str>>) -> Self {
        Self::Detail(StatusCode::BAD_REQUEST, detail.into())
    }

    pub(crate) fn forbidden(detail: impl Into<Cow<'static, str>>) -> Self {
        Self::Detail(StatusCode::FORBIDDEN, detail.into())
    }

    pub(crate) fn not_found(detail: impl Into<Cow<'static, str>>) -> Self {
        Self::Detail(StatusCode::NOT_FOUND, detail.into())
    }

    pub(crate) fn unavailable(detail: impl Into<Cow<'static, str>>) -> Self {
        Self::Detail(StatusCode::SERVICE_UNAVAILABLE, detail.into())
    }

    /// Logs `cause` and answers `500 {"detail": public}`.
    pub(crate) fn masked(public: &'static str) -> impl Fn(DataLayerError) -> Self {
        move |cause| {
            tracing::error!(
                event_name = "public_api_internal_error",
                error = %crate::error::redact_error_detail(&cause),
                "internal public API error hidden from client"
            );
            Self::Detail(StatusCode::INTERNAL_SERVER_ERROR, public.into())
        }
    }

    /// Write failures: rejected input is the caller's error (400), the rest is internal.
    pub(crate) fn from_write(error: DataLayerError) -> Self {
        match error {
            DataLayerError::InvalidInput(detail) => Self::bad_request(detail),
            other => other.into(),
        }
    }
}

impl From<GatewayError> for ApiError {
    fn from(error: GatewayError) -> Self {
        Self::Gateway(error)
    }
}

impl From<DataLayerError> for ApiError {
    fn from(error: DataLayerError) -> Self {
        Self::Gateway(error.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            Self::Detail(status, detail) => {
                (status, axum::Json(json!({ "detail": detail }))).into_response()
            }
            Self::Gateway(error) => error.into_response(),
            Self::Response(response) => response,
        }
    }
}

impl AppState {
    /// The PostgreSQL backend, or `503` when the gateway runs without a database.
    pub(crate) fn db(&self) -> ApiResult<&PostgresBackend> {
        self.data
            .pg()
            .ok_or_else(|| ApiError::unavailable("Database unavailable"))
    }
}

/// Query-string extractor. Like the legacy `query_param_value`, each key
/// takes its first non-empty, trimmed value; failures answer `400 {"detail"}`
/// with the deserializer's message (see [`de`] for field-level messages).
pub(crate) struct Query<T>(pub(crate) T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> ApiResult<Self> {
        let raw = parts.uri.query().unwrap_or_default();
        let mut seen = HashSet::new();
        let mut normalized = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in url::form_urlencoded::parse(raw.as_bytes()) {
            let value = value.trim();
            if !value.is_empty() && seen.insert(key.clone()) {
                normalized.append_pair(&key, value);
            }
        }
        serde_urlencoded::from_str(&normalized.finish())
            .map(Self)
            .map_err(|error| ApiError::bad_request(error.to_string()))
    }
}

/// A request body type and the `{"detail"}` it answers when the body is not valid JSON for it.
pub(crate) trait JsonBody: DeserializeOwned {
    const INVALID: &'static str;
}

/// JSON body extractor (no `Content-Type` requirement) and JSON response.
pub(crate) struct Json<T>(pub(crate) T);

impl<T: JsonBody, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> ApiResult<Self> {
        let body = Bytes::from_request(request, state)
            .await
            .map_err(|_| ApiError::bad_request(T::INVALID))?;
        serde_json::from_slice(&body)
            .map(Self)
            .map_err(|_| ApiError::bad_request(T::INVALID))
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// Like [`axum::extract::Path`], but rejects with the `{"detail"}` envelope.
pub(crate) struct Path<T>(pub(crate) T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> ApiResult<Self> {
        axum::extract::Path::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Path(value)| Self(value))
            .map_err(|rejection| ApiError::bad_request(rejection.body_text()))
    }
}

/// Field deserializers for [`Query`] structs: query values arrive as strings.
/// `?limit=&offset=` for list endpoints: `limit` is 1..=200 (default 20),
/// `offset` is non-negative (default 0). Flatten it into a list's query.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub(crate) struct Paging {
    #[serde(default = "Paging::default_limit", deserialize_with = "Paging::limit")]
    pub(crate) limit: i64,
    #[serde(default, deserialize_with = "Paging::offset")]
    pub(crate) offset: i64,
}

impl Paging {
    fn default_limit() -> i64 {
        20
    }

    fn limit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        de::checked(
            deserializer,
            |limit| (1..=200).contains(limit),
            "limit must be an integer between 1 and 200",
        )
    }

    fn offset<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        de::checked(
            deserializer,
            |offset| *offset >= 0,
            "offset must be a non-negative integer",
        )
    }
}

pub(crate) mod de {
    use std::str::FromStr;

    use serde::{de::Error, Deserialize, Deserializer};

    /// Parses the value, or fails with `message` when it is malformed or rejected by `valid`.
    pub(crate) fn checked<'de, D, T>(
        deserializer: D,
        valid: impl Fn(&T) -> bool,
        message: &'static str,
    ) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: FromStr,
    {
        String::deserialize(deserializer)?
            .parse()
            .ok()
            .filter(valid)
            .ok_or_else(|| D::Error::custom(message))
    }

    /// For `Option<Option<T>>` body fields with `#[serde(default)]`: a present
    /// `null` is `Some(None)`, an absent field stays `None`.
    pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Option::<T>::deserialize(deserializer).map(Some)
    }

    /// Parses the value; a malformed one counts as absent.
    pub(crate) fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: FromStr,
    {
        Ok(String::deserialize(deserializer)?.parse().ok())
    }

    /// `1/true/yes/on` or `0/false/no/off` (any case); anything else counts as absent.
    pub(crate) fn flag<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<bool>, D::Error> {
        Ok(
            match String::deserialize(deserializer)?
                .to_ascii_lowercase()
                .as_str()
            {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            },
        )
    }
}
