use super::maybe_build_local_admin_monitoring_response;
use super::test_support::*;
use crate::control::GatewayPublicRequestContext;
use crate::handlers::admin::request::{AdminAppState, AdminRequestContext};
use crate::AppState;
use aether_common::crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_db::repository::{
    candidates::{RequestCandidateStatus, StoredRequestCandidate},
    provider_catalog::{
        StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
    },
    usage::StoredRequestUsageAudit,
};
use axum::body::to_bytes;
use serde_json::json;
use std::sync::Arc;

use aether_db::repository::auth::StoredAuthApiKeyExportRecord;
use aether_db::repository::users::{StoredUserAuthRecord, StoredUserExportRow};

mod basics;

pub(super) async fn local_monitoring_response(
    state: &AppState,
    context: &GatewayPublicRequestContext,
) -> crate::handlers::admin::request::AdminRouteResult {
    maybe_build_local_admin_monitoring_response(
        &AdminAppState::new(state),
        &AdminRequestContext::new(context),
    )
    .await
}

#[tokio::test]
async fn admin_monitoring_cache_affinities_returns_empty_payload_without_runtime_or_test_entries() {
    let state = AppState::new().expect("state should build");
    let context = request_context(http::Method::GET, "/api/admin/monitoring/cache/affinities");

    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["data"]["items"], json!([]));
    assert_eq!(payload["data"]["meta"]["total"], json!(0));
    assert_eq!(payload["data"]["meta"]["count"], json!(0));
    assert_eq!(payload["data"]["matched_user_id"], serde_json::Value::Null);
}

#[tokio::test]
async fn admin_monitoring_cache_users_delete_returns_not_found_for_unknown_identifier() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-1:openai:model-alpha",
            json!({
                "provider_id": "provider-1",
                "endpoint_id": "endpoint-1",
                "key_id": "provider-key-1",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 7,
            }),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/users/unknown",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::NOT_FOUND);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(
        payload["detail"],
        json!("无法识别的标识符: unknown。支持用户名、邮箱、User ID或API Key ID")
    );
}

#[tokio::test]
async fn admin_monitoring_cache_flush_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-1:openai:model-alpha",
            json!({
                "provider_id": "provider-1",
                "endpoint_id": "endpoint-1",
                "key_id": "provider-key-1",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 7,
            }),
        )
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-2:openai:model-beta",
            json!({
                "provider_id": "provider-2",
                "endpoint_id": "endpoint-2",
                "key_id": "provider-key-2",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 4,
            }),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(http::Method::DELETE, "/api/admin/monitoring/cache"),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["message"], json!("已清除全部缓存亲和性"));
    assert_eq!(payload["deleted_affinities"], json!(2));
    assert!(state
        .list_admin_monitoring_cache_affinity_entries_for_tests()
        .is_empty());
}

#[tokio::test]
async fn admin_monitoring_cache_provider_delete_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-1:openai:model-alpha",
            json!({
                "provider_id": "provider-1",
                "endpoint_id": "endpoint-1",
                "key_id": "provider-key-1",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 7,
            }),
        )
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-2:openai:model-beta",
            json!({
                "provider_id": "provider-2",
                "endpoint_id": "endpoint-2",
                "key_id": "provider-key-2",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 4,
            }),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/providers/provider-1",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(
        payload["message"],
        json!("已清除 provider provider-1 的缓存亲和性")
    );
    assert_eq!(payload["provider_id"], json!("provider-1"));
    assert_eq!(payload["deleted_affinities"], json!(1));
    assert_eq!(
        state
            .list_admin_monitoring_cache_affinity_entries_for_tests()
            .len(),
        1
    );
}

#[tokio::test]
async fn admin_monitoring_model_mapping_delete_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_redis_key_for_tests("model:id:model-1", json!({"id": "model-1"}))
        .with_admin_monitoring_redis_key_for_tests(
            "model:provider_global:provider-1:model-alpha",
            json!({"provider_id": "provider-1", "global_model_id": "model-alpha"}),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "global_model:name:model-alpha",
            json!({"name": "model-alpha"}),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "global_model:resolve:model-alpha",
            json!({"id": "model-alpha"}),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/model-mapping",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["message"], json!("已清除所有模型映射缓存"));
    assert_eq!(payload["deleted_count"], json!(4));
    assert!(state
        .list_admin_monitoring_redis_keys_for_tests()
        .is_empty());
}

#[tokio::test]
async fn admin_monitoring_model_mapping_delete_model_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_redis_key_for_tests(
            "global_model:name:model-alpha",
            json!({"name": "model-alpha"}),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "global_model:resolve:model-alpha",
            json!({"id": "model-alpha"}),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "global_model:name:model-beta",
            json!({"name": "model-beta"}),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/model-mapping/model-alpha",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["model_name"], json!("model-alpha"));
    assert_eq!(
        payload["deleted_keys"],
        json!([
            "global_model:name:model-alpha",
            "global_model:resolve:model-alpha"
        ])
    );
    assert_eq!(
        state.list_admin_monitoring_redis_keys_for_tests(),
        vec!["global_model:name:model-beta".to_string()]
    );
}

