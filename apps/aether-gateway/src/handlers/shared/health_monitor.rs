//! Service health v2 (`.../health/v2/{summary,objects,objects/{id},probe}`)
//! for admins (whole installation), signed-in users (their allowed catalog)
//! and the public status page (an explicit publication allowlist).

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::AdminGlobalModelListQuery;
use aether_db::repository::usage::{
    HealthObservationBucket, HealthObservationMetrics, HealthObservationObjectKind as Kind,
    HealthObservationQuery, HealthObservationSummary,
};
use aether_db::repository::users::StoredUserAuthRecord;
use aether_scheduler_core::{
    api_format_matches_allowed_value, provider_key_circuit_payload_is_active_open_at,
};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::handlers::public::api_format_display_name;
use crate::handlers::shared::{provider_key_health_summary_at, unix_ms_to_rfc3339};
use crate::{AppState, GatewayError};

// ---- policy --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum HealthStatus {
    Healthy,
    Degraded,
    Unavailable,
    Unknown,
}

use HealthStatus::{Degraded, Healthy, Unavailable, Unknown};

impl HealthStatus {
    fn label(self) -> &'static str {
        match self {
            Healthy => "healthy",
            Degraded => "degraded",
            Unavailable => "unavailable",
            Unknown => "unknown",
        }
    }

    fn is_bad(self) -> bool {
        matches!(self, Degraded | Unavailable)
    }
}

#[derive(Clone, Debug, Serialize)]
struct HealthPolicy {
    version: &'static str,
    minimum_samples: u64,
    healthy_threshold: f64,
    degraded_threshold: f64,
}

const POLICY: HealthPolicy = HealthPolicy {
    version: "service-health-v2",
    minimum_samples: 5,
    healthy_threshold: 0.99,
    degraded_threshold: 0.95,
};

#[derive(Clone, Debug, Serialize)]
struct HealthRatio {
    numerator: u64,
    denominator: u64,
    value: Option<f64>,
}

impl HealthRatio {
    fn new(numerator: u64, denominator: u64) -> Self {
        Self {
            numerator,
            denominator,
            value: (denominator > 0).then(|| numerator as f64 / denominator as f64),
        }
    }
}

/// `(successes, failures, unknown)`: classified outcomes plus failures that
/// may or may not be the service's fault.
type Counts = (u64, u64, u64);

impl HealthPolicy {
    fn ratio_status(&self, (s, f, u): Counts) -> HealthStatus {
        let samples = s + f;
        if u > 0 {
            // Unknown failures are judged by their worst and best case.
            let total = (samples + u) as f64;
            let worst = s as f64 / total;
            let best = (s + u) as f64 / total;
            return if worst >= self.healthy_threshold {
                Healthy
            } else if best < self.degraded_threshold {
                Unavailable
            } else if worst >= self.degraded_threshold && best < self.healthy_threshold {
                Degraded
            } else {
                Unknown
            };
        }
        let ratio = s as f64 / samples as f64;
        if ratio >= self.healthy_threshold {
            Healthy
        } else if ratio >= self.degraded_threshold {
            Degraded
        } else {
            Unavailable
        }
    }

    /// Window or recent-window status: 3+ pure failures are an outage even
    /// below `minimum_samples`; otherwise tiny samples stay `Unknown`, and
    /// 1-2 isolated failures among fewer than 20 samples only degrade.
    fn status(&self, (s, f, u): Counts) -> HealthStatus {
        let samples = s + f;
        if f >= 3
            && s == 0
            && (u == 0 || (u as f64 / (samples + u) as f64) < self.degraded_threshold)
        {
            return Unavailable;
        }
        if samples < self.minimum_samples {
            return Unknown;
        }
        match self.ratio_status((s, f, u)) {
            Unavailable if samples < 20 && f < 3 => Degraded,
            status => status,
        }
    }

    /// One timeline segment, without the window's minimum sample count.
    fn bucket_status(&self, (s, f, u): Counts) -> HealthStatus {
        let samples = s + f;
        if samples == 0 {
            return Unknown;
        }
        if f == 0 && u == 0 {
            return Healthy;
        }
        if samples < self.minimum_samples {
            let best = (s + u) as f64 / (samples + u) as f64;
            return if s == 0 && f >= 2 && (u == 0 || best < self.degraded_threshold) {
                Unavailable
            } else if u > 0 && f == 0 {
                Unknown
            } else {
                Degraded
            };
        }
        match self.ratio_status((s, f, u)) {
            Unavailable if samples < 20 && f < 2 => Degraded,
            status => status,
        }
    }
}

/// Worst status among determined targets (probes); `Unknown` only when none is determined.
fn overall_status(statuses: impl Iterator<Item = HealthStatus>) -> HealthStatus {
    let mut result = Unknown;
    for status in statuses {
        match status {
            Unavailable => return Unavailable,
            Degraded => result = Degraded,
            Healthy if result == Unknown => result = Healthy,
            _ => {}
        }
    }
    result
}

/// Status page summary: idle objects are ignored and a partial outage
/// (some objects down) only degrades unless overall traffic is down too.
fn summary_status(
    statuses: impl Iterator<Item = HealthStatus>,
    traffic: HealthStatus,
) -> HealthStatus {
    let [healthy, degraded, unavailable, _] = count_statuses(statuses);
    let determined = healthy + degraded + unavailable;
    if determined == 0 {
        Unknown
    } else if unavailable + degraded == 0 {
        Healthy
    } else if unavailable == determined || (unavailable > 0 && traffic == Unavailable) {
        Unavailable
    } else {
        Degraded
    }
}

/// `[healthy, degraded, unavailable, unknown]`.
fn count_statuses(statuses: impl Iterator<Item = HealthStatus>) -> [usize; 4] {
    let mut counts = [0; 4];
    for status in statuses {
        counts[status as usize] += 1;
    }
    counts
}

// ---- publication ---------------------------------------------------------

