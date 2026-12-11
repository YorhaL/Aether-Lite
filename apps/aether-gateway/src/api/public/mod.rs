//! Native Axum public and user-facing API (`/api/auth/*`, `/api/users/me/*`,
//! `/api/me/*`, `/api/public/*`, `/api/oauth/*`, `/api/user/oauth/*`, install
//! scripts and the system catalog).
//!
//! Every endpoint declares a [`PublicRouteSpec`] (audit family/kind and the
//! auth endpoint signature used to resolve API-key auth contexts). The spec
//! drives [`gate::serve`], which performs frontdoor admission, decision and
//! auth-context resolution, API-key IP rules, request-body buffering, the
//! family handler, refresh-cookie policy and response finalization.

mod gate;
mod routes;

use axum::extract::{ConnectInfo, Request};
use axum::routing::MethodFilter;

use super::native::NativeRoutes;
use crate::state::AppState;

/// Declared audit/auth metadata for one public endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublicRouteSpec {
    pub(crate) family: &'static str,
    pub(crate) kind: &'static str,
    /// Auth endpoint signature, e.g. `user:self` or `aether:ccswitch_usage`.
    pub(crate) signature: &'static str,
}

impl PublicRouteSpec {
    pub(crate) const fn new(
        family: &'static str,
        kind: &'static str,
        signature: &'static str,
    ) -> Self {
        Self {
            family,
            kind,
            signature,
        }
    }
}

/// Builder that registers gated public handlers into the shared native path table.
pub(crate) struct PublicRoutes {
    state: AppState,
    native: NativeRoutes,
    #[cfg(test)]
    registered: Vec<(MethodFilter, &'static str, PublicRouteSpec)>,
}

impl PublicRoutes {
    fn new(state: AppState, native: NativeRoutes) -> Self {
        Self {
            state,
            native,
            #[cfg(test)]
            registered: Vec::new(),
        }
    }

    pub(crate) fn get(self, path: &'static str, spec: PublicRouteSpec) -> Self {
        self.on(MethodFilter::GET, path, spec)
    }

    pub(crate) fn post(self, path: &'static str, spec: PublicRouteSpec) -> Self {
        self.on(MethodFilter::POST, path, spec)
    }

    pub(crate) fn put(self, path: &'static str, spec: PublicRouteSpec) -> Self {
        self.on(MethodFilter::PUT, path, spec)
    }

    pub(crate) fn patch(self, path: &'static str, spec: PublicRouteSpec) -> Self {
        self.on(MethodFilter::PATCH, path, spec)
    }

    pub(crate) fn delete(self, path: &'static str, spec: PublicRouteSpec) -> Self {
        self.on(MethodFilter::DELETE, path, spec)
    }

    fn on(mut self, filter: MethodFilter, path: &'static str, spec: PublicRouteSpec) -> Self {
        #[cfg(test)]
        self.registered.push((filter, path, spec));
        let state = self.state.clone();
        let handler = move |ConnectInfo(remote_addr): ConnectInfo<std::net::SocketAddr>,
                            request: Request| {
            gate::serve(state.clone(), spec, remote_addr, request)
        };
        self.native.on(filter, path, handler);
        self
    }
}

/// Registers all native public/user routes into `native`.
pub(crate) fn register(native: NativeRoutes, state: AppState) -> NativeRoutes {
    routes::routes(PublicRoutes::new(state, native)).native
}

#[cfg(test)]
mod tests;
