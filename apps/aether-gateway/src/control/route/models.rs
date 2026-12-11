//! Model listing routes (`/v1/models`, `/v1beta/models`, `/codex/models`).
//!
//! They stay on the proxy pipeline because their auth signature is detected
//! from the client's AI credentials. Every other public/user endpoint is a
//! native Axum route (`api::public`).

use super::{classified, is_gemini_models_route, is_gemini_operation_route, ClassifiedRoute};

pub(super) fn classify_models_route(
    method: &http::Method,
    normalized_path: &str,
    public_models_auth_signature: &str,
) -> Option<ClassifiedRoute> {
    if method == http::Method::GET && matches!(normalized_path, "/codex/models" | "/codex/models/")
    {
        Some(classified(
            "public_support",
            "models",
            "codex_catalog",
            "openai:responses",
            false,
        ))
    } else if method == http::Method::GET && normalized_path == "/v1/models" {
        Some(classified(
            "public_support",
            "models",
            "list",
            public_models_auth_signature,
            false,
        ))
    } else if method == http::Method::GET
        && normalized_path.starts_with("/v1/models/")
        && !is_gemini_models_route(normalized_path)
        && !is_gemini_operation_route(normalized_path)
    {
        Some(classified(
            "public_support",
            "models",
            "detail",
            public_models_auth_signature,
            false,
        ))
    } else if method == http::Method::GET && normalized_path == "/v1beta/models" {
        Some(classified(
            "public_support",
            "models",
            "list",
            public_models_auth_signature,
            false,
        ))
    } else if method == http::Method::GET
        && normalized_path.starts_with("/v1beta/models/")
        && !is_gemini_models_route(normalized_path)
        && !is_gemini_operation_route(normalized_path)
    {
        Some(classified(
            "public_support",
            "models",
            "detail",
            public_models_auth_signature,
            false,
        ))
    } else {
        None
    }
}
