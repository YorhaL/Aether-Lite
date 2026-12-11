use super::{
    sanitize_public_model_capabilities, sanitize_public_model_config_for_user,
    sanitize_public_tiered_pricing, PUBLIC_CAPABILITY_DEFINITIONS,
};
use crate::control::GatewayPublicRequestContext;
use crate::handlers::shared::{
    decrypt_catalog_secret_with_fallbacks, decrypt_or_migrate_auth_api_key_secret,
    decrypt_or_migrate_system_config_secret, encrypt_catalog_secret_with_fallbacks,
    escape_admin_email_template_html, query_param_bool, query_param_optional_bool,
    query_param_value, read_admin_email_template_payload, render_admin_email_template_html,
    system_config_bool, system_config_string, unix_secs_to_rfc3339,
};
use crate::{AppState, GatewayError};
use axum::body::{Body, Bytes};
use axum::http::{self, Response};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;

#[path = "support/auth.rs"]
mod support_auth;
#[path = "support/ccswitch.rs"]
mod support_ccswitch;
#[path = "support/dashboard.rs"]
mod support_dashboard;
#[path = "support/install.rs"]
mod support_install;
#[path = "support/models.rs"]
mod support_models;
#[path = "support/monitoring.rs"]
mod support_monitoring;
#[path = "support/oauth.rs"]
mod support_oauth;
#[path = "support/test_connection.rs"]
mod support_test_connection;
#[path = "support/user_me.rs"]
mod support_user_me;
#[path = "support/wallet.rs"]
mod support_wallet;

pub(crate) use self::support_auth::auth_registration::routes as auth_registration_routes;
pub(crate) use self::support_auth::auth_session::resolve_authenticated_local_user;
pub(crate) use self::support_models::matches_model_mapping_for_models;

use self::support_auth::auth_session::{
    build_auth_wallet_summary_payload, handle_auth_me, AuthenticatedLocalUserContext,
};
pub(crate) use self::support_auth::{
    auth_email_is_verified, build_auth_json_response, build_auth_refresh_cookie_clear_header,
    consume_auth_email_registration_proof,
};
use self::support_auth::{
    build_auth_error_response, build_auth_registration_settings_payload,
    build_auth_settings_payload, extract_client_device_id, mark_sensitive_response_no_store,
    maybe_build_local_auth_response,
};
use self::support_ccswitch::maybe_build_local_ccswitch_response;
use self::support_dashboard::maybe_build_local_dashboard_response;
pub(crate) use self::support_install::{
    base_url_from_request, build_api_key_install_session_response,
    CreateApiKeyInstallSessionRequest,
};
use self::support_install::{
    handle_users_me_api_key_install_session_create, maybe_build_local_install_response,
    users_me_api_key_install_sessions_path_matches,
};
use self::support_models::{
    build_models_auth_error_response, maybe_build_local_models_response, models_api_format,
};
use self::support_monitoring::maybe_build_local_user_monitoring_response;
use self::support_oauth::maybe_build_local_oauth_response;
use self::support_test_connection::maybe_build_local_test_connection_response;
use self::support_user_me::maybe_build_local_users_me_response;

use self::support_wallet::{
    build_wallet_balance_payload_for_auth_scope, build_wallet_balance_payload_for_user,
    build_wallet_live_today_usage_payload_for_api_key,
    build_wallet_live_today_usage_payload_for_user, maybe_build_local_wallet_response,
};

pub(crate) fn build_public_support_route_not_found_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    let decision = request_context
        .control_decision
        .as_ref()
        .expect("public support response requires control decision");
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({
            "detail": "Route not found",
            "route_family": decision.route_family,
            "route_kind": decision.route_kind,
            "request_path": request_context.request_path,
        })),
    )
        .into_response()
}

pub(crate) async fn maybe_build_local_public_support_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
    client_ip: std::net::IpAddr,
    request_body: Option<&Bytes>,
) -> Option<Response<Body>> {
    let response = build_local_public_support_response(
        state,
        request_context,
        headers,
        remote_addr,
        client_ip,
        request_body,
    )
    .await?;
    Some(support_auth_cookie_policy::finalize_refresh_cookie(
        response,
        headers,
        request_context.host_header.as_deref(),
        remote_addr,
    ))
}

