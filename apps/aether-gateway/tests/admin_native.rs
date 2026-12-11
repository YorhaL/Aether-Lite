//! HTTP-level regression suite for the native Axum admin API (`api/admin`).
//!
//! Exercises real routing, the admin gate (401/403), the `{"detail"}` error
//! envelope and core CRUD against a live PostgreSQL database. Skips when no
//! PostgreSQL is available (see `EphemeralPostgresDatabase::try_create`).

mod common;

use aether_gateway::build_router;
use common::{send, AdminFixture};
use http::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::Connection;

#[tokio::test]
async fn native_admin_routes_require_authentication() {
    let router = build_router().expect("gateway router should build");
    for (method, path) in [
        (Method::GET, "/api/admin/wallets"),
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
    assert!(list.body["items"].is_array() && list.body["total"].is_number());
    assert_eq!(list.body.get("limit"), None);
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
    assert_eq!(
        invalid_body.body["detail"],
        "request body must be {\"amount_usd\": number}"
    );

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
async fn announcements_admin_lifecycle() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let invalid = fixture
        .admin(
            Method::POST,
            "/api/admin/announcements",
            Some(json!({ "title": "only a title" })),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        invalid.body["detail"],
        "title, content and type are required"
    );
    let bad_kind = fixture
        .admin(
            Method::POST,
            "/api/admin/announcements",
            Some(json!({ "title": "t", "content": "c", "type": "spam" })),
        )
        .await;
    assert_eq!(
        bad_kind.status,
        StatusCode::BAD_REQUEST,
        "{}",
        bad_kind.body
    );

    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/announcements",
            Some(json!({
                "title": "Native maintenance",
                "content": "Gateway upgrade tonight",
                "type": "maintenance",
                "priority": 3,
                "is_pinned": true,
                "end_time": "2099-01-01T00:00:00Z",
            })),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["title"], "Native maintenance");
    assert_eq!(created.body["end_time"], "2099-01-01T00:00:00Z");
    let id = created.body["id"].as_str().expect("id").to_string();
    let path = format!("/api/admin/announcements/{id}");

    // PATCH keeps absent fields and clears a schedule bound sent as null.
    let updated = fixture
        .admin(
            Method::PATCH,
            &path,
            Some(json!({ "title": "Native maintenance (updated)", "end_time": null, "is_active": false })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(updated.body["title"], "Native maintenance (updated)");
    assert_eq!(updated.body["content"], "Gateway upgrade tonight");
    assert_eq!(updated.body["end_time"], serde_json::Value::Null);
    assert_eq!(updated.body["is_active"], false);

    // Admins still see (and can re-enable) an inactive announcement.
    let listed = fixture
        .admin(Method::GET, "/api/admin/announcements", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body["total"], 1);
    assert_eq!(listed.body["items"][0]["id"], id.as_str());
    assert_eq!(listed.body["items"][0]["is_read"], false);
    let feed = fixture
        .admin(Method::GET, "/api/me/announcements", None)
        .await;
    assert_eq!(
        feed.body["total"], 0,
        "inactive announcements are not in the feed"
    );

    let missing = fixture
        .admin(
            Method::PATCH,
            "/api/admin/announcements/missing",
            Some(json!({ "title": "x" })),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let deleted = fixture.admin(Method::DELETE, &path, None).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let deleted_again = fixture.admin(Method::DELETE, &path, None).await;
    assert_eq!(deleted_again.status, StatusCode::NOT_FOUND);
    assert_eq!(deleted_again.body["detail"], "Announcement not found");

    fixture.cleanup().await;
}

#[tokio::test]
async fn background_tasks_routes_and_escalated_permissions() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let mut db = sqlx::PgConnection::connect(fixture.db.database_url())
        .await
        .expect("test database should accept connections");
    sqlx::query(
        "INSERT INTO background_task_runs
           (id, task_key, kind, \"trigger\", status, attempt, max_attempts, progress_percent,
            payload_json, created_by, created_at_unix_secs, started_at_unix_secs,
            updated_at_unix_secs)
         VALUES ('run-1', 'admin.provider.delete', 'on_demand', 'manual', 'running', 1, 3, 40,
                 '{\"total_keys\": 2}', 'admin', 1, 2, 2)",
    )
    .execute(&mut db)
    .await
    .expect("seed task run");

    let list = fixture
        .admin(Method::GET, "/api/admin/tasks?status=running&limit=5", None)
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    assert_eq!(list.body["total"], 1);
    let item = &list.body["items"][0];
    assert_eq!(
        (item["id"].as_str(), item["has_payload"].as_bool()),
        (Some("run-1"), Some(true))
    );
    assert!(item.get("payload").is_none() && list.body.get("definitions").is_none());

    let bad_status = fixture
        .admin(Method::GET, "/api/admin/tasks?status=bogus", None)
        .await;
    assert_eq!(
        bad_status.status,
        StatusCode::BAD_REQUEST,
        "{}",
        bad_status.body
    );

    let stats = fixture
        .admin(Method::GET, "/api/admin/tasks/stats", None)
        .await;
    assert_eq!(stats.status, StatusCode::OK, "{}", stats.body);
    assert!(stats.body["registered_tasks"].as_u64().unwrap_or(0) > 0);
    assert_eq!(
        (
            stats.body["running_count"].as_i64(),
            stats.body["by_status"]["running"].as_i64()
        ),
        (Some(1), Some(1))
    );

    let cancel = fixture
        .admin(Method::POST, "/api/admin/tasks/run-1/cancel", None)
        .await;
    assert_eq!(cancel.status, StatusCode::NO_CONTENT, "{}", cancel.body);
    let detail = fixture
        .admin(Method::GET, "/api/admin/tasks/run-1", None)
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    assert_eq!(detail.body["cancel_requested"], true);
    assert_eq!(detail.body["payload"], json!({ "total_keys": 2 }));
    assert_eq!(detail.body["events"][0]["event_type"], "cancel_requested");
    assert!(detail.body.get("owner_instance").is_none());

    let missing = fixture
        .admin(Method::GET, "/api/admin/tasks/missing-run", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["detail"], "Task not found");
    let cancel_missing = fixture
        .admin(Method::POST, "/api/admin/tasks/missing-run/cancel", None)
        .await;
    assert_eq!(cancel_missing.status, StatusCode::NOT_FOUND);

    // Task detail exposes payloads, so it requires `admin:tasks:admin`.
    let read_token = fixture.management_token(&["admin:tasks:read"]).await;
    let listed = fixture
        .with_token(&read_token, Method::GET, "/api/admin/tasks", None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let denied = fixture
        .with_token(&read_token, Method::GET, "/api/admin/tasks/run-1", None)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);
    assert_eq!(denied.body["required_permission"], "admin:tasks:admin");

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
        // Rewritten domains follow the no-trailing-slash convention.
        (Method::GET, "/api/admin/wallets/"),
        (Method::GET, "/api/admin/tasks/"),
        (Method::GET, "/api/admin/tasks/stats/"),
        // Removed: events are part of the detail, providers are deleted directly.
        (Method::GET, "/api/admin/tasks/run-1/events"),
        (
            Method::POST,
            "/api/admin/tasks/admin.provider.delete/trigger",
        ),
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
        "/api/admin/adaptive/summary/",
        "/api/admin/security/ip/blacklist/",
        "/api/admin/system/configs/",
        "/api/admin/system/email/templates/",
        "/api/admin/routing/groups/",
    ] {
        let reply = fixture.admin(Method::GET, path, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    }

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
            "/api/admin/management-tokens/permissions",
            None,
        )
        .await;
    assert_eq!(catalog.status, StatusCode::OK, "{}", catalog.body);
    assert!(catalog.body["items"][0]["access"].is_string());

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
            Method::PATCH,
            &path,
            Some(json!({ "description": "rotated", "is_active": false })),
        )
        .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(
        (
            updated.body["description"].as_str(),
            updated.body["is_active"].as_bool()
        ),
        (Some("rotated"), Some(false))
    );
    let enabled = fixture
        .admin(Method::PATCH, &path, Some(json!({ "is_active": true })))
        .await;
    assert_eq!(enabled.body["is_active"], true, "{}", enabled.body);
    assert_eq!(enabled.body["description"], "rotated");

    // Even a token holding the scope may not manage tokens.
    let denied = fixture
        .with_token(&secret, Method::GET, "/api/admin/management-tokens", None)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.body);

    let regenerated = fixture
        .admin(Method::POST, &format!("{path}/regenerate"), None)
        .await;
    assert_eq!(regenerated.status, StatusCode::OK, "{}", regenerated.body);
    assert!(regenerated.body["secret"]
        .as_str()
        .is_some_and(|token| token != secret));
    assert_eq!(regenerated.body["token"]["id"], id.as_str());
    assert_eq!(regenerated.headers["cache-control"], "no-store");

    let deleted = fixture.admin(Method::DELETE, &path, None).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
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
    // Rewritten domains follow the no-trailing-slash convention.
    assert_eq!(
        token_slash.status,
        StatusCode::NOT_FOUND,
        "{}",
        token_slash.body
    );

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

