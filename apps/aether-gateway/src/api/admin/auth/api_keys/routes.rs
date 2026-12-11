//! Native routes for standalone (non-user) gateway API keys.

use super::install_routes::build_admin_create_api_key_install_session_response;
use super::mutation_routes::{
    build_admin_create_api_key_response, build_admin_delete_api_key_response,
    build_admin_toggle_api_key_response, build_admin_update_api_key_response,
};
use super::read_routes::{build_admin_api_key_detail_response, build_admin_list_api_keys_response};
use crate::api::admin::{admin_handler, AdminContext, AdminRouteSpec, AdminRoutes};
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use std::net::SocketAddr;

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("api_keys_manage", kind, "admin:api_keys")
}

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const KEYS: &str = "/api/admin/api-keys/";
    const KEY: &str = "/api/admin/api-keys/{key_id}";
    routes
        .get(
            KEYS,
            spec("list_api_keys"),
            admin_handler!(|state, admin, body| build_admin_list_api_keys_response(state, admin)),
        )
        .post(
            KEYS,
            spec("create_api_key"),
            admin_handler!(|state, admin, body| build_admin_create_api_key_response(
                state, admin, body
            )),
        )
        .get(
            "/api/admin/api-keys/{key_id}/",
            spec("api_key_detail"),
            admin_handler!(|state, admin, body| build_admin_api_key_detail_response(state, admin)),
        )
        .put(
            "/api/admin/api-keys/{key_id}/",
            spec("update_api_key"),
            admin_handler!(|state, admin, body| build_admin_update_api_key_response(
                state, admin, body
            )),
        )
        .patch(
            KEY,
            spec("toggle_api_key"),
            admin_handler!(|state, admin, body| build_admin_toggle_api_key_response(
                state, admin, body
            )),
        )
        .delete(
            KEY,
            spec("delete_api_key"),
            admin_handler!(|state, admin, body| build_admin_delete_api_key_response(state, admin)),
        )
        .post(
            "/api/admin/api-keys/{key_id}/install-sessions/",
            spec("create_api_key_install_session"),
            create_install_session,
        )
}

async fn create_install_session(
    State(state): State<AppState>,
    ConnectInfo(remote_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    admin: AdminContext,
    body: Bytes,
) -> crate::api::admin::support::AdminResult {
    build_admin_create_api_key_install_session_response(
        &state,
        &admin,
        &headers,
        &remote_addr,
        Some(&body),
    )
    .await
}
