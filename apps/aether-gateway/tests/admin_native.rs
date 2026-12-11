//! HTTP-level regression suite for the native Axum admin API (`api/admin`).
//!
//! Exercises real routing, the admin gate (401/403), the `{"detail"}` error
//! envelope and core CRUD against a live PostgreSQL database. Skips when no
//! PostgreSQL is available (see `EphemeralPostgresDatabase::try_create`).

mod common;

use std::net::SocketAddr;

use aether_gateway::build_router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use common::{send, AdminFixture};
use http::{Method, Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

#[tokio::test]
async fn native_admin_routes_require_authentication() {
    let router = build_router().expect("gateway router should build");
    for (method, path) in [
        (Method::GET, "/api/admin/wallets"),
        (Method::GET, "/api/admin/wallets/"),
        (Method::GET, "/api/admin/wallets/wallet-1"),
        (Method::POST, "/api/admin/wallets/wallet-1/adjust"),
    ] {
        let reply = send(&router, method.clone(), path, &[], Some(json!({}))).await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {}",
            reply.body
        );
        assert_eq!(reply.body["detail"], "admin authentication required");
        assert_eq!(reply.headers["cache-control"], "no-store");
    }
}

#[tokio::test]
async fn wallets_crud_permissions_and_errors() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let list = fixture
        .admin(Method::GET, "/api/admin/wallets?limit=10", None)
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(list.body["limit"], 10);
    assert_eq!(list.body["offset"], 0);
    assert!(list.body["items"].is_array());
    assert_eq!(list.headers["cache-control"], "no-store");
    assert_eq!(
        list.headers["x-aether-control-route-family"],
        "wallets_manage"
    );

    let bad_limit = fixture
        .admin(Method::GET, "/api/admin/wallets?limit=0", None)
        .await;
    assert_eq!(bad_limit.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_limit.body["detail"],
        "limit must be an integer between 1 and 200"
    );

    let missing = fixture
        .admin(Method::GET, "/api/admin/wallets/missing-wallet", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["detail"], "Wallet not found");

    let invalid_body = fixture
        .admin(
            Method::POST,
            "/api/admin/wallets/missing-wallet/adjust",
            Some(json!({ "amount_usd": "abc" })),
        )
        .await;
    assert_eq!(invalid_body.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid_body.body["detail"], "请求体格式无效");

    let zero = fixture
        .admin(
            Method::POST,
            "/api/admin/wallets/missing-wallet/adjust",
            Some(json!({ "amount_usd": 0 })),
        )
        .await;
    assert_eq!(zero.status, StatusCode::BAD_REQUEST);

    // Methods that are not native on a native path keep the legacy 404.
    let unknown_method = fixture
        .admin(Method::DELETE, "/api/admin/wallets", None)
        .await;
    assert_eq!(unknown_method.status, StatusCode::NOT_FOUND);

    // Scoped management tokens: read may list, but may not adjust balances.
    let read_token = fixture.management_token(&["admin:wallets:read"]).await;
    let read = fixture
        .with_token(&read_token, Method::GET, "/api/admin/wallets", None)
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    let denied = fixture
        .with_token(
            &read_token,
            Method::POST,
            "/api/admin/wallets/missing-wallet/adjust",
            Some(json!({ "amount_usd": 1 })),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    assert_eq!(denied.body["detail"], "management token permission denied");
    assert_eq!(denied.body["required_permission"], "admin:wallets:write");

    fixture.cleanup().await;
}

#[tokio::test]
async fn announcements_admin_lifecycle_and_public_reads() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let invalid = fixture
        .admin(
            Method::POST,
            "/api/announcements",
            Some(json!({ "title": 1 })),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.body["detail"], "请求体必须是合法的 JSON 对象");

    let created = fixture
        .admin(
            Method::POST,
            "/api/announcements",
            Some(json!({
                "title": "Native maintenance",
                "content": "Gateway upgrade tonight",
                "type": "info",
                "priority": 3,
                "is_pinned": true,
            })),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.body);
    assert_eq!(created.body["message"], "公告创建成功");
    assert_eq!(created.body["title"], "Native maintenance");
    let id = created.body["id"].as_str().expect("id").to_string();

    // Public reads on the same path still go through the public pipeline.
    let public_list = send(
        &fixture.router,
        Method::GET,
        "/api/announcements",
        &[],
        None,
    )
    .await;
    assert_eq!(public_list.status, StatusCode::OK, "{}", public_list.body);

    let updated = fixture
        .admin(
            Method::PUT,
            &format!("/api/announcements/{id}"),
            Some(json!({ "title": "Native maintenance (updated)" })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["message"], "公告更新成功");

    let deleted = fixture
        .admin(Method::DELETE, &format!("/api/announcements/{id}"), None)
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);
    assert_eq!(deleted.body["message"], "公告已删除");

    let deleted_again = fixture
        .admin(Method::DELETE, &format!("/api/announcements/{id}"), None)
        .await;
    assert_eq!(deleted_again.status, StatusCode::NOT_FOUND);
    assert_eq!(deleted_again.body["detail"], "Announcement not found");

    fixture.cleanup().await;
}

