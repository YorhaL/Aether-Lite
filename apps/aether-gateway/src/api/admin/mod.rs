//! Native Axum admin API.
//!
//! Every admin endpoint is registered with an [`AdminRouteSpec`] that declares
//! its audit family/kind and its management-token permission scope. The spec
//! drives [`gate::admin_gate`], which performs frontdoor admission,
//! authentication (401), permission checks (403), request-body buffering and
//! response finalization (trace/no-store/audit headers) before the handler runs.
//!
//! Methods that are not registered on a path fall back to `proxy_request`,
//! which answers unknown admin routes with `404 Route not found` (never `405`),
//! and keeps public/user methods on shared paths (e.g. `/api/announcements`)
//! on the public pipeline.

pub(crate) mod api_keys;
mod context;
pub(crate) mod core;
pub(crate) mod domains;
mod endpoint_health;
mod gate;
mod oauth;
pub(crate) mod observability;
pub(crate) mod provider;
mod routing;
pub(crate) mod shared;
pub(crate) mod support;
pub(crate) mod system;
pub(crate) mod tasks;
mod user_groups;
pub(crate) mod users;
pub(crate) mod wallets;

use axum::handler::Handler;
use axum::routing::MethodFilter;

use super::native::NativeRoutes;
use crate::state::AppState;

pub(crate) use context::AdminContext;
pub(crate) use support::{admin_handler, IntoAdminResult};

pub(crate) use self::observability::{
    admin_stats_bad_request_response, maybe_build_local_admin_usage_response, parse_bounded_u32,
    round_to, AdminStatsTimeRange, AdminStatsUsageFilter,
};

/// Declared audit/permission metadata for one admin endpoint.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AdminRouteSpec {
    pub(crate) family: &'static str,
    pub(crate) kind: &'static str,
    /// Management-token scope signature, e.g. `admin:wallets`.
    pub(crate) scope: &'static str,
}

impl AdminRouteSpec {
    pub(crate) const fn new(family: &'static str, kind: &'static str, scope: &'static str) -> Self {
        Self {
            family,
            kind,
            scope,
        }
    }
}

/// Builder that registers gated admin handlers into the shared native path table.
pub(crate) struct AdminRoutes {
    state: AppState,
    native: NativeRoutes,
    #[cfg(test)]
    registered: Vec<(MethodFilter, &'static str, AdminRouteSpec)>,
}

impl AdminRoutes {
    pub(crate) fn new(state: AppState, native: NativeRoutes) -> Self {
        Self {
            state,
            native,
            #[cfg(test)]
            registered: Vec::new(),
        }
    }

    pub(crate) fn get<H, T>(self, path: &'static str, spec: AdminRouteSpec, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.on(MethodFilter::GET, path, spec, handler)
    }

    pub(crate) fn post<H, T>(self, path: &'static str, spec: AdminRouteSpec, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.on(MethodFilter::POST, path, spec, handler)
    }

    pub(crate) fn put<H, T>(self, path: &'static str, spec: AdminRouteSpec, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.on(MethodFilter::PUT, path, spec, handler)
    }

    pub(crate) fn patch<H, T>(self, path: &'static str, spec: AdminRouteSpec, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.on(MethodFilter::PATCH, path, spec, handler)
    }

    pub(crate) fn delete<H, T>(self, path: &'static str, spec: AdminRouteSpec, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.on(MethodFilter::DELETE, path, spec, handler)
    }

    fn on<H, T>(
        mut self,
        filter: MethodFilter,
        path: &'static str,
        spec: AdminRouteSpec,
        handler: H,
    ) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        #[cfg(test)]
        self.registered.push((filter, path, spec));
        let gated = handler.layer(axum::middleware::from_fn_with_state(
            gate::GateState::new(self.state.clone(), spec),
            gate::admin_gate,
        ));
        self.native.on(filter, path, gated);
        self
    }

    /// Hands every method on `path` to `proxy_request` (the public pipeline),
    /// shadowing a native parameterized route that would otherwise capture it.
    pub(crate) fn passthrough(mut self, path: &'static str) -> Self {
        self.native.passthrough(path);
        self
    }

    pub(crate) fn into_native(self) -> NativeRoutes {
        self.native
    }
}

/// Registers all native admin routes into `native`.
pub(crate) fn register(native: NativeRoutes, state: AppState) -> NativeRoutes {
    native_admin_routes(state, native).into_native()
}

fn native_admin_routes(state: AppState, native: NativeRoutes) -> AdminRoutes {
    let routes = AdminRoutes::new(state, native);
    let routes = crate::api::announcements::admin_routes(routes);
    let routes = endpoint_health::routes(routes);
    let routes = crate::api::management_tokens::admin_routes(routes);
    let routes = routing::routes(routes);
    let routes = system::routes(routes);
    let routes = tasks::routes(routes);
    let routes = user_groups::routes(routes);
    let routes = users::routes(routes);
    let routes = api_keys::routes(routes);
    let routes = oauth::routes(routes);
    let routes = provider::routes(routes);
    let routes = domains::routes(routes);
    wallets::routes(routes)
}

#[cfg(test)]
mod tests;
