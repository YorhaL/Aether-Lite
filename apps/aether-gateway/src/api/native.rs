//! Path table shared by the natively routed APIs (admin and public/user).
//!
//! Admin and public endpoints can share a path (e.g. `/api/announcements/{id}`
//! is a public `GET` and an admin `PUT`/`DELETE`), so every native handler is
//! registered into one per-path [`MethodRouter`] map that is mounted once.

use std::collections::BTreeMap;

use axum::extract::DefaultBodyLimit;
use axum::handler::Handler;
use axum::routing::{MethodFilter, MethodRouter};
use axum::Router;

use crate::handlers::proxy::proxy_request;
use crate::state::AppState;

#[derive(Default)]
pub(crate) struct NativeRoutes {
    paths: BTreeMap<String, MethodRouter<AppState>>,
}

impl NativeRoutes {
    /// Registers a gated handler for `filter` on `path`. A path declared with a
    /// trailing `/` accepts both forms (the legacy classifiers matched
    /// `"/x" | "/x/"` for those); all others match exactly.
    pub(crate) fn on<H, T>(&mut self, filter: MethodFilter, path: &'static str, handler: H)
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let variants = match path.strip_suffix('/') {
            Some(trimmed) if !trimmed.is_empty() => vec![trimmed.to_string(), path.to_string()],
            _ => vec![path.to_string()],
        };
        for variant in variants {
            let method_router = self.paths.remove(&variant).unwrap_or_default();
            self.paths
                .insert(variant, method_router.on(filter, handler.clone()));
        }
    }

    /// Hands every method on `path` to `proxy_request`, shadowing a native
    /// parameterized route that would otherwise capture it.
    pub(crate) fn passthrough(&mut self, path: &'static str) {
        self.paths.entry(path.to_string()).or_default();
    }

    /// Mounts every registered path onto `router`.
    pub(crate) fn mount(self, mut router: Router<AppState>) -> Router<AppState> {
        for (path, method_router) in self.paths {
            // Gates buffer and size-limit bodies with the frontdoor policy.
            // HEAD goes to `proxy_request` explicitly instead of Axum running GET
            // handlers, and unregistered methods fall back to it (never `405`).
            let method_router = method_router
                .layer(DefaultBodyLimit::disable())
                .head(proxy_request)
                .fallback(proxy_request);
            router = router.route(&path, method_router);
        }
        router
    }
}