fn is_rfc3339_secs(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.len() == 20 && text.ends_with('Z'))
}

#[tokio::test]
async fn rewritten_domains_keep_their_json_contracts() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    // Wallets: the bootstrap admin owns one.
    let list = fixture.admin(Method::GET, "/api/admin/wallets", None).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let wallet = list.body["items"][0].clone();
    assert_eq!(wallet["owner_type"], "user");
    assert_eq!(wallet["owner_name"], "native_admin");
    assert!(wallet["unlimited"].is_boolean() && wallet["balance"].is_number());
    assert!(is_rfc3339_secs(&wallet["created_at"]) && is_rfc3339_secs(&wallet["updated_at"]));
    let path = format!("/api/admin/wallets/{}", wallet["id"].as_str().unwrap());
    let detail = fixture.admin(Method::GET, &path, None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    assert_eq!(detail.body["created_at"], wallet["created_at"]);
    assert_eq!(detail.body["owner_name"], "native_admin");
    let adjusted = fixture
        .admin(
            Method::POST,
            &format!("{path}/adjust"),
            Some(json!({ "amount_usd": 2.5 })),
        )
        .await;
    assert_eq!(adjusted.status, StatusCode::OK, "{}", adjusted.body);
    assert_eq!(adjusted.body["id"], wallet["id"]);
    assert_eq!(
        adjusted.body["balance"].as_f64(),
        wallet["balance"].as_f64().map(|balance| balance + 2.5)
    );

    // Announcements: created resources carry the author and RFC 3339 times.
    let created = fixture
        .admin(
            Method::POST,
            "/api/admin/announcements",
            Some(json!({ "title": "t", "content": "c", "type": "info", "requires_ack": true })),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["author"]["username"], "native_admin");
    assert_eq!(created.body["start_time"], Value::Null);
    assert!(is_rfc3339_secs(&created.body["created_at"]));
    let bad_limit = fixture
        .admin(Method::GET, "/api/admin/announcements?limit=0", None)
        .await;
    assert_eq!(
        bad_limit.body["detail"],
        "limit must be an integer between 1 and 200"
    );

    // Tasks: list items carry presence flags, never payloads.
    let tasks = fixture.admin(Method::GET, "/api/admin/tasks", None).await;
    assert_eq!(tasks.status, StatusCode::OK, "{}", tasks.body);
    for item in tasks.body["items"].as_array().unwrap() {
        assert!(item["has_payload"].is_boolean() && item.get("payload").is_none());
    }
    let stats = fixture
        .admin(Method::GET, "/api/admin/tasks/stats", None)
        .await;
    assert!(stats.body["by_status"].is_object() && stats.body["total"].is_number());

    // Management tokens: admin view includes the owner, never the hash.
    fixture.management_token(&["admin:wallets:read"]).await;
    let tokens = fixture
        .admin(Method::GET, "/api/admin/management-tokens", None)
        .await;
    let token = &tokens.body["items"][0];
    assert_eq!(token["user"]["username"], "native_admin");
    assert!(token["token_display"]
        .as_str()
        .is_some_and(|d| d.ends_with("...****")));
    assert_eq!(token["permission_mode"], "read_only");
    assert!(token.get("token_prefix").is_none() && token.get("token_hash").is_none());
    assert_eq!(token["expires_at"], Value::Null);
    assert!(is_rfc3339_secs(&token["created_at"]));

    fixture.cleanup().await;
}

