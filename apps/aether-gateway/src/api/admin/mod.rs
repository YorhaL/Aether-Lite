//! Native Axum admin API.
//!
//! Every admin endpoint is registered with an [`AdminRouteSpec`] that declares
//! its audit family/kind and its management-token permission scope. The spec
//! drives [`gate::admin_gate`], which performs frontdoor admission,
//! authentication (401), permission checks (403), request-body buffering and
//! response finalization (trace/no-store/audit headers) before the handler runs.
//!
//! Paths registered here take precedence over the legacy `/api/admin/{*path}`
//! wildcard. Methods that are not (yet) native on a registered path fall back to
//! the legacy `proxy_request` pipeline, so partially migrated paths never turn
//! into `405 Method Not Allowed`.

mod announcements;
mod context;
mod endpoint_health;
mod gate;
mod routing;
mod support;
pub(crate) mod system;
mod tasks;
mod wallets;

use std::collections::BTreeMap;

use axum::extract::DefaultBodyLimit;
use axum::handler::Handler;
use axum::routing::{MethodFilter, MethodRouter};
use axum::Router;

use crate::handlers::proxy::proxy_request;
use crate::state::AppState;

pub(crate) use context::AdminContext;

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

/// Builder that registers gated admin handlers and merges them per path.
pub(crate) struct AdminRoutes {
    state: AppState,
    paths: BTreeMap<String, MethodRouter<AppState>>,
    #[cfg(test)]
    registered: Vec<(MethodFilter, &'static str, AdminRouteSpec)>,
}

impl AdminRoutes {
    pub(crate) fn new(state: AppState) -> Self {
        Self {
            state,
            paths: BTreeMap::new(),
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
        // A path declared with a trailing `/` accepts both forms (the legacy
        // classifier matched `"/x" | "/x/"` for those); all others match exactly.
        let variants = match path.strip_suffix('/') {
            Some(trimmed) if !trimmed.is_empty() => vec![trimmed.to_string(), path.to_string()],
            _ => vec![path.to_string()],
        };
        for variant in variants {
            let method_router = self.paths.remove(&variant).unwrap_or_default();
            self.paths
                .insert(variant, method_router.on(filter, gated.clone()));
        }
        self
    }

    /// Keeps `path` on the legacy pipeline for every method, shadowing a
    /// native parameterized route that would otherwise capture it.
    pub(crate) fn legacy(mut self, path: &'static str) -> Self {
        self.paths.entry(path.to_string()).or_default();
        self
    }

    /// Mounts every registered path onto `router`.
    pub(crate) fn mount(self, mut router: Router<AppState>) -> Router<AppState> {
        for (path, method_router) in self.paths {
            // The gate buffers and size-limits bodies with the frontdoor policy.
            // Explicit HEAD keeps the legacy behavior instead of Axum running GET handlers.
            let method_router = method_router
                .layer(DefaultBodyLimit::disable())
                .head(proxy_request)
                .fallback(proxy_request);
            router = router.route(&path, method_router);
        }
        router
    }
}

/// Registers all native admin routes. Must be mounted before the legacy
/// `/api/admin/{*admin_path}` wildcard.
pub(crate) fn mount_native_admin_routes(
    router: Router<AppState>,
    state: AppState,
) -> Router<AppState> {
    native_admin_routes(state).mount(router)
}

fn native_admin_routes(state: AppState) -> AdminRoutes {
    let routes = AdminRoutes::new(state);
    let routes = announcements::routes(routes);
    let routes = endpoint_health::routes(routes);
    let routes = routing::routes(routes);
    let routes = system::routes(routes);
    let routes = tasks::routes(routes);
    wallets::routes(routes)
}

#[cfg(test)]
mod tests;
