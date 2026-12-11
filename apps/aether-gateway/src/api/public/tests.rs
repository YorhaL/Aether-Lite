use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{Method, Request};
use axum::routing::{MethodFilter, MethodRouter};
use axum::Router;
use tower::ServiceExt;

use super::{routes, PublicRouteSpec, PublicRoutes};
use crate::api::native::NativeRoutes;
use crate::state::AppState;

fn registered() -> Vec<(MethodFilter, &'static str, PublicRouteSpec)> {
    let state = AppState::new().expect("app state should build");
    routes::routes(PublicRoutes::new(state, NativeRoutes::default())).registered
}

/// Resolves `(method, path)` against the declared table exactly as Axum would.
async fn resolve(router: &Router, method: &Method, path: &str) -> Option<String> {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    (!text.is_empty()).then_some(text)
}

fn spec_router() -> Router {
    let mut paths = std::collections::BTreeMap::<String, MethodRouter>::new();
    for (filter, path, spec) in registered() {
        let label = format!("{}|{}|{}", spec.family, spec.kind, spec.signature);
        let variants = match path.strip_suffix('/') {
            Some(trimmed) if !trimmed.is_empty() => vec![trimmed.to_string(), path.to_string()],
            _ => vec![path.to_string()],
        };
        for variant in variants {
            let label = label.clone();
            let method_router = paths.remove(&variant).unwrap_or_default();
            paths.insert(
                variant,
                method_router.on(filter, move || async move { label }),
            );
        }
    }
    let mut router = Router::new();
    for (path, method_router) in paths {
        router = router.route(&path, method_router.fallback(|| async { "" }));
    }
    router.fallback(|| async { "" })
}

#[test]
fn every_public_route_declares_a_known_signature() {
    let routes = registered();
    assert!(!routes.is_empty());
    for (_, path, spec) in routes {
        assert!(
            spec.signature.starts_with("user:")
                || spec.signature.starts_with("public:")
                || spec.signature == "aether:ccswitch_usage",
            "{path} declares unexpected signature {}",
            spec.signature
        );
    }
}

async fn spec_for(router: &Router, method: Method, path: &str) -> Option<String> {
    resolve(router, &method, path).await
}

#[tokio::test]
async fn representative_routes_resolve_to_their_declared_specs() {
    let router = spec_router();
    for (method, path, expected) in [
        (
            Method::GET,
            "/api/announcements",
            "announcements|list|public:announcements",
        ),
        (
            Method::GET,
            "/api/announcements/",
            "announcements|list|public:announcements",
        ),
        (
            Method::GET,
            "/api/announcements/active",
            "announcements|active|public:announcements",
        ),
        (
            Method::GET,
            "/api/announcements/a1",
            "announcements|detail|public:announcements",
        ),
        (
            Method::GET,
            "/api/announcements/users/me/unread-count/",
            "announcement_user|unread_count|user:announcements",
        ),
        (
            Method::PATCH,
            "/api/announcements/a1/read-status",
            "announcement_user|read_status|user:announcements",
        ),
        (
            Method::GET,
            "/api/users/me/health/v2/objects/o1",
            "health_user|health_v2|user:health",
        ),
        (
            Method::GET,
            "/api/public/site-info",
            "public_catalog|site_info|public:catalog",
        ),
        (Method::POST, "/api/auth/login", "auth|login|user:auth"),
        (Method::GET, "/api/auth/me", "auth|me|user:auth"),
        (
            Method::GET,
            "/api/ccswitch/usage/",
            "ccswitch|usage|aether:ccswitch_usage",
        ),
        (
            Method::DELETE,
            "/api/users/me/sessions/others",
            "users_me|sessions_others_delete|user:self",
        ),
        (
            Method::DELETE,
            "/api/users/me/sessions/s1/",
            "users_me|session_delete|user:self",
        ),
        (
            Method::PUT,
            "/api/users/me/api-keys/k1/providers/",
            "users_me|api_key_providers_update|user:self",
        ),
        (
            Method::POST,
            "/api/users/me/api-keys/k1/install-sessions",
            "users_me|api_key_install_session_create|user:self",
        ),
        (
            Method::POST,
            "/api/me/management-tokens/t1/regenerate",
            "users_me|management_token_regenerate|user:self",
        ),
        (
            Method::GET,
            "/api/oauth/github/callback",
            "oauth|callback|user:oauth",
        ),
        (
            Method::DELETE,
            "/api/user/oauth/github/",
            "oauth|unbind|user:oauth",
        ),
        (
            Method::GET,
            "/api/capabilities/model/gpt-5/x",
            "capabilities|model|public:capabilities",
        ),
        (
            Method::GET,
            "/v1/providers/p1",
            "system_catalog|provider_detail|public:system_catalog",
        ),
        (Method::GET, "/i/abc/", "install|script|public:install"),
        (
            Method::GET,
            "/",
            "system_catalog|root|public:system_catalog",
        ),
    ] {
        assert_eq!(
            spec_for(&router, method.clone(), path).await.as_deref(),
            Some(expected),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn state_changing_auth_endpoints_never_accept_get() {
    let router = spec_router();
    for path in [
        "/api/auth/login",
        "/api/auth/refresh",
        "/api/auth/register",
        "/api/auth/logout",
        "/api/auth/send-verification-code",
        "/api/auth/verify-email",
        "/api/auth/verification-status",
    ] {
        assert_eq!(spec_for(&router, Method::GET, path).await, None, "{path}");
    }
}

#[tokio::test]
async fn removed_lite_routes_are_not_registered() {
    let router = spec_router();
    for (method, path) in [
        (Method::POST, "/api/vscodex/pair"),
        (Method::GET, "/api/users/me/vscodex/devices"),
        (Method::POST, "/api/users/me/vscodex/pairings"),
        (Method::DELETE, "/api/users/me/vscodex/devices/device-1"),
        (Method::GET, "/api/install-tunnel"),
    ] {
        assert_eq!(
            spec_for(&router, method.clone(), path).await,
            None,
            "{method} {path}"
        );
    }
}

#[test]
fn body_carrying_user_writes_are_buffered() {
    let buffered = |method: Method, path: &str, spec: PublicRouteSpec| {
        let uri: http::Uri = path.parse().unwrap();
        let decision = crate::control::declared_decision(
            &uri,
            "public_support",
            spec.family,
            spec.kind,
            spec.signature,
        );
        let context = crate::control::GatewayPublicRequestContext::from_request_parts(
            "trace-buffer",
            &method,
            &uri,
            &http::HeaderMap::new(),
            Some(decision),
        );
        crate::handlers::shared::public_support_local_requires_buffered_body(&context)
    };
    let specs = registered();
    let spec = |kind: &str| {
        specs
            .iter()
            .find(|(_, _, spec)| spec.kind == kind)
            .map(|(_, _, spec)| *spec)
            .unwrap()
    };
    assert!(buffered(
        Method::POST,
        "/api/users/me/api-keys/key-1/install-sessions",
        spec("api_key_install_session_create")
    ));
    assert!(buffered(Method::POST, "/api/auth/login", spec("login")));
    assert!(!buffered(Method::POST, "/api/auth/logout", spec("logout")));
}