#[tokio::test]
async fn background_tasks_routes_and_escalated_permissions() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let list = fixture
        .admin(Method::GET, "/api/admin/tasks?page=1&page_size=5", None)
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(list.body["page_size"], 5);
    assert!(list.body["definitions"]
        .as_array()
        .is_some_and(|d| !d.is_empty()));

    let stats = fixture
        .admin(Method::GET, "/api/admin/tasks/stats", None)
        .await;
    assert_eq!(stats.status, StatusCode::OK, "{}", stats.body);
    assert!(stats.body["registered_tasks"].as_u64().unwrap_or(0) > 0);

    let detail = fixture
        .admin(Method::GET, "/api/admin/tasks/missing-run", None)
        .await;
    assert_eq!(detail.status, StatusCode::NOT_FOUND);
    assert_eq!(detail.body["detail"], "Task not found");

    let cancel = fixture
        .admin(Method::POST, "/api/admin/tasks/missing-run/cancel", None)
        .await;
    assert_eq!(cancel.status, StatusCode::NOT_FOUND);

    let unsupported = fixture
        .admin(
            Method::POST,
            "/api/admin/tasks/unknown.task/trigger",
            Some(json!({})),
        )
        .await;
    assert_eq!(unsupported.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        unsupported.body["detail"],
        "Unsupported task_key: unknown.task"
    );

    // Task detail/events expose raw payloads, so they require `admin:tasks:admin`.
    let read_token = fixture.management_token(&["admin:tasks:read"]).await;
    let listed = fixture
        .with_token(&read_token, Method::GET, "/api/admin/tasks", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    for path in ["/api/admin/tasks/run-1", "/api/admin/tasks/run-1/events"] {
        let denied = fixture
            .with_token(&read_token, Method::GET, path, None)
            .await;
        assert_eq!(
            denied.status,
            StatusCode::FORBIDDEN,
            "{path}: {}",
            denied.body
        );
        assert_eq!(denied.body["required_permission"], "admin:tasks:admin");
    }

    fixture.cleanup().await;
}

