//! Shared real-PostgreSQL gateway fixture for integration tests.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Once;

use aether_db::PostgresPoolConfig;
use aether_gateway::{build_router_with_state, AppState, GatewayDataConfig};
use aether_testkit::{prepare_aether_postgres_schema, EphemeralPostgresDatabase};
use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

pub async fn send(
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
pub struct AdminFixture {
    pub db: EphemeralPostgresDatabase,
    pub router: axum::Router,
    pub bearer: String,
}

impl AdminFixture {
    pub async fn start() -> Option<Self> {
        ensure_jwt_secret();
        let db = EphemeralPostgresDatabase::try_create()
            .await
            .expect("ephemeral postgres probe should not error unexpectedly")?;
        prepare_aether_postgres_schema(db.database_url())
            .await
            .expect("fresh PostgreSQL migrations should succeed");
        let state = AppState::new()
            .expect("AppState should initialize")
            .with_data_config(
                GatewayDataConfig::from_postgres_config(PostgresPoolConfig {
                    database_url: db.database_url().to_string(),
                    ..Default::default()
                })
                .with_encryption_key("aether-admin-native-encryption-key-0123456789abcdef"),
            )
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

    pub async fn admin(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        let headers = [
            ("authorization", self.bearer.as_str()),
            ("x-client-device-id", "native-device-1"),
        ];
        send(&self.router, method, uri, &headers, body).await
    }

    /// Creates a management token with exactly `permissions` and returns its secret.
    pub async fn management_token(&self, permissions: &[&str]) -> String {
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
        reply.body["secret"]
            .as_str()
            .expect("token creation should return the secret")
            .to_string()
    }

    pub async fn with_token(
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

    pub async fn cleanup(self) {
        self.db.cleanup().await;
    }
}
