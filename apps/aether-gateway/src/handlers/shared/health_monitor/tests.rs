use super::api::{
    build_health_v2_response, build_publication_response, public_projection, AdminAttemptMetrics,
    AdminHealthObject, HealthAudience, HealthRequest,
};
use super::policy::{overall_status, HealthPolicy, HealthRatio, HealthStatus};
use super::publication::HealthPublication;
use crate::data::GatewayDataState;
use crate::AppState;
use aether_data::repository::global_models::InMemoryGlobalModelReadRepository;
use aether_data::repository::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data::repository::usage::InMemoryUsageReadRepository;
use aether_data_contracts::repository::global_models::StoredAdminGlobalModel;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::usage::{
    HealthObservationMetrics, HealthObservationObjectKind, StoredRequestUsageAudit,
};
use axum::body::to_bytes;
use axum::http::StatusCode;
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
fn health_policy_distinguishes_unknown_and_insufficient_samples() {
    let policy = HealthPolicy::default();
    assert_eq!(policy.status(0, 0, 0), HealthStatus::Unknown);
    assert_eq!(policy.status(19, 0, 0), HealthStatus::Unknown);
    assert_eq!(policy.status(100, 0, 1), HealthStatus::Healthy);
    assert_eq!(policy.status(99, 0, 2), HealthStatus::Unknown);
    assert_eq!(policy.status(97, 2, 1), HealthStatus::Degraded);
    assert_eq!(policy.status(0, 100, 1), HealthStatus::Unavailable);
    assert_eq!(policy.status(99, 1, 0), HealthStatus::Healthy);
    assert_eq!(policy.status(96, 4, 0), HealthStatus::Degraded);
    assert_eq!(policy.status(90, 10, 0), HealthStatus::Unavailable);
    assert_eq!(HealthRatio::new(0, 0).value, None);
    assert_eq!(
        overall_status([HealthStatus::Healthy, HealthStatus::Unknown].into_iter()),
        HealthStatus::Unknown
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

#[tokio::test]
async fn health_v2_reports_current_freshness_sorts_unhealthy_first_and_redacts_disabled_models() {
    let now_secs = chrono::Utc::now().timestamp();
    let mut records = Vec::new();
    for i in 0..25 {
        records.push(sample_usage(
            &format!("ok-{i}"),
            "model-healthy",
            "openai:chat",
            "prov-b",
            "completed",
            None,
            Some(500),
            Some(120),
            now_secs - 60,
        ));
    }
    for i in 0..25 {
        records.push(sample_usage(
            &format!("bad-{i}"),
            "model-unhealthy",
            "claude:messages",
            "prov-a",
            "failed",
            Some("upstream"),
            Some(900),
            Some(300),
            now_secs - 30,
        ));
    }
    records.push(sample_usage(
        "hidden-disabled",
        "model-disabled",
        "openai:chat",
        "prov-b",
        "completed",
        None,
        Some(400),
        Some(80),
        now_secs - 20,
    ));

    let provider_a = StoredProviderCatalogProvider::new(
        "prov-a".to_string(),
        "Provider Alpha".to_string(),
        Some("https://alpha.example".to_string()),
    )
    .unwrap()
    .with_transport_fields(true, None, None, None, None, None);
    let provider_b = StoredProviderCatalogProvider::new(
        "prov-b".to_string(),
        "Provider Beta".to_string(),
        Some("https://beta.example".to_string()),
    )
    .unwrap()
    .with_transport_fields(true, None, None, None, None, None);
    let endpoint_chat = StoredProviderCatalogEndpoint::new(
        "ep-chat".to_string(),
        "prov-b".to_string(),
        "openai:chat".to_string(),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
    )
    .unwrap();
    let endpoint_messages = StoredProviderCatalogEndpoint::new(
        "ep-msg".to_string(),
        "prov-a".to_string(),
        "claude:messages".to_string(),
        Some("claude".to_string()),
        Some("messages".to_string()),
        true,
    )
    .unwrap();

    let data = GatewayDataState::with_usage_reader_for_tests(Arc::new(
        InMemoryUsageReadRepository::seed(records),
    ))
    .with_provider_catalog_reader(Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider_a, provider_b],
        vec![endpoint_chat, endpoint_messages],
        vec![],
    )))
    .with_global_model_reader(Arc::new(
        InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
            sample_global_model("gm-1", "model-healthy", "Healthy Model", true),
            sample_global_model("gm-2", "model-unhealthy", "Unhealthy Model", true),
            sample_global_model("gm-3", "model-idle", "Idle Model", true),
            sample_global_model("gm-4", "model-disabled", "Disabled Model", false),
        ]),
    ));
    let state = AppState::new()
        .expect("state should build")
        .with_data_state_for_tests(data);

    // 1. Admin api_format view formats display names, sorts unavailable first, includes TTFB & freshness=current.
    let format_resp = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/objects",
        Some("kind=api_format&window=1h"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(format_resp.status(), StatusCode::OK);
    let format_json = read_json_body(format_resp).await;
    assert_eq!(format_json["meta"]["freshness"], "current");
    assert!(format_json["meta"]["data_through"].is_string());
    let format_items = format_json["data"]["items"].as_array().unwrap();
    assert_eq!(format_items.len(), 2);
    assert_eq!(format_items[0]["name"], "Claude Messages");
    assert_eq!(format_items[0]["source_value"], "claude:messages");
    assert_eq!(format_items[0]["status"], "unavailable");
    assert_eq!(format_items[0]["average_first_byte_ms"], 300.0);
    assert_eq!(format_items[1]["name"], "OpenAI Chat");
    assert_eq!(format_items[1]["status"], "healthy");

    // 2. Authenticated model view hides disabled model, sorts unhealthy -> healthy -> idle, includes 24 timeline buckets even when idle.
    let user_resp = build_health_v2_response(
        &state,
        "/api/users/me/health/v2/objects",
        Some("kind=model&window=1h"),
        HealthAudience::Authenticated,
    )
    .await;
    assert_eq!(user_resp.status(), StatusCode::OK);
    let user_json = read_json_body(user_resp).await;
    let user_items = user_json["data"]["items"].as_array().unwrap();
    assert_eq!(user_items.len(), 3);
    assert_eq!(user_items[0]["name"], "Unhealthy Model");
    assert_eq!(user_items[1]["name"], "Healthy Model");
    assert_eq!(user_items[2]["name"], "Idle Model");
    assert_eq!(user_items[2]["timeline"].as_array().unwrap().len(), 24);
    assert!(!user_json.to_string().contains("Disabled Model"));
    assert!(!user_json.to_string().contains("source_value"));

    // 3. Admin search matches display name or source value.
    let search_resp = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/objects",
        Some("kind=model&window=1h&search=disabled"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(search_resp.status(), StatusCode::OK);
    let search_json = read_json_body(search_resp).await;
    assert_eq!(search_json["data"]["total"], 1);
    assert_eq!(search_json["data"]["items"][0]["name"], "Disabled Model");
}

#[tokio::test]
async fn health_v2_public_preserves_publication_order_and_blocks_internal_search_probing() {
    let data = GatewayDataState::with_usage_reader_for_tests(Arc::new(
        InMemoryUsageReadRepository::seed(Vec::new()),
    ))
    .with_system_config_values_for_tests(vec![(
        "health_publication_v1".to_string(),
        json!({ "enabled": false, "objects": [] }),
    )]);
    let state = AppState::new()
        .expect("state should build")
        .with_data_state_for_tests(data);

    let disabled_resp = build_health_v2_response(
        &state,
        "/api/public/health/v2/objects",
        Some("kind=api_format&window=1h"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(disabled_resp.status(), StatusCode::NOT_FOUND);

    let publication = json!({
        "enabled": true,
        "objects": [
            { "public_id": "zeta-entry", "kind": "api_format", "value": "internal-secret-format", "display_name": "Zeta API" },
            { "public_id": "alpha-entry", "kind": "api_format", "value": "openai:chat", "display_name": "Alpha API" }
        ]
    });
    let save_bytes = serde_json::to_vec(&publication).unwrap();
    let save_resp = build_publication_response(&state, Some(&save_bytes)).await;
    assert_eq!(save_resp.status(), StatusCode::OK);

    let list_resp = build_health_v2_response(
        &state,
        "/api/public/health/v2/objects",
        Some("kind=api_format&window=1h"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_json = read_json_body(list_resp).await;
    assert_eq!(list_json["meta"]["freshness"], "current");
    let items = list_json["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], "zeta-entry");
    assert_eq!(items[1]["id"], "alpha-entry");
    assert_eq!(items[0]["timeline"].as_array().unwrap().len(), 24);

    // Probing internal source_value via search must not match public objects.
    let probe_resp = build_health_v2_response(
        &state,
        "/api/public/health/v2/objects",
        Some("kind=api_format&window=1h&search=internal-secret"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(probe_resp.status(), StatusCode::OK);
    let probe_json = read_json_body(probe_resp).await;
    assert_eq!(probe_json["data"]["total"], 0);
}

#[test]
fn health_probe_query_validates_target_fail_on_and_mode_boundaries() {
    assert!(
        HealthRequest::parse_with_mode(Some("target=openai"), false, false, 30_000_000).is_err()
    );
    assert!(
        HealthRequest::parse_with_mode(Some("fail_on=degraded"), false, false, 30_000_000).is_err()
    );
    assert!(HealthRequest::parse_with_mode(Some("limit=10"), false, true, 30_000_000).is_err());
    assert!(HealthRequest::parse_with_mode(Some("search=gpt"), false, true, 30_000_000).is_err());
    assert!(
        HealthRequest::parse_with_mode(Some("fail_on=invalid"), false, true, 30_000_000).is_err()
    );
    assert!(HealthRequest::parse_with_mode(Some("kind=provider"), true, true, 30_000_000).is_err());
    let oversized_target = format!("target={}", "a".repeat(257));
    assert!(
        HealthRequest::parse_with_mode(Some(&oversized_target), false, true, 30_000_000).is_err()
    );

    let parsed = HealthRequest::parse_with_mode(
        Some("kind=provider&window=1h&target=%20prov-a%20&fail_on=degraded"),
        false,
        true,
        30_000_000,
    )
    .unwrap();
    assert_eq!(parsed.kind, HealthObservationObjectKind::Provider);
    assert_eq!(parsed.window_label, "1h");
    assert_eq!(parsed.target.as_deref(), Some("prov-a"));
}

#[tokio::test]
async fn health_v2_admin_probe_evaluates_global_and_targeted_thresholds() {
    let now_secs = chrono::Utc::now().timestamp();
    let mut records = Vec::new();
    // Healthy provider & model: 25/25 succeeded (100%)
    for i in 0..25 {
        records.push(sample_usage(
            &format!("h-{i}"),
            "gpt-healthy",
            "openai:chat",
            "prov-healthy",
            "completed",
            None,
            Some(300),
            Some(90),
            now_secs - 60,
        ));
    }
    // Degraded provider: 24/25 succeeded (96%, between 95% and 99%)
    for i in 0..24 {
        records.push(sample_usage(
            &format!("d-ok-{i}"),
            "gpt-degraded",
            "openai:chat",
            "prov-degraded",
            "completed",
            None,
            Some(400),
            Some(100),
            now_secs - 50,
        ));
    }
    records.push(sample_usage(
        "d-bad-0",
        "gpt-degraded",
        "openai:chat",
        "prov-degraded",
        "failed",
        Some("upstream"),
        Some(900),
        Some(200),
        now_secs - 45,
    ));
    // Unavailable provider: 0/25 succeeded (0%)
    for i in 0..25 {
        records.push(sample_usage(
            &format!("u-{i}"),
            "claude-down",
            "claude:messages",
            "prov-down",
            "failed",
            Some("upstream"),
            Some(800),
            Some(250),
            now_secs - 30,
        ));
    }

    let providers = vec![
        StoredProviderCatalogProvider::new(
            "prov-healthy".to_string(),
            "Provider Healthy".to_string(),
            Some("https://healthy.example".to_string()),
        )
        .unwrap()
        .with_transport_fields(true, None, None, None, None, None),
        StoredProviderCatalogProvider::new(
            "prov-degraded".to_string(),
            "Provider Degraded".to_string(),
            Some("https://degraded.example".to_string()),
        )
        .unwrap()
        .with_transport_fields(true, None, None, None, None, None),
        StoredProviderCatalogProvider::new(
            "prov-down".to_string(),
            "Provider Down".to_string(),
            Some("https://down.example".to_string()),
        )
        .unwrap()
        .with_transport_fields(true, None, None, None, None, None),
        StoredProviderCatalogProvider::new(
            "prov-idle".to_string(),
            "Provider Idle".to_string(),
            Some("https://idle.example".to_string()),
        )
        .unwrap()
        .with_transport_fields(true, None, None, None, None, None),
    ];

    let data = GatewayDataState::with_usage_reader_for_tests(Arc::new(
        InMemoryUsageReadRepository::seed(records),
    ))
    .with_provider_catalog_reader(Arc::new(InMemoryProviderCatalogReadRepository::seed(
        providers,
        vec![],
        vec![],
    )))
    .with_global_model_reader(Arc::new(
        InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
            sample_global_model("gm-1", "gpt-healthy", "GPT Healthy", true),
            sample_global_model("gm-2", "gpt-degraded", "GPT Degraded", true),
            sample_global_model("gm-3", "claude-down", "Claude Down", true),
            sample_global_model("gm-4", "model-hidden", "Hidden Model", false),
        ]),
    ));
    let state = AppState::new()
        .expect("state should build")
        .with_data_state_for_tests(data);

    // 1. Global provider probe (default fail_on=unavailable) -> 503 listing only prov-down.
    let global_unavail = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(global_unavail.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        global_unavail
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    let body = read_json_body(global_unavail).await;
    assert_eq!(body["ok"], false);
    assert_eq!(body["status"], "unavailable");
    assert_eq!(body["fail_on"], "unavailable");
    assert_eq!(body["window"], "1h");
    assert_eq!(body["counts"]["total"], 4);
    assert_eq!(body["counts"]["healthy"], 1);
    assert_eq!(body["counts"]["degraded"], 1);
    assert_eq!(body["counts"]["unavailable"], 1);
    assert_eq!(body["counts"]["unknown"], 1);
    let failing = body["failing"].as_array().unwrap();
    assert_eq!(failing.len(), 1);
    assert_eq!(failing[0]["source_value"], "prov-down");
    assert!(body["summary"].as_str().unwrap().contains("Provider Down"));

    // 2. Global provider probe with fail_on=degraded -> 503 listing down + degraded.
    let global_degraded = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&fail_on=degraded"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(global_degraded.status(), StatusCode::SERVICE_UNAVAILABLE);
    let degraded_body = read_json_body(global_degraded).await;
    assert_eq!(degraded_body["failing"].as_array().unwrap().len(), 2);

    // 3. Global provider probe with fail_on=non_healthy -> 503 listing down + degraded + idle.
    let global_non_healthy = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&fail_on=non_healthy"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(global_non_healthy.status(), StatusCode::SERVICE_UNAVAILABLE);
    let non_healthy_body = read_json_body(global_non_healthy).await;
    assert_eq!(non_healthy_body["failing"].as_array().unwrap().len(), 3);

    // 4. Targeted healthy provider by source_value -> 200 OK with object payload.
    let healthy_target = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=prov-healthy"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(healthy_target.status(), StatusCode::OK);
    let healthy_body = read_json_body(healthy_target).await;
    assert_eq!(healthy_body["ok"], true);
    assert_eq!(healthy_body["status"], "healthy");
    assert_eq!(healthy_body["object"]["source_value"], "prov-healthy");
    assert!(healthy_body["object"]["attempts"].is_object());

    // 5. Targeted degraded provider by case-insensitive display name:
    //    200 under fail_on=unavailable, 503 under fail_on=degraded.
    let degraded_ok = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=provider%20degraded"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(degraded_ok.status(), StatusCode::OK);
    let degraded_ok_body = read_json_body(degraded_ok).await;
    assert_eq!(degraded_ok_body["ok"], true);
    assert_eq!(degraded_ok_body["status"], "degraded");

    let degraded_fail = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=provider%20degraded&fail_on=degraded"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(degraded_fail.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 6. Targeted idle (unknown) provider: 200 under default, 503 under fail_on=non_healthy.
    let idle_ok = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=prov-idle"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(idle_ok.status(), StatusCode::OK);
    let idle_fail = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=prov-idle&fail_on=non_healthy"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(idle_fail.status(), StatusCode::SERVICE_UNAVAILABLE);

    // 7. Missing target -> 404 Not Found with Cache-Control: no-store.
    let missing_target = build_health_v2_response(
        &state,
        "/api/admin/endpoints/health/v2/probe",
        Some("kind=provider&window=1h&target=does-not-exist"),
        HealthAudience::Admin,
    )
    .await;
    assert_eq!(missing_target.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        missing_target
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );

    // 8. Authenticated user probe hides disabled models and redacts source_value.
    let hidden_model = build_health_v2_response(
        &state,
        "/api/users/me/health/v2/probe",
        Some("kind=model&window=1h&target=Hidden%20Model"),
        HealthAudience::Authenticated,
    )
    .await;
    assert_eq!(hidden_model.status(), StatusCode::NOT_FOUND);

    let user_down = build_health_v2_response(
        &state,
        "/api/users/me/health/v2/probe",
        Some("kind=model&window=1h&target=Claude%20Down"),
        HealthAudience::Authenticated,
    )
    .await;
    assert_eq!(user_down.status(), StatusCode::SERVICE_UNAVAILABLE);
    let user_down_body = read_json_body(user_down).await;
    assert!(!user_down_body.to_string().contains("source_value"));
    assert!(!user_down_body.to_string().contains("attempts"));
}

#[tokio::test]
async fn health_v2_public_probe_enforces_publication_and_redaction() {
    let now_secs = chrono::Utc::now().timestamp();
    let mut records = Vec::new();
    for i in 0..25 {
        records.push(sample_usage(
            &format!("pub-down-{i}"),
            "internal-secret-model",
            "openai:chat",
            "prov-a",
            "failed",
            Some("upstream"),
            Some(500),
            Some(120),
            now_secs - 30,
        ));
    }

    let data = GatewayDataState::with_usage_reader_for_tests(Arc::new(
        InMemoryUsageReadRepository::seed(records),
    ))
    .with_system_config_values_for_tests(vec![(
        "health_publication_v1".to_string(),
        json!({ "enabled": false, "objects": [] }),
    )]);
    let state = AppState::new()
        .expect("state should build")
        .with_data_state_for_tests(data);

    // Disabled publication -> 404.
    let disabled = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=model&window=1h"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(disabled.status(), StatusCode::NOT_FOUND);

    // Provider kind is forbidden on public probe -> 400 with Cache-Control: no-store.
    let forbidden_kind = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=provider&window=1h"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(forbidden_kind.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        forbidden_kind
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );

    // Publish empty list -> 200 under default fail_on, 503 under fail_on=non_healthy.
    let empty_pub = serde_json::to_vec(&json!({ "enabled": true, "objects": [] })).unwrap();
    assert_eq!(
        build_publication_response(&state, Some(&empty_pub))
            .await
            .status(),
        StatusCode::OK
    );
    let empty_default = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=model&window=1h"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(empty_default.status(), StatusCode::OK);
    let empty_strict = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=model&window=1h&fail_on=non_healthy"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(empty_strict.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Publish model under public_id -> probing by internal source_value must fail with 404.
    let pub_bytes = serde_json::to_vec(&json!({
        "enabled": true,
        "objects": [
            {
                "public_id": "flagship-chat",
                "kind": "model",
                "value": "internal-secret-model",
                "display_name": "Flagship Chat"
            }
        ]
    }))
    .unwrap();
    assert_eq!(
        build_publication_response(&state, Some(&pub_bytes))
            .await
            .status(),
        StatusCode::OK
    );

    let secret_probe = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=model&window=1h&target=internal-secret-model"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(secret_probe.status(), StatusCode::NOT_FOUND);

    // Probing by public_id works, returns 503, and never leaks internal source_value.
    let public_probe = build_health_v2_response(
        &state,
        "/api/public/health/v2/probe",
        Some("kind=model&window=1h&target=flagship-chat"),
        HealthAudience::Public,
    )
    .await;
    assert_eq!(public_probe.status(), StatusCode::SERVICE_UNAVAILABLE);
    let public_body = read_json_body(public_probe).await;
    assert_eq!(public_body["ok"], false);
    assert_eq!(public_body["failing"][0]["id"], "flagship-chat");
    assert!(!public_body.to_string().contains("internal-secret-model"));
    assert!(!public_body.to_string().contains("source_value"));
}