#[tokio::test]
async fn provider_catalog_contracts_and_secret_handling() {
    let Some(f) = AdminFixture::start().await else {
        return;
    };
    let id = |reply: &common::Reply| reply.body["id"].as_str().unwrap_or_default().to_string();

    // Providers: validation messages and the summary view after an update.
    let provider = f
        .admin(
            Method::POST,
            "/api/admin/providers/",
            Some(json!({ "name": "p1", "request_timeout": "30", "failover_rules": {"rules": []} })),
        )
        .await;
    assert_eq!(
        provider.body["message"], "提供商创建成功",
        "{}",
        provider.body
    );
    let p = id(&provider);
    for (body, detail) in [
        (json!({"name": "p1"}), "提供商名称 'p1' 已存在"),
        (json!({"name": "  "}), "name 为必填字段"),
        (json!({}), "请求体必须是合法的 JSON 对象"),
        (
            json!({"name": "px", "request_timeout": -1}),
            "request_timeout 必须是 1 到",
        ),
    ] {
        let reply = f
            .admin(Method::POST, "/api/admin/providers/", Some(body))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        let text = reply.body["detail"].as_str().unwrap_or_default();
        assert!(text.starts_with(detail), "{}", reply.body);
    }
    let summary = f
        .admin(
            Method::PATCH,
            &format!("/api/admin/providers/{p}"),
            Some(json!({"description": "d2"})),
        )
        .await;
    assert_eq!(summary.body["description"], "d2");
    assert_eq!(summary.body["request_timeout"], 30.0);
    assert_eq!(summary.body["failover_rules"], json!({"rules": []}));
    assert!(is_rfc3339_secs(&summary.body["created_at"]));
    let missing = f
        .admin(Method::PATCH, "/api/admin/providers/nope", Some(json!({})))
        .await;
    assert_eq!(missing.body["detail"], "Provider nope 不存在");

    // Endpoints: secret header values are masked in views and revealed only on demand.
    let endpoint = f
        .admin(
            Method::POST,
            &format!("/api/admin/endpoints/providers/{p}/endpoints"),
            Some(json!({
                "provider_id": p, "api_format": "openai:chat", "base_url": "https://api.example.com/",
                "header_rules": [{"action": "set", "key": "X-A", "value": "header-secret"}]
            })),
        )
        .await;
    assert_eq!(endpoint.body["base_url"], "https://api.example.com");
    assert_eq!(endpoint.body["header_rules"][0]["value"], "***");
    let e = id(&endpoint);
    let reveal_rules = format!("/api/admin/endpoints/{e}/rules/reveal");
    let revealed = f.admin(Method::GET, &reveal_rules, None).await;
    assert_eq!(revealed.body["header_rules"][0]["value"], "header-secret");
    assert_eq!(revealed.headers["cache-control"], "no-store");
    let masked_rules = json!({ "header_rules": endpoint.body["header_rules"] });
    let kept = f
        .admin(
            Method::PUT,
            &format!("/api/admin/endpoints/{e}"),
            Some(masked_rules),
        )
        .await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.body);
    let revealed = f.admin(Method::GET, &reveal_rules, None).await;
    assert_eq!(revealed.body["header_rules"][0]["value"], "header-secret");
    let defaults = f
        .admin(
            Method::GET,
            "/api/admin/endpoints/defaults/bad/body-rules",
            None,
        )
        .await;
    assert_eq!(defaults.body["detail"], "无效的 api_format: bad");

    // Keys: sealed secrets, masked views, duplicate detection and plaintext reveal.
    let keys = format!("/api/admin/endpoints/providers/{p}/keys");
    let new_key = |name: &str| json!({ "name": name, "api_key": "sk-test-1234567890abcdef", "api_formats": ["openai:chat"] });
    let key = f.admin(Method::POST, &keys, Some(new_key("k1"))).await;
    assert_eq!(
        key.body["api_key_masked"], "sk-test-***cdef",
        "{}",
        key.body
    );
    assert!(!key.body.to_string().contains("1234567890abcdef"));
    let k = id(&key);
    let duplicate = f.admin(Method::POST, &keys, Some(new_key("k2"))).await;
    assert_eq!(
        duplicate.body["detail"],
        "该 API Key 已存在于当前 Provider 中（名称: k1）"
    );
    let reveal = f
        .admin(
            Method::GET,
            &format!("/api/admin/endpoints/keys/{k}/reveal"),
            None,
        )
        .await;
    assert_eq!(reveal.body["api_key"], "sk-test-1234567890abcdef");
    assert_eq!(reveal.headers["cache-control"], "no-store");
    let page = f
        .admin(Method::GET, &format!("{keys}?page=1&page_size=1"), None)
        .await;
    assert_eq!(page.body["total"], 1, "{}", page.body);
    let bad_page = f.admin(Method::GET, &format!("{keys}?page=0"), None).await;
    assert_eq!(
        bad_page.body["detail"],
        "page must be an integer between 1 and 10000"
    );

    // Global and provider models: effective pricing, batch semantics and routing.
    let gm = f
        .admin(
            Method::POST,
            "/api/admin/models/global",
            Some(json!({
                "name": "gpt-4o", "display_name": "GPT-4o",
                "default_tiered_pricing": {"tiers": [{"up_to": null, "input_price_per_1m": 2.5, "output_price_per_1m": 10}]}
            })),
        )
        .await;
    assert_eq!(gm.status, StatusCode::CREATED, "{}", gm.body);
    let g = id(&gm);
    let embedding = f
        .admin(
            Method::POST,
            "/api/admin/models/global",
            Some(json!({ "name": "emb", "display_name": "E", "supported_capabilities": ["embedding"] })),
        )
        .await;
    let detail = embedding.body["detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("embedding global model requires"),
        "{detail}"
    );
    let models = format!("/api/admin/providers/{p}/models");
    let pm = f
        .admin(
            Method::POST,
            &models,
            Some(json!({ "provider_model_name": "gpt-4o-2024", "global_model_id": g, "price_per_request": "0.01" })),
        )
        .await;
    assert_eq!(pm.body["effective_input_price"], 2.5, "{}", pm.body);
    assert_eq!(pm.body["price_per_request"], 0.01);
    let batch = f
        .admin(
            Method::POST,
            &format!("{models}/batch"),
            Some(json!([
                {"provider_model_name": "gpt-4o-2024", "global_model_id": g},
                {"provider_model_name": "other", "global_model_id": g}
            ])),
        )
        .await;
    assert_eq!(
        batch.body.as_array().map(Vec::len),
        Some(1),
        "{}",
        batch.body
    );
    let routing = f
        .admin(
            Method::GET,
            &format!("/api/admin/models/global/{g}/routing"),
            None,
        )
        .await;
    let first_key = &routing.body["providers"][0]["endpoints"][0]["keys"][0];
    assert_eq!(
        first_key["masked_key"], "sk-test-***cdef",
        "{}",
        routing.body
    );
    let detail = f
        .admin(Method::GET, &format!("/api/admin/models/global/{g}"), None)
        .await;
    assert_eq!(detail.body["price_range"]["min_input"], 2.5);
    assert_eq!(detail.body["total_models"], 2);

    // Public catalog views.
    let public = send(&f.router, Method::GET, "/api/public/models", &[], None).await;
    assert_eq!(public.status, StatusCode::OK);
    let search = send(
        &f.router,
        Method::GET,
        "/api/public/search/models",
        &[],
        None,
    )
    .await;
    assert_eq!(search.body["detail"], "Route not found");
    let caps = send(
        &f.router,
        Method::GET,
        "/api/capabilities/model/missing",
        &[],
        None,
    )
    .await;
    assert_eq!(caps.body["error"], "模型不存在");
    let v1 = send(
        &f.router,
        Method::GET,
        &format!("/v1/providers/{p}?include_endpoints=true"),
        &[],
        None,
    )
    .await;
    assert_eq!(
        v1.body["endpoints"][0]["api_format"], "openai:chat",
        "{}",
        v1.body
    );

    // Deleting a provider runs as a background task that removes everything.
    let task = f
        .admin(Method::DELETE, &format!("/api/admin/providers/{p}"), None)
        .await;
    let task_id = task.body["task_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let mut status = Value::Null;
    for _ in 0..100 {
        let path = format!("/api/admin/providers/{p}/delete-task/{task_id}");
        status = f.admin(Method::GET, &path, None).await.body["status"].clone();
        if status == "completed" || status == "failed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(status, "completed");
    let gone = f
        .admin(Method::GET, &format!("/api/admin/endpoints/{e}"), None)
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);

    f.cleanup().await;
}
