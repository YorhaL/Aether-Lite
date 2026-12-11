use super::{
    auth_email_is_verified, base_url_from_request, build_auth_error_response,
    build_auth_json_response, build_auth_refresh_cookie_clear_header,
    build_auth_wallet_summary_payload, consume_auth_email_registration_proof,
    decrypt_catalog_secret_with_fallbacks, encrypt_catalog_secret_with_fallbacks, handle_auth_me,
    handle_users_me_api_key_install_session_create, query_param_optional_bool, query_param_value,
    resolve_authenticated_local_user, sanitize_public_model_capabilities,
    sanitize_public_model_config_for_user, sanitize_public_tiered_pricing, unix_secs_to_rfc3339,
    users_me_api_key_install_sessions_path_matches, AppState, AuthenticatedLocalUserContext,
    GatewayPublicRequestContext, PUBLIC_CAPABILITY_DEFINITIONS,
};
use crate::handlers::shared::{
    admin_stats_bad_request_response, parse_bounded_u32, round_to, AdminStatsTimeRange,
    AdminStatsUsageFilter,
};

const USERS_ME_AVAILABLE_MODELS_FETCH_LIMIT: usize = 1000;

#[path = "user_me_usage.rs"]
mod user_me_usage;
use user_me_usage::*;
#[path = "user_me_catalog.rs"]
mod user_me_catalog;
use user_me_catalog::*;
#[path = "user_me_routing_groups.rs"]
mod user_me_routing_groups;
use user_me_routing_groups::*;
#[path = "user_me_routes.rs"]
mod user_me_routes;
use user_me_routes::*;

pub(super) use self::user_me_routes::maybe_build_local_users_me_response;