#[tokio::test]
async fn routing_groups_and_bindings_lifecycle() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let invalid = fixture
        .admin(Method::POST, "/api/admin/routing/groups", Some(json!([1])))
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert!(invalid.body["error"]["message"]
        .as_str()
        .is_some_and(|message| message.starts_with("request body must be valid JSON")));

    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/routing/groups",
            Some(json!({ "id": "group-native", "name": "Native group" })),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.body);
    assert_eq!(created.body["version"], 1);

    let fetched = fixture
        .admin(Method::GET, "/api/admin/routing/groups/group-native/", None)
        .await;
    assert_eq!(fetched.status, StatusCode::OK, "{}", fetched.body);
    assert_eq!(fetched.body["name"], "Native group");

    let patched = fixture
        .admin(
            Method::PATCH,
            "/api/admin/routing/groups/group-native",
            Some(json!({ "description": "patched", "sort_order": 4 })),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.body);
    assert_eq!(patched.body["description"], "patched");

    let published = fixture
        .admin(
            Method::POST,
            "/api/admin/routing/groups/group-native/publish",
            None,
        )
        .await;
    assert_eq!(published.status, StatusCode::OK, "{}", published.body);
    let versions = fixture
        .admin(
            Method::GET,
            "/api/admin/routing/groups/group-native/versions",
            None,
        )
        .await;
    assert_eq!(versions.status, StatusCode::OK, "{}", versions.body);
    assert_eq!(versions.body["total"], 1);

    let dry_run = fixture
        .admin(
            Method::POST,
            "/api/admin/routing/groups/group-native/dry-run",
            Some(json!({ "model": "gpt-4o" })),
        )
        .await;
    assert_eq!(dry_run.status, StatusCode::OK, "{}", dry_run.body);
    assert_eq!(dry_run.body["candidate_preview"]["status"], "policy_only");
    let empty_model = fixture
        .admin(
            Method::POST,
            "/api/admin/routing/groups/group-native/dry-run",
            Some(json!({ "model": " " })),
        )
        .await;
    assert_eq!(empty_model.status, StatusCode::BAD_REQUEST);
    assert_eq!(empty_model.body["detail"], "model must not be empty");

    let binding = fixture
        .admin(
            Method::POST,
            "/api/admin/routing/bindings",
            Some(json!({
                "id": "binding-native",
                "group_id": "group-native",
                "subject_type": "user_group",
                "subject_id": "ug-1",
            })),
        )
        .await;
    assert_eq!(binding.status, StatusCode::OK, "{}", binding.body);
    let bindings = fixture
        .admin(
            Method::GET,
            "/api/admin/routing/bindings?group_id=group-native",
            None,
        )
        .await;
    assert_eq!(bindings.status, StatusCode::OK, "{}", bindings.body);
    assert_eq!(bindings.body["total"], 1);
    let deleted_binding = fixture
        .admin(
            Method::DELETE,
            "/api/admin/routing/bindings/binding-native",
            None,
        )
        .await;
    assert_eq!(deleted_binding.status, StatusCode::NO_CONTENT);

    let deleted = fixture
        .admin(
            Method::DELETE,
            "/api/admin/routing/groups/group-native",
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let missing = fixture
        .admin(Method::GET, "/api/admin/routing/groups/group-native", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(
        missing.body["detail"],
        "routing group group-native not found"
    );

    fixture.cleanup().await;
}

#[tokio::test]
async fn endpoint_health_and_rpm_routes() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    for path in [
        "/api/admin/endpoints/health/v2/summary?kind=api_format&window=6h",
        "/api/admin/endpoints/health/v2/objects?kind=api_format&window=6h",
        "/api/admin/endpoints/health/v2/publication",
    ] {
        let reply = fixture.admin(Method::GET, path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
        assert_eq!(
            reply.headers["x-aether-control-route-family"],
            "endpoints_health"
        );
    }

    for (method, path) in [
        (Method::GET, "/api/admin/endpoints/health/key/missing-key"),
        (
            Method::PATCH,
            "/api/admin/endpoints/health/keys/missing-key",
        ),
        (Method::GET, "/api/admin/endpoints/rpm/key/missing-key"),
        (Method::DELETE, "/api/admin/endpoints/rpm/key/missing-key"),
    ] {
        let reply = fixture.admin(method.clone(), path, None).await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{method} {path}: {}",
            reply.body
        );
        assert_eq!(reply.body["detail"], "Key missing-key 不存在");
    }

    let recover_all = fixture
        .admin(Method::PATCH, "/api/admin/endpoints/health/keys", None)
        .await;
    assert_eq!(recover_all.status, StatusCode::OK, "{}", recover_all.body);

    fixture.cleanup().await;
}

#[tokio::test]
async fn adaptive_and_security_routes() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let keys = fixture
        .admin(Method::GET, "/api/admin/adaptive/keys", None)
        .await;
    assert_eq!(keys.status, StatusCode::OK, "{}", keys.body);
    assert_eq!(keys.body, json!([]));
    let summary = fixture
        .admin(Method::GET, "/api/admin/adaptive/summary", None)
        .await;
    assert_eq!(summary.status, StatusCode::OK, "{}", summary.body);
    assert_eq!(summary.body["total_adaptive_keys"], 0);
    let stats = fixture
        .admin(Method::GET, "/api/admin/adaptive/keys/missing/stats", None)
        .await;
    assert_eq!(stats.status, StatusCode::NOT_FOUND);
    assert_eq!(stats.body["detail"], "Key missing 不存在");
    let no_limit = fixture
        .admin(
            Method::PATCH,
            "/api/admin/adaptive/keys/missing/limit",
            None,
        )
        .await;
    assert_eq!(no_limit.status, StatusCode::BAD_REQUEST);
    assert_eq!(no_limit.body["detail"], "缺少 limit 参数");
    let bad_mode = fixture
        .admin(
            Method::PATCH,
            "/api/admin/adaptive/keys/missing/mode",
            Some(json!({ "enabled": "yes" })),
        )
        .await;
    assert_eq!(bad_mode.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad_mode.body["error"]["type"], "invalid_request");

    for path in [
        "/api/admin/security/ip/blacklist",
        "/api/admin/security/ip/blacklist/stats",
        "/api/admin/security/ip/whitelist",
    ] {
        let reply = fixture.admin(Method::GET, path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }
    let invalid_blacklist = fixture
        .admin(
            Method::POST,
            "/api/admin/security/ip/blacklist",
            Some(json!({ "ip_address": "not-an-ip", "reason": "x" })),
        )
        .await;
    assert_eq!(invalid_blacklist.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid_blacklist.body["detail"], "请求数据验证失败");
    for path in [
        "/api/admin/security/ip/whitelist/10.9.0.0%2F16",
        "/api/admin/security/ip/whitelist/10.9.0.0/16",
    ] {
        let reply = fixture.admin(Method::DELETE, path, None).await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{path}: {}",
            reply.body
        );
        assert_eq!(reply.body["detail"], "IP 10.9.0.0/16 不在白名单中");
    }
    let bad_remove = fixture
        .admin(
            Method::DELETE,
            "/api/admin/security/ip/blacklist/nope",
            None,
        )
        .await;
    assert_eq!(bad_remove.status, StatusCode::BAD_REQUEST);

    fixture.cleanup().await;
}

