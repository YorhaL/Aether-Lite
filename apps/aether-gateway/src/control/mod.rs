#[cfg(test)]
use axum::http::Uri;

mod auth;
mod management_token_permissions;
mod public;
mod route;

pub(crate) use auth::{
    execution_plan_balance_capacity_rejection, execution_plan_cost_is_proven_zero,
    extract_requested_model, refresh_execution_runtime_auth_context, request_model_local_rejection,
    resolve_execution_runtime_auth_context, should_buffer_request_for_local_auth,
    trusted_auth_local_rejection, GatewayAdminPrincipalContext, GatewayControlAuthContext,
    GatewayCredentialCarrier, GatewayLocalAuthRejection,
};
pub(crate) use management_token_permissions::{
    all_assignable_management_token_permissions,
    audit_admin_read_only_management_token_permissions, is_known_management_token_permission_scope,
    legacy_full_management_token_permissions, management_token_permission_catalog,
    management_token_permission_keys_from_value, management_token_permission_mode,
    management_token_principal_has_permission, management_token_required_permission,
    normalize_assignable_management_token_permissions, read_only_management_token_permissions,
    validate_management_token_admin_route_permission, ManagementTokenPermissionCatalog,
    ManagementTokenPermissionMode,
};
pub(crate) use public::{resolve_public_request_context, GatewayPublicRequestContext};
#[cfg(test)]
pub(crate) use route::classify_control_route;
pub(crate) use route::{
    declared_decision, resolve_control_route, resolve_native_decision, GatewayControlDecision,
};

pub(crate) use auth::resolve_local_admin_session_principal;
pub(crate) use public::resolve_public_request_context_without_trusted_auth;

#[cfg(test)]
mod tests;
