//! Native routes for users, user groups, sessions and per-user API keys.

use super::{
    build_admin_create_user_api_key_response, build_admin_create_user_group_response,
    build_admin_create_user_response, build_admin_delete_user_api_key_response,
    build_admin_delete_user_group_response, build_admin_delete_user_response,
    build_admin_delete_user_session_response, build_admin_delete_user_sessions_response,
    build_admin_get_user_response, build_admin_list_user_api_keys_response,
    build_admin_list_user_group_members_response, build_admin_list_user_groups_response,
    build_admin_list_user_sessions_response, build_admin_list_users_response,
    build_admin_replace_user_group_members_response, build_admin_resolve_user_selection_response,
    build_admin_reveal_user_api_key_response, build_admin_set_default_user_group_response,
    build_admin_toggle_user_api_key_lock_response, build_admin_update_user_api_key_response,
    build_admin_update_user_group_response, build_admin_update_user_response,
    build_admin_user_batch_action_response,
};
use crate::api::admin::{admin_handler, AdminRouteSpec, AdminRoutes};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("users_manage", kind, "admin:users")
}

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const GROUPS: &str = "/api/admin/user-groups/";
    const GROUP: &str = "/api/admin/user-groups/{group_id}";
    const GROUP_MEMBERS: &str = "/api/admin/user-groups/{group_id}/members";
    const USERS: &str = "/api/admin/users/";
    const USER: &str = "/api/admin/users/{user_id}";
    const SESSIONS: &str = "/api/admin/users/{user_id}/sessions";
    const API_KEYS: &str = "/api/admin/users/{user_id}/api-keys";
    const API_KEY: &str = "/api/admin/users/{user_id}/api-keys/{key_id}";
    routes
        .get(
            GROUPS,
            spec("list_user_groups"),
            admin_handler!(|state, admin, body| build_admin_list_user_groups_response(state)),
        )
        .post(
            GROUPS,
            spec("create_user_group"),
            admin_handler!(|state, admin, body| build_admin_create_user_group_response(
                state, body
            )),
        )
        .put(
            "/api/admin/user-groups/default/",
            spec("set_default_user_group"),
            admin_handler!(
                |state, admin, body| build_admin_set_default_user_group_response(state, body)
            ),
        )
        .put(
            GROUP,
            spec("update_user_group"),
            admin_handler!(|state, admin, body| build_admin_update_user_group_response(
                state, admin, body
            )),
        )
        .delete(
            GROUP,
            spec("delete_user_group"),
            admin_handler!(|state, admin, body| build_admin_delete_user_group_response(
                state, admin
            )),
        )
        .get(
            GROUP_MEMBERS,
            spec("list_user_group_members"),
            admin_handler!(
                |state, admin, body| build_admin_list_user_group_members_response(state, admin)
            ),
        )
        .put(
            GROUP_MEMBERS,
            spec("replace_user_group_members"),
            admin_handler!(|state, admin, body| {
                build_admin_replace_user_group_members_response(state, admin, body)
            }),
        )
        .get(
            USERS,
            spec("list_users"),
            admin_handler!(|state, admin, body| build_admin_list_users_response(state, admin)),
        )
        .post(
            USERS,
            spec("create_user"),
            admin_handler!(|state, admin, body| build_admin_create_user_response(
                state, admin, body
            )),
        )
        .post(
            "/api/admin/users/resolve-selection/",
            spec("resolve_user_selection"),
            admin_handler!(|state, admin, body| {
                build_admin_resolve_user_selection_response(state, admin, body)
            }),
        )
        .post(
            "/api/admin/users/batch-action/",
            spec("batch_action_users"),
            admin_handler!(|state, admin, body| build_admin_user_batch_action_response(
                state, admin, body
            )),
        )
        .get(
            USER,
            spec("get_user"),
            admin_handler!(|state, admin, body| build_admin_get_user_response(state, admin)),
        )
        .put(
            USER,
            spec("update_user"),
            admin_handler!(|state, admin, body| build_admin_update_user_response(
                state, admin, body
            )),
        )
        .delete(
            USER,
            spec("delete_user"),
            admin_handler!(|state, admin, body| build_admin_delete_user_response(state, admin)),
        )
        .get(
            SESSIONS,
            spec("list_user_sessions"),
            admin_handler!(
                |state, admin, body| build_admin_list_user_sessions_response(state, admin)
            ),
        )
        .delete(
            SESSIONS,
            spec("delete_user_sessions"),
            admin_handler!(
                |state, admin, body| build_admin_delete_user_sessions_response(state, admin)
            ),
        )
        .delete(
            "/api/admin/users/{user_id}/sessions/{session_id}",
            spec("delete_user_session"),
            admin_handler!(
                |state, admin, body| build_admin_delete_user_session_response(state, admin)
            ),
        )
        .get(
            API_KEYS,
            spec("list_user_api_keys"),
            admin_handler!(
                |state, admin, body| build_admin_list_user_api_keys_response(state, admin)
            ),
        )
        .post(
            API_KEYS,
            spec("create_user_api_key"),
            admin_handler!(
                |state, admin, body| build_admin_create_user_api_key_response(state, admin, body)
            ),
        )
        .put(
            API_KEY,
            spec("update_user_api_key"),
            admin_handler!(
                |state, admin, body| build_admin_update_user_api_key_response(state, admin, body)
            ),
        )
        .delete(
            API_KEY,
            spec("delete_user_api_key"),
            admin_handler!(
                |state, admin, body| build_admin_delete_user_api_key_response(state, admin)
            ),
        )
        .patch(
            "/api/admin/users/{user_id}/api-keys/{key_id}/lock",
            spec("lock_user_api_key"),
            admin_handler!(|state, admin, body| {
                build_admin_toggle_user_api_key_lock_response(state, admin, body)
            }),
        )
        .get(
            "/api/admin/users/{user_id}/api-keys/{key_id}/full-key",
            spec("reveal_user_api_key"),
            admin_handler!(
                |state, admin, body| build_admin_reveal_user_api_key_response(state, admin)
            ),
        )
}