#[tokio::test]
async fn system_settings_configs_templates_and_maintenance() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    for path in [
        "/api/admin/system/version",
        "/api/admin/system/aws-regions",
        "/api/admin/system/stats",
        "/api/admin/system/api-formats",
        "/api/admin/system/settings",
        "/api/admin/system/configs",
        "/api/admin/system/email/templates",
        "/api/admin/system/cleanup/runs",
        "/api/admin/system/cleanup/usage/preview?older_than_days=30",
    ] {
        let reply = fixture.admin(Method::GET, path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }

    let settings = fixture
        .admin(
            Method::PUT,
            "/api/admin/system/settings",
            Some(json!({ "password_policy_level": "strong" })),
        )
        .await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);
    let settings = fixture
        .admin(Method::GET, "/api/admin/system/settings", None)
        .await;
    assert_eq!(settings.body["password_policy_level"], "strong");

    let set = fixture
        .admin(
            Method::PUT,
            "/api/admin/system/configs/site_name",
            Some(json!({ "value": "Native Gateway" })),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let get = fixture
        .admin(Method::GET, "/api/admin/system/configs/site_name", None)
        .await;
    assert_eq!(get.status, StatusCode::OK, "{}", get.body);
    assert_eq!(get.body["value"], "Native Gateway");
    let deleted = fixture
        .admin(Method::DELETE, "/api/admin/system/configs/site_name", None)
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);

    let template = fixture
        .admin(
            Method::GET,
            "/api/admin/system/email/templates/verification",
            None,
        )
        .await;
    assert_eq!(template.status, StatusCode::OK, "{}", template.body);
    let unknown = fixture
        .admin(
            Method::GET,
            "/api/admin/system/email/templates/unknown",
            None,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.body["detail"], "模板类型 'unknown' 不存在");
    let empty_update = fixture
        .admin(
            Method::PUT,
            "/api/admin/system/email/templates/verification",
            Some(json!({})),
        )
        .await;
    assert_eq!(empty_update.status, StatusCode::BAD_REQUEST);
    assert_eq!(empty_update.body["detail"], "请提供 subject 或 html");
    let saved = fixture
        .admin(
            Method::PUT,
            "/api/admin/system/email/templates/verification",
            Some(json!({ "subject": "Your code" })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let preview = fixture
        .admin(
            Method::POST,
            "/api/admin/system/email/templates/verification/preview",
            Some(json!({ "code": "999111" })),
        )
        .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert_eq!(preview.body["variables"]["code"], "999111");
    let reset = fixture
        .admin(
            Method::POST,
            "/api/admin/system/email/templates/verification/reset",
            None,
        )
        .await;
    assert_eq!(reset.status, StatusCode::OK, "{}", reset.body);
    assert_eq!(reset.body["template"]["type"], "verification");

    let bad_cleanup = fixture
        .admin(
            Method::POST,
            "/api/admin/system/cleanup/usage/manual",
            Some(json!({ "mode": "nope" })),
        )
        .await;
    assert_eq!(bad_cleanup.status, StatusCode::BAD_REQUEST);
    let bad_preview = fixture
        .admin(
            Method::GET,
            "/api/admin/system/cleanup/usage/preview?older_than_days=0",
            None,
        )
        .await;
    assert_eq!(bad_preview.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad_preview.body["detail"], "older_than_days 必须为正整数");

    fixture.cleanup().await;
}

fn with_merge_mode(mut document: Value, merge_mode: &str) -> Value {
    document["merge_mode"] = json!(merge_mode);
    document
}

#[tokio::test]
async fn system_transfer_round_trip_and_permissions() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let config = fixture
        .admin(Method::GET, "/api/admin/system/config/export", None)
        .await;
    assert_eq!(config.status, StatusCode::OK, "{}", config.body);
    assert!(config.headers["cache-control"]
        .to_str()
        .is_ok_and(|value| value.contains("no-store")));
    assert!(config.body["version"].is_string());

    let imported = fixture
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(with_merge_mode(config.body.clone(), "skip")),
        )
        .await;
    assert_eq!(imported.status, StatusCode::OK, "{}", imported.body);

    let users = fixture
        .admin(Method::GET, "/api/admin/system/users/export", None)
        .await;
    assert_eq!(users.status, StatusCode::OK, "{}", users.body);
    let users_imported = fixture
        .admin(
            Method::POST,
            "/api/admin/system/users/import",
            Some(with_merge_mode(users.body.clone(), "skip")),
        )
        .await;
    assert_eq!(
        users_imported.status,
        StatusCode::OK,
        "{}",
        users_imported.body
    );

    let data = fixture
        .admin(Method::GET, "/api/admin/system/data/export", None)
        .await;
    assert_eq!(data.status, StatusCode::OK, "{}", data.body);

    let invalid = fixture
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(json!({ "version": "0.1" })),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST, "{}", invalid.body);

    // Exports carry credentials: `admin:system:read`/`write` are not enough.
    let token = fixture
        .management_token(&["admin:system:read", "admin:system:write"])
        .await;
    let denied = fixture
        .with_token(&token, Method::GET, "/api/admin/system/config/export", None)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    assert_eq!(denied.body["required_permission"], "admin:system:admin");
    let allowed = fixture
        .with_token(&token, Method::GET, "/api/admin/system/version", None)
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.body);

    fixture.cleanup().await;
}

