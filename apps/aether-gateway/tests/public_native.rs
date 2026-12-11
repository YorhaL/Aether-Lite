//! Real-PostgreSQL HTTP tests for the native public/user API.

mod common;

use common::{send, AdminFixture};
use http::{Method, StatusCode};
use serde_json::json;

const DEVICE: (&str, &str) = ("x-client-device-id", "native-device-1");

fn refresh_cookie(reply: &common::Reply) -> Option<String> {
    reply
        .headers
        .get_all(http::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|cookie| cookie.starts_with("aether_refresh_token="))
        .map(ToOwned::to_owned)
}

#[tokio::test]
async fn auth_login_refresh_and_logout_keep_cookie_policy() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };
    let login = send(
        &fixture.router,
        Method::POST,
        "/api/auth/login",
        &[DEVICE],
        Some(json!({
            "email": "admin@native.local",
            "password": "NativeAdmin#2026",
            "auth_type": "local",
        })),
    )
    .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    let cookie = refresh_cookie(&login).expect("login sets the refresh cookie");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(cookie.contains("SameSite=Lax"), "{cookie}");
    assert!(cookie.contains("Path=/api/auth"), "{cookie}");
    assert_eq!(
        login
            .headers
            .get(http::header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap()),
        Some("no-store")
    );

    // State-changing auth endpoints never run for GET.
    let get_login = send(
        &fixture.router,
        Method::GET,
        "/api/auth/login",
        &[DEVICE],
        None,
    )
    .await;
    assert_ne!(get_login.status, StatusCode::OK);
    assert!(refresh_cookie(&get_login).is_none());

    let pair = cookie.split(';').next().unwrap().to_string();
    let refreshed = send(
        &fixture.router,
        Method::POST,
        "/api/auth/refresh",
        &[DEVICE, ("cookie", pair.as_str())],
        None,
    )
    .await;
    assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.body);
    assert!(refreshed.body["access_token"].is_string());

    // A login from the same device replaces that device's session, so log out
    // with the freshly refreshed access token.
    let bearer = format!(
        "Bearer {}",
        refreshed.body["access_token"].as_str().unwrap()
    );
    let logout = send(
        &fixture.router,
        Method::POST,
        "/api/auth/logout",
        &[DEVICE, ("authorization", bearer.as_str())],
        None,
    )
    .await;
    assert_eq!(logout.status, StatusCode::OK, "{}", logout.body);
    let cleared = refresh_cookie(&logout).expect("logout clears the refresh cookie");
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    fixture.cleanup().await;
}

#[tokio::test]
async fn users_me_routes_require_a_session_and_manage_own_resources() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };
    let anonymous = send(&fixture.router, Method::GET, "/api/users/me", &[], None).await;
    assert_eq!(
        anonymous.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        anonymous.body
    );

    let me = fixture.admin(Method::GET, "/api/users/me", None).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    assert_eq!(me.body["email"], "admin@native.local");

    let created = fixture
        .admin(
            Method::POST,
            "/api/users/me/api-keys",
            Some(json!({ "name": "native-public-key" })),
        )
        .await;
    assert!(created.status.is_success(), "{}", created.body);
    let key_id = created.body["id"].as_str().expect("key id").to_string();

    let listed = fixture
        .admin(Method::GET, "/api/users/me/api-keys", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert!(listed.body.to_string().contains(&key_id));

    // Trailing-slash form of a parameterized route.
    let detail = fixture
        .admin(
            Method::GET,
            &format!("/api/users/me/api-keys/{key_id}/"),
            None,
        )
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);

    let deleted = fixture
        .admin(
            Method::DELETE,
            &format!("/api/users/me/api-keys/{key_id}"),
            None,
        )
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);

    let sessions = fixture
        .admin(Method::GET, "/api/users/me/sessions", None)
        .await;
    assert_eq!(sessions.status, StatusCode::OK, "{}", sessions.body);
    fixture.cleanup().await;
}

#[tokio::test]
async fn public_catalog_and_announcements_are_anonymous() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };
    let site = send(
        &fixture.router,
        Method::GET,
        "/api/public/site-info",
        &[],
        None,
    )
    .await;
    assert_eq!(site.status, StatusCode::OK, "{}", site.body);
    assert!(site.body["site_name"].is_string());

    for path in [
        "/api/announcements",
        "/api/announcements/",
        "/api/announcements/active",
    ] {
        let reply = send(&fixture.router, Method::GET, path, &[], None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }
    let settings = send(
        &fixture.router,
        Method::GET,
        "/api/auth/settings",
        &[],
        None,
    )
    .await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);

    // Unknown announcement → the family's not-found answer, not a 405.
    let missing = send(
        &fixture.router,
        Method::GET,
        "/api/announcements/does-not-exist",
        &[],
        None,
    )
    .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);

    // Unregistered methods fall back to the proxy pipeline instead of 405.
    let wrong_method = send(&fixture.router, Method::DELETE, "/api/auth/me", &[], None).await;
    assert_ne!(wrong_method.status, StatusCode::METHOD_NOT_ALLOWED);
    fixture.cleanup().await;
}
