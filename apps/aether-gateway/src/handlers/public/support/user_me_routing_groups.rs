use aether_common::routing::RoutingGroupConfig;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use super::{
    build_auth_error_response, resolve_authenticated_local_user, AppState,
    GatewayPublicRequestContext,
};
use crate::routing::selection::routing_group_is_user_visible;

pub(super) async fn handle_users_me_routing_groups_get(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
) -> Response<Body> {
    if let Err(response) = resolve_authenticated_local_user(state, request_context, headers).await {
        return response;
    }
    let Some(groups) = state.routing_groups() else {
        return build_auth_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            "策略分组目录暂不可用",
            false,
        );
    };
    let groups = match groups.list_groups().await {
        Ok(groups) => groups,
        Err(error) => {
            return build_auth_error_response(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                format!("user routing group lookup failed: {error:?}"),
                false,
            )
        }
    };
    let items = groups
        .into_iter()
        .filter(|group| group.enabled && routing_group_is_user_visible(group))
        .filter(|group| {
            serde_json::from_value::<RoutingGroupConfig>(group.config_json.clone()).is_ok()
        })
        .map(|group| {
            json!({
                "id": group.id,
                "name": group.name,
                "is_default": group.is_system_default,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"total": items.len(), "items": items})).into_response()
}
