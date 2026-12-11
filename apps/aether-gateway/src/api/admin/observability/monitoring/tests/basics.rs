use super::super::test_support::{request_context, sample_key, sample_provider, sample_usage};
use super::local_monitoring_response;
use crate::api::admin::core::observability::monitoring::{
    match_admin_monitoring_route, AdminMonitoringRoute,
};
use crate::AppState;
use axum::body::to_bytes;
use serde_json::json;
use std::sync::Arc;

#[test]
fn admin_monitoring_matches_typical_routes() {
    assert_eq!(
        match_admin_monitoring_route(&http::Method::GET, "/api/admin/monitoring/trace/request-1"),
        Some(AdminMonitoringRoute::TraceRequest)
    );
    assert_eq!(
        match_admin_monitoring_route(&http::Method::GET, "/api/admin/monitoring/cache/stats"),
        Some(AdminMonitoringRoute::CacheStats)
    );
    assert_eq!(
        match_admin_monitoring_route(
            &http::Method::GET,
            "/api/admin/monitoring/resilience-status"
        ),
        Some(AdminMonitoringRoute::ResilienceStatus)
    );
    assert_eq!(
        match_admin_monitoring_route(
            &http::Method::GET,
            "/api/admin/monitoring/trace/stats/provider/provider-1"
        ),
        Some(AdminMonitoringRoute::TraceProviderStats)
    );
}

#[test]
fn admin_monitoring_matches_cache_delete_shapes_and_trailing_slashes() {
    assert_eq!(
        match_admin_monitoring_route(&http::Method::DELETE, "/api/admin/monitoring/cache/"),
        Some(AdminMonitoringRoute::CacheFlush)
    );
    assert_eq!(
        match_admin_monitoring_route(
            &http::Method::DELETE,
            "/api/admin/monitoring/cache/model-mapping/provider/provider-1/model-1"
        ),
        Some(AdminMonitoringRoute::CacheModelMappingDeleteProvider)
    );
    assert_eq!(
        match_admin_monitoring_route(
            &http::Method::DELETE,
            "/api/admin/monitoring/cache/affinity/a/b/c/d"
        ),
        Some(AdminMonitoringRoute::CacheAffinityDelete)
    );
}

#[tokio::test]
async fn admin_monitoring_model_mapping_delete_returns_empty_runtime_payload_without_entries() {
    let state = AppState::new().expect("state should build");
    let context = request_context(
        http::Method::DELETE,
        "/api/admin/monitoring/cache/model-mapping",
    );
    let response = local_monitoring_response(&state, &context)
        .await
        .expect("handler should not error")
        .expect("monitoring route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["deleted_count"], json!(0));
}

#[tokio::test]
async fn admin_monitoring_cache_stats_count_runtime_scheduler_affinities() {
    let state = AppState::new().expect("state should build");
    let affinity_cache_key =
        aether_scheduler_core::build_scheduler_affinity_cache_key_for_api_key_id(
            "user-key-1",
            "openai:chat",
            "model-alpha",
        )
        .expect("scheduler affinity cache key should build");
    state.remember_scheduler_affinity_target(
        &affinity_cache_key,
        crate::cache::SchedulerAffinityTarget {
            provider_id: "provider-1".to_string(),
            endpoint_id: "endpoint-1".to_string(),
            key_id: "provider-key-1".to_string(),
        },
        crate::scheduler::affinity::SCHEDULER_AFFINITY_TTL,
        128,
    );

    let response = local_monitoring_response(
        &state,
        &request_context(http::Method::GET, "/api/admin/monitoring/cache/stats"),
    )
    .await
    .expect("handler should not error")
    .expect("monitoring route should be handled locally");

    assert_eq!(response.status(), http::StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert_eq!(payload["status"], json!("ok"));
    assert_eq!(payload["data"]["total_affinities"], json!(1));
    assert_eq!(
        payload["data"]["affinity_stats"]["total_affinities"],
        json!(1)
    );
    assert_eq!(
        payload["data"]["affinity_stats"]["active_affinities"],
        json!(1)
    );
    assert_eq!(
        payload["data"]["affinity_stats"]["storage_type"],
        json!("memory")
    );
}
