//! Route table for the native public/user API. Paths declared with a trailing
//! `/` also accept the form without it.

use super::{PublicRouteSpec as Spec, PublicRoutes};

const CATALOG: &str = "public:catalog";
const AUTH: &str = "user:auth";
const SELF: &str = "user:self";
const OAUTH: &str = "user:oauth";

const fn auth(kind: &'static str) -> Spec {
    Spec::new("auth", kind, AUTH)
}
const fn auth_public(kind: &'static str) -> Spec {
    Spec::new("auth_public", kind, "public:auth")
}
const fn dashboard(kind: &'static str) -> Spec {
    Spec::new("dashboard", kind, "user:dashboard")
}
const fn me(kind: &'static str) -> Spec {
    Spec::new("users_me", kind, SELF)
}
const fn oauth(kind: &'static str) -> Spec {
    Spec::new("oauth", kind, OAUTH)
}

const USER_HEALTH: Spec = Spec::new("health_user", "health_v2", "user:health");
const PUBLIC_HEALTH: Spec = Spec::new("public_catalog", "health_v2", CATALOG);

pub(super) fn routes(routes: PublicRoutes) -> PublicRoutes {
    let routes = crate::api::announcements::public_routes(routes);
    let routes = health(routes);
    let routes = super::catalog::routes(routes);
    let routes = auth_routes(routes);
    let routes = users_me(routes);
    let routes = crate::api::management_tokens::user_routes(routes);
    let routes = crate::api::me::routes(routes);
    let routes = crate::handlers::public::auth_registration_routes(routes);
    let routes = oauth_routes(routes);
    system(routes)
}

fn health(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get("/api/users/me/health/v2/summary", USER_HEALTH)
        .get("/api/users/me/health/v2/objects", USER_HEALTH)
        .get("/api/users/me/health/v2/objects/{object_id}", USER_HEALTH)
        .get("/api/users/me/health/v2/probe", USER_HEALTH)
        .get("/api/public/health/v2/summary", PUBLIC_HEALTH)
        .get("/api/public/health/v2/objects", PUBLIC_HEALTH)
        .get("/api/public/health/v2/objects/{object_id}", PUBLIC_HEALTH)
        .get("/api/public/health/v2/probe", PUBLIC_HEALTH)
}

fn auth_routes(routes: PublicRoutes) -> PublicRoutes {
    // State-changing authentication endpoints are POST-only so that browser
    // prefetches or cross-site GETs cannot log in, refresh, log out or register.
    routes
        .get(
            "/api/auth/registration-settings",
            auth_public("registration_settings"),
        )
        .get("/api/auth/settings", auth_public("settings"))
        .post("/api/auth/login", auth("login"))
        .post("/api/auth/refresh", auth("refresh"))
        .post("/api/auth/logout", auth("logout"))
        .get("/api/auth/me", auth("me"))
        .get("/api/auth/invite-code", auth("invite_code"))
        .get("/api/dashboard/stats", dashboard("stats"))
        .get(
            "/api/dashboard/recent-requests",
            dashboard("recent_requests"),
        )
        .get(
            "/api/dashboard/provider-status",
            dashboard("provider_status"),
        )
        .get("/api/dashboard/daily-stats", dashboard("daily_stats"))
        .get(
            "/api/monitoring/rate-limit-status",
            Spec::new("monitoring_user", "rate_limit_status", "user:monitoring"),
        )
        .get(
            "/api/wallet/balance",
            Spec::new("wallet", "balance", "user:wallet"),
        )
        .get(
            "/api/ccswitch/usage/",
            Spec::new("ccswitch", "usage", "aether:ccswitch_usage"),
        )
}

fn users_me(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get("/api/users/me", me("detail"))
        .get("/api/users/me/usage", me("usage"))
        .get("/api/users/me/usage/active", me("usage_active"))
        .get(
            "/api/users/me/usage/interval-timeline",
            me("usage_interval_timeline"),
        )
        .get("/api/users/me/usage/heatmap", me("usage_heatmap"))
        .get("/api/users/me/providers", me("providers"))
        .get("/api/users/me/routing-groups", me("routing_groups"))
        .get("/api/users/me/available-models", me("available_models"))
        .get("/api/users/me/client-config", me("client_config"))
        .post(
            "/api/users/me/api-keys/{key_id}/install-sessions/",
            me("api_key_install_session_create"),
        )
}

fn oauth_routes(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get("/api/oauth/providers", oauth("list_providers"))
        .get("/api/oauth/{provider}/authorize", oauth("authorize"))
        .get("/api/oauth/{provider}/callback", oauth("callback"))
        .get(
            "/api/user/oauth/bindable-providers",
            oauth("bindable_providers"),
        )
        .get("/api/user/oauth/links", oauth("links"))
        // Static segments shadow `{provider}`; keep the legacy unbind kind.
        .delete("/api/user/oauth/links/", oauth("unbind"))
        .post("/api/user/oauth/{provider}/bind-token", oauth("bind_token"))
        .get("/api/user/oauth/{provider}/bind", oauth("bind"))
        .delete("/api/user/oauth/{provider}/", oauth("unbind"))
}

fn system(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get(
            "/install/{install_id}/",
            Spec::new("install", "script", "public:install"),
        )
        .get(
            "/i/{install_id}/",
            Spec::new("install", "script", "public:install"),
        )
}
