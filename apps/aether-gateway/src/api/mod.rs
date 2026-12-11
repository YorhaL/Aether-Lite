pub(crate) mod admin;
pub(crate) mod ai;
mod announcements;
pub(crate) mod backend;
mod core;
pub(crate) mod http;
mod management_tokens;
pub(crate) mod me;
pub(crate) mod native;
mod ops;
pub(crate) mod public;
pub(crate) mod response;
pub(crate) mod types;
pub(crate) mod wallet;

pub(crate) use ai::mount_ai_routes;
pub(crate) use backend::mount_public_support_routes;
pub(crate) use core::mount_core_routes;
pub(crate) use ops::mount_operational_routes;

/// Registers the natively routed admin and public/user APIs into one path table.
pub(crate) fn mount_native_routes(
    router: axum::Router<crate::state::AppState>,
    state: crate::state::AppState,
) -> axum::Router<crate::state::AppState> {
    let native = admin::register(native::NativeRoutes::default(), state.clone());
    public::register(native, state).mount(router)
}