/// Regressions found in the v0.4.1 review: native routing must not widen the
/// legacy classifier's matching (trailing slashes, HEAD, shadowed paths).
#[tokio::test]
async fn native_routes_keep_legacy_matching_edges() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    for (method, path) in [
        // Trailing slash used to mean "recover one key with an empty id".
        (Method::PATCH, "/api/admin/endpoints/health/keys/"),
        // Exact-match legacy routes do not accept a trailing slash.
        (Method::POST, "/api/admin/tasks/run-1/cancel/"),
        (Method::POST, "/api/admin/system/purge/users/"),
        (Method::GET, "/api/admin/system/configs/site_name/"),
        // HEAD never ran admin handlers.
        (Method::HEAD, "/api/admin/system/data/export"),
        (Method::HEAD, "/api/admin/wallets"),
        // `active` is a public path, never an announcement id.
        (Method::PUT, "/api/announcements/active"),
        (Method::DELETE, "/api/announcements/active"),
    ] {
        let reply = fixture.admin(method.clone(), path, None).await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{method} {path}: {}",
            reply.body
        );
    }

    // Legacy trailing-slash forms stay accepted where the classifier allowed them.
    for path in [
        "/api/admin/wallets/",
        "/api/admin/tasks/",
        "/api/admin/tasks/stats/",
        "/api/admin/adaptive/summary/",
        "/api/admin/security/ip/blacklist/",
        "/api/admin/system/configs/",
        "/api/admin/system/email/templates/",
        "/api/admin/routing/groups/",
    ] {
        let reply = fixture.admin(Method::GET, path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }
    let active = send(
        &fixture.router,
        Method::GET,
        "/api/announcements/active",
        &[],
        None,
    )
    .await;
    assert_eq!(active.status, StatusCode::OK, "{}", active.body);

    // Unsupported task keys are rejected before the body is parsed.
    let mut request = Request::builder()
        .method(Method::POST)
        .uri("/api/admin/tasks/unknown.task/trigger")
        .header("authorization", fixture.bearer.as_str())
        .header("x-client-device-id", "native-device-1")
        .body(Body::from("not-json"))
        .expect("request should build");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 42_000))));
    let response = fixture
        .router
        .clone()
        .oneshot(request)
        .await
        .expect("router should respond");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    fixture.cleanup().await;
}