const PUBLICATION_KEY: &str = "health_publication_v1";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HealthPublication {
    enabled: bool,
    objects: Vec<PublishedObject>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PublishedObject {
    public_id: String,
    kind: Kind,
    value: String,
    display_name: String,
}

impl HealthPublication {
    fn validate(&self) -> Result<(), &'static str> {
        if self.objects.len() > 200 {
            return Err("At most 200 public health objects may be published");
        }
        let (mut ids, mut values) = (BTreeSet::new(), BTreeSet::new());
        for object in &self.objects {
            let id_ok = (1..=80).contains(&object.public_id.len())
                && object
                    .public_id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
            if !id_ok {
                return Err(
                    "Public IDs must contain 1 to 80 letters, digits, hyphens or underscores",
                );
            }
            if object.kind == Kind::Provider {
                return Err("Internal providers cannot be published as public health objects");
            }
            if object.value.trim().is_empty()
                || object.value.len() > 256
                || object.display_name.trim().is_empty()
                || object.display_name.len() > 120
            {
                return Err("Every public object requires a bounded source value and display name");
            }
            if !ids.insert(&object.public_id) || !values.insert((object.kind as u8, &object.value))
            {
                return Err("Public IDs and health source objects must be unique");
            }
        }
        Ok(())
    }
}

fn detail(status: StatusCode, detail: &str) -> Response {
    (status, Json(json!({ "detail": detail }))).into_response()
}

async fn read_publication(state: &AppState) -> Result<HealthPublication, GatewayError> {
    let config: HealthPublication = match state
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
        .map_err(|error| GatewayError::Internal(error.into()))?;
    Ok(config)
}

/// `GET` (no body) or `PUT` the publication allowlist.
pub(crate) async fn build_publication_response(state: &AppState, body: Option<&[u8]>) -> Response {
    const UNAVAILABLE: &str = "Health publication is unavailable";
    let Some(body) = body else {
        return match read_publication(state).await {
            Ok(config) => Json(config).into_response(),
            Err(_) => detail(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE),
        };
    };
    let config: HealthPublication = match serde_json::from_slice(body) {
        Ok(config) => config,
        Err(_) => {
            return detail(
                StatusCode::BAD_REQUEST,
                "Invalid health publication configuration",
            )
        }
    };
    if let Err(error) = config.validate() {
        return detail(StatusCode::BAD_REQUEST, error);
    }
    let saved = match serde_json::to_value(&config) {
        Ok(value) => {
            state
                .upsert_system_config_json_value(
                    PUBLICATION_KEY,
                    &value,
                    Some("Public status object allowlist"),
                )
                .await
        }
        Err(error) => Err(GatewayError::Internal(error.to_string())),
    };
    match saved {
        Ok(_) => Json(config).into_response(),
        Err(_) => detail(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE),
    }
}

// ---- request -------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HealthAudience {
    Admin,
    Authenticated,
    Public,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ProbeFailOn {
    Unavailable,
    Degraded,
    NonHealthy,
}

impl ProbeFailOn {
    fn matches(self, status: HealthStatus) -> bool {
        match self {
            Self::Unavailable => status == Unavailable,
            Self::Degraded => status.is_bad(),
            Self::NonHealthy => status != Healthy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObjectFilter {
    All,
    Active,
    Unhealthy,
}

#[derive(Clone, Debug)]
struct HealthRequest {
    kind: Kind,
    window: &'static str,
    from_unix_ms: u64,
    to_unix_ms: u64,
    limit: usize,
    offset: usize,
    search: Option<String>,
    filter: ObjectFilter,
    target: Option<String>,
    fail_on: ProbeFailOn,
}

impl HealthRequest {
    /// Rejects unknown and duplicated parameters; `public` callers cannot see providers.
    fn parse(
        query: Option<&str>,
        public: bool,
        probe: bool,
        now_ms: u64,
    ) -> Result<Self, &'static str> {
        let allowed: &[&str] = match probe {
            true => &["kind", "window", "target", "fail_on"],
            false => &["kind", "window", "limit", "offset", "search", "filter"],
        };
        let mut params = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
            if !allowed.contains(&key.as_ref()) {
                return Err("Unsupported health query parameter");
            }
            if params
                .insert(key.into_owned(), value.into_owned())
                .is_some()
            {
                return Err("Duplicate health query parameter");
            }
        }
        let raw = |name: &str| params.get(name).map(String::as_str);
        // Trimmed, empty counts as absent.
        let text = |name: &str| raw(name).map(str::trim).filter(|value| !value.is_empty());
        let kind = match raw("kind").unwrap_or("api_format") {
            "api_format" => Kind::ApiFormat,
            "model" => Kind::Model,
            "provider" if !public => Kind::Provider,
            _ => return Err("Unsupported health object kind"),
        };
        let (window, hours) = match raw("window").unwrap_or("6h") {
            "1h" => ("1h", 1),
            "6h" => ("6h", 6),
            "24h" => ("24h", 24),
            "72h" => ("72h", 72),
            _ => return Err("Health window must be 1h, 6h, 24h or 72h"),
        };
        let size = |name: &str, default: usize| {
            raw(name).map_or(Ok(default), |value| {
                value.parse().map_err(|_| "Invalid pagination value")
            })
        };
        let (limit, offset) = (size("limit", 25)?, size("offset", 0)?);
        if !(1..=100).contains(&limit) || offset > 10_000 {
            return Err("Health pagination exceeds the supported range");
        }
        if text("search").is_some_and(|value| value.chars().count() > 128) {
            return Err("Health search query exceeds the supported length");
        }
        if text("target").is_some_and(|value| value.chars().count() > 256) {
            return Err("Health probe target exceeds the supported length");
        }
        Ok(Self {
            kind,
            window,
            from_unix_ms: now_ms.saturating_sub(hours * 3_600_000),
            to_unix_ms: now_ms,
            limit,
            offset,
            search: text("search").map(str::to_lowercase),
            filter: match text("filter") {
                None | Some("all") => ObjectFilter::All,
                Some("active") => ObjectFilter::Active,
                Some("unhealthy") => ObjectFilter::Unhealthy,
                Some(_) => return Err("Health filter must be all, active or unhealthy"),
            },
            target: text("target").map(str::to_owned),
            fail_on: match text("fail_on") {
                None | Some("unavailable") => ProbeFailOn::Unavailable,
                Some("degraded") => ProbeFailOn::Degraded,
                Some("non_healthy") => ProbeFailOn::NonHealthy,
                Some(_) => {
                    return Err("Health probe fail_on must be unavailable, degraded or non_healthy")
                }
            },
        })
    }
}

// ---- projection ----------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
struct Coverage {
    status: &'static str,
    sample_status: &'static str,
    classified_count: u64,
    unknown_failure_count: u64,
    excluded_count: u64,
    exclusion_policy: &'static str,
}

#[derive(Clone, Debug, Serialize)]
struct ServiceHealth {
    id: String,
    kind: Kind,
    name: String,
    status: HealthStatus,
    window_status: HealthStatus,
    status_basis: &'static str,
    metric_basis: &'static str,
    request_count: u64,
    request_success: HealthRatio,
    service_availability: HealthRatio,
    recent_availability: HealthRatio,
    coverage: Coverage,
    average_latency_ms: Option<f64>,
    latency_sample_count: u64,
    average_first_byte_ms: Option<f64>,
    first_byte_sample_count: u64,
    last_request_at: Option<String>,
    timeline: Vec<Bucket>,
}

#[derive(Clone, Debug, Serialize)]
struct Bucket {
    from: String,
    to: String,
    status: HealthStatus,
    request_count: u64,
    service_availability: HealthRatio,
    unknown_failure_count: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
struct CircuitBreakers {
    active_keys: usize,
    open_keys: usize,
    degraded_keys: usize,
    open_formats: Vec<String>,
}

/// The admin view; non-admin audiences only ever see [`external`].
#[derive(Clone, Debug, Serialize)]
struct HealthObject {
    #[serde(flatten)]
    service: ServiceHealth,
    source_value: String,
    attempts: Attempts,
    #[serde(skip_serializing_if = "Option::is_none")]
    circuit_breaker: Option<CircuitBreakers>,
}

#[derive(Clone, Debug, Serialize)]
struct Attempts {
    succeeded_count: u64,
    failed_count: u64,
    in_progress_count: u64,
    cancelled_count: u64,
    success: HealthRatio,
}

impl Attempts {
    fn of(m: &HealthObservationMetrics) -> Self {
        Self {
            succeeded_count: m.attempt_succeeded_count,
            failed_count: m.attempt_failed_count,
            in_progress_count: m.attempt_in_progress_count,
            cancelled_count: m.attempt_cancelled_count,
            success: HealthRatio::new(
                m.attempt_succeeded_count,
                m.attempt_succeeded_count + m.attempt_failed_count,
            ),
        }
    }

