use super::api::{
    build_health_v2_response, build_health_v2_response_for_user, build_publication_response,
    public_projection, AdminAttemptMetrics, AdminHealthObject, HealthAudience, HealthObjectFilter,
    HealthRequest,
};
use super::policy::{
    overall_status, summary_overall_status, HealthPolicy, HealthRatio, HealthStatus,
};
use super::publication::HealthPublication;
use crate::data::GatewayDataState;
use crate::AppState;
use aether_db::repository::candidates::{RequestCandidateStatus, StoredRequestCandidate};
use aether_db::repository::global_models::StoredAdminGlobalModel;
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_db::repository::usage::{
    HealthObservationMetrics, HealthObservationObjectKind, StoredRequestUsageAudit,
};
use axum::body::to_bytes;
use axum::http::StatusCode;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;
use std::sync::Arc;

fn sample_usage(
    request_id: &str,
    model: &str,
    api_format: &str,
    provider_id: &str,
    status: &str,
    origin: Option<&str>,
    response_time_ms: Option<i32>,
    first_byte_time_ms: Option<i32>,
    created_at_unix_secs: i64,
) -> StoredRequestUsageAudit {
    let mut record = StoredRequestUsageAudit::new(
        format!("usage-{request_id}"),
        request_id.to_string(),
        Some("user-1".to_string()),
        Some("key-1".to_string()),
        Some("alice".to_string()),
        Some("default".to_string()),
        provider_id.to_string(),
        model.to_string(),
        None,
        Some(provider_id.to_string()),
        Some("ep-1".to_string()),
        Some("pk-1".to_string()),
        Some("chat".to_string()),
        Some(api_format.to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        Some(api_format.to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        false,
        10,
        10,
        20,
        0.01,
        0.01,
        Some(if status == "completed" { 200 } else { 502 }),
        (status != "completed").then(|| "upstream failed".to_string()),
        (status != "completed").then(|| "upstream_error".to_string()),
        response_time_ms,
        first_byte_time_ms,
        status.to_string(),
        "billed".to_string(),
        created_at_unix_secs,
        created_at_unix_secs,
        Some(created_at_unix_secs),
    )
    .expect("usage record should build");
    if let Some(origin) = origin {
        record.request_metadata = Some(json!({
            "analytics_failure": { "origin": origin }
        }));
    }
    record
}

fn sample_global_model(
    id: &str,
    name: &str,
    display_name: &str,
    is_active: bool,
) -> StoredAdminGlobalModel {
    StoredAdminGlobalModel::new(
        id.to_string(),
        name.to_string(),
        display_name.to_string(),
        is_active,
        None,
        None,
        None,
        None,
        0,
        0,
        0,
        Some(1_711_000_000),
        Some(1_711_000_000),
    )
    .expect("global model should build")
}

async fn read_json_body(response: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body should read");
    serde_json::from_slice(&bytes).expect("response body should be valid JSON")
}

#[test]
fn health_policy_distinguishes_unknown_low_samples_buckets_and_partial_outages() {
    let policy = HealthPolicy::default();
    assert_eq!(policy.status(0, 0, 0), HealthStatus::Unknown);
    assert_eq!(policy.status(4, 0, 0), HealthStatus::Unknown);
    assert_eq!(policy.status(5, 0, 0), HealthStatus::Healthy);
    // Acute outage: 3+ pure failures immediately mark unavailable even below minimum_samples.
    assert_eq!(policy.status(0, 3, 0), HealthStatus::Unavailable);
    // Low-sample guard: 1-2 isolated failures in <20 samples soften unavailable to degraded.
    assert_eq!(policy.status(5, 1, 0), HealthStatus::Degraded);
    assert_eq!(policy.status(7, 3, 0), HealthStatus::Unavailable);
    // Unknown failure conservative bounds.
    assert_eq!(policy.status(100, 0, 1), HealthStatus::Healthy);
    assert_eq!(policy.status(99, 0, 2), HealthStatus::Unknown);
    assert_eq!(policy.status(97, 2, 1), HealthStatus::Degraded);
    assert_eq!(policy.status(0, 100, 1), HealthStatus::Unavailable);
    assert_eq!(policy.status(99, 1, 0), HealthStatus::Healthy);
    assert_eq!(policy.status(96, 4, 0), HealthStatus::Degraded);
    assert_eq!(policy.status(90, 10, 0), HealthStatus::Unavailable);
    assert_eq!(HealthRatio::new(0, 0).value, None);

    // Per-bucket status paints low-traffic buckets accurately instead of gray unknown.
    assert_eq!(policy.bucket_status(0, 0, 0), HealthStatus::Unknown);
    assert_eq!(policy.bucket_status(1, 0, 0), HealthStatus::Healthy);
    assert_eq!(policy.bucket_status(0, 1, 0), HealthStatus::Degraded);
    assert_eq!(policy.bucket_status(0, 2, 0), HealthStatus::Unavailable);
    assert_eq!(policy.bucket_status(0, 15, 0), HealthStatus::Unavailable);
    assert_eq!(policy.bucket_status(8, 1, 0), HealthStatus::Degraded);
    assert_eq!(policy.bucket_status(7, 2, 0), HealthStatus::Unavailable);

    // Idle unknown targets never poison overall status.
    assert_eq!(
        overall_status([HealthStatus::Healthy, HealthStatus::Unknown].into_iter()),
        HealthStatus::Healthy
    );
    assert_eq!(
        overall_status([HealthStatus::Unknown, HealthStatus::Unknown].into_iter()),
        HealthStatus::Unknown
    );
    assert_eq!(
        overall_status([HealthStatus::Healthy, HealthStatus::Unavailable].into_iter()),
        HealthStatus::Unavailable
    );

    // Summary distinguishes partial outage (Degraded) from major outage (Unavailable).
    assert_eq!(
        summary_overall_status(
            [HealthStatus::Healthy, HealthStatus::Unknown].into_iter(),
            HealthStatus::Healthy
        ),
        HealthStatus::Healthy
    );
    assert_eq!(
        summary_overall_status(
            [HealthStatus::Healthy, HealthStatus::Unavailable].into_iter(),
            HealthStatus::Healthy
        ),
        HealthStatus::Degraded
    );
    assert_eq!(
        summary_overall_status(
            [HealthStatus::Healthy, HealthStatus::Unavailable].into_iter(),
            HealthStatus::Unavailable
        ),
        HealthStatus::Unavailable
    );
    assert_eq!(
        summary_overall_status(
            [HealthStatus::Unavailable, HealthStatus::Unknown].into_iter(),
            HealthStatus::Healthy
        ),
        HealthStatus::Unavailable
    );
}

#[test]
fn health_query_rejects_ambiguous_and_internal_public_filters() {
    assert!(HealthRequest::parse(Some("provider_id=secret"), true, 30_000_000).is_err());
    assert!(HealthRequest::parse(Some("kind=provider"), true, 30_000_000).is_err());
    assert!(HealthRequest::parse(Some("window=6h&window=24h"), false, 30_000_000).is_err());
    assert!(HealthRequest::parse(Some("limit=101"), false, 30_000_000).is_err());
    let oversized_search = format!("search={}", "a".repeat(129));
    assert!(HealthRequest::parse(Some(&oversized_search), false, 30_000_000).is_err());

    let query = HealthRequest::parse(
        Some("kind=model&window=1h&limit=50&offset=25&search=%20GPT-5%20"),
        true,
        30_000_000,
    )
    .unwrap();
    assert_eq!(query.from_unix_ms, 26_400_000);
    assert_eq!(query.to_unix_ms, 30_000_000);
    assert_eq!(query.offset, 25);
    assert_eq!(query.search.as_deref(), Some("gpt-5"));

    let empty_search = HealthRequest::parse(Some("search=%20%20"), true, 30_000_000).unwrap();
    assert_eq!(empty_search.search, None);
    assert_eq!(empty_search.filter, HealthObjectFilter::All);

    let active_filter = HealthRequest::parse(Some("filter=active"), true, 30_000_000).unwrap();
    assert_eq!(active_filter.filter, HealthObjectFilter::Active);
    assert!(HealthRequest::parse(Some("filter=bogus"), true, 30_000_000).is_err());
    assert!(
        HealthRequest::parse_with_mode(Some("filter=active"), false, true, 30_000_000).is_err()
    );
}

#[test]
fn public_publication_is_explicit_and_rejects_provider_and_duplicate_sources() {
    let config: HealthPublication = serde_json::from_value(json!({"enabled": true, "objects": [
        {"public_id": "chat", "kind": "api_format", "value": "openai:chat", "display_name": "Chat"}
    ]}))
    .unwrap();
    assert!(config.validate().is_ok());
    let mut duplicated = config.clone();
    duplicated.objects.push(duplicated.objects[0].clone());
    assert!(duplicated.validate().is_err());
    let mut provider = config;
    provider.objects[0].kind = HealthObservationObjectKind::Provider;
    assert!(provider.validate().is_err());
    assert!(serde_json::from_value::<HealthPublication>(
        json!({"enabled": true, "objects": [], "publish_all": true})
    )
    .is_err());
}

#[test]
fn public_dto_cannot_serialize_internal_source_or_attempts() {
    let metrics = HealthObservationMetrics {
        request_count: 105,
        succeeded_count: 100,
        failed_count: 4,
        cancelled_count: 1,
        service_succeeded_count: 100,
        service_failed_count: 2,
        excluded_count: 2,
        unknown_failure_count: 1,
        latency_sum_ms: 21_000.0,
        latency_sample_count: 105,
        first_byte_sum_ms: 10_500.0,
        first_byte_sample_count: 105,
        ..Default::default()
    };
    let public = public_projection(
        "chat".into(),
        HealthObservationObjectKind::ApiFormat,
        "Chat".into(),
        &metrics,
        &HealthPolicy::default(),
    );
    assert_eq!(public.request_success.denominator, 105);
    assert_eq!(public.service_availability.denominator, 102);
    assert_eq!(public.average_first_byte_ms, Some(100.0));
    assert_eq!(public.first_byte_sample_count, 105);
    let admin = AdminHealthObject {
        service: public.clone(),
        source_value: "internal-provider-id".into(),
        attempts: AdminAttemptMetrics {
            succeeded_count: 100,
            failed_count: 20,
            in_progress_count: 1,
            cancelled_count: 1,
            success: HealthRatio::new(100, 120),
        },
        circuit_breaker: None,
    };
    let public_json = serde_json::to_value(public).unwrap();
    assert!(public_json.get("source_value").is_none());
    assert!(public_json.get("attempts").is_none());
    assert!(!public_json.to_string().contains("internal-provider-id"));
    assert!(serde_json::to_value(admin)
        .unwrap()
        .get("attempts")
        .is_some());
}
