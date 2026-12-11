//! Native Axum public and user-facing API (`/api/auth/*`, `/api/users/me/*`,
//! `/api/me/*`, `/api/public/*`, `/api/oauth/*`, `/api/user/oauth/*`, install
//! scripts and the system catalog).
//!
//! Every endpoint declares a [`PublicRouteSpec`] (audit family/kind and the
//! auth endpoint signature used to resolve API-key auth contexts). The spec
//! drives [`gate::serve`], which performs frontdoor admission, decision and
//! auth-context resolution, API-key IP rules, request-body buffering, the
//! family handler, refresh-cookie policy and response finalization.

mod catalog;
mod gate;
mod routes;

use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::response::Response;
use axum::routing::MethodFilter;

use super::native::NativeRoutes;
use crate::control::GatewayPublicRequestContext;
use crate::handlers::public::resolve_authenticated_local_user;
use crate::state::AppState;
use crate::GatewayError;
use aether_db::repository::users::StoredUserAuthRecord;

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

    /// Registers a native handler behind the public gate; it may extract
    /// [`PublicContext`] and [`LocalUser`].
    pub(crate) fn handle<H, T>(
        mut self,
        filter: MethodFilter,
        path: &'static str,
        spec: PublicRouteSpec,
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
            gate::public_gate,
        ));
        self.native.on(filter, path, gated);
        self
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

/// Request context of a gated public request (inserted by the public gate).
pub(crate) struct PublicContext(pub(crate) GatewayPublicRequestContext);

impl<S: Send + Sync> FromRequestParts<S> for PublicContext {
    type Rejection = GatewayError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<GatewayPublicRequestContext>()
            .cloned()
            .map(Self)
            .ok_or_else(|| GatewayError::Internal("public context missing on public route".into()))
    }
}

/// The signed-in local user; rejects with the auth envelope (401) otherwise.
pub(crate) struct LocalUser(pub(crate) StoredUserAuthRecord);

impl FromRequestParts<AppState> for LocalUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        use axum::response::IntoResponse;
        let PublicContext(context) = PublicContext::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        resolve_authenticated_local_user(state, &context, &parts.headers)
            .await
            .map(|auth| Self(auth.user))
    }
}

/// Registers all native public/user routes into `native`.
pub(crate) fn register(native: NativeRoutes, state: AppState) -> NativeRoutes {
    routes::routes(PublicRoutes::new(state, native)).native
}

#[cfg(test)]
mod tests;