#[tokio::test]
async fn management_tokens_lifecycle_and_self_management_ban() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let catalog = fixture
        .admin(
            Method::GET,
            "/api/admin/management-tokens/permissions/catalog",
            None,
        )
        .await;
    assert_eq!(catalog.status, StatusCode::OK, "{}", catalog.body);

    let invalid = fixture
        .admin(
            Method::POST,
            "/api/admin/management-tokens",
            Some(json!({ "name": "" })),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);

    let secret = fixture.management_token(&["admin:wallets:read"]).await;
    let list = fixture
        .admin(Method::GET, "/api/admin/management-tokens?limit=10", None)
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(list.body["total"], 1);
    let id = list.body["items"][0]["id"]
        .as_str()
        .expect("token id")
        .to_string();
    let path = format!("/api/admin/management-tokens/{id}");

    let fetched = fixture.admin(Method::GET, &path, None).await;
    assert_eq!(fetched.status, StatusCode::OK, "{}", fetched.body);
    let updated = fixture
        .admin(
            Method::PUT,
            &path,
            Some(json!({ "description": "rotated" })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["message"], "更新成功");
    let toggled = fixture
        .admin(Method::PATCH, &format!("{path}/status"), None)
        .await;
    assert_eq!(toggled.status, StatusCode::OK, "{}", toggled.body);
    assert_eq!(toggled.body["message"], "Token 已禁用");
    let toggled = fixture
        .admin(Method::PATCH, &format!("{path}/status"), None)
        .await;
    assert_eq!(toggled.body["message"], "Token 已启用");

    // Even a token holding the scope may not manage tokens.
    let denied = fixture
        .with_token(&secret, Method::GET, "/api/admin/management-tokens", None)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);

    let regenerated = fixture
        .admin(Method::POST, &format!("{path}/regenerate"), None)
        .await;
    assert_eq!(regenerated.status, StatusCode::OK, "{}", regenerated.body);
    assert!(regenerated.body["token"]
        .as_str()
        .is_some_and(|token| token != secret));
    assert_eq!(regenerated.headers["cache-control"], "no-store");

    let deleted = fixture.admin(Method::DELETE, &path, None).await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);
    let missing = fixture.admin(Method::GET, &path, None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["detail"], "Management Token 不存在");

    fixture.cleanup().await;
}