#[tokio::test]
async fn admin_monitoring_model_mapping_delete_provider_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_redis_key_for_tests(
            "model:provider_global:provider-1:model-alpha",
            json!({"provider_id": "provider-1"}),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "model:provider_global:hits:provider-1:model-alpha",
            json!(12),
        )
        .with_admin_monitoring_redis_key_for_tests(
            "model:provider_global:provider-2:model-alpha",
            json!({"provider_id": "provider-2"}),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/model-mapping/provider/provider-1/model-alpha",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["provider_id"], json!("provider-1"));
    assert_eq!(payload["global_model_id"], json!("model-alpha"));
    assert_eq!(
        payload["deleted_keys"],
        json!([
            "model:provider_global:hits:provider-1:model-alpha",
            "model:provider_global:provider-1:model-alpha"
        ])
    );
    assert_eq!(
        state.list_admin_monitoring_redis_keys_for_tests(),
        vec!["model:provider_global:provider-2:model-alpha".to_string()]
    );
}

#[tokio::test]
async fn admin_monitoring_redis_keys_delete_returns_local_payload_from_test_store() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_redis_key_for_tests("dashboard:summary:user-1", json!({"ok": true}))
        .with_admin_monitoring_redis_key_for_tests("dashboard:stats:user-1", json!({"ok": true}))
        .with_admin_monitoring_redis_key_for_tests("user:user-1", json!({"ok": true}));

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/redis-keys/dashboard",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["category"], json!("dashboard"));
    assert_eq!(payload["deleted_count"], json!(2));
    assert_eq!(payload["message"], json!("已清除 仪表盘 缓存"));
    assert_eq!(
        state.list_admin_monitoring_redis_keys_for_tests(),
        vec!["user:user-1".to_string()]
    );
}

#[tokio::test]
async fn admin_monitoring_cache_affinity_delete_returns_not_found_for_mismatched_endpoint() {
    let state = AppState::new()
        .expect("state should build")
        .with_admin_monitoring_cache_affinity_entry_for_tests(
            "cache_affinity:user-key-1:openai:model-alpha",
            json!({
                "provider_id": "provider-1",
                "endpoint_id": "endpoint-1",
                "key_id": "provider-key-1",
                "created_at": 1710000000,
                "expire_at": 1710000300,
                "request_count": 7,
            }),
        );

    let response = local_monitoring_response(
        &state,
        &request_context(
            http::Method::DELETE,
            "/api/admin/monitoring/cache/affinity/user-key-1/endpoint-2/model-alpha/openai",
        ),
    )
    .await
    .expect("handler should not error")
    .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::NOT_FOUND);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["detail"], json!("未找到指定的缓存亲和性记录"));
}

#[tokio::test]
async fn admin_monitoring_cache_config_returns_local_payload() {
    let state = AppState::new().expect("state should build");
    let context = request_context(http::Method::GET, "/api/admin/monitoring/cache/config");

    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["data"]["cache_ttl_seconds"], json!(300));
    assert_eq!(payload["data"]["cache_reservation_ratio"], json!(0.1));
    assert_eq!(
        payload["data"]["dynamic_reservation"]["enabled"],
        json!(true)
    );
    assert_eq!(
        payload["data"]["dynamic_reservation"]["config"]["probe_phase_requests"],
        json!(100)
    );
    assert_eq!(
        payload["data"]["dynamic_reservation"]["config"]["stable_max_reservation"],
        json!(0.35)
    );
    assert_eq!(
        payload["data"]["description"]["dynamic_reservation"],
        json!("动态预留机制配置")
    );
}

#[tokio::test]
async fn admin_monitoring_model_mapping_stats_returns_local_payload_without_redis() {
    let state = AppState::new().expect("state should build");
    let context = request_context(
        http::Method::GET,
        "/api/admin/monitoring/cache/model-mapping/stats",
    );

    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["data"]["available"], json!(true));
    assert_eq!(payload["data"]["backend"], json!("memory"));
    assert_eq!(payload["data"]["total_keys"], json!(0));
}

#[tokio::test]
async fn admin_monitoring_redis_keys_returns_local_payload_without_redis() {
    let state = AppState::new().expect("state should build");
    let context = request_context(http::Method::GET, "/api/admin/monitoring/cache/redis-keys");

    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["data"]["available"], json!(true));
    assert_eq!(payload["data"]["backend"], json!("memory"));
    assert_eq!(payload["data"]["total_keys"], json!(0));
    assert_eq!(payload["data"]["diagnostics"], serde_json::Value::Null);
}

#[tokio::test]
async fn admin_monitoring_redis_keys_delete_returns_empty_runtime_payload_without_redis() {
    let state = AppState::new().expect("state should build");
    let context = request_context(
        http::Method::DELETE,
        "/api/admin/monitoring/cache/redis-keys/upstream_models",
    );

    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["category"], json!("upstream_models"));
    assert_eq!(payload["deleted_count"], json!(0));
}
