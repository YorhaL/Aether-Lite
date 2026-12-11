use crate::constants::{
    TRUSTED_ADMIN_MANAGEMENT_TOKEN_ID_HEADER, TRUSTED_ADMIN_SESSION_ID_HEADER,
    TRUSTED_ADMIN_USER_ID_HEADER, TRUSTED_ADMIN_USER_ROLE_HEADER,
};
use crate::control::GatewayControlDecision;
use crate::control::GatewayPublicRequestContext;
use crate::headers::header_value_str;
use axum::http::{self, HeaderName};
use chrono::{SecondsFormat, Utc};
use url::form_urlencoded;

use super::OFFICIAL_EXTERNAL_MODEL_PROVIDERS;

pub(crate) fn mark_external_models_official_providers(
    value: &serde_json::Value,
) -> Option<serde_json::Value> {
    let providers = value.as_object()?;
    Some(serde_json::Value::Object(
        providers
            .iter()
            .map(|(provider_id, provider_value)| {
                let updated = match provider_value.as_object() {
                    Some(object) => {
                        let mut cloned = object.clone();
                        cloned.insert(
                            "official".to_string(),
                            serde_json::Value::Bool(
                                OFFICIAL_EXTERNAL_MODEL_PROVIDERS
                                    .iter()
                                    .any(|value| value == provider_id),
                            ),
                        );
                        serde_json::Value::Object(cloned)
                    }
                    None => provider_value.clone(),
                };
                (provider_id.clone(), updated)
            })
            .collect(),
    ))
}

pub(crate) fn security_log_url_origin(value: &str) -> String {
    let Ok(parsed) = url::Url::parse(value.trim()) else {
        return "-".to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return "-".to_string();
    }
    let Some(host) = parsed.host_str() else {
        return "-".to_string();
    };
    match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    }
}

pub(crate) fn query_param_bool(query: Option<&str>, key: &str, default: bool) -> bool {
    let Some(query) = query else {
        return default;
    };
    for (entry_key, value) in form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let normalized = value.trim().to_ascii_lowercase();
            return matches!(normalized.as_str(), "1" | "true" | "yes" | "on");
        }
    }
    default
}

pub(crate) fn query_param_optional_bool(query: Option<&str>, key: &str) -> Option<bool> {
    let query = query?;
    for (entry_key, value) in form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let normalized = value.trim().to_ascii_lowercase();
            return match normalized.as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            };
        }
    }
    None
}

pub(crate) fn query_param_value(query: Option<&str>, key: &str) -> Option<String> {
    let query = query?;
    for (entry_key, value) in form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub(crate) fn unix_secs_to_rfc3339(unix_secs: u64) -> Option<String> {
    let timestamp = i64::try_from(unix_secs).ok()?;
    Some(
        chrono::DateTime::<Utc>::from_timestamp(timestamp, 0)?
            .to_rfc3339_opts(SecondsFormat::Secs, true),
    )
}

pub(crate) fn unix_ms_to_rfc3339(unix_ms: u64) -> Option<String> {
    let secs = i64::try_from(unix_ms / 1000).ok()?;
    let nanos = ((unix_ms % 1000) * 1_000_000) as u32;
    Some(
        chrono::DateTime::<Utc>::from_timestamp(secs, nanos)?
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    )
}

pub(crate) fn json_string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .collect()
}

