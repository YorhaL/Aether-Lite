use super::handle_users_me_routing_groups_get;
use crate::handlers::public::support::build_public_support_route_not_found_response;
use axum::{body::Body, http, response::Response};

use super::{
    base_url_from_request, handle_auth_me, handle_users_me_api_key_install_session_create,
    handle_users_me_available_models, handle_users_me_providers_get,
    handle_users_me_usage_active_get, handle_users_me_usage_get, handle_users_me_usage_heatmap_get,
    handle_users_me_usage_interval_timeline_get, resolve_authenticated_local_user,
    users_me_api_key_install_sessions_path_matches, AppState, GatewayPublicRequestContext,
};
use axum::{response::IntoResponse, Json};
use serde_json::json;

pub(crate) async fn maybe_build_local_users_me_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
    request_body: Option<&axum::body::Bytes>,
) -> Option<Response<Body>> {
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("users_me") {
        return None;
    }

    match decision.route_kind.as_deref() {
        Some("detail") if request_context.request_path == "/api/users/me" => {
            Some(handle_auth_me(state, request_context, headers).await)
        }
        Some("api_key_install_session_create")
            if users_me_api_key_install_sessions_path_matches(&request_context.request_path) =>
        {
            Some(
                handle_users_me_api_key_install_session_create(
                    state,
                    request_context,
                    headers,
                    remote_addr,
                    request_body,
                )
                .await,
            )
        }
        Some("usage") if request_context.request_path == "/api/users/me/usage" => {
            Some(handle_users_me_usage_get(state, request_context, headers).await)
        }
        Some("usage_active") if request_context.request_path == "/api/users/me/usage/active" => {
            Some(handle_users_me_usage_active_get(state, request_context, headers).await)
        }
        Some("usage_interval_timeline")
            if request_context.request_path == "/api/users/me/usage/interval-timeline" =>
        {
            Some(handle_users_me_usage_interval_timeline_get(state, request_context, headers).await)
        }
        Some("usage_heatmap") if request_context.request_path == "/api/users/me/usage/heatmap" => {
            Some(handle_users_me_usage_heatmap_get(state, request_context, headers).await)
        }
        Some("providers") if request_context.request_path == "/api/users/me/providers" => {
            Some(handle_users_me_providers_get(state, request_context, headers).await)
        }
        Some("routing_groups")
            if request_context.request_path == "/api/users/me/routing-groups" =>
        {
            Some(handle_users_me_routing_groups_get(state, request_context, headers).await)
        }
        Some("available_models")
            if request_context.request_path == "/api/users/me/available-models" =>
        {
            Some(handle_users_me_available_models(state, request_context, headers).await)
        }
        Some("client_config") if request_context.request_path == "/api/users/me/client-config" => {
            Some(
                handle_users_me_client_config_get(state, request_context, headers, remote_addr)
                    .await,
            )
        }
        _ => Some(build_public_support_route_not_found_response(
            request_context,
        )),
    }
}

pub(super) async fn handle_users_me_client_config_get(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    remote_addr: &std::net::SocketAddr,
) -> Response<Body> {
    if let Err(response) = resolve_authenticated_local_user(state, request_context, headers).await {
        return response;
    }

    let site_name = state
        .read_system_config_json_value("site_name")
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "Aether Lite".to_string());

    Json(json!({
        "base_url": base_url_from_request(headers, request_context, remote_addr),
        "site_name": site_name,
    }))
    .into_response()
}
