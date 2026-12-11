//! Milestone 0 regression smoke suite for Aether-Lite v0.4.0 architectural slimming.
//!
//! Guards externally observable HTTP router, auth, health v2, and live PostgreSQL
//! migration/bootstrap invariants across every slimming milestone.

use std::net::SocketAddr;
use std::sync::Once;

use aether_db::{DataBackends, DataLayerConfig, PostgresPoolConfig};
use aether_gateway::{build_router, build_router_with_state, AppState, GatewayDataConfig};
use aether_testkit::{prepare_aether_postgres_schema, EphemeralPostgresDatabase};
use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

async fn send_request(
    router: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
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
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 41_000))));
    let response = router
        .clone()
        .oneshot(request)
        .await
        .expect("router should respond");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("response body should collect")
        .to_bytes();
    let payload = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
    (status, payload)
}

#[tokio::test]
async fn smoke_core_liveness_and_auth_boundaries_hold() {
    let router = build_router().expect("gateway router should build");

    for path in ["/health", "/v1/health"] {
        let (status, _) = send_request(&router, Method::GET, path, &[], None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "liveness route {path} must return 200"
        );
    }

    // Protected admin endpoints must require authentication.
    for path in [
        "/api/admin/providers",
        "/api/admin/models/global",
        "/api/admin/users",
        "/api/admin/endpoints/health/v2/objects?kind=api_format&window=6h",
        "/api/admin/endpoints/health/v2/summary?kind=api_format&window=6h",
        "/api/admin/usage/records",
        "/api/admin/usage/stats",
    ] {
        let (status, _) = send_request(&router, Method::GET, path, &[], None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "unauthenticated admin route {path} must return 401"
        );
    }

    // Legacy v1 health summary endpoint was removed in v0.4.0 M1.
    let (status, _) = send_request(
        &router,
        Method::GET,
        "/api/admin/endpoints/health/summary",
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "removed v1 health summary endpoint must return 404"
    );

    // Protected authenticated-user endpoints must require user authentication.
    for path in [
        "/api/users/me/health/v2/objects?kind=api_format&window=6h",
        "/api/users/me/health/v2/summary?kind=api_format&window=6h",
    ] {
        let (status, _) = send_request(&router, Method::GET, path, &[], None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "unauthenticated user route {path} must return 401"
        );
    }

    // Without a configured database backend, LLM proxy endpoints fail closed with 503.
    for path in ["/v1/chat/completions", "/v1/responses", "/v1/messages"] {
        let (status, _) = send_request(
            &router,
            Method::POST,
            path,
            &[],
            Some(serde_json::json!({"model": "gpt-4o", "messages": []})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "proxy route {path} without data backend must fail closed with 503"
        );
    }

    // Public health v2 must reject forbidden provider kind cleanly.
    let (status, _) = send_request(
        &router,
        Method::GET,
        "/api/public/health/v2/objects?kind=provider&window=6h",
        &[],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

static SMOKE_JWT_SECRET_INIT: Once = Once::new();

fn ensure_smoke_jwt_secret() {
    SMOKE_JWT_SECRET_INIT.call_once(|| {
        let missing = std::env::var("JWT_SECRET_KEY")
            .ok()
            .is_none_or(|value| value.trim().is_empty());
        if missing {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-smoke-v04-jwt-secret-key-at-least-32-bytes",
            );
        }
    });
}

#[tokio::test]
async fn smoke_live_postgres_fresh_migrations_and_gateway_boot() {
    ensure_smoke_jwt_secret();
    let Some(db) = EphemeralPostgresDatabase::try_create()
        .await
        .expect("ephemeral postgres probe should not error unexpectedly")
    else {
        return;
    };

    // 1. Fresh empty database migrates cleanly via single-source SQLx migrations.
    prepare_aether_postgres_schema(db.database_url())
        .await
        .expect("fresh PostgreSQL migrations should succeed");

    // 2. Startup preparation is idempotent after migrations are applied.
    let backends = DataBackends::from_config(DataLayerConfig::from_postgres(PostgresPoolConfig {
        database_url: db.database_url().to_string(),
        ..Default::default()
    }))
    .expect("data backends should build");
    let pending = backends
        .prepare_database_for_startup()
        .await
        .expect("re-checking startup migrations should succeed")
        .unwrap_or_default();
    assert!(
        pending.is_empty(),
        "no migrations should remain pending after initial run: {pending:?}"
    );

    // 3. Gateway router wired to real PostgreSQL bootstraps admin + serves authenticated routes.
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
        .ensure_bootstrap_admin("smoke_admin", Some("admin@smoke.local"), "SmokeAdmin#2026")
        .await
        .expect("bootstrap admin should succeed on fresh PostgreSQL");
    // Re-running bootstrap admin must be idempotent.
    state
        .ensure_bootstrap_admin("smoke_admin", Some("admin@smoke.local"), "SmokeAdmin#2026")
        .await
        .expect("repeated bootstrap admin should be idempotent");
    let router = build_router_with_state(state);

    let (status, login_payload) = send_request(
        &router,
        Method::POST,
        "/api/auth/login",
        &[("x-client-device-id", "smoke-device-1")],
        Some(serde_json::json!({
            "email": "admin@smoke.local",
            "password": "SmokeAdmin#2026",
            "auth_type": "local",
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "bootstrapped admin login should succeed: {login_payload}"
    );
    let access_token = login_payload["access_token"]
        .as_str()
        .expect("login response should contain access_token");
    let auth_header = format!("Bearer {access_token}");
    let admin_headers = [
        ("authorization", auth_header.as_str()),
        ("x-client-device-id", "smoke-device-1"),
    ];

    for path in [
        "/api/admin/endpoints/health/v2/summary?kind=api_format&window=6h",
        "/api/admin/endpoints/health/v2/objects?kind=api_format&window=6h",
        "/api/admin/providers",
        "/api/admin/models/global",
        "/api/users/me/health/v2/summary?kind=api_format&window=6h",
    ] {
        let (status, payload) =
            send_request(&router, Method::GET, path, &admin_headers, None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "authenticated route {path} should succeed against PostgreSQL: {payload}"
        );
    }

    let (status, _) = send_request(
        &router,
        Method::GET,
        "/api/public/health/v2/objects?kind=api_format&window=6h",
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "public status page is disabled by default on a fresh database"
    );

    let (status, _) = send_request(
        &router,
        Method::GET,
        "/api/users/me/available-models",
        &[],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "unauthenticated user catalog route must return 401 once PostgreSQL is wired"
    );

    for (path, invalid_auth_header) in [
        (
            "/v1/chat/completions",
            ("authorization", "Bearer sk-invalid-smoke-key"),
        ),
        (
            "/v1/responses",
            ("authorization", "Bearer sk-invalid-smoke-key"),
        ),
        ("/v1/messages", ("x-api-key", "sk-invalid-smoke-key")),
    ] {
        let (status, payload) = send_request(
            &router,
            Method::POST,
            path,
            &[invalid_auth_header],
            Some(serde_json::json!({"model": "gpt-4o", "messages": []})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "invalid API key on proxy route {path} must return 401 once PostgreSQL is wired: {payload}"
        );

        let (missing_status, _) = send_request(
            &router,
            Method::POST,
            path,
            &[],
            Some(serde_json::json!({"model": "gpt-4o", "messages": []})),
        )
        .await;
        assert_eq!(
            missing_status,
            StatusCode::SERVICE_UNAVAILABLE,
            "missing credentials on proxy route {path} must fail closed with 503"
        );
    }

    db.cleanup().await;
}
