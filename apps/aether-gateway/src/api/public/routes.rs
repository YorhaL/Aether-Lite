//! Route table for the native public/user API. Paths declared with a trailing
//! `/` also accept the form without it.

use super::{PublicRouteSpec as Spec, PublicRoutes};

const ANNOUNCEMENTS: &str = "public:announcements";
const USER_ANNOUNCEMENTS: &str = "user:announcements";
const CATALOG: &str = "public:catalog";
const AUTH: &str = "user:auth";
const SELF: &str = "user:self";
const OAUTH: &str = "user:oauth";
const SYSTEM_CATALOG: &str = "public:system_catalog";
const CAPABILITIES: &str = "public:capabilities";

const fn announcement(kind: &'static str) -> Spec {
    Spec::new("announcements", kind, ANNOUNCEMENTS)
}
const fn user_announcement(kind: &'static str) -> Spec {
    Spec::new("announcement_user", kind, USER_ANNOUNCEMENTS)
}
const fn catalog(kind: &'static str) -> Spec {
    Spec::new("public_catalog", kind, CATALOG)
}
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
const fn system_catalog(kind: &'static str) -> Spec {
    Spec::new("system_catalog", kind, SYSTEM_CATALOG)
}
const fn capabilities(kind: &'static str) -> Spec {
    Spec::new("capabilities", kind, CAPABILITIES)
}

const USER_HEALTH: Spec = Spec::new("health_user", "health_v2", "user:health");
const PUBLIC_HEALTH: Spec = Spec::new("public_catalog", "health_v2", CATALOG);

pub(super) fn routes(routes: PublicRoutes) -> PublicRoutes {
    let routes = announcements(routes);
    let routes = health(routes);
    let routes = catalog_routes(routes);
    let routes = auth_routes(routes);
    let routes = users_me(routes);
    let routes = oauth_routes(routes);
    system(routes)
}

fn announcements(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get("/api/announcements/", announcement("list"))
        .get("/api/announcements/active/", announcement("active"))
        .get(
            "/api/announcements/{announcement_id}/",
            announcement("detail"),
        )
        .get("/api/announcements/users/me/", user_announcement("list"))
        .get(
            "/api/announcements/users/me/unread-count/",
            user_announcement("unread_count"),
        )
        .get(
            "/api/announcements/users/me/required-unread/",
            user_announcement("required_unread"),
        )
        .post(
            "/api/announcements/read-all/",
            user_announcement("read_all"),
        )
        // Static segments shadow `{announcement_id}`; keep the legacy detail kind.
        .get("/api/announcements/read-all/", announcement("detail"))
        .patch(
            "/api/announcements/{announcement_id}/read-status/",
            user_announcement("read_status"),
        )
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

fn catalog_routes(routes: PublicRoutes) -> PublicRoutes {
    routes
        .get("/api/public/site-info", catalog("site_info"))
        .get("/api/public/providers", catalog("providers"))
        .get("/api/public/models", catalog("models"))
        .get("/api/public/search/models", catalog("search_models"))
        .get("/api/public/stats", catalog("stats"))
        .get("/api/public/global-models", catalog("global_models"))
        .get("/api/capabilities", capabilities("list"))
        .get(
            "/api/capabilities/user-configurable",
            capabilities("user_configurable"),
        )
        .get("/api/capabilities/model/{*model}", capabilities("model"))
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
        .post("/api/auth/register", auth("register"))
        .post("/api/auth/logout", auth("logout"))
        .post(
            "/api/auth/send-verification-code",
            auth("send_verification_code"),
        )
        .post("/api/auth/verify-email", auth("verify_email"))
        .post("/api/auth/verification-status", auth("verification_status"))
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
        .put("/api/users/me", me("update_detail"))
        .patch("/api/users/me/password", me("password"))
        .get("/api/users/me/sessions", me("sessions"))
        .delete(
            "/api/users/me/sessions/others",
            me("sessions_others_delete"),
        )
        .patch("/api/users/me/sessions/others", me("session_update"))
        .patch("/api/users/me/sessions/{session_id}/", me("session_update"))
        .delete("/api/users/me/sessions/{session_id}/", me("session_delete"))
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
        .get("/api/users/me/preferences", me("preferences"))
        .put("/api/users/me/preferences", me("preferences_update"))
        .get("/api/users/me/model-capabilities", me("model_capabilities"))
        .put(
            "/api/users/me/model-capabilities",
            me("model_capabilities_update"),
        )
        .get("/api/users/me/api-keys", me("api_keys_list"))
        .post("/api/users/me/api-keys", me("api_keys_create"))
        .get("/api/users/me/api-keys/{key_id}/", me("api_key_detail"))
        .put("/api/users/me/api-keys/{key_id}/", me("api_key_update"))
        .patch("/api/users/me/api-keys/{key_id}/", me("api_key_patch"))
        .delete("/api/users/me/api-keys/{key_id}/", me("api_key_delete"))
        .put(
            "/api/users/me/api-keys/{key_id}/providers/",
            me("api_key_providers_update"),
        )
        .put(
            "/api/users/me/api-keys/{key_id}/capabilities/",
            me("api_key_capabilities_update"),
        )
        .post(
            "/api/users/me/api-keys/{key_id}/install-sessions/",
            me("api_key_install_session_create"),
        )
        .get("/api/me/management-tokens/", me("management_tokens_list"))
        .post("/api/me/management-tokens/", me("management_tokens_create"))
        .get(
            "/api/me/management-tokens/{token_id}/",
            me("management_token_detail"),
        )
        .put(
            "/api/me/management-tokens/{token_id}/",
            me("management_token_update"),
        )
        .delete(
            "/api/me/management-tokens/{token_id}/",
            me("management_token_delete"),
        )
        .post(
            "/api/me/management-tokens/{token_id}/regenerate",
            me("management_token_regenerate"),
        )
        .patch(
            "/api/me/management-tokens/{token_id}/status",
            me("management_token_toggle"),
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
        .get("/", system_catalog("root"))
        .get("/health", system_catalog("health"))
        .get("/v1/health", system_catalog("health"))
        .get("/v1/providers", system_catalog("providers"))
        .get(
            "/v1/providers/{*provider}",
            system_catalog("provider_detail"),
        )
        .get("/v1/test-connection", system_catalog("test_connection"))
        .get("/test-connection", system_catalog("test_connection"))
        .get(
            "/install/{install_id}/",
            Spec::new("install", "script", "public:install"),
        )
        .get(
            "/i/{install_id}/",
            Spec::new("install", "script", "public:install"),
        )
}