    fn total(&self) -> u64 {
        self.succeeded_count + self.failed_count + self.in_progress_count + self.cancelled_count
    }
}

impl HealthObject {
    fn activity(&self) -> u64 {
        self.service.request_count.max(self.attempts.total())
    }

    fn open_circuits(&self) -> bool {
        self.circuit_breaker
            .as_ref()
            .is_some_and(|cb| cb.open_keys > 0)
    }

    fn is_active(&self) -> bool {
        self.activity() > 0 || self.open_circuits()
    }

    fn is_unhealthy(&self) -> bool {
        self.service.status.is_bad() || self.service.window_status.is_bad() || self.open_circuits()
    }

    /// Worst first; idle objects last.
    fn rank(&self) -> u8 {
        let service = &self.service;
        let availability = &service.service_availability;
        match service.status {
            Unavailable => 0,
            Degraded => 1,
            Healthy if service.window_status.is_bad() => 2,
            Unknown
                if service.coverage.unknown_failure_count > 0
                    || availability.denominator > availability.numerator =>
            {
                3
            }
            Healthy => 4,
            Unknown if self.is_active() => 5,
            Unknown => 6,
        }
    }
}

/// Providers are judged by upstream attempts when there are any.
fn uses_attempts(kind: Kind, m: &HealthObservationMetrics) -> bool {
    kind == Kind::Provider && (m.attempt_succeeded_count > 0 || m.attempt_failed_count > 0)
}

fn counts(m: &HealthObservationMetrics, attempts: bool) -> Counts {
    match attempts {
        true => (m.attempt_succeeded_count, m.attempt_failed_count, 0),
        false => (
            m.service_succeeded_count,
            m.service_failed_count,
            m.unknown_failure_count,
        ),
    }
}

/// Number of trailing buckets the current status looks at (roughly 15m-3h).
fn recent_buckets(window: &str) -> usize {
    match window {
        "1h" => 6,
        "24h" => 2,
        "72h" => 1,
        _ => 4,
    }
}

/// The current status from the newest buckets, falling back to the window.
fn recent_status(
    buckets: &[Counts],
    window: &str,
    window_status: HealthStatus,
) -> (HealthStatus, &'static str, HealthRatio) {
    let tail = &buckets[buckets.len().saturating_sub(recent_buckets(window))..];
    let active = |&&(s, f, u): &&Counts| s + f + u > 0;
    // A live outage in the newest active bucket is not diluted by older ones.
    if let Some(&(s, f, u)) = tail.iter().rev().find(active) {
        if s == 0 && f >= 5 && POLICY.status((s, f, u)) == Unavailable {
            return (Unavailable, "recent", HealthRatio::new(s, s + f));
        }
    }
    let (mut s, mut f, mut u) = (0, 0, 0);
    for &(bs, bf, bu) in tail.iter().rev().skip_while(|bucket| !active(bucket)) {
        (s, f, u) = (s + bs, f + bf, u + bu);
        if s + f >= 20 {
            break;
        }
    }
    let ratio = HealthRatio::new(s, s + f);
    match POLICY.status((s, f, u)) {
        Unknown if window_status != Unknown => (window_status, "window", ratio),
        Unknown if buckets.iter().any(|bucket| active(&bucket)) => (Unknown, "window", ratio),
        Unknown => (Unknown, "idle", ratio),
        status => (status, "recent", ratio),
    }
}

fn project(
    id: String,
    kind: Kind,
    name: String,
    m: &HealthObservationMetrics,
    attempts: bool,
    buckets: &[HealthObservationBucket],
    window: &str,
) -> ServiceHealth {
    let (s, f, u) = counts(m, attempts);
    let classified = s + f;
    let window_status = POLICY.status((s, f, u));
    let raw: Vec<Counts> = buckets
        .iter()
        .map(|b| counts(&b.metrics, attempts))
        .collect();
    let timeline = buckets
        .iter()
        .zip(&raw)
        .map(|(bucket, &(bs, bf, bu))| Bucket {
            from: unix_ms_to_rfc3339(bucket.from_unix_ms).unwrap_or_default(),
            to: unix_ms_to_rfc3339(bucket.to_unix_ms).unwrap_or_default(),
            status: POLICY.bucket_status((bs, bf, bu)),
            request_count: match attempts {
                true => Attempts::of(&bucket.metrics).total(),
                false => bucket.metrics.request_count,
            },
            service_availability: HealthRatio::new(bs, bs + bf),
            unknown_failure_count: bu,
        })
        .collect();
    let (status, status_basis, recent_availability) = recent_status(&raw, window, window_status);
    let average = |sum: f64, count: u64| (count > 0).then(|| sum / count as f64);
    ServiceHealth {
        id,
        kind,
        name,
        status,
        window_status,
        status_basis,
        metric_basis: if attempts { "attempts" } else { "requests" },
        request_count: m.request_count,
        request_success: HealthRatio::new(
            m.succeeded_count,
            m.succeeded_count + m.failed_count + m.cancelled_count,
        ),
        service_availability: HealthRatio::new(s, classified),
        recent_availability,
        coverage: Coverage {
            status: if u > 0 { "partial" } else { "complete" },
            sample_status: match classified {
                0 => "empty",
                n if n < POLICY.minimum_samples => "insufficient",
                _ => "sufficient",
            },
            classified_count: classified,
            unknown_failure_count: u,
            excluded_count: m.excluded_count,
            exclusion_policy: "client_cancelled_invalid_input_identity_or_quota_policy",
        },
        average_latency_ms: average(m.latency_sum_ms, m.latency_sample_count),
        latency_sample_count: m.latency_sample_count,
        average_first_byte_ms: average(m.first_byte_sum_ms, m.first_byte_sample_count),
        first_byte_sample_count: m.first_byte_sample_count,
        last_request_at: m.last_request_at_unix_ms.and_then(unix_ms_to_rfc3339),
        timeline,
    }
}

fn external_bucket(bucket: &Bucket) -> Value {
    json!({
        "from": bucket.from,
        "to": bucket.to,
        "status": bucket.status,
        "service_availability": { "value": bucket.service_availability.value },
    })
}

/// What non-admin audiences may see: no source values, counts or attempts.
fn external(object: &ServiceHealth) -> Value {
    json!({
        "id": object.id,
        "kind": object.kind,
        "name": object.name,
        "status": object.status,
        "window_status": object.window_status,
        "status_basis": object.status_basis,
        "service_availability": { "value": object.service_availability.value },
        "recent_availability": { "value": object.recent_availability.value },
        "coverage": {
            "status": object.coverage.status,
            "sample_status": object.coverage.sample_status,
        },
        "average_latency_ms": object.average_latency_ms,
        "average_first_byte_ms": object.average_first_byte_ms,
        "timeline": object.timeline.iter().map(external_bucket).collect::<Vec<_>>(),
    })
}

fn view(object: &HealthObject, redact: bool) -> Value {
    match redact {
        true => external(&object.service),
        false => json!(object),
    }
}

// ---- catalog -------------------------------------------------------------

/// Objects known to the catalog: `baseline` is listed even when idle,
/// `names` labels anything observed (admins).
#[derive(Default)]
struct Catalog {
    baseline: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
}

/// A non-admin user's effective list policies (lower-cased where matched by name).
struct UserPolicies {
    providers: Option<BTreeSet<String>>,
    api_formats: Option<Vec<String>>,
    models: Option<BTreeSet<String>>,
}

async fn user_policies(
    state: &AppState,
    user: Option<&StoredUserAuthRecord>,
) -> Result<Option<UserPolicies>, GatewayError> {
    let Some(user) = user.filter(|user| !user.role.eq_ignore_ascii_case("admin")) else {
        return Ok(None);
    };
    let policies = state
        .data
        .resolve_user_effective_list_policies(user)
        .await
        .map_err(|error| GatewayError::Internal(error.to_string()))?;
    let lower = |values: Option<Vec<String>>| {
        values.map(|values| {
            values
                .into_iter()
                .map(|value| value.trim().to_ascii_lowercase())
                .filter(|value| !value.is_empty())
                .collect()
        })
    };
    Ok(Some(UserPolicies {
        providers: lower(policies.allowed_providers),
        api_formats: policies.allowed_api_formats,
        models: lower(policies.allowed_models),
    }))
}

async fn allowed_provider_ids(
    state: &AppState,
    allowed: Option<&BTreeSet<String>>,
) -> Result<Vec<String>, GatewayError> {
    Ok(state
        .list_provider_catalog_providers(true)
        .await?
        .into_iter()
        .filter(|provider| {
            allowed.is_none_or(|allowed| {
                allowed.contains(&provider.id.to_ascii_lowercase())
                    || allowed.contains(&provider.name.to_ascii_lowercase())
            })
        })
        .map(|provider| provider.id)
        .collect())
}

async fn load_catalog(
    state: &AppState,
    kind: Kind,
    policies: Option<&UserPolicies>,
) -> Result<Catalog, GatewayError> {
    let mut catalog = Catalog::default();
    let allowed_providers = policies.and_then(|policies| policies.providers.as_ref());
    match kind {
        Kind::ApiFormat => {
            let ids = allowed_provider_ids(state, allowed_providers).await?;
            let formats = policies.and_then(|policies| policies.api_formats.as_deref());
            if ids.is_empty() {
                return Ok(catalog);
            }
            for endpoint in state
                .list_provider_catalog_endpoints_by_provider_ids(&ids)
                .await?
            {
                let label = api_format_display_name(&endpoint.api_format);
                catalog
                    .names
                    .insert(endpoint.api_format.clone(), label.clone());
                let allowed = formats.is_none_or(|formats| {
                    formats.iter().any(|pattern| {
                        api_format_matches_allowed_value(&endpoint.api_format, pattern)
                    })
                });
                if endpoint.is_active && allowed {
                    catalog.baseline.insert(endpoint.api_format, label);
                }
            }
        }
        Kind::Provider => {
            for provider in state.list_provider_catalog_providers(false).await? {
                catalog
                    .names
                    .insert(provider.id.clone(), provider.name.clone());
                if provider.is_active {
                    catalog.baseline.insert(provider.id, provider.name);
                }
            }
        }
        Kind::Model => {
            let provider_models: Option<BTreeSet<String>> = match allowed_providers {
                None => None,
                Some(allowed) => {
                    let ids = match allowed.is_empty() {
                        true => Vec::new(),
                        false => allowed_provider_ids(state, Some(allowed)).await?,
                    };
                    Some(match ids.is_empty() {
                        true => BTreeSet::new(),
                        false => state
                            .list_active_global_model_ids_by_provider_ids(&ids)
                            .await?
                            .into_iter()
                            .map(|entry| entry.global_model_id)
                            .collect(),
                    })
                }
            };
            let models = policies.and_then(|policies| policies.models.as_ref());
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
                    let label = match model.display_name.trim() {
                        "" => model.name.clone(),
                        _ => model.display_name.clone(),
                    };
                    catalog.names.insert(model.name.clone(), label.clone());
                    if model.is_active
                        && provider_models
                            .as_ref()
                            .is_none_or(|ids| ids.contains(&model.id))
                        && models
                            .is_none_or(|names| names.contains(&model.name.to_ascii_lowercase()))
                    {
                        catalog.baseline.insert(model.name.clone(), label);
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

async fn provider_circuit_breakers(
    state: &AppState,
    provider_ids: &[String],
    now_secs: u64,
) -> Result<BTreeMap<String, CircuitBreakers>, GatewayError> {
    if provider_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut by_provider: BTreeMap<String, (CircuitBreakers, BTreeSet<String>)> = BTreeMap::new();
    for key in state
        .list_provider_catalog_key_summaries_by_provider_ids(provider_ids)
        .await?
        .iter()
        .filter(|key| key.is_active)
    {
        let (score, _, _, open, by_format) = provider_key_health_summary_at(key, now_secs);
        let (entry, formats) = by_provider.entry(key.provider_id.clone()).or_default();
        entry.active_keys += 1;
        entry.degraded_keys += usize::from(score < 0.8);
        if open {
            entry.open_keys += 1;
            formats.extend(
                by_format
                    .iter()
                    .filter(|(_, value)| {
                        provider_key_circuit_payload_is_active_open_at(value, now_secs)
                    })
                    .map(|(format, _)| format.clone()),
            );
        }
    }
    Ok(by_provider
        .into_iter()
        .map(|(id, (mut breakers, formats))| {
            breakers.open_formats = formats.into_iter().collect();
            (id, breakers)
        })
        .collect())
}

// ---- responses -----------------------------------------------------------

pub(crate) async fn build_health_v2_response(
    state: &AppState,
    path: &str,
    query: Option<&str>,
    audience: HealthAudience,
) -> Response {
    build_health_v2_response_for_user(state, path, query, audience, None).await
}

pub(crate) async fn build_health_v2_response_for_user(
    state: &AppState,
    path: &str,
    query: Option<&str>,
    audience: HealthAudience,
    user: Option<&StoredUserAuthRecord>,
) -> Response {
    let now_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    let prefix = match audience {
        HealthAudience::Public => "/api/public/health/v2/",
        HealthAudience::Authenticated => "/api/users/me/health/v2/",
        HealthAudience::Admin => "/api/admin/endpoints/health/v2/",
    };
    let tail = path.strip_prefix(prefix).unwrap_or_default();
    let probe = tail == "probe";
    let object_id = tail
        .strip_prefix("objects/")
        .filter(|id| !id.is_empty() && !id.contains('/'));
    if !matches!(tail, "summary" | "objects" | "probe") && object_id.is_none() {
        return detail(StatusCode::NOT_FOUND, "Health resource not found");
    }
    let mut response = match HealthRequest::parse(
        query,
        audience != HealthAudience::Admin,
        probe,
        now_ms,
    ) {
        Err(message) => detail(StatusCode::BAD_REQUEST, message),
        Ok(request) => {
            let built = Health {
                state,
                request: &request,
                audience,
                now_ms,
            }
            .build(tail, object_id, user)
            .await;
            match built {
                Ok(Some((status, payload))) => (status, Json(payload)).into_response(),
                Ok(None) => detail(
                    StatusCode::NOT_FOUND,
                    if probe && request.target.is_some() && audience != HealthAudience::Public {
                        "Health probe target was not found"
                    } else {
                        "Health object is not published or does not exist"
                    },
                ),
                Err(error) => {
                    tracing::warn!(error = %crate::error::redact_error_detail(&format!("{error:?}")), "health observation query failed");
                    detail(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Health observations are temporarily unavailable",
                    )
                }
            }
        }
    };
    if probe {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

struct Health<'a> {
    state: &'a AppState,
    request: &'a HealthRequest,
    audience: HealthAudience,
    now_ms: u64,
}

type Built = Result<Option<(StatusCode, Value)>, GatewayError>;

impl Health<'_> {
    /// Placeholder observation with 24 empty buckets.
    fn empty_observation(&self) -> HealthObservationSummary {
        let (from, to) = (self.request.from_unix_ms, self.request.to_unix_ms);
        let width = (to - from).div_ceil(24);
        HealthObservationSummary {
            timeline: (0..24u64)
                .map(|segment| from + segment * width)
                .filter(|&start| start < to)
                .map(|start| HealthObservationBucket {
                    from_unix_ms: start,
                    to_unix_ms: (start + width).min(to),
                    metrics: Default::default(),
                })
                .collect(),
            data_through_unix_ms: Some(to),
            ..Default::default()
        }
    }

    async fn build(
        &self,
        tail: &str,
        object_id: Option<&str>,
        user: Option<&StoredUserAuthRecord>,
    ) -> Built {
        let (state, request, audience) = (self.state, self.request, self.audience);
        let public = audience == HealthAudience::Public;
        let authenticated = audience == HealthAudience::Authenticated;
        let redact = audience != HealthAudience::Admin;
        let publication = match public {
            true => read_publication(state).await?,
            false => HealthPublication::default(),
        };
        if public && !publication.enabled {
            return Ok(None);
        }
        let published: Vec<&PublishedObject> = publication
            .objects
            .iter()
            .filter(|object| object.kind == request.kind)
            .collect();
        let catalog = match (public, authenticated) {
            (true, _) => Catalog::default(),
            (false, true) => {
                let policies = user_policies(state, user).await?;
                load_catalog(state, request.kind, policies.as_ref()).await?
            }
            (false, false) => load_catalog(state, request.kind, None).await?,
        };

        // Listed objects as (source value, display name), in listing order.
        let mut entries: Vec<(String, String)> = match public {
            true => published
                .iter()
                .map(|object| (object.value.clone(), object.display_name.clone()))
                .collect(),
            false => catalog.baseline.clone().into_iter().collect(),
        };
        // Non-admins only ever see (and query) their allowlist; single-object
        // lookups query just that object.
        let mut values = (public || authenticated).then(|| {
            entries
                .iter()
                .map(|(value, _)| value.clone())
                .collect::<Vec<_>>()
        });
        if let Some(id) = object_id {
            let target = match public {
                true => published
                    .iter()
                    .find(|object| object.public_id == id)
                    .map(|object| object.value.clone()),
                false => URL_SAFE_NO_PAD
                    .decode(id)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .filter(|value| !authenticated || catalog.baseline.contains_key(value)),
            };
            let Some(target) = target else {
                return Ok(None);
            };
            entries.retain(|(value, _)| *value == target);
            values = Some(vec![target]);
        }
        let observation = match values {
            Some(ref values) if values.is_empty() => self.empty_observation(),
            values => state
                .data
                .summarize_health_observations(&HealthObservationQuery {
                    from_unix_ms: request.from_unix_ms,
                    to_unix_ms: request.to_unix_ms,
                    object_kind: request.kind,
                    object_values: values,
                    segments: 24,
                })
                .await
                .map_err(|error| GatewayError::Internal(error.to_string()))?,
        };

        let mut observed = BTreeMap::new();
        let listed: BTreeSet<String> = entries.iter().map(|(value, _)| value.clone()).collect();
        for object in &observation.objects {
            let value = &object.object_value;
            if !listed.contains(value) {
                // Admins also see observed objects missing from the catalog.
                if redact {
                    continue;
                }
                let name =
                    catalog
                        .names
                        .get(value)
                        .cloned()
                        .unwrap_or_else(|| match request.kind {
                            Kind::ApiFormat => api_format_display_name(value),
                            _ => value.clone(),
                        });
                entries.push((value.clone(), name));
            }
            observed.insert(value.clone(), (&object.metrics, object.timeline.as_slice()));
        }

        let breakers = match (redact, request.kind) {
            (false, Kind::Provider) => {
                let ids: Vec<String> = entries.iter().map(|(value, _)| value.clone()).collect();
                Some(provider_circuit_breakers(state, &ids, self.now_ms / 1000).await?)
            }
            _ => None,
        };
        let idle: Vec<HealthObservationBucket> = observation
            .timeline
            .iter()
            .map(|bucket| HealthObservationBucket {
                metrics: Default::default(),
                ..bucket.clone()
            })
            .collect();
        let no_metrics = HealthObservationMetrics::default();
        let mut objects: Vec<HealthObject> = entries
            .into_iter()
            .map(|(value, name)| {
                let (metrics, timeline) = observed
                    .get(&value)
                    .copied()
                    .unwrap_or((&no_metrics, idle.as_slice()));
                let id = match public {
                    true => published
                        .iter()
                        .find(|object| object.value == value)
                        .map(|object| object.public_id.clone())
                        .unwrap_or_default(),
                    false => URL_SAFE_NO_PAD.encode(value.as_bytes()),
                };
                let attempts = uses_attempts(request.kind, metrics);
                let mut service = project(
                    id,
                    request.kind,
                    name,
                    metrics,
                    attempts,
                    timeline,
                    request.window,
                );
                let circuit_breaker = breakers.as_ref().map(|breakers| {
                    let cb = breakers.get(&value).cloned().unwrap_or_default();
                    if cb.active_keys > 0 && cb.open_keys == cb.active_keys {
                        (service.status, service.status_basis) = (Unavailable, "circuit_breaker");
                    } else if cb.open_keys > 0 && matches!(service.status, Healthy | Unknown) {
                        (service.status, service.status_basis) = (Degraded, "circuit_breaker");
                    }
                    cb
                });
                HealthObject {
                    service,
                    source_value: value,
                    attempts: Attempts::of(metrics),
                    circuit_breaker,
                }
            })
            .collect();
        if !public {
            let name = |object: &HealthObject| object.service.name.to_ascii_lowercase();
            objects.sort_by(|left, right| {
                left.rank()
                    .cmp(&right.rank())
                    .then_with(|| right.activity().cmp(&left.activity()))
                    .then_with(|| name(left).cmp(&name(right)))
                    .then_with(|| left.source_value.cmp(&right.source_value))
            });
        }

        let through = observation.data_through_unix_ms;
        let meta = json!({
            "schema_version": 2,
            "metric_version": POLICY.version,
            "scope": {
                "kind": match audience {
                    HealthAudience::Public => "published",
                    HealthAudience::Authenticated => "authenticated",
                    HealthAudience::Admin => "installation",
                },
                "object_kind": request.kind,
            },
            "range": {
                "from": unix_ms_to_rfc3339(request.from_unix_ms),
                "to": unix_ms_to_rfc3339(request.to_unix_ms),
                "timezone": "UTC",
                "time_basis": "request_started_at",
            },
            "generated_at": unix_ms_to_rfc3339(self.now_ms),
            "data_through": through.and_then(unix_ms_to_rfc3339),
            "freshness": match through {
                Some(time) if self.now_ms.saturating_sub(time) > 120_000 => "stale",
                Some(_) => "current",
                None => "unknown",
            },
            "policy": POLICY,
        });
        if tail == "probe" {
            return Ok(self.probe(&objects, meta));
        }
        let data = if tail == "summary" {
            self.summary(&objects, &observation)
        } else if let Some(id) = object_id {
            match objects.iter().find(|object| object.service.id == id) {
                Some(object) => view(object, redact),
                None => return Ok(None),
            }
        } else {
            let filtered: Vec<&HealthObject> = objects
                .iter()
                .filter(|object| match request.filter {
                    ObjectFilter::All => true,
                    ObjectFilter::Active => object.is_active(),
                    ObjectFilter::Unhealthy => object.is_unhealthy(),
                })
                .filter(|object| {
                    let Some(needle) = request.search.as_deref() else {
                        return true;
                    };
                    let key = match redact {
                        true => &object.service.id,
                        false => &object.source_value,
                    };
                    object.service.name.to_lowercase().contains(needle)
                        || key.to_lowercase().contains(needle)
                })
                .collect();
            json!({
                "items": filtered
                    .iter()
                    .skip(request.offset)
                    .take(request.limit)
                    .map(|object| view(object, redact))
                    .collect::<Vec<_>>(),
                "total": filtered.len(),
                "limit": request.limit,
                "offset": request.offset,
                "summary": self.summary(&objects, &observation),
            })
        };
        Ok(Some((
            StatusCode::OK,
            json!({ "meta": meta, "data": data }),
        )))
    }

    fn summary(&self, objects: &[HealthObject], observation: &HealthObservationSummary) -> Value {
        let request = self.request;
        let attempts = uses_attempts(request.kind, &observation.overall);
        let overall = project(
            String::new(),
            request.kind,
            String::new(),
            &observation.overall,
            attempts,
            &observation.timeline,
            request.window,
        );
        let statuses = || objects.iter().map(|object| object.service.status);
        let [healthy, degraded, unavailable, unknown] = count_statuses(statuses());
        let active = objects.iter().filter(|object| object.is_active()).count();
        let mut summary = json!({
            "status": summary_status(statuses(), overall.status),
            "object_count": objects.len(),
            "active_object_count": active,
            "idle_object_count": objects.len() - active,
            "healthy_count": healthy,
            "degraded_count": degraded,
            "unavailable_count": unavailable,
            "unknown_count": unknown,
        });
        if self.audience != HealthAudience::Admin {
            summary["timeline"] = overall.timeline.iter().map(external_bucket).collect();
            summary["requests"] = external(&overall);
        } else {
            summary["timeline"] = json!(overall.timeline);
            summary["requests"] = json!(overall);
            summary["attempts"] = json!(Attempts::of(&observation.overall));
            summary["open_circuit_provider_count"] = json!(objects
                .iter()
                .filter(|object| object.open_circuits())
                .count());
        }
        summary
    }

    /// Alerting probe: `503` when the evaluated objects fail `fail_on`.
    fn probe(&self, objects: &[HealthObject], meta: Value) -> Option<(StatusCode, Value)> {
        let (request, redact) = (self.request, self.audience != HealthAudience::Admin);
        let target = match request.target.as_deref() {
            Some(target) => Some(find_probe_target(objects, target, redact)?),
            None => None,
        };
        let evaluated: Vec<&HealthObject> = match target {
            Some(object) => vec![object],
            None => objects.iter().collect(),
        };
        let statuses = || evaluated.iter().map(|object| object.service.status);
        let status = overall_status(statuses());
        let [healthy, degraded, unavailable, unknown] = count_statuses(statuses());
        let failing: Vec<&HealthObject> = evaluated
            .iter()
            .copied()
            .filter(|object| request.fail_on.matches(object.service.status))
            .collect();
        let ok = failing.is_empty() && !request.fail_on.matches(status);
        let kind = |count: usize| match (request.kind, count == 1) {
            (Kind::ApiFormat, true) => "api_format",
            (Kind::ApiFormat, false) => "api_formats",
            (Kind::Model, true) => "model",
            (Kind::Model, false) => "models",
            (Kind::Provider, true) => "provider",
            (Kind::Provider, false) => "providers",
        };
        let brief = |object: &HealthObject| {
            let (service, ratio) = (&object.service, &object.service.service_availability);
            let (name, label) = (&service.name, service.status.label());
            match (ratio.value, redact) {
                (Some(value), true) => format!("{name} ({label}, {:.1}%)", value * 100.0),
                (Some(value), false) => format!(
                    "{name} ({label}, {:.1}% {}/{})",
                    value * 100.0,
                    ratio.numerator,
                    ratio.denominator
                ),
                (None, true) => format!("{name} ({label}, no samples)"),
                (None, false) => format!("{name} ({label}, 0/0 samples)"),
            }
        };
        let summary = match (ok, target) {
            (true, Some(object)) => format!("{} ok", brief(object)),
            (true, None) => format!(
                "all {} {} ok (healthy={healthy}, degraded={degraded}, unavailable={unavailable}, unknown={unknown})",
                evaluated.len(),
                kind(evaluated.len()),
            ),
            (false, _) if failing.is_empty() => {
                format!("no {} available (status={})", kind(0), status.label())
            }
            (false, _) => {
                const MAX_LISTED: usize = 5;
                let mut preview: Vec<String> = failing
                    .iter()
                    .take(MAX_LISTED)
                    .map(|object| brief(object))
                    .collect();
                if failing.len() > MAX_LISTED {
                    preview.push(format!("+{} more", failing.len() - MAX_LISTED));
                }
                let count = failing.len();
                format!("{count} {} failing: {}", kind(count), preview.join(", "))
            }
        };
        let failing: Vec<Value> = failing
            .iter()
            .map(|object| {
                let service = &object.service;
                let mut item = json!({
                    "id": service.id,
                    "name": service.name,
                    "status": service.status,
                    "window_status": service.window_status,
                    "availability": service.service_availability.value,
                });
                if !redact {
                    item["source_value"] = json!(object.source_value);
                    item["classified_count"] = json!(service.coverage.classified_count);
                    item["unknown_failure_count"] = json!(service.coverage.unknown_failure_count);
                }
                item
            })
            .collect();
        let mut payload = json!({
            "ok": ok,
            "status": status,
            "fail_on": request.fail_on,
            "kind": request.kind,
            "window": request.window,
            "target": request.target,
            "summary": summary,
            "counts": {
                "total": evaluated.len(),
                "healthy": healthy,
                "degraded": degraded,
                "unavailable": unavailable,
                "unknown": unknown,
            },
            "failing": failing,
        });
        if let Some(object) = target {
            payload["object"] = view(object, redact);
        }
        payload["meta"] = meta;
        let code = match ok {
            true => StatusCode::OK,
            false => StatusCode::SERVICE_UNAVAILABLE,
        };
        Some((code, payload))
    }
}

/// By id, then (admins) source value, then case-insensitive name / source value.
fn find_probe_target<'a>(
    objects: &'a [HealthObject],
    target: &str,
    redact: bool,
) -> Option<&'a HealthObject> {
    let lower = target.to_lowercase();
    let find = |matches: &dyn Fn(&HealthObject) -> bool| objects.iter().find(|o| matches(o));
    find(&|object| object.service.id == target)
        .or_else(|| find(&|object| !redact && object.source_value == target))
        .or_else(|| find(&|object| object.service.name.to_lowercase() == lower))
        .or_else(|| find(&|object| !redact && object.source_value.to_lowercase() == lower))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_statuses() {
        let window = [
            ((0, 0, 0), Unknown),
            ((4, 0, 0), Unknown),
            ((5, 0, 0), Healthy),
            ((0, 3, 0), Unavailable),
            ((5, 1, 0), Degraded),
            ((7, 3, 0), Unavailable),
            ((100, 0, 1), Healthy),
            ((99, 0, 2), Unknown),
            ((97, 2, 1), Degraded),
            ((0, 100, 1), Unavailable),
            ((99, 1, 0), Healthy),
            ((96, 4, 0), Degraded),
            ((90, 10, 0), Unavailable),
        ];
        for (counts, want) in window {
            assert_eq!(POLICY.status(counts), want, "window {counts:?}");
        }
        let bucket = [
            ((0, 0, 0), Unknown),
            ((1, 0, 0), Healthy),
            ((0, 1, 0), Degraded),
            ((0, 2, 0), Unavailable),
            ((0, 15, 0), Unavailable),
            ((8, 1, 0), Degraded),
            ((7, 2, 0), Unavailable),
            ((1, 0, 1), Unknown),
        ];
        for (counts, want) in bucket {
            assert_eq!(POLICY.bucket_status(counts), want, "bucket {counts:?}");
        }
        assert_eq!(HealthRatio::new(0, 0).value, None);
        // statuses -> (probe status, summary with healthy traffic, summary with an outage)
        let overall = [
            (vec![Healthy, Unknown], Healthy, Healthy, Healthy),
            (vec![Unknown, Unknown], Unknown, Unknown, Unknown),
            (
                vec![Healthy, Unavailable],
                Unavailable,
                Degraded,
                Unavailable,
            ),
            (
                vec![Unavailable, Unknown],
                Unavailable,
                Unavailable,
                Unavailable,
            ),
        ];
        for (statuses, probe, calm, outage) in overall {
            assert_eq!(overall_status(statuses.iter().copied()), probe);
            assert_eq!(summary_status(statuses.iter().copied(), Healthy), calm);
            assert_eq!(
                summary_status(statuses.iter().copied(), Unavailable),
                outage
            );
        }
    }

    #[test]
    fn query_validation() {
        let parse = |query: &str, public: bool, probe: bool| {
            HealthRequest::parse(Some(query), public, probe, 30_000_000)
        };
        let long_search = format!("search={}", "a".repeat(129));
        for (query, public, probe) in [
            ("provider_id=secret", true, false),
            ("kind=provider", true, false),
            ("window=6h&window=24h", false, false),
            ("limit=101", false, false),
            (long_search.as_str(), false, false),
            ("filter=bogus", true, false),
            ("filter=active", false, true),
            ("fail_on=sometimes", false, true),
        ] {
            assert!(parse(query, public, probe).is_err(), "{query}");
        }
        let query = parse(
            "kind=model&window=1h&limit=50&offset=25&search=%20GPT-5%20",
            true,
            false,
        )
        .unwrap();
        assert_eq!(
            (query.from_unix_ms, query.to_unix_ms),
            (26_400_000, 30_000_000)
        );
        assert_eq!((query.offset, query.search.as_deref()), (25, Some("gpt-5")));
        let blank = parse("search=%20%20&filter=active", true, false).unwrap();
        assert_eq!((blank.search, blank.filter), (None, ObjectFilter::Active));
    }

    #[test]
    fn publication_rejects_providers_duplicates_and_unknown_fields() {
        let config: HealthPublication = serde_json::from_value(json!({"enabled": true, "objects": [
            {"public_id": "chat", "kind": "api_format", "value": "openai:chat", "display_name": "Chat"}
        ]}))
        .unwrap();
        assert!(config.validate().is_ok());
        let mut duplicated = config.clone();
        duplicated.objects.push(duplicated.objects[0].clone());
        assert!(duplicated.validate().is_err());
        let mut provider = config;
        provider.objects[0].kind = Kind::Provider;
        assert!(provider.validate().is_err());
        assert!(serde_json::from_value::<HealthPublication>(
            json!({"enabled": true, "objects": [], "publish_all": true})
        )
        .is_err());
    }

    #[test]
    fn external_view_hides_sources_counts_and_attempts() {
        let metrics = HealthObservationMetrics {
            request_count: 105,
            succeeded_count: 100,
            failed_count: 4,
            cancelled_count: 1,
            service_succeeded_count: 100,
            service_failed_count: 2,
            excluded_count: 2,
            unknown_failure_count: 1,
            first_byte_sum_ms: 10_500.0,
            first_byte_sample_count: 105,
            attempt_failed_count: 3,
            ..Default::default()
        };
        let service = project(
            "chat".into(),
            Kind::ApiFormat,
            "Chat".into(),
            &metrics,
            false,
            &[],
            "6h",
        );
        assert_eq!(service.request_success.denominator, 105);
        assert_eq!(service.service_availability.denominator, 102);
        assert_eq!(service.average_first_byte_ms, Some(100.0));
        let object = HealthObject {
            service,
            source_value: "internal-provider-id".into(),
            attempts: Attempts::of(&metrics),
            circuit_breaker: None,
        };
        let public = view(&object, true);
        assert!(!public.to_string().contains("internal-provider-id"));
        assert!(public.get("attempts").is_none());
        assert!(public["service_availability"].get("numerator").is_none());
        assert_eq!(view(&object, false)["attempts"]["failed_count"], 3);
    }
}
