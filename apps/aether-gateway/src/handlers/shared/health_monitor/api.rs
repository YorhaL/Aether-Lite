use super::policy::{
    overall_status, summary_overall_status, HealthPolicy, HealthRatio, HealthStatus,
};
use super::publication::{HealthPublication, PUBLICATION_KEY};
use crate::handlers::public::api_format_display_name;
use crate::handlers::shared::{provider_key_health_summary_at, unix_ms_to_rfc3339};
use crate::{AppState, GatewayError};
use aether_db::repository::global_models::AdminGlobalModelListQuery;
use aether_db::repository::usage::{
    HealthObservationBucket, HealthObservationMetrics, HealthObservationObjectKind,
    HealthObservationQuery, HealthObservationSummary,
};
use aether_db::repository::users::StoredUserAuthRecord;
use aether_scheduler_core::{
    api_format_matches_allowed_value, provider_key_circuit_payload_is_active_open_at,
};
use axum::{
    body::Body,
    http::{header, HeaderValue, StatusCode},
    response::IntoResponse,
    response::Response,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HealthAudience {
    Admin,
    Authenticated,
    Public,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ProbeFailOn {
    Unavailable,
    Degraded,
    NonHealthy,
}

impl ProbeFailOn {
    fn parse(raw: &str) -> Result<Self, &'static str> {
        match raw {
            "unavailable" => Ok(Self::Unavailable),
            "degraded" => Ok(Self::Degraded),
            "non_healthy" => Ok(Self::NonHealthy),
            _ => Err("Health probe fail_on must be unavailable, degraded or non_healthy"),
        }
    }

    fn matches(self, status: HealthStatus) -> bool {
        match self {
            Self::Unavailable => status == HealthStatus::Unavailable,
            Self::Degraded => matches!(status, HealthStatus::Degraded | HealthStatus::Unavailable),
            Self::NonHealthy => status != HealthStatus::Healthy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HealthObjectFilter {
    All,
    Active,
    Unhealthy,
}

impl HealthObjectFilter {
    fn parse(raw: &str) -> Result<Self, &'static str> {
        match raw {
            "all" => Ok(Self::All),
            "active" => Ok(Self::Active),
            "unhealthy" => Ok(Self::Unhealthy),
            _ => Err("Health filter must be all, active or unhealthy"),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct HealthRequest {
    pub kind: HealthObservationObjectKind,
    pub window_label: &'static str,
    pub from_unix_ms: u64,
    pub to_unix_ms: u64,
    pub limit: usize,
    pub offset: usize,
    pub search: Option<String>,
    pub filter: HealthObjectFilter,
    pub target: Option<String>,
    pub fail_on: ProbeFailOn,
}

impl HealthRequest {
    pub fn parse(query: Option<&str>, public: bool, now_ms: u64) -> Result<Self, &'static str> {
        Self::parse_with_mode(query, public, false, now_ms)
    }

    pub fn parse_with_mode(
        query: Option<&str>,
        public: bool,
        is_probe: bool,
        now_ms: u64,
    ) -> Result<Self, &'static str> {
        let mut params = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            let supported = if is_probe {
                matches!(key.as_ref(), "kind" | "window" | "target" | "fail_on")
            } else {
                matches!(
                    key.as_ref(),
                    "kind" | "window" | "limit" | "offset" | "search" | "filter"
                )
            };
            if !supported {
                return Err("Unsupported health query parameter");
            }
            if params
                .insert(key.into_owned(), value.into_owned())
                .is_some()
            {
                return Err("Duplicate health query parameter");
            }
        }
        let kind = match params
            .get("kind")
            .map(String::as_str)
            .unwrap_or("api_format")
        {
            "api_format" => HealthObservationObjectKind::ApiFormat,
            "model" => HealthObservationObjectKind::Model,
            "provider" if !public => HealthObservationObjectKind::Provider,
            _ => return Err("Unsupported health object kind"),
        };
        let (window_label, hours) = match params.get("window").map(String::as_str).unwrap_or("6h") {
            "1h" => ("1h", 1),
            "6h" => ("6h", 6),
            "24h" => ("24h", 24),
            "72h" => ("72h", 72),
            _ => return Err("Health window must be 1h, 6h, 24h or 72h"),
        };
        let parse_size = |name: &str, default: usize| -> Result<usize, &'static str> {
            params
                .get(name)
                .map(|value| value.parse().map_err(|_| "Invalid pagination value"))
                .unwrap_or(Ok(default))
        };
        let limit = parse_size("limit", 25)?;
        let offset = parse_size("offset", 0)?;
        if !(1..=100).contains(&limit) || offset > 10_000 {
            return Err("Health pagination exceeds the supported range");
        }
        let search = match params.get("search").map(|value| value.trim()) {
            Some("") | None => None,
            Some(value) if value.chars().count() > 128 => {
                return Err("Health search query exceeds the supported length");
            }
            Some(value) => Some(value.to_lowercase()),
        };
        let filter = match params.get("filter").map(|value| value.trim()) {
            Some("") | None => HealthObjectFilter::All,
            Some(value) => HealthObjectFilter::parse(value)?,
        };
        let target = match params.get("target").map(|value| value.trim()) {
            Some("") | None => None,
            Some(value) if value.chars().count() > 256 => {
                return Err("Health probe target exceeds the supported length");
            }
            Some(value) => Some(value.to_string()),
        };
        let fail_on = match params.get("fail_on").map(|value| value.trim()) {
            Some("") | None => ProbeFailOn::Unavailable,
            Some(value) => ProbeFailOn::parse(value)?,
        };
        Ok(Self {
            kind,
            window_label,
            from_unix_ms: now_ms.saturating_sub(hours * 3_600_000),
            to_unix_ms: now_ms,
            limit,
            offset,
            search,
            filter,
            target,
            fail_on,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct HealthCoverage {
    pub status: &'static str,
    pub sample_status: &'static str,
    pub classified_count: u64,
    pub unknown_failure_count: u64,
    pub excluded_count: u64,
    pub exclusion_policy: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct PublicHealthObject {
    pub id: String,
    pub kind: HealthObservationObjectKind,
    pub name: String,
    pub status: HealthStatus,
    pub window_status: HealthStatus,
    pub status_basis: &'static str,
    pub metric_basis: &'static str,
    pub request_count: u64,
    pub request_success: HealthRatio,
    pub service_availability: HealthRatio,
    pub recent_availability: HealthRatio,
    pub coverage: HealthCoverage,
    pub average_latency_ms: Option<f64>,
    pub latency_sample_count: u64,
    pub average_first_byte_ms: Option<f64>,
    pub first_byte_sample_count: u64,
    pub last_request_at: Option<String>,
    pub timeline: Vec<PublicHealthBucket>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct PublicHealthBucket {
    pub from: String,
    pub to: String,
    pub status: HealthStatus,
    pub request_count: u64,
    pub service_availability: HealthRatio,
    pub unknown_failure_count: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct AdminCircuitBreakerState {
    pub active_keys: usize,
    pub open_keys: usize,
    pub degraded_keys: usize,
    pub open_formats: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct AdminHealthObject {
    #[serde(flatten)]
    pub service: PublicHealthObject,
    pub source_value: String,
    pub attempts: AdminAttemptMetrics,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub circuit_breaker: Option<AdminCircuitBreakerState>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct AdminAttemptMetrics {
    pub succeeded_count: u64,
    pub failed_count: u64,
    pub in_progress_count: u64,
    pub cancelled_count: u64,
    pub success: HealthRatio,
}

fn attempt_metrics_from(metrics: &HealthObservationMetrics) -> AdminAttemptMetrics {
    AdminAttemptMetrics {
        succeeded_count: metrics.attempt_succeeded_count,
        failed_count: metrics.attempt_failed_count,
        in_progress_count: metrics.attempt_in_progress_count,
        cancelled_count: metrics.attempt_cancelled_count,
        success: HealthRatio::new(
            metrics.attempt_succeeded_count,
            metrics
                .attempt_succeeded_count
                .saturating_add(metrics.attempt_failed_count),
        ),
    }
}

fn primary_counts(
    kind: HealthObservationObjectKind,
    metrics: &HealthObservationMetrics,
    use_attempts: bool,
) -> (u64, u64, u64) {
    if kind == HealthObservationObjectKind::Provider && use_attempts {
        (
            metrics.attempt_succeeded_count,
            metrics.attempt_failed_count,
            0,
        )
    } else {
        (
            metrics.service_succeeded_count,
            metrics.service_failed_count,
            metrics.unknown_failure_count,
        )
    }
}

fn primary_bucket_activity(
    kind: HealthObservationObjectKind,
    metrics: &HealthObservationMetrics,
    use_attempts: bool,
) -> u64 {
    if kind == HealthObservationObjectKind::Provider && use_attempts {
        metrics
            .attempt_succeeded_count
            .saturating_add(metrics.attempt_failed_count)
            .saturating_add(metrics.attempt_in_progress_count)
            .saturating_add(metrics.attempt_cancelled_count)
    } else {
        metrics.request_count
    }
}

fn recent_bucket_limit(window_label: &str) -> usize {
    match window_label {
        "1h" => 6,  // up to last 15 minutes (6 x 2.5m)
        "6h" => 4,  // up to last 60 minutes (4 x 15m)
        "24h" => 2, // up to last 2 hours (2 x 1h)
        "72h" => 1, // last 3 hours (1 x 3h)
        _ => 4,
    }
}

fn evaluate_recent_status(
    buckets: &[(u64, u64, u64)],
    window_label: &str,
    window_status: HealthStatus,
    policy: &HealthPolicy,
) -> (HealthStatus, &'static str, HealthRatio) {
    let span = recent_bucket_limit(window_label).min(buckets.len());
    let tail = &buckets[buckets.len().saturating_sub(span)..];

    // Acute live outage check: if the newest non-empty bucket in the recent tail has >= 5 pure
    // failures and zero successes, surface Unavailable immediately without diluting with older buckets.
    if let Some(&(s, f, u)) = tail.iter().rev().find(|&&(s, f, u)| s + f + u > 0) {
        if s == 0 && f >= 5 {
            let status = policy.status(s, f, u);
            if status == HealthStatus::Unavailable {
                return (status, "recent", HealthRatio::new(s, s.saturating_add(f)));
            }
        }
    }

    let mut acc_s = 0u64;
    let mut acc_f = 0u64;
    let mut acc_u = 0u64;
    let mut has_any = false;
    for &(s, f, u) in tail.iter().rev() {
        if s + f + u == 0 && !has_any {
            continue;
        }
        has_any = true;
        acc_s = acc_s.saturating_add(s);
        acc_f = acc_f.saturating_add(f);
        acc_u = acc_u.saturating_add(u);
        if acc_s.saturating_add(acc_f) >= 20 {
            break;
        }
    }

    let recent_ratio = HealthRatio::new(acc_s, acc_s.saturating_add(acc_f));
    let recent_status = policy.status(acc_s, acc_f, acc_u);
    if recent_status != HealthStatus::Unknown {
        return (recent_status, "recent", recent_ratio);
    }

    if window_status != HealthStatus::Unknown {
        return (window_status, "window", recent_ratio);
    }

    let basis = if buckets.iter().any(|&(s, f, u)| s + f + u > 0) {
        "window"
    } else {
        "idle"
    };
    (HealthStatus::Unknown, basis, recent_ratio)
}

fn build_timeline(
    kind: HealthObservationObjectKind,
    buckets: &[HealthObservationBucket],
    use_attempts: bool,
    policy: &HealthPolicy,
) -> (Vec<PublicHealthBucket>, Vec<(u64, u64, u64)>) {
    let mut raw_counts = Vec::with_capacity(buckets.len());
    let mut projected = Vec::with_capacity(buckets.len());
    for bucket in buckets {
        let (s, f, u) = primary_counts(kind, &bucket.metrics, use_attempts);
        raw_counts.push((s, f, u));
        projected.push(PublicHealthBucket {
            from: unix_ms_to_rfc3339(bucket.from_unix_ms).unwrap_or_default(),
            to: unix_ms_to_rfc3339(bucket.to_unix_ms).unwrap_or_default(),
            status: policy.bucket_status(s, f, u),
            request_count: primary_bucket_activity(kind, &bucket.metrics, use_attempts),
            service_availability: HealthRatio::new(s, s.saturating_add(f)),
            unknown_failure_count: u,
        });
    }
    (projected, raw_counts)
}

pub(super) fn public_projection(
    id: String,
    kind: HealthObservationObjectKind,
    name: String,
    metrics: &HealthObservationMetrics,
    policy: &HealthPolicy,
) -> PublicHealthObject {
    project_service(id, kind, name, metrics, policy, false, None, "6h")
}

#[allow(clippy::too_many_arguments)]
fn project_service(
    id: String,
    kind: HealthObservationObjectKind,
    name: String,
    metrics: &HealthObservationMetrics,
    policy: &HealthPolicy,
    use_attempts: bool,
    raw_timeline: Option<&[HealthObservationBucket]>,
    window_label: &str,
) -> PublicHealthObject {
    let (primary_s, primary_f, primary_u) = primary_counts(kind, metrics, use_attempts);
    let classified = primary_s.saturating_add(primary_f);
    let window_status = policy.status(primary_s, primary_f, primary_u);
    let service_availability = HealthRatio::new(primary_s, classified);

    let (timeline, status, status_basis, recent_availability) = match raw_timeline {
        Some(buckets) => {
            let (timeline, raw_counts) = build_timeline(kind, buckets, use_attempts, policy);
            let (current_status, basis, recent_ratio) =
                evaluate_recent_status(&raw_counts, window_label, window_status, policy);
            (timeline, current_status, basis, recent_ratio)
        }
        None => (
            Vec::new(),
            window_status,
            if classified > 0 || primary_u > 0 {
                "window"
            } else {
                "idle"
            },
            service_availability.clone(),
        ),
    };

    PublicHealthObject {
        id,
        kind,
        name,
        status,
        window_status,
        status_basis,
        metric_basis: if use_attempts { "attempts" } else { "requests" },
        request_count: metrics.request_count,
        request_success: HealthRatio::new(
            metrics.succeeded_count,
            metrics
                .succeeded_count
                .saturating_add(metrics.failed_count)
                .saturating_add(metrics.cancelled_count),
        ),
        service_availability,
        recent_availability,
        coverage: HealthCoverage {
            status: if primary_u > 0 { "partial" } else { "complete" },
            sample_status: if classified == 0 {
                "empty"
            } else if classified < policy.minimum_samples {
                "insufficient"
            } else {
                "sufficient"
            },
            classified_count: classified,
            unknown_failure_count: primary_u,
            excluded_count: metrics.excluded_count,
            exclusion_policy: "client_cancelled_invalid_input_identity_or_quota_policy",
        },
        average_latency_ms: (metrics.latency_sample_count > 0)
            .then(|| metrics.latency_sum_ms / metrics.latency_sample_count as f64),
        latency_sample_count: metrics.latency_sample_count,
        average_first_byte_ms: (metrics.first_byte_sample_count > 0)
            .then(|| metrics.first_byte_sum_ms / metrics.first_byte_sample_count as f64),
        first_byte_sample_count: metrics.first_byte_sample_count,
        last_request_at: metrics.last_request_at_unix_ms.and_then(unix_ms_to_rfc3339),
        timeline,
    }
}

fn response_error(status: StatusCode, detail: &str) -> Response<Body> {
    (status, Json(json!({ "detail": detail }))).into_response()
}

async fn read_publication(state: &AppState) -> Result<HealthPublication, GatewayError> {
    let config = match state
        .read_system_config_json_value_strong(PUBLICATION_KEY)
        .await?
    {
        Some(value) => serde_json::from_value(value).map_err(|error| {
            GatewayError::Internal(format!("Invalid health publication configuration: {error}"))
        })?,
        None => HealthPublication::default(),
    };
    config
        .validate()
        .map_err(|error| GatewayError::Internal(error.to_string()))?;
    Ok(config)
}

pub(crate) async fn build_publication_response(
    state: &AppState,
    body: Option<&[u8]>,
) -> Response<Body> {
    if let Some(body) = body {
        let config: HealthPublication = match serde_json::from_slice(body) {
            Ok(config) => config,
            Err(_) => {
                return response_error(
                    StatusCode::BAD_REQUEST,
                    "Invalid health publication configuration",
                )
            }
        };
        if let Err(error) = config.validate() {
            return response_error(StatusCode::BAD_REQUEST, error);
        }
        let value = match serde_json::to_value(&config) {
            Ok(value) => value,
            Err(_) => {
                return response_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not encode health publication",
                )
            }
        };
        return match state
            .upsert_system_config_json_value(
                PUBLICATION_KEY,
                &value,
                Some("Public status object allowlist"),
            )
            .await
        {
            Ok(_) => Json(config).into_response(),
            Err(_) => response_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Health publication is unavailable",
            ),
        };
    }
    match read_publication(state).await {
        Ok(config) => Json(config).into_response(),
        Err(_) => response_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Health publication is unavailable",
        ),
    }
}

fn finalize_health_response(mut response: Response<Body>, is_probe: bool) -> Response<Body> {
    if is_probe {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

pub(crate) async fn build_health_v2_response(
    state: &AppState,
    path: &str,
    query: Option<&str>,
    audience: HealthAudience,
) -> Response<Body> {
    build_health_v2_response_for_user(state, path, query, audience, None).await
}

pub(crate) async fn build_health_v2_response_for_user(
    state: &AppState,
    path: &str,
    query: Option<&str>,
    audience: HealthAudience,
    authenticated_user: Option<&StoredUserAuthRecord>,
) -> Response<Body> {
    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
    let prefix = match audience {
        HealthAudience::Public => "/api/public/health/v2/",
        HealthAudience::Authenticated => "/api/users/me/health/v2/",
        HealthAudience::Admin => "/api/admin/endpoints/health/v2/",
    };
    let tail = path.strip_prefix(prefix).unwrap_or_default();
    let is_probe = tail == "probe";
    if tail != "summary"
        && tail != "objects"
        && !is_probe
        && !tail
            .strip_prefix("objects/")
            .is_some_and(|id| !id.is_empty() && !id.contains('/'))
    {
        return response_error(StatusCode::NOT_FOUND, "Health resource not found");
    }
    let request = match HealthRequest::parse_with_mode(
        query,
        audience != HealthAudience::Admin,
        is_probe,
        now_ms,
    ) {
        Ok(request) => request,
        Err(detail) => {
            return finalize_health_response(
                response_error(StatusCode::BAD_REQUEST, detail),
                is_probe,
            );
        }
    };
    let response = match build_health_payload(
        state,
        &request,
        tail,
        audience,
        authenticated_user,
        now_ms,
    )
    .await
    {
        Ok(Some((status, payload))) => (status, Json(payload)).into_response(),
        Ok(None) => {
            let detail =
                if is_probe && request.target.is_some() && audience != HealthAudience::Public {
                    "Health probe target was not found"
                } else {
                    "Health object is not published or does not exist"
                };
            response_error(StatusCode::NOT_FOUND, detail)
        }
        Err(error) => {
            tracing::warn!(error = %crate::error::redact_error_detail(&format!("{error:?}")), "health observation query failed");
            response_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Health observations are temporarily unavailable",
            )
        }
    };
    finalize_health_response(response, is_probe)
}

#[derive(Default)]
struct CatalogObjects {
    baseline: BTreeMap<String, String>,
    all_names: BTreeMap<String, String>,
    hidden_for_non_admin: BTreeSet<String>,
}

#[derive(Default)]
struct UserHealthPolicies {
    allowed_providers: Option<BTreeSet<String>>,
    allowed_api_formats: Option<Vec<String>>,
    allowed_models: Option<BTreeSet<String>>,
}

fn normalize_policy_set(values: Option<Vec<String>>) -> Option<BTreeSet<String>> {
    values.map(|items| {
        items
            .into_iter()
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty())
            .collect()
    })
}

async fn resolve_user_health_policies(
    state: &AppState,
    audience: HealthAudience,
    authenticated_user: Option<&StoredUserAuthRecord>,
) -> Result<Option<UserHealthPolicies>, GatewayError> {
    if audience != HealthAudience::Authenticated {
        return Ok(None);
    }
    let Some(user) = authenticated_user else {
        return Ok(None);
    };
    if user.role.eq_ignore_ascii_case("admin") {
        return Ok(None);
    }
    let policies = state
        .data
        .resolve_user_effective_list_policies(user)
        .await
        .map_err(|error| GatewayError::Internal(error.to_string()))?;
    Ok(Some(UserHealthPolicies {
        allowed_providers: normalize_policy_set(policies.allowed_providers),
        allowed_api_formats: policies.allowed_api_formats,
        allowed_models: normalize_policy_set(policies.allowed_models),
    }))
}

fn default_object_display_name(kind: HealthObservationObjectKind, value: &str) -> String {
    match kind {
        HealthObservationObjectKind::ApiFormat => api_format_display_name(value),
        HealthObservationObjectKind::Model | HealthObservationObjectKind::Provider => {
            value.to_string()
        }
    }
}

async fn resolve_allowed_active_provider_ids(
    state: &AppState,
    allowed_providers: Option<&BTreeSet<String>>,
) -> Result<Vec<String>, GatewayError> {
    let providers = state.list_provider_catalog_providers(true).await?;
    Ok(providers
        .into_iter()
        .filter(|provider| {
            allowed_providers.is_none_or(|allowed| {
                allowed.contains(&provider.id.to_ascii_lowercase())
                    || allowed.contains(&provider.name.to_ascii_lowercase())
            })
        })
        .map(|provider| provider.id)
        .collect())
}

async fn load_catalog_objects(
    state: &AppState,
    kind: HealthObservationObjectKind,
    user_policies: Option<&UserHealthPolicies>,
) -> Result<CatalogObjects, GatewayError> {
    let mut catalog = CatalogObjects::default();
    match kind {
        HealthObservationObjectKind::ApiFormat => {
            let ids = resolve_allowed_active_provider_ids(
                state,
                user_policies.and_then(|policies| policies.allowed_providers.as_ref()),
            )
            .await?;
            let allowed_api_formats =
                user_policies.and_then(|policies| policies.allowed_api_formats.as_deref());
            if !ids.is_empty() {
                for endpoint in state
                    .list_provider_catalog_endpoints_by_provider_ids(&ids)
                    .await?
                {
                    let label = api_format_display_name(&endpoint.api_format);
                    catalog
                        .all_names
                        .insert(endpoint.api_format.clone(), label.clone());
                    let format_allowed = allowed_api_formats.is_none_or(|allowed| {
                        allowed.iter().any(|pattern| {
                            api_format_matches_allowed_value(&endpoint.api_format, pattern)
                        })
                    });
                    if endpoint.is_active && format_allowed {
                        catalog.baseline.insert(endpoint.api_format, label);
                    } else if !format_allowed {
                        catalog.hidden_for_non_admin.insert(endpoint.api_format);
                    }
                }
            }
        }
        HealthObservationObjectKind::Provider => {
            for provider in state.list_provider_catalog_providers(false).await? {
                catalog
                    .all_names
                    .insert(provider.id.clone(), provider.name.clone());
                if provider.is_active {
                    catalog.baseline.insert(provider.id, provider.name);
                } else {
                    catalog.hidden_for_non_admin.insert(provider.id);
                }
            }
        }
        HealthObservationObjectKind::Model => {
            let allowed_provider_model_ids: Option<BTreeSet<String>> = match user_policies
                .and_then(|policies| policies.allowed_providers.as_ref())
            {
                None => None,
                Some(allowed_providers) if allowed_providers.is_empty() => Some(BTreeSet::new()),
                Some(allowed_providers) => {
                    let provider_ids =
                        resolve_allowed_active_provider_ids(state, Some(allowed_providers)).await?;
                    if provider_ids.is_empty() {
                        Some(BTreeSet::new())
                    } else {
                        let refs = state
                            .list_active_global_model_ids_by_provider_ids(&provider_ids)
                            .await?;
                        Some(
                            refs.into_iter()
                                .map(|entry| entry.global_model_id)
                                .collect(),
                        )
                    }
                }
            };
            let allowed_models =
                user_policies.and_then(|policies| policies.allowed_models.as_ref());
            let mut offset = 0;
            loop {
                let page = state
                    .list_admin_global_models(&AdminGlobalModelListQuery {
                        offset,
                        limit: 500,
                        ..Default::default()
                    })
                    .await?;
                for model in &page.items {
                    let label = if model.display_name.trim().is_empty() {
                        model.name.clone()
                    } else {
                        model.display_name.clone()
                    };
                    catalog.all_names.insert(model.name.clone(), label.clone());
                    let model_allowed = model.is_active
                        && allowed_provider_model_ids
                            .as_ref()
                            .is_none_or(|ids| ids.contains(&model.id))
                        && allowed_models
                            .as_ref()
                            .is_none_or(|names| names.contains(&model.name.to_ascii_lowercase()));
                    if model_allowed {
                        catalog.baseline.insert(model.name.clone(), label);
                    } else {
                        catalog.hidden_for_non_admin.insert(model.name.clone());
                    }
                }
                offset += page.items.len();
                if offset >= page.total || page.items.is_empty() {
                    break;
                }
                if offset >= 10_000 {
                    return Err(GatewayError::Internal(
                        "Health model catalog exceeds query budget".into(),
                    ));
                }
            }
        }
    }
    Ok(catalog)
}

async fn load_provider_circuit_breakers(
    state: &AppState,
    provider_ids: &[String],
    now_unix_secs: u64,
) -> Result<BTreeMap<String, AdminCircuitBreakerState>, GatewayError> {
    if provider_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let keys = state
        .list_provider_catalog_key_summaries_by_provider_ids(provider_ids)
        .await?;
    let mut by_provider: BTreeMap<String, (AdminCircuitBreakerState, BTreeSet<String>)> =
        BTreeMap::new();
    for key in &keys {
        if !key.is_active {
            continue;
        }
        let (health_score, _consecutive, _last_failure, circuit_open, circuit_by_format) =
            provider_key_health_summary_at(key, now_unix_secs);
        let (entry, formats) = by_provider.entry(key.provider_id.clone()).or_default();
        entry.active_keys += 1;
        if health_score < 0.8 {
            entry.degraded_keys += 1;
        }
        if circuit_open {
            entry.open_keys += 1;
            for (api_format, value) in &circuit_by_format {
                if provider_key_circuit_payload_is_active_open_at(value, now_unix_secs) {
                    formats.insert(api_format.clone());
                }
            }
        }
    }
    Ok(by_provider
        .into_iter()
        .map(|(provider_id, (mut state, formats))| {
            state.open_formats = formats.into_iter().collect();
            (provider_id, state)
        })
        .collect())
}

fn object_activity_volume(object: &AdminHealthObject) -> u64 {
    let attempt_total = object
        .attempts
        .succeeded_count
        .saturating_add(object.attempts.failed_count)
        .saturating_add(object.attempts.in_progress_count)
        .saturating_add(object.attempts.cancelled_count);
    object.service.request_count.max(attempt_total)
}

fn object_has_activity(object: &AdminHealthObject) -> bool {
    object_activity_volume(object) > 0
        || object
            .circuit_breaker
            .as_ref()
            .is_some_and(|cb| cb.open_keys > 0)
}

fn object_is_unhealthy(object: &AdminHealthObject) -> bool {
    matches!(
        object.service.status,
        HealthStatus::Unavailable | HealthStatus::Degraded
    ) || matches!(
        object.service.window_status,
        HealthStatus::Unavailable | HealthStatus::Degraded
    ) || object
        .circuit_breaker
        .as_ref()
        .is_some_and(|cb| cb.open_keys > 0)
}

fn object_sort_rank(object: &AdminHealthObject) -> u8 {
    match object.service.status {
        HealthStatus::Unavailable => 0,
        HealthStatus::Degraded => 1,
        HealthStatus::Healthy
            if matches!(
                object.service.window_status,
                HealthStatus::Unavailable | HealthStatus::Degraded
            ) =>
        {
            2
        }
        HealthStatus::Unknown
            if object.service.coverage.unknown_failure_count > 0
                || object.service.service_availability.denominator
                    > object.service.service_availability.numerator =>
        {
            3
        }
        HealthStatus::Healthy => 4,
        HealthStatus::Unknown if object_has_activity(object) => 5,
        HealthStatus::Unknown => 6,
    }
}

fn serialize_external_ratio(ratio: &HealthRatio) -> serde_json::Value {
    json!({ "value": ratio.value })
}

fn serialize_external_bucket(bucket: &PublicHealthBucket) -> serde_json::Value {
    json!({
        "from": bucket.from,
        "to": bucket.to,
        "status": bucket.status,
        "service_availability": serialize_external_ratio(&bucket.service_availability),
    })
}

fn serialize_external_object(object: &PublicHealthObject) -> serde_json::Value {
    json!({
        "id": object.id,
        "kind": object.kind,
        "name": object.name,
        "status": object.status,
        "window_status": object.window_status,
        "status_basis": object.status_basis,
        "service_availability": serialize_external_ratio(&object.service_availability),
        "recent_availability": serialize_external_ratio(&object.recent_availability),
        "coverage": {
            "status": object.coverage.status,
            "sample_status": object.coverage.sample_status,
        },
        "average_latency_ms": object.average_latency_ms,
        "average_first_byte_ms": object.average_first_byte_ms,
        "timeline": object
            .timeline
            .iter()
            .map(serialize_external_bucket)
            .collect::<Vec<_>>(),
    })
}

fn empty_observation_summary(request: &HealthRequest) -> HealthObservationSummary {
    let width = (request.to_unix_ms - request.from_unix_ms).div_ceil(24);
    let timeline = (0..24u64)
        .filter_map(|segment| {
            let from = request.from_unix_ms + segment * width;
            (from < request.to_unix_ms).then(|| HealthObservationBucket {
                from_unix_ms: from,
                to_unix_ms: (from + width).min(request.to_unix_ms),
                metrics: Default::default(),
            })
        })
        .collect();
    HealthObservationSummary {
        timeline,
        data_through_unix_ms: Some(request.to_unix_ms),
        ..Default::default()
    }
}

fn build_summary_payload(
    request: &HealthRequest,
    objects: &[AdminHealthObject],
    observation: &HealthObservationSummary,
    policy: &HealthPolicy,
    redact_internal: bool,
) -> serde_json::Value {
    let overall_use_attempts = request.kind == HealthObservationObjectKind::Provider
        && (observation.overall.attempt_succeeded_count > 0
            || observation.overall.attempt_failed_count > 0);
    let overall_projection = project_service(
        String::new(),
        request.kind,
        String::new(),
        &observation.overall,
        policy,
        overall_use_attempts,
        Some(&observation.timeline),
        request.window_label,
    );
    let status = summary_overall_status(
        objects.iter().map(|object| object.service.status),
        overall_projection.status,
    );
    let active_object_count = objects
        .iter()
        .filter(|object| object_has_activity(object))
        .count();
    let mut payload = serde_json::Map::new();
    payload.insert("status".into(), json!(status));
    payload.insert("object_count".into(), json!(objects.len()));
    payload.insert("active_object_count".into(), json!(active_object_count));
    payload.insert(
        "idle_object_count".into(),
        json!(objects.len().saturating_sub(active_object_count)),
    );
    payload.insert(
        "healthy_count".into(),
        json!(objects
            .iter()
            .filter(|object| object.service.status == HealthStatus::Healthy)
            .count()),
    );
    payload.insert(
        "degraded_count".into(),
        json!(objects
            .iter()
            .filter(|object| object.service.status == HealthStatus::Degraded)
            .count()),
    );
    payload.insert(
        "unavailable_count".into(),
        json!(objects
            .iter()
            .filter(|object| object.service.status == HealthStatus::Unavailable)
            .count()),
    );
    payload.insert(
        "unknown_count".into(),
        json!(objects
            .iter()
            .filter(|object| object.service.status == HealthStatus::Unknown)
            .count()),
    );
    if redact_internal {
        payload.insert(
            "timeline".into(),
            json!(overall_projection
                .timeline
                .iter()
                .map(serialize_external_bucket)
                .collect::<Vec<_>>()),
        );
        payload.insert(
            "requests".into(),
            serialize_external_object(&overall_projection),
        );
    } else {
        payload.insert("timeline".into(), json!(overall_projection.timeline));
        payload.insert("requests".into(), json!(overall_projection));
        payload.insert(
            "attempts".into(),
            json!(attempt_metrics_from(&observation.overall)),
        );
        payload.insert(
            "open_circuit_provider_count".into(),
            json!(objects
                .iter()
                .filter(|object| object
                    .circuit_breaker
                    .as_ref()
                    .is_some_and(|cb| cb.open_keys > 0))
                .count()),
        );
    }
    serde_json::Value::Object(payload)
}

async fn build_health_payload(
    state: &AppState,
    request: &HealthRequest,
    tail: &str,
    audience: HealthAudience,
    authenticated_user: Option<&StoredUserAuthRecord>,
    now_ms: u64,
) -> Result<Option<(StatusCode, serde_json::Value)>, GatewayError> {
    let policy = HealthPolicy::default();
    let public = audience == HealthAudience::Public;
    let authenticated = audience == HealthAudience::Authenticated;
    let redact_internal = audience != HealthAudience::Admin;
    let single_object_id = tail.strip_prefix("objects/");
    let publication = if public {
        Some(read_publication(state).await?)
    } else {
        None
    };
    if publication.as_ref().is_some_and(|config| !config.enabled) {
        return Ok(None);
    }
    let published_list: Vec<_> = publication
        .as_ref()
        .map(|config| {
            config
                .objects
                .iter()
                .filter(|object| object.kind == request.kind)
                .collect()
        })
        .unwrap_or_default();
    let published: BTreeMap<_, _> = published_list
        .iter()
        .map(|object| (object.value.clone(), *object))
        .collect();
    let user_policies = resolve_user_health_policies(state, audience, authenticated_user).await?;
    let catalog = if public {
        CatalogObjects::default()
    } else {
        load_catalog_objects(state, request.kind, user_policies.as_ref()).await?
    };

    // Push down single-object lookups into SQL so clicking a row scans only that one target.
    let single_target_value: Option<String> = if let Some(id) = single_object_id {
        if public {
            let Some(entry) = published_list.iter().find(|object| object.public_id == id) else {
                return Ok(None);
            };
            Some(entry.value.clone())
        } else {
            let Ok(bytes) = URL_SAFE_NO_PAD.decode(id) else {
                return Ok(None);
            };
            let Ok(source_value) = String::from_utf8(bytes) else {
                return Ok(None);
            };
            if authenticated && !catalog.baseline.contains_key(&source_value) {
                return Ok(None);
            }
            Some(source_value)
        }
    } else {
        None
    };

    let object_values = if let Some(target_value) = single_target_value.as_ref() {
        Some(vec![target_value.clone()])
    } else if public {
        Some(published.keys().cloned().collect())
    } else if authenticated {
        // Strictly push the user's authorized allowlist into SQL so summary.requests and
        // summary.timeline never mix in disabled, unregistered, or unauthorized objects.
        Some(catalog.baseline.keys().cloned().collect())
    } else {
        None
    };

    let empty_allowlist = (public && published.is_empty())
        || (authenticated && single_target_value.is_none() && catalog.baseline.is_empty());
    let observation = if empty_allowlist {
        empty_observation_summary(request)
    } else {
        state
            .data
            .summarize_health_observations(&HealthObservationQuery {
                from_unix_ms: request.from_unix_ms,
                to_unix_ms: request.to_unix_ms,
                object_kind: request.kind,
                object_values,
                segments: 24,
            })
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?
    };

    let mut metrics_by_value = BTreeMap::new();
    let mut timeline_by_value = BTreeMap::new();
    let mut ordered_entries: Vec<(String, String)> =
        if let Some(target_value) = single_target_value.as_ref() {
            if public {
                published
                    .get(target_value)
                    .map(|object| vec![(object.value.clone(), object.display_name.clone())])
                    .unwrap_or_default()
            } else if let Some(label) = catalog.baseline.get(target_value) {
                vec![(target_value.clone(), label.clone())]
            } else {
                Vec::new()
            }
        } else if public {
            published_list
                .iter()
                .map(|object| (object.value.clone(), object.display_name.clone()))
                .collect()
        } else {
            catalog.baseline.into_iter().collect()
        };
    let mut seen_values: BTreeSet<String> = ordered_entries
        .iter()
        .map(|(value, _)| value.clone())
        .collect();
    for object in observation.objects.iter() {
        if public && !published.contains_key(&object.object_value) {
            continue;
        }
        if authenticated && !seen_values.contains(&object.object_value) {
            // Never expose unregistered or unauthorized models/formats to non-admin users.
            continue;
        }
        if audience == HealthAudience::Admin && seen_values.insert(object.object_value.clone()) {
            let label = catalog
                .all_names
                .get(&object.object_value)
                .cloned()
                .unwrap_or_else(|| default_object_display_name(request.kind, &object.object_value));
            ordered_entries.push((object.object_value.clone(), label));
        }
        timeline_by_value.insert(object.object_value.clone(), object.timeline.as_slice());
        metrics_by_value.insert(object.object_value.clone(), &object.metrics);
    }

    let provider_circuit_breakers =
        if !redact_internal && request.kind == HealthObservationObjectKind::Provider {
            let provider_ids: Vec<String> = ordered_entries
                .iter()
                .map(|(value, _)| value.clone())
                .collect();
            load_provider_circuit_breakers(state, &provider_ids, now_ms / 1000).await?
        } else {
            BTreeMap::new()
        };

    let empty_buckets: Vec<HealthObservationBucket> = observation
        .timeline
        .iter()
        .map(|bucket| HealthObservationBucket {
            from_unix_ms: bucket.from_unix_ms,
            to_unix_ms: bucket.to_unix_ms,
            metrics: HealthObservationMetrics::default(),
        })
        .collect();
    let mut objects = Vec::with_capacity(ordered_entries.len());
    for (value, name) in ordered_entries {
        let default_metrics = HealthObservationMetrics::default();
        let metrics = metrics_by_value.remove(&value).unwrap_or(&default_metrics);
        let id = if public {
            published[&value].public_id.clone()
        } else {
            URL_SAFE_NO_PAD.encode(value.as_bytes())
        };
        let use_attempts = request.kind == HealthObservationObjectKind::Provider
            && (metrics.attempt_succeeded_count > 0 || metrics.attempt_failed_count > 0);
        let raw_timeline = timeline_by_value
            .remove(&value)
            .unwrap_or(empty_buckets.as_slice());
        let mut service = project_service(
            id,
            request.kind,
            name,
            metrics,
            &policy,
            use_attempts,
            Some(raw_timeline),
            request.window_label,
        );

        let circuit_breaker =
            if !redact_internal && request.kind == HealthObservationObjectKind::Provider {
                let cb = provider_circuit_breakers
                    .get(&value)
                    .cloned()
                    .unwrap_or_default();
                if cb.active_keys > 0 && cb.open_keys == cb.active_keys {
                    service.status = HealthStatus::Unavailable;
                    service.status_basis = "circuit_breaker";
                } else if cb.open_keys > 0
                    && matches!(
                        service.status,
                        HealthStatus::Healthy | HealthStatus::Unknown
                    )
                {
                    service.status = HealthStatus::Degraded;
                    service.status_basis = "circuit_breaker";
                }
                Some(cb)
            } else {
                None
            };

        objects.push(AdminHealthObject {
            service,
            source_value: value,
            attempts: attempt_metrics_from(metrics),
            circuit_breaker,
        });
    }
    if !public {
        objects.sort_by(|left, right| {
            object_sort_rank(left)
                .cmp(&object_sort_rank(right))
                .then_with(|| object_activity_volume(right).cmp(&object_activity_volume(left)))
                .then_with(|| {
                    left.service
                        .name
                        .to_ascii_lowercase()
                        .cmp(&right.service.name.to_ascii_lowercase())
                })
                .then_with(|| left.source_value.cmp(&right.source_value))
        });
    }
    let meta = json!({
        "schema_version": 2, "metric_version": policy.version,
        "scope": { "kind": match audience { HealthAudience::Public => "published", HealthAudience::Authenticated => "authenticated", HealthAudience::Admin => "installation" }, "object_kind": request.kind },
        "range": { "from": unix_ms_to_rfc3339(request.from_unix_ms), "to": unix_ms_to_rfc3339(request.to_unix_ms), "timezone": "UTC", "time_basis": "request_started_at" },
        "generated_at": unix_ms_to_rfc3339(now_ms),
        "data_through": observation.data_through_unix_ms.and_then(unix_ms_to_rfc3339),
        "freshness": if observation.data_through_unix_ms.is_some_and(|time| now_ms.saturating_sub(time) > 120_000) { "stale" } else if observation.data_through_unix_ms.is_some() { "current" } else { "unknown" },
        "policy": policy,
    });
    if tail == "probe" {
        return build_probe_payload(request, &objects, redact_internal, meta);
    }
    let data = if tail == "summary" {
        build_summary_payload(request, &objects, &observation, &policy, redact_internal)
    } else if let Some(id) = single_object_id {
        let Some(object) = objects.iter().find(|object| object.service.id == id) else {
            return Ok(None);
        };
        if redact_internal {
            Ok(serialize_external_object(&object.service))
        } else {
            serde_json::to_value(object)
        }
        .map_err(|error| GatewayError::Internal(error.to_string()))?
    } else {
        let summary_payload =
            build_summary_payload(request, &objects, &observation, &policy, redact_internal);
        let filtered: Vec<&AdminHealthObject> = objects
            .iter()
            .filter(|object| match request.filter {
                HealthObjectFilter::All => true,
                HealthObjectFilter::Active => object_has_activity(object),
                HealthObjectFilter::Unhealthy => object_is_unhealthy(object),
            })
            .filter(|object| {
                let Some(needle) = request.search.as_deref() else {
                    return true;
                };
                let matches_name = object.service.name.to_lowercase().contains(needle);
                if redact_internal {
                    matches_name || object.service.id.to_lowercase().contains(needle)
                } else {
                    matches_name || object.source_value.to_lowercase().contains(needle)
                }
            })
            .collect();
        let total = filtered.len();
        let items: Vec<serde_json::Value> = filtered
            .into_iter()
            .skip(request.offset)
            .take(request.limit)
            .map(|object| {
                if redact_internal {
                    Ok(serialize_external_object(&object.service))
                } else {
                    serde_json::to_value(object)
                }
            })
            .collect::<Result<_, _>>()
            .map_err(|error| GatewayError::Internal(error.to_string()))?;
        json!({
            "items": items,
            "total": total,
            "limit": request.limit,
            "offset": request.offset,
            "summary": summary_payload,
        })
    };
    Ok(Some((
        StatusCode::OK,
        json!({ "meta": meta, "data": data }),
    )))
}

fn find_probe_target<'a>(
    objects: &'a [AdminHealthObject],
    target: &str,
    redact_internal: bool,
) -> Option<&'a AdminHealthObject> {
    if let Some(found) = objects.iter().find(|object| object.service.id == target) {
        return Some(found);
    }
    if !redact_internal {
        if let Some(found) = objects.iter().find(|object| object.source_value == target) {
            return Some(found);
        }
    }
    let target_lower = target.to_lowercase();
    if let Some(found) = objects
        .iter()
        .find(|object| object.service.name.to_lowercase() == target_lower)
    {
        return Some(found);
    }
    if !redact_internal {
        return objects
            .iter()
            .find(|object| object.source_value.to_lowercase() == target_lower);
    }
    None
}

fn health_status_label(status: HealthStatus) -> &'static str {
    match status {
        HealthStatus::Healthy => "healthy",
        HealthStatus::Degraded => "degraded",
        HealthStatus::Unavailable => "unavailable",
        HealthStatus::Unknown => "unknown",
    }
}

fn probe_kind_label(kind: HealthObservationObjectKind, count: usize) -> &'static str {
    match (kind, count == 1) {
        (HealthObservationObjectKind::ApiFormat, true) => "api_format",
        (HealthObservationObjectKind::ApiFormat, false) => "api_formats",
        (HealthObservationObjectKind::Model, true) => "model",
        (HealthObservationObjectKind::Model, false) => "models",
        (HealthObservationObjectKind::Provider, true) => "provider",
        (HealthObservationObjectKind::Provider, false) => "providers",
    }
}

fn format_probe_object_brief(object: &AdminHealthObject, redact_internal: bool) -> String {
    let ratio = &object.service.service_availability;
    let status = health_status_label(object.service.status);
    match (ratio.value, redact_internal) {
        (Some(value), true) => format!(
            "{} ({}, {:.1}%)",
            object.service.name,
            status,
            value * 100.0
        ),
        (Some(value), false) => format!(
            "{} ({}, {:.1}% {}/{})",
            object.service.name,
            status,
            value * 100.0,
            ratio.numerator,
            ratio.denominator
        ),
        (None, true) => format!("{} ({}, no samples)", object.service.name, status),
        (None, false) => format!("{} ({}, 0/0 samples)", object.service.name, status),
    }
}

fn build_probe_failing_item(
    object: &AdminHealthObject,
    redact_internal: bool,
) -> serde_json::Value {
    let mut item = serde_json::Map::new();
    item.insert("id".into(), json!(object.service.id));
    item.insert("name".into(), json!(object.service.name));
    if !redact_internal {
        item.insert("source_value".into(), json!(object.source_value));
    }
    item.insert("status".into(), json!(object.service.status));
    item.insert("window_status".into(), json!(object.service.window_status));
    item.insert(
        "availability".into(),
        json!(object.service.service_availability.value),
    );
    if !redact_internal {
        item.insert(
            "classified_count".into(),
            json!(object.service.coverage.classified_count),
        );
        item.insert(
            "unknown_failure_count".into(),
            json!(object.service.coverage.unknown_failure_count),
        );
    }
    serde_json::Value::Object(item)
}

fn build_probe_payload(
    request: &HealthRequest,
    objects: &[AdminHealthObject],
    redact_internal: bool,
    meta: serde_json::Value,
) -> Result<Option<(StatusCode, serde_json::Value)>, GatewayError> {
    let (targeted, evaluated): (Option<&AdminHealthObject>, Vec<&AdminHealthObject>) =
        if let Some(target) = request.target.as_deref() {
            let Some(found) = find_probe_target(objects, target, redact_internal) else {
                return Ok(None);
            };
            (Some(found), vec![found])
        } else {
            (None, objects.iter().collect())
        };

    let evaluated_status = overall_status(evaluated.iter().map(|object| object.service.status));
    let healthy = evaluated
        .iter()
        .filter(|object| object.service.status == HealthStatus::Healthy)
        .count();
    let degraded = evaluated
        .iter()
        .filter(|object| object.service.status == HealthStatus::Degraded)
        .count();
    let unavailable = evaluated
        .iter()
        .filter(|object| object.service.status == HealthStatus::Unavailable)
        .count();
    let unknown = evaluated
        .iter()
        .filter(|object| object.service.status == HealthStatus::Unknown)
        .count();

    let failing: Vec<&AdminHealthObject> = evaluated
        .iter()
        .copied()
        .filter(|object| request.fail_on.matches(object.service.status))
        .collect();
    let ok = failing.is_empty() && !request.fail_on.matches(evaluated_status);
    let http_status = if ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    let summary = if ok {
        if let Some(object) = targeted {
            format!("{} ok", format_probe_object_brief(object, redact_internal))
        } else {
            format!(
                "all {} {} ok (healthy={}, degraded={}, unavailable={}, unknown={})",
                evaluated.len(),
                probe_kind_label(request.kind, evaluated.len()),
                healthy,
                degraded,
                unavailable,
                unknown
            )
        }
    } else if failing.is_empty() {
        format!(
            "no {} available (status={})",
            probe_kind_label(request.kind, 0),
            health_status_label(evaluated_status)
        )
    } else {
        const MAX_LISTED: usize = 5;
        let mut preview = failing
            .iter()
            .take(MAX_LISTED)
            .map(|object| format_probe_object_brief(object, redact_internal))
            .collect::<Vec<_>>()
            .join(", ");
        if failing.len() > MAX_LISTED {
            preview.push_str(&format!(", +{} more", failing.len() - MAX_LISTED));
        }
        format!(
            "{} {} failing: {}",
            failing.len(),
            probe_kind_label(request.kind, failing.len()),
            preview
        )
    };

    let failing_items: Vec<serde_json::Value> = failing
        .iter()
        .map(|object| build_probe_failing_item(object, redact_internal))
        .collect();

    let mut payload = serde_json::Map::new();
    payload.insert("ok".into(), json!(ok));
    payload.insert("status".into(), json!(evaluated_status));
    payload.insert("fail_on".into(), json!(request.fail_on));
    payload.insert("kind".into(), json!(request.kind));
    payload.insert("window".into(), json!(request.window_label));
    payload.insert("target".into(), json!(request.target));
    payload.insert("summary".into(), json!(summary));
    payload.insert(
        "counts".into(),
        json!({
            "total": evaluated.len(),
            "healthy": healthy,
            "degraded": degraded,
            "unavailable": unavailable,
            "unknown": unknown,
        }),
    );
    payload.insert("failing".into(), json!(failing_items));
    if let Some(target_object) = targeted {
        let serialized = if redact_internal {
            Ok(serialize_external_object(&target_object.service))
        } else {
            serde_json::to_value(target_object)
        }
        .map_err(|error| GatewayError::Internal(error.to_string()))?;
        payload.insert("object".into(), serialized);
    }
    payload.insert("meta".into(), meta);

    Ok(Some((http_status, serde_json::Value::Object(payload))))
}