async fn build_local_public_support_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
    client_ip: std::net::IpAddr,
    request_body: Option<&Bytes>,
) -> Option<Response<Body>> {
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_class.as_deref() != Some("public_support") {
        return None;
    }

    if decision.route_family.as_deref() == Some("health_user") {
        let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
            Ok(value) => value,
            Err(response) => return Some(response),
        };
        return Some(
            crate::handlers::shared::health_monitor::build_health_v2_response_for_user(
                state,
                &request_context.request_path,
                request_context.request_query_string.as_deref(),
                crate::handlers::shared::health_monitor::HealthAudience::Authenticated,
                Some(&auth.user),
            )
            .await,
        );
    }

    if decision.route_family.as_deref() == Some("auth") {
        return maybe_build_local_auth_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("oauth") {
        return maybe_build_local_oauth_response(
            state,
            request_context,
            headers,
            client_ip,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("dashboard") {
        return Some(maybe_build_local_dashboard_response(state, request_context, headers).await);
    }

    if decision.route_family.as_deref() == Some("monitoring_user") {
        return maybe_build_local_user_monitoring_response(state, request_context, headers).await;
    }

    // Announcement routes are native (`api::announcements`); anything else in
    // these families that reaches the legacy classifier is unknown.
    if matches!(
        decision.route_family.as_deref(),
        Some("announcements" | "announcement_user")
    ) {
        return Some(build_public_support_route_not_found_response(
            request_context,
        ));
    }

    if decision.route_family.as_deref() == Some("wallet") {
        if let Some(response) =
            maybe_build_local_wallet_response(state, request_context, headers).await
        {
            return Some(response);
        }
        return Some(build_public_support_route_not_found_response(
            request_context,
        ));
    }

    if decision.route_family.as_deref() == Some("ccswitch") {
        if let Some(response) = maybe_build_local_ccswitch_response(state, request_context).await {
            return Some(response);
        }
        return Some(build_public_support_route_not_found_response(
            request_context,
        ));
    }

    if decision.route_family.as_deref() == Some("users_me") {
        return maybe_build_local_users_me_response(
            state,
            request_context,
            headers,
            remote_addr,
            request_body,
        )
        .await;
    }

    if decision.route_family.as_deref() == Some("install") {
        return maybe_build_local_install_response(state, request_context).await;
    }

    if decision.route_family.as_deref() == Some("models") {
        if decision.auth_context.is_none() {
            return Some(build_models_auth_error_response(
                models_api_format(request_context).unwrap_or("openai:chat"),
            ));
        }
        if let Some(response) = maybe_build_local_models_response(state, request_context).await {
            return Some(response);
        }
    }

    if decision.route_family.as_deref() == Some("auth_public") {
        if decision.route_kind.as_deref() == Some("registration_settings")
            && request_context.request_path == "/api/auth/registration-settings"
        {
            let payload = build_auth_registration_settings_payload(state).await.ok()?;
            return Some(Json(payload).into_response());
        }

        if decision.route_kind.as_deref() == Some("settings")
            && request_context.request_path == "/api/auth/settings"
        {
            let payload = build_auth_settings_payload(state).await.ok()?;
            return Some(Json(payload).into_response());
        }
    }

    if decision.route_family.as_deref() == Some("public_catalog")
        && decision.route_kind.as_deref() == Some("health_v2")
    {
        return Some(
            crate::handlers::shared::health_monitor::build_health_v2_response(
                state,
                &request_context.request_path,
                request_context.request_query_string.as_deref(),
                crate::handlers::shared::health_monitor::HealthAudience::Public,
            )
            .await,
        );
    }

    if decision.route_family.as_deref() == Some("system_catalog") {
        if decision.route_kind.as_deref() == Some("test_connection")
            && request_context.request_path == "/v1/test-connection"
        {
            return maybe_build_local_test_connection_response(state, request_context, headers)
                .await;
        }

        if decision.route_kind.as_deref() == Some("test_connection")
            && request_context.request_path == "/test-connection"
        {
            return Some(
                (
                    http::StatusCode::GONE,
                    Json(json!({
                        "detail": "Deprecated endpoint. Please use /v1/test-connection.",
                    })),
                )
                    .into_response(),
            );
        }
    }

    None
}

#[path = "support/auth_cookie_policy.rs"]
mod support_auth_cookie_policy;