#[tokio::test]
async fn users_groups_sessions_and_user_api_keys_lifecycle() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let group = fixture
        .admin(
            Method::POST,
            "/api/admin/user-groups",
            Some(json!({ "name": "native-group" })),
        )
        .await;
    assert!(group.status.is_success(), "{}", group.body);
    let groups = fixture
        .admin(Method::GET, "/api/admin/user-groups/", None)
        .await;
    assert_eq!(groups.status, StatusCode::OK, "{}", groups.body);
    let group_id = groups.body["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["name"] == "native-group"))
        .and_then(|item| item["id"].as_str())
        .expect("created group should be listed")
        .to_string();

    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/users",
            Some(json!({
                "username": "native_user",
                "password": "NativeUser#2026",
                "email": "native.user@native.local",
                "group_ids": [group_id],
            })),
        )
        .await;
    assert!(created.status.is_success(), "{}", created.body);
    let user_id = created.body["id"].as_str().expect("user id").to_string();
    let user_path = format!("/api/admin/users/{user_id}");

    let fetched = fixture.admin(Method::GET, &user_path, None).await;
    assert_eq!(fetched.status, StatusCode::OK, "{}", fetched.body);
    assert_eq!(fetched.body["username"], "native_user");
    let listed = fixture
        .admin(Method::GET, "/api/admin/users?limit=50", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let members = fixture
        .admin(
            Method::GET,
            &format!("/api/admin/user-groups/{group_id}/members"),
            None,
        )
        .await;
    assert_eq!(members.status, StatusCode::OK, "{}", members.body);

    let updated = fixture
        .admin(
            Method::PUT,
            &user_path,
            Some(json!({ "email": "renamed@native.local" })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    let sessions = fixture
        .admin(Method::GET, &format!("{user_path}/sessions"), None)
        .await;
    assert_eq!(sessions.status, StatusCode::OK, "{}", sessions.body);

    let key = fixture
        .admin(
            Method::POST,
            &format!("{user_path}/api-keys"),
            Some(json!({ "name": "native-key" })),
        )
        .await;
    assert!(key.status.is_success(), "{}", key.body);
    let key_id = key.body["id"].as_str().expect("key id").to_string();
    let key_path = format!("{user_path}/api-keys/{key_id}");
    let keys = fixture
        .admin(Method::GET, &format!("{user_path}/api-keys"), None)
        .await;
    assert_eq!(keys.status, StatusCode::OK, "{}", keys.body);
    let revealed = fixture
        .admin(Method::GET, &format!("{key_path}/full-key"), None)
        .await;
    assert_eq!(revealed.status, StatusCode::OK, "{}", revealed.body);
    assert_eq!(revealed.headers["cache-control"], "no-store");

    // Revealing a usable key is an `admin`-level permission even for `users:write` tokens.
    let token = fixture
        .management_token(&["admin:users:read", "admin:users:write"])
        .await;
    let denied = fixture
        .with_token(&token, Method::GET, &format!("{key_path}/full-key"), None)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    assert_eq!(denied.body["required_permission"], "admin:users:admin");

    let deleted_key = fixture.admin(Method::DELETE, &key_path, None).await;
    assert!(deleted_key.status.is_success(), "{}", deleted_key.body);
    let deleted_user = fixture.admin(Method::DELETE, &user_path, None).await;
    assert!(deleted_user.status.is_success(), "{}", deleted_user.body);
    let deleted_group = fixture
        .admin(
            Method::DELETE,
            &format!("/api/admin/user-groups/{group_id}"),
            None,
        )
        .await;
    assert!(deleted_group.status.is_success(), "{}", deleted_group.body);

    fixture.cleanup().await;
}

#[tokio::test]
async fn standalone_api_keys_and_oauth_provider_routes() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/api-keys",
            Some(json!({ "name": "native-standalone" })),
        )
        .await;
    assert!(created.status.is_success(), "{}", created.body);
    let key_id = created.body["id"].as_str().expect("api key id").to_string();
    let listed = fixture
        .admin(Method::GET, "/api/admin/api-keys/", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let detail = fixture
        .admin(Method::GET, &format!("/api/admin/api-keys/{key_id}"), None)
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);

    // `include_key=true` reveals a usable credential and needs `admin:api_keys:admin`.
    let token = fixture.management_token(&["admin:api_keys:read"]).await;
    let plain = fixture
        .with_token(
            &token,
            Method::GET,
            &format!("/api/admin/api-keys/{key_id}"),
            None,
        )
        .await;
    assert_eq!(plain.status, StatusCode::OK, "{}", plain.body);
    let revealed = fixture
        .with_token(
            &token,
            Method::GET,
            &format!("/api/admin/api-keys/{key_id}?include_key=true"),
            None,
        )
        .await;
    assert_eq!(revealed.status, StatusCode::FORBIDDEN, "{}", revealed.body);
    assert_eq!(revealed.body["required_permission"], "admin:api_keys:admin");

    let toggled = fixture
        .admin(
            Method::PATCH,
            &format!("/api/admin/api-keys/{key_id}"),
            Some(json!({})),
        )
        .await;
    assert!(toggled.status.is_success(), "{}", toggled.body);
    let deleted = fixture
        .admin(
            Method::DELETE,
            &format!("/api/admin/api-keys/{key_id}"),
            None,
        )
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);

    let types = fixture
        .admin(Method::GET, "/api/admin/oauth/supported-types", None)
        .await;
    assert_eq!(types.status, StatusCode::OK, "{}", types.body);
    let providers = fixture
        .admin(Method::GET, "/api/admin/oauth/providers", None)
        .await;
    assert_eq!(providers.status, StatusCode::OK, "{}", providers.body);
    let missing = fixture
        .admin(Method::GET, "/api/admin/oauth/providers/linuxdo", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["detail"], "Provider 配置不存在");
    let invalid = fixture
        .admin(
            Method::PUT,
            "/api/admin/oauth/providers/linuxdo",
            Some(json!([])),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.body["error"]["type"], "invalid_request");

    fixture.cleanup().await;
}

