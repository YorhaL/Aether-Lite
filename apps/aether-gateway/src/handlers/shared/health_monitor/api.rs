use super::policy::{overall_status, HealthPolicy, HealthRatio, HealthStatus};
use super::publication::{HealthPublication, PUBLICATION_KEY};
use crate::handlers::public::api_format_display_name;
use crate::handlers::shared::unix_ms_to_rfc3339;
use crate::{AppState, GatewayError};
use aether_data_contracts::repository::global_models::AdminGlobalModelListQuery;
use aether_data_contracts::repository::usage::{
    HealthObservationMetrics, HealthObservationObjectKind, HealthObservationQuery,
    HealthObservationSummary,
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

#[derive(Clone, Debug)]
pub(super) struct HealthRequest {
    pub kind: HealthObservationObjectKind,
    pub window_label: &'static str,
    pub from_unix_ms: u64,
    pub to_unix_ms: u64,
    pub limit: usize,
    pub offset: usize,
    pub search: Option<String>,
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
                    "kind" | "window" | "limit" | "offset" | "search"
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
    pub request_count: u64,
    pub request_success: HealthRatio,
    pub service_availability: HealthRatio,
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
    pub service_availability: HealthRatio,
    pub unknown_failure_count: u64,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct AdminHealthObject {
    #[serde(flatten)]
    pub service: PublicHealthObject,
    pub source_value: String,
    pub attempts: AdminAttemptMetrics,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct AdminAttemptMetrics {
    pub succeeded_count: u64,
    pub failed_count: u64,
    pub in_progress_count: u64,
    pub cancelled_count: u64,
    pub success: HealthRatio,
}

pub(super) fn public_projection(
    id: String,
    kind: HealthObservationObjectKind,
    name: String,
    metrics: &HealthObservationMetrics,
    policy: &HealthPolicy,
) -> PublicHealthObject {
    let classified = metrics
        .service_succeeded_count
        .saturating_add(metrics.service_failed_count);
    PublicHealthObject {
        id,
        kind,
        name,
        status: policy.status(
            metrics.service_succeeded_count,
            metrics.service_failed_count,
            metrics.unknown_failure_count,
        ),
        request_count: metrics.request_count,
        request_success: HealthRatio::new(
            metrics.succeeded_count,
            metrics
                .succeeded_count
                .saturating_add(metrics.failed_count)
                .saturating_add(metrics.cancelled_count),
        ),
        service_availability: HealthRatio::new(metrics.service_succeeded_count, classified),
        coverage: HealthCoverage {
            status: if metrics.unknown_failure_count > 0 {
                "partial"
            } else {
                "complete"
            },
            sample_status: if classified == 0 {
                "empty"
            } else if classified < policy.minimum_samples {
                "insufficient"
            } else {
                "sufficient"
            },
            classified_count: classified,
            unknown_failure_count: metrics.unknown_failure_count,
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
        timeline: Vec::new(),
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
    let response = match build_health_payload(state, &request, tail, audience, now_ms).await {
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

fn default_object_display_name(kind: HealthObservationObjectKind, value: &str) -> String {
    match kind {
        HealthObservationObjectKind::ApiFormat => api_format_display_name(value),
        HealthObservationObjectKind::Model | HealthObservationObjectKind::Provider => {
            value.to_string()
        }
    }
}

async fn load_catalog_objects(
    state: &AppState,
    kind: HealthObservationObjectKind,
) -> Result<CatalogObjects, GatewayError> {
    let mut catalog = CatalogObjects::default();
    match kind {
        HealthObservationObjectKind::ApiFormat => {
            let providers = state.list_provider_catalog_providers(true).await?;
            let ids: Vec<_> = providers
                .iter()
                .map(|provider| provider.id.clone())
                .collect();
            for endpoint in state
                .list_provider_catalog_endpoints_by_provider_ids(&ids)
                .await?
            {
                let label = api_format_display_name(&endpoint.api_format);
                catalog
                    .all_names
                    .insert(endpoint.api_format.clone(), label.clone());
                if endpoint.is_active {
                    catalog.baseline.insert(endpoint.api_format, label);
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
                    if model.is_active {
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

fn object_sort_rank(object: &AdminHealthObject) -> u8 {
    match object.service.status {
        HealthStatus::Unavailable => 0,
        HealthStatus::Degraded => 1,
        HealthStatus::Unknown
            if object.service.coverage.unknown_failure_count > 0
                || object.service.service_availability.denominator
                    > object.service.service_availability.numerator =>
        {
            2
        }
        HealthStatus::Healthy => 3,
        HealthStatus::Unknown if object.service.request_count > 0 => 4,
        HealthStatus::Unknown => 5,
    }
}

async fn build_health_payload(
    state: &AppState,
    request: &HealthRequest,
    tail: &str,
    audience: HealthAudience,
    now_ms: u64,
) -> Result<Option<(StatusCode, serde_json::Value)>, GatewayError> {
    let policy = HealthPolicy::default();
    let public = audience == HealthAudience::Public;
    let redact_internal = audience != HealthAudience::Admin;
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
    let catalog = if public {
        CatalogObjects::default()
    } else {
        load_catalog_objects(state, request.kind).await?
    };
    let observation = if public && published.is_empty() {
        HealthObservationSummary {
            data_through_unix_ms: Some(request.to_unix_ms),
            ..Default::default()
        }
    } else {
        state
            .data
            .summarize_health_observations(&HealthObservationQuery {
                from_unix_ms: request.from_unix_ms,
                to_unix_ms: request.to_unix_ms,
                object_kind: request.kind,
                object_values: public.then(|| published.keys().cloned().collect()),
                segments: 24,
            })
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?
    };
    let mut metrics_by_value = BTreeMap::new();
    let mut timeline_by_value = BTreeMap::new();
    let mut ordered_entries: Vec<(String, String)> = if public {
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
    for object in observation.objects {
        if public && !published.contains_key(&object.object_value) {
            continue;
        }
        if audience == HealthAudience::Authenticated
            && catalog.hidden_for_non_admin.contains(&object.object_value)
        {
            continue;
        }
        if !public && seen_values.insert(object.object_value.clone()) {
            let label = catalog
                .all_names
                .get(&object.object_value)
                .cloned()
                .unwrap_or_else(|| default_object_display_name(request.kind, &object.object_value));
            ordered_entries.push((object.object_value.clone(), label));
        }
        timeline_by_value.insert(object.object_value.clone(), object.timeline);
        metrics_by_value.insert(object.object_value, object.metrics);
    }
    let empty_timeline: Vec<PublicHealthBucket> = observation
        .timeline
        .iter()
        .map(|bucket| PublicHealthBucket {
            from: unix_ms_to_rfc3339(bucket.from_unix_ms).unwrap_or_default(),
            to: unix_ms_to_rfc3339(bucket.to_unix_ms).unwrap_or_default(),
            status: HealthStatus::Unknown,
            service_availability: HealthRatio::new(0, 0),
            unknown_failure_count: 0,
        })
        .collect();
    let mut objects = Vec::with_capacity(ordered_entries.len());
    for (value, name) in ordered_entries {
        let metrics = metrics_by_value.remove(&value).unwrap_or_default();
        let id = if public {
            published[&value].public_id.clone()
        } else {
            URL_SAFE_NO_PAD.encode(value.as_bytes())
        };
        let mut service = public_projection(id, request.kind, name, &metrics, &policy);
        service.timeline = match timeline_by_value.remove(&value) {
            Some(buckets) => buckets
                .into_iter()
                .map(|bucket| PublicHealthBucket {
                    from: unix_ms_to_rfc3339(bucket.from_unix_ms).unwrap_or_default(),
                    to: unix_ms_to_rfc3339(bucket.to_unix_ms).unwrap_or_default(),
                    status: policy.status(
                        bucket.metrics.service_succeeded_count,
                        bucket.metrics.service_failed_count,
                        bucket.metrics.unknown_failure_count,
                    ),
                    service_availability: HealthRatio::new(
                        bucket.metrics.service_succeeded_count,
                        bucket
                            .metrics
                            .service_succeeded_count
                            .saturating_add(bucket.metrics.service_failed_count),
                    ),
                    unknown_failure_count: bucket.metrics.unknown_failure_count,
                })
                .collect(),
            None => empty_timeline.clone(),
        };
        objects.push(AdminHealthObject {
            service,
            source_value: value,
            attempts: AdminAttemptMetrics {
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
            },
        });
    }
    if !public {
        objects.sort_by(|left, right| {
            object_sort_rank(left)
                .cmp(&object_sort_rank(right))
                .then_with(|| right.service.request_count.cmp(&left.service.request_count))
                .then_with(|| {
                    left.service
                        .name
                        .to_ascii_lowercase()
                        .cmp(&right.service.name.to_ascii_lowercase())
                })
                .then_with(|| left.source_value.cmp(&right.source_value))
        });
    }
    let status = overall_status(objects.iter().map(|object| object.service.status));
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
        json!({ "status": status, "object_count": objects.len(),
            "healthy_count": objects.iter().filter(|object| object.service.status == HealthStatus::Healthy).count(),
            "degraded_count": objects.iter().filter(|object| object.service.status == HealthStatus::Degraded).count(),
            "unavailable_count": objects.iter().filter(|object| object.service.status == HealthStatus::Unavailable).count(),
            "unknown_count": objects.iter().filter(|object| object.service.status == HealthStatus::Unknown).count(),
            "requests": public_projection(String::new(), request.kind, String::new(), &observation.overall, &policy),
        })
    } else if let Some(id) = tail.strip_prefix("objects/") {
        let Some(object) = objects.iter().find(|object| object.service.id == id) else {
            return Ok(None);
        };
        if redact_internal {
            serde_json::to_value(&object.service)
        } else {
            serde_json::to_value(object)
        }
        .map_err(|error| GatewayError::Internal(error.to_string()))?
    } else {
        let filtered: Vec<&AdminHealthObject> = objects
            .iter()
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
                    serde_json::to_value(&object.service)
                } else {
                    serde_json::to_value(object)
                }
            })
            .collect::<Result<_, _>>()
            .map_err(|error| GatewayError::Internal(error.to_string()))?;
        json!({ "items": items, "total": total, "limit": request.limit, "offset": request.offset })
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

fn format_probe_object_brief(object: &AdminHealthObject) -> String {
    let ratio = &object.service.service_availability;
    let status = health_status_label(object.service.status);
    match ratio.value {
        Some(value) => format!(
            "{} ({}, {:.1}% {}/{})",
            object.service.name,
            status,
            value * 100.0,
            ratio.numerator,
            ratio.denominator
        ),
        None => format!("{} ({}, 0/0 samples)", object.service.name, status),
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
    item.insert(
        "availability".into(),
        json!(object.service.service_availability.value),
    );
    item.insert(
        "classified_count".into(),
        json!(object.service.coverage.classified_count),
    );
    item.insert(
        "unknown_failure_count".into(),
        json!(object.service.coverage.unknown_failure_count),
    );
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
            format!("{} ok", format_probe_object_brief(object))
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
            .map(|object| format_probe_object_brief(object))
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
            serde_json::to_value(&target_object.service)
        } else {
            serde_json::to_value(target_object)
        }
        .map_err(|error| GatewayError::Internal(error.to_string()))?;
        payload.insert("object".into(), serialized);
    }
    payload.insert("meta".into(), meta);

    Ok(Some((http_status, serde_json::Value::Object(payload))))
}