pub(crate) fn admin_proxy_local_requires_buffered_body(
    request_context: &GatewayPublicRequestContext,
) -> bool {
    request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            if decision.route_class.as_deref() != Some("admin_proxy") {
                return false;
            }

            match (
                decision.route_family.as_deref(),
                request_context.request_method.clone(),
                decision.route_kind.as_deref(),
            ) {
                (Some("endpoints_manage"), http::Method::POST, Some("create_provider_key"))
                | (Some("endpoints_manage"), http::Method::POST, Some("create_endpoint"))
                | (Some("endpoints_manage"), http::Method::POST, Some("batch_delete_keys"))
                | (Some("endpoints_manage"), http::Method::PUT, Some("update_key"))
                | (Some("endpoints_manage"), http::Method::PUT, Some("update_endpoint"))
                | (Some("management_tokens_manage"), http::Method::POST, Some("create_token"))
                | (Some("management_tokens_manage"), http::Method::PUT, Some("update_token"))
                | (Some("oauth_manage"), http::Method::PUT, Some("upsert_provider"))
                | (Some("oauth_manage"), http::Method::POST, Some("test_provider"))
                | (
                    Some("provider_models_manage"),
                    http::Method::POST,
                    Some("create_provider_model"),
                )
                | (
                    Some("provider_models_manage"),
                    http::Method::PATCH,
                    Some("update_provider_model"),
                )
                | (
                    Some("provider_models_manage"),
                    http::Method::POST,
                    Some("batch_create_provider_models"),
                )
                | (
                    Some("provider_models_manage"),
                    http::Method::POST,
                    Some("assign_global_models"),
                )
                | (
                    Some("provider_models_manage"),
                    http::Method::POST,
                    Some("import_from_upstream"),
                )
                | (Some("provider_query_manage"), http::Method::POST, Some("query_models"))
                | (
                    Some("api_keys_manage"),
                    http::Method::POST,
                    Some("create_api_key" | "create_api_key_install_session"),
                )
                | (Some("api_keys_manage"), http::Method::PUT, Some("update_api_key"))
                | (Some("api_keys_manage"), http::Method::PATCH, Some("toggle_api_key"))
                | (Some("users_manage"), http::Method::POST, Some("create_user"))
                | (Some("users_manage"), http::Method::POST, Some("resolve_user_selection"))
                | (Some("users_manage"), http::Method::POST, Some("batch_action_users"))
                | (Some("users_manage"), http::Method::PUT, Some("update_user"))
                | (Some("users_manage"), http::Method::POST, Some("create_user_group"))
                | (Some("users_manage"), http::Method::PUT, Some("update_user_group"))
                | (
                    Some("users_manage"),
                    http::Method::PUT,
                    Some("replace_user_group_members" | "set_default_user_group"),
                )
                | (Some("users_manage"), http::Method::POST, Some("create_user_api_key"))
                | (Some("users_manage"), http::Method::PUT, Some("update_user_api_key"))
                | (Some("users_manage"), http::Method::PATCH, Some("lock_user_api_key"))
                | (Some("usage_manage"), http::Method::POST, Some("replay"))
                | (Some("global_models_manage"), http::Method::POST, Some("create_global_model"))
                | (
                    Some("global_models_manage"),
                    http::Method::PATCH,
                    Some("update_global_model"),
                )
                | (
                    Some("global_models_manage"),
                    http::Method::POST,
                    Some("batch_delete_global_models"),
                )
                | (Some("global_models_manage"), http::Method::POST, Some("assign_to_providers"))
                | (Some("providers_manage"), http::Method::POST, Some("create_provider"))
                | (Some("providers_manage"), http::Method::PATCH, Some("update_provider")) => true,
                _ => false,
            }
        })
}

pub(crate) fn public_support_local_requires_buffered_body(
    request_context: &GatewayPublicRequestContext,
) -> bool {
    request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            if decision.route_class.as_deref() != Some("public_support") {
                return false;
            }

            matches!(
                (
                    decision.route_family.as_deref(),
                    request_context.request_method.clone(),
                    decision.route_kind.as_deref(),
                ),
                (
                    Some("auth"),
                    http::Method::POST,
                    Some(
                        "login"
                            | "register"
                            | "send_verification_code"
                            | "verify_email"
                            | "verification_status"
                    ),
                ) | (
                    Some("users_me"),
                    http::Method::PUT,
                    Some(
                        "update_detail"
                            | "model_capabilities_update"
                            | "preferences_update"
                            | "api_key_update"
                            | "management_token_update"
                            | "api_key_providers_update"
                            | "api_key_capabilities_update",
                    ),
                ) | (
                    Some("users_me"),
                    http::Method::PATCH,
                    Some("password" | "session_update" | "api_key_patch"),
                ) | (
                    Some("users_me"),
                    http::Method::POST,
                    Some(
                        "api_keys_create"
                            | "api_key_install_session_create"
                            | "management_tokens_create",
                    ),
                )
            )
        })
}

pub(crate) fn local_proxy_route_requires_buffered_body(
    request_context: &GatewayPublicRequestContext,
) -> bool {
    admin_proxy_local_requires_buffered_body(request_context)
        || public_support_local_requires_buffered_body(request_context)
}