#[tokio::test]
async fn global_models_and_model_catalog_routes() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/models/global",
            Some(json!({ "name": "native-model", "display_name": "Native Model" })),
        )
        .await;
    assert!(created.status.is_success(), "{}", created.body);
    let model_id = created.body["id"]
        .as_str()
        .expect("global model id")
        .to_string();
    let path = format!("/api/admin/models/global/{model_id}");

    for path in [
        "/api/admin/models/global".to_string(),
        "/api/admin/models/catalog".to_string(),
        path.clone(),
        format!("{path}/providers"),
        format!("{path}/routing"),
    ] {
        let reply = fixture.admin(Method::GET, &path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }
    let updated = fixture
        .admin(
            Method::PATCH,
            &path,
            Some(json!({ "display_name": "Renamed" })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["display_name"], "Renamed");

    let deleted = fixture.admin(Method::DELETE, &path, None).await;
    assert!(deleted.status.is_success(), "{}", deleted.body);
    let missing = fixture.admin(Method::GET, &path, None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);

    fixture.cleanup().await;
}

#[tokio::test]
async fn providers_endpoints_and_observability_routes() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let provider = fixture
        .admin(
            Method::POST,
            "/api/admin/providers",
            Some(json!({ "name": "native-provider" })),
        )
        .await;
    assert!(provider.status.is_success(), "{}", provider.body);
    let provider_id = provider.body["id"]
        .as_str()
        .expect("provider id")
        .to_string();

    let endpoint = fixture
        .admin(
            Method::POST,
            &format!("/api/admin/endpoints/providers/{provider_id}/endpoints"),
            Some(json!({
                "provider_id": provider_id,
                "api_format": "openai:chat",
                "base_url": "https://api.example.com",
            })),
        )
        .await;
    assert!(endpoint.status.is_success(), "{}", endpoint.body);
    let endpoint_id = endpoint.body["id"]
        .as_str()
        .expect("endpoint id")
        .to_string();

    for path in [
        "/api/admin/providers".to_string(),
        "/api/admin/providers/summary".to_string(),
        format!("/api/admin/providers/{provider_id}/summary"),
        format!("/api/admin/providers/{provider_id}/models"),
        format!("/api/admin/endpoints/providers/{provider_id}/endpoints"),
        format!("/api/admin/endpoints/providers/{provider_id}/keys"),
        format!("/api/admin/endpoints/{endpoint_id}"),
        "/api/admin/endpoints/keys/grouped-by-format".to_string(),
        "/api/admin/usage/records?limit=5".to_string(),
        "/api/admin/usage/stats".to_string(),
        "/api/admin/stats/leaderboard/models".to_string(),
        "/api/admin/overview/dashboard/summary".to_string(),
        "/api/admin/monitoring/system-status".to_string(),
        "/api/admin/monitoring/resilience-status".to_string(),
        "/api/admin/monitoring/cache/stats".to_string(),
    ] {
        let reply = fixture.admin(Method::GET, &path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }

    // Reading endpoint rules in plaintext is an `admin`-level permission.
    let token = fixture
        .management_token(&[
            "admin:endpoints_manage:read",
            "admin:endpoints_manage:write",
        ])
        .await;
    let denied = fixture
        .with_token(
            &token,
            Method::GET,
            &format!("/api/admin/endpoints/{endpoint_id}/rules/reveal"),
            None,
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    assert_eq!(
        denied.body["required_permission"],
        "admin:endpoints_manage:admin"
    );

    // Trailing-slash forms the legacy parsers accepted keep working.
    for path in [
        format!("/api/admin/endpoints/{endpoint_id}/"),
        "/api/admin/monitoring/cache/stats".to_string(),
    ] {
        let reply = fixture.admin(Method::GET, &path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }
    let token_list = fixture
        .admin(Method::GET, "/api/admin/management-tokens", None)
        .await;
    let token_id = token_list.body["items"][0]["id"]
        .as_str()
        .expect("token id")
        .to_string();
    let token_slash = fixture
        .admin(
            Method::GET,
            &format!("/api/admin/management-tokens/{token_id}/"),
            None,
        )
        .await;
    assert_eq!(token_slash.status, StatusCode::OK, "{}", token_slash.body);

    let unknown = fixture
        .admin(Method::GET, "/api/admin/does-not-exist", None)
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.body["detail"], "Route not found");

    let deleted = fixture
        .admin(
            Method::DELETE,
            &format!("/api/admin/endpoints/{endpoint_id}"),
            None,
        )
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);
    let deleted = fixture
        .admin(
            Method::DELETE,
            &format!("/api/admin/providers/{provider_id}"),
            None,
        )
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);

    fixture.cleanup().await;
}
