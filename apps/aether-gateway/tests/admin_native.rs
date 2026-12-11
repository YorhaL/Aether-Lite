//! HTTP-level regression suite for the native Axum admin API (`api/admin`).
//!
//! Exercises real routing, the admin gate (401/403), the `{"detail"}` error
//! envelope and core CRUD against a live PostgreSQL database. Skips when no
//! PostgreSQL is available (see `EphemeralPostgresDatabase::try_create`).

use std::net::SocketAddr;
use std::sync::Once;

use aether_db::PostgresPoolConfig;
use aether_gateway::{build_router, build_router_with_state, AppState, GatewayDataConfig};
use aether_testkit::{prepare_aether_postgres_schema, EphemeralPostgresDatabase};
use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(
    router: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Reply {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value).expect("json body should serialize"))
        }
        None => Body::empty(),
    };
    let mut request = builder.body(body).expect("request should build");
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 42_000))));
    let response = router
        .clone()
        .oneshot(request)
        .await
        .expect("router should respond");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("response body should collect")
        .to_bytes();
    Reply {
        status,
        headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

static JWT_SECRET_INIT: Once = Once::new();

fn ensure_jwt_secret() {
    JWT_SECRET_INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY")
            .ok()
            .is_none_or(|value| value.trim().is_empty())
        {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-admin-native-jwt-secret-key-at-least-32-bytes",
            );
        }
    });
}

/// A gateway wired to a fresh PostgreSQL database with a logged-in admin.
struct AdminFixture {
    db: EphemeralPostgresDatabase,
    router: axum::Router,
    bearer: String,
}

impl AdminFixture {
    async fn start() -> Option<Self> {
        ensure_jwt_secret();
        let db = EphemeralPostgresDatabase::try_create()
            .await
            .expect("ephemeral postgres probe should not error unexpectedly")?;
        prepare_aether_postgres_schema(db.database_url())
            .await
            .expect("fresh PostgreSQL migrations should succeed");
        let state = AppState::new()
            .expect("AppState should initialize")
            .with_data_config(GatewayDataConfig::from_postgres_config(
                PostgresPoolConfig {
                    database_url: db.database_url().to_string(),
                    ..Default::default()
                },
            ))
            .expect("AppState should bind PostgreSQL config");
        state
            .ensure_bootstrap_admin(
                "native_admin",
                Some("admin@native.local"),
                "NativeAdmin#2026",
            )
            .await
            .expect("bootstrap admin should succeed");
        let router = build_router_with_state(state);
        let login = send(
            &router,
            Method::POST,
            "/api/auth/login",
            &[("x-client-device-id", "native-device-1")],
            Some(json!({
                "email": "admin@native.local",
                "password": "NativeAdmin#2026",
                "auth_type": "local",
            })),
        )
        .await;
        assert_eq!(login.status, StatusCode::OK, "admin login: {}", login.body);
        let token = login.body["access_token"]
            .as_str()
            .expect("login should return access_token");
        Some(Self {
            db,
            router,
            bearer: format!("Bearer {token}"),
        })
    }

    async fn admin(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        let headers = [
            ("authorization", self.bearer.as_str()),
            ("x-client-device-id", "native-device-1"),
        ];
        send(&self.router, method, uri, &headers, body).await
    }

    /// Creates a management token with exactly `permissions` and returns its secret.
    async fn management_token(&self, permissions: &[&str]) -> String {
        let reply = self
            .admin(
                Method::POST,
                "/api/admin/management-tokens",
                Some(json!({ "name": "native-test-token", "permissions": permissions })),
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::CREATED,
            "create token: {}",
            reply.body
        );
        reply.body["token"]
            .as_str()
            .expect("token creation should return the secret")
            .to_string()
    }

    async fn with_token(
        &self,
        token: &str,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> Reply {
        let bearer = format!("Bearer {token}");
        send(
            &self.router,
            method,
            uri,
            &[("authorization", bearer.as_str())],
            body,
        )
        .await
    }

    async fn cleanup(self) {
        self.db.cleanup().await;
    }
}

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
