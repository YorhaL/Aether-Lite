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

    let settings = send(
        &fixture.router,
        Method::GET,
        "/api/auth/settings",
        &[],
        None,
    )
    .await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);

    // Unregistered methods fall back to the proxy pipeline instead of 405.
    let wrong_method = send(&fixture.router, Method::DELETE, "/api/auth/me", &[], None).await;
    assert_ne!(wrong_method.status, StatusCode::METHOD_NOT_ALLOWED);
    fixture.cleanup().await;
}

#[tokio::test]
async fn my_wallet_matches_the_auth_me_billing_summary() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };
    let anonymous = send(&fixture.router, Method::GET, "/api/me/wallet", &[], None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let wallet = fixture.admin(Method::GET, "/api/me/wallet", None).await;
    assert_eq!(wallet.status, StatusCode::OK, "{}", wallet.body);
    assert!(wallet.body["id"].is_string() && wallet.body["balance"].is_number());
    assert!(wallet.body["unlimited"].is_boolean());
    let me = fixture.admin(Method::GET, "/api/auth/me", None).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    assert_eq!(me.body["billing"], wallet.body);

    let legacy = fixture
        .admin(Method::GET, "/api/wallet/balance", None)
        .await;
    assert_eq!(legacy.status, StatusCode::NOT_FOUND, "{}", legacy.body);
}

#[tokio::test]
async fn user_announcement_read_state_and_own_management_tokens() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };
    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/announcements",
            Some(json!({ "title": "t", "content": "c", "type": "info", "requires_ack": true })),
        )
        .await;
    let id = created.body["id"].as_str().expect("id").to_string();

    let anonymous = send(
        &fixture.router,
        Method::GET,
        "/api/me/announcements",
        &[],
        None,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let page = fixture
        .admin(Method::GET, "/api/me/announcements?limit=5", None)
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(
        (
            page.body["total"].clone(),
            page.body["unread_count"].clone()
        ),
        (json!(1), json!(1))
    );
    assert_eq!(page.body["items"][0]["is_read"], false);
    let unread = fixture
        .admin(Method::GET, "/api/me/announcements/unread", None)
        .await;
    assert_eq!(unread.body["count"], 1);
    assert_eq!(unread.body["required"][0]["id"], id.as_str());

    let missing = fixture
        .admin(Method::POST, "/api/me/announcements/missing/read", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let read = fixture
        .admin(
            Method::POST,
            &format!("/api/me/announcements/{id}/read"),
            None,
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT, "{}", read.body);
    let unread = fixture
        .admin(Method::GET, "/api/me/announcements/unread", None)
        .await;
    assert_eq!(
        (
            unread.body["count"].clone(),
            unread.body["required"].clone()
        ),
        (json!(0), json!([]))
    );
    let read_all = fixture
        .admin(Method::POST, "/api/me/announcements/read-all", None)
        .await;
    assert_eq!(read_all.status, StatusCode::NO_CONTENT);

    // Self-service tokens: no owner in the view, quota reported, duplicates rejected.
    let created = fixture
        .admin(
            Method::POST,
            "/api/me/management-tokens",
            Some(json!({ "name": "mine", "permissions": ["admin:wallets:read"] })),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.headers["pragma"], "no-cache");
    assert_eq!(created.body["token"]["user"], serde_json::Value::Null);
    let token_id = created.body["token"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let duplicate = fixture
        .admin(
            Method::POST,
            "/api/me/management-tokens",
            Some(json!({ "name": "mine" })),
        )
        .await;
    assert_eq!(duplicate.status, StatusCode::BAD_REQUEST);
    assert_eq!(duplicate.body["detail"], "已存在名为 'mine' 的 Token");
    let list = fixture
        .admin(Method::GET, "/api/me/management-tokens", None)
        .await;
    assert_eq!(list.body["quota"]["used"], 1);
    let cleared = fixture
        .admin(
            Method::PATCH,
            &format!("/api/me/management-tokens/{token_id}"),
            Some(json!({ "description": "", "expires_at": "2999-01-01T00:00:00" })),
        )
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.body);
    assert_eq!(cleared.body["description"], serde_json::Value::Null);
    assert_eq!(cleared.body["expires_at"], "2999-01-01T00:00:00Z");
    let disabled = fixture
        .admin(
            Method::PATCH,
            &format!("/api/me/management-tokens/{token_id}"),
            Some(json!({ "is_active": false })),
        )
        .await;
    assert_eq!(disabled.body["is_active"], false, "{}", disabled.body);
    let deleted = fixture
        .admin(
            Method::DELETE,
            &format!("/api/me/management-tokens/{token_id}"),
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let missing = fixture
        .admin(Method::GET, "/api/me/management-tokens/missing", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["detail"], "Management Token 不存在");
    fixture.cleanup().await;
}
