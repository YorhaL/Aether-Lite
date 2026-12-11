use crate::contracts::repository::usage::{
    canonical_usage_body_ref_for, read_decompressed_usage_json, StoredUsageBodyPayload,
};
use crate::contracts::repository::usage::{
    parse_usage_body_ref, usage_body_ref, ApiKeyLastUsedDelta, ManagementTokenCounterDelta,
    StoredUsageAuditAggregation, StoredUsageAuditSummary, StoredUsageBreakdownSummaryRow,
    StoredUsageCacheAffinityHitSummary, StoredUsageCacheAffinityIntervalRow,
    StoredUsageCacheHitSummary, StoredUsageCostSavingsSummary, StoredUsageDailyActualCostRollup,
    StoredUsageDashboardDailyBreakdownRow, StoredUsageDashboardProviderCount,
    StoredUsageDashboardStatsSummary, StoredUsageDashboardSummary, StoredUsageErrorDistributionRow,
    StoredUsageLeaderboardSummary, StoredUsagePerformancePercentilesRow,
    StoredUsageProviderPerformance, StoredUsageProviderPerformanceProviderRow,
    StoredUsageProviderPerformanceSummary, StoredUsageProviderPerformanceTimelineRow,
    StoredUsageSettledCostSummary, StoredUsageTimeSeriesBucket, StoredUsageUserTotals,
    UsageAuditAggregationGroupBy, UsageAuditAggregationQuery, UsageAuditKeywordSearchQuery,
    UsageAuditSummaryQuery, UsageBodyCaptureState, UsageBodyField, UsageBreakdownGroupBy,
    UsageBreakdownSummaryQuery, UsageCacheAffinityHitSummaryQuery,
    UsageCacheAffinityIntervalGroupBy, UsageCacheAffinityIntervalQuery, UsageCacheHitSummaryQuery,
    UsageCleanupExecutionMode, UsageCleanupTargets, UsageCleanupWindow,
    UsageCostSavingsSummaryQuery, UsageDailyActualCostRollupQuery,
    UsageDashboardDailyBreakdownQuery, UsageDashboardProviderCountsQuery,
    UsageDashboardSummaryQuery, UsageErrorDistributionQuery, UsageLeaderboardGroupBy,
    UsageLeaderboardQuery, UsageMonitoringErrorCountQuery, UsageMonitoringErrorListQuery,
    UsagePerformancePercentilesQuery, UsageProviderPerformanceQuery, UsageSettledCostSummaryQuery,
    UsageTimeSeriesGranularity, UsageTimeSeriesQuery,
};
use chrono::{DateTime, Utc};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use futures_util::future::{try_join, BoxFuture};
use futures_util::TryStreamExt;
use serde_json::Map;
use serde_json::Value;
use sqlx::{
    postgres::{PgArguments, PgRow},
    query::Query,
    PgPool, Postgres, QueryBuilder, Row,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufWriter, Write};
use uuid::Uuid;

use crate::contracts::repository::usage::{
    api_key_usage_contribution, model_usage_contribution, preserve_usage_routing_group_snapshot,
    provider_api_key_usage_contribution, sanitize_usage_capture_controls_for_persistence,
    sanitize_usage_for_persistence, sanitize_usage_request_metadata,
    usage_can_recover_terminal_failure, usage_error_category_for_status_code,
    usage_lifecycle_update_allowed, ApiKeyUsageDelta, ModelUsageDelta, PendingUsageCleanupSummary,
    ProviderApiKeyUsageContribution, ProviderApiKeyUsageDelta, StoredRequestUsageAudit,
    StoredUsageDailySummary, UpsertUsageRecord, UsageAuditListQuery, UsageCounterFlushSummary,
    UsageCounterHealthSnapshot, UsageCounterPendingHealthSnapshot, UsageDailyHeatmapQuery,
    BILLING_MULTIPLIER_SNAPSHOT_METADATA_KEY, PROVIDER_CACHE_TTL_MINUTES_METADATA_KEY,
    PROVIDER_REASONING_EFFORT_METADATA_KEY, PROVIDER_SERVICE_TIER_METADATA_KEY,
    REQUESTED_REASONING_EFFORT_METADATA_KEY, ROUTING_GROUP_BILLING_MULTIPLIER_METADATA_KEY,
    ROUTING_GROUP_ID_METADATA_KEY, ROUTING_GROUP_NAME_METADATA_KEY,
};
use crate::contracts::DataLayerError;
use crate::postgres::{
    error::{postgres_error, SqlxResultExt},
    PostgresTransactionRunner,
};

mod analytics;
#[cfg(test)]
mod analytics_tests;
mod attribution;
pub mod cleanup;
mod dashboard;
mod dashboard_charts;
mod dashboard_history;
#[cfg(test)]
mod dashboard_history_tests;
mod dashboard_retention;
mod dashboard_summary;
#[cfg(test)]
mod dashboard_summary_tests;
mod health;
mod overview_buckets;
mod preparation;
mod projection_reader;

use preparation::prepare_usage_in_background;

// Legacy inline body columns on public.usage are deprecated. Keep the threshold at zero so
// newly captured bodies always spill to usage_body_blobs and resolve through usage_http_audits.
const MAX_INLINE_USAGE_BODY_BYTES: usize = 0;
const MAX_SUPPORTED_UNIX_SECS: u64 = 253_402_300_799;
const FIND_USAGE_BODY_BLOB_BY_REF_SQL: &str = r#"SELECT CASE WHEN octet_length(payload_gzip) <= $4 THEN payload_gzip END AS payload_gzip FROM usage_body_blobs WHERE body_ref = $1 AND request_id = $2 AND body_field = $3 LIMIT 1"#;
const DELETE_USAGE_BODY_BLOB_SQL: &str = include_str!("queries/delete_usage_body_blob_sql.sql");
static USAGE_BODY_DECODE_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

struct UsageAnalyticsDrilldown<'a> {
    provider_id: Option<&'a str>,
    api_key_id: Option<&'a str>,
    request_id: Option<&'a str>,
    attribution_kind: Option<&'a str>,
    actor_user_id: Option<&'a str>,
    endpoint_kind: Option<&'a str>,
    request_type: Option<&'a str>,
    slow_threshold_ms: Option<u64>,
    has_format_conversion: Option<bool>,
}

fn pg_u64(row: &PgRow, col: &str) -> Result<u64, DataLayerError> {
    Ok(row.try_get::<i64, _>(col).map_postgres_err()?.max(0) as u64)
}

fn pg_opt_u64(row: &PgRow, col: &str) -> Result<Option<u64>, DataLayerError> {
    Ok(row
        .try_get::<Option<i64>, _>(col)
        .map_postgres_err()?
        .map(|value| value.max(0) as u64))
}

fn pg_f64(row: &PgRow, col: &str) -> Result<f64, DataLayerError> {
    row.try_get::<f64, _>(col).map_postgres_err()
}

fn pg_opt_f64(row: &PgRow, col: &str) -> Result<Option<f64>, DataLayerError> {
    row.try_get::<Option<f64>, _>(col).map_postgres_err()
}

fn pg_str(row: &PgRow, col: &str) -> Result<String, DataLayerError> {
    row.try_get::<String, _>(col).map_postgres_err()
}

fn pg_opt_str(row: &PgRow, col: &str) -> Result<Option<String>, DataLayerError> {
    row.try_get::<Option<String>, _>(col).map_postgres_err()
}

fn push_usage_where_ts_gte(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    unix_secs: u64,
) {
    push_postgres_usage_where(builder, has_where);
    builder
        .push("\"usage\".created_at >= TO_TIMESTAMP(")
        .push_bind(unix_secs as f64)
        .push("::double precision)");
}

fn push_usage_where_ts_lt(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    unix_secs: u64,
) {
    push_postgres_usage_where(builder, has_where);
    builder
        .push("\"usage\".created_at < TO_TIMESTAMP(")
        .push_bind(unix_secs as f64)
        .push("::double precision)");
}

fn push_usage_where_ts_range(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    from_unix_secs: u64,
    until_unix_secs: u64,
) {
    push_usage_where_ts_gte(builder, has_where, from_unix_secs);
    push_usage_where_ts_lt(builder, has_where, until_unix_secs);
}

fn push_usage_where_opt_eq(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    column: &str,
    value: Option<&str>,
) {
    if let Some(value) = value {
        push_postgres_usage_where(builder, has_where);
        builder
            .push(column)
            .push(" = ")
            .push_bind(value.to_string());
    }
}

fn push_usage_time_bucket_expr(
    builder: &mut QueryBuilder<'_, Postgres>,
    column: &str,
    granularity: UsageTimeSeriesGranularity,
    tz_offset_minutes: i32,
    alias: &str,
) {
    let (unit, fmt) = match granularity {
        UsageTimeSeriesGranularity::Day => ("day", "'YYYY-MM-DD'"),
        UsageTimeSeriesGranularity::Hour => ("hour", "'YYYY-MM-DD\"T\"HH24:00:00+00:00'"),
    };
    builder
        .push("TO_CHAR(date_trunc('")
        .push(unit)
        .push("', ")
        .push(column)
        .push(" + (")
        .push_bind(tz_offset_minutes)
        .push("::integer * INTERVAL '1 minute')), ")
        .push(fmt)
        .push(") AS ")
        .push(alias);
}

fn push_usage_analytics_drilldown(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    filters: UsageAnalyticsDrilldown<'_>,
) {
    for (column, value) in [
        ("\"usage\".provider_id", filters.provider_id),
        ("\"usage\".api_key_id", filters.api_key_id),
        ("\"usage\".request_id", filters.request_id),
        ("\"usage\".endpoint_kind", filters.endpoint_kind),
        ("\"usage\".request_type", filters.request_type),
    ] {
        push_usage_where_opt_eq(builder, has_where, column, value);
    }
    for (column, value) in [
        ("attribution_kind", filters.attribution_kind),
        ("actor_user_id", filters.actor_user_id),
    ] {
        if let Some(value) = value {
            push_postgres_usage_where(builder, has_where);
            builder
                .push("EXISTS(SELECT 1 FROM usage_analytics_facts_v1 f WHERE f.request_id=\"usage\".request_id AND f.")
                .push(column)
                .push(" = ")
                .push_bind(value.to_string())
                .push(")");
        }
    }
    if let Some(value) = filters.slow_threshold_ms {
        push_postgres_usage_where(builder, has_where);
        builder
            .push("\"usage\".response_time_ms >= ")
            .push_bind(i64::try_from(value).unwrap_or(i64::MAX));
    }
    if let Some(value) = filters.has_format_conversion {
        push_postgres_usage_where(builder, has_where);
        builder
            .push("\"usage\".has_format_conversion = ")
            .push_bind(value);
    }
}

async fn decode_usage_body_in_background(
    decode: impl FnOnce() -> Result<Option<Value>, DataLayerError> + Send + 'static,
) -> Result<Option<Value>, DataLayerError> {
    let permit = USAGE_BODY_DECODE_SLOTS.acquire().await.map_err(|error| {
        DataLayerError::UnexpectedValue(format!("usage body decoder unavailable: {error}"))
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        decode()
    })
    .await
    .map_err(|error| {
        DataLayerError::UnexpectedValue(format!("usage body decoder failed: {error}"))
    })?
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct AggregateRangeSplit {
    raw_leading: Option<(DateTime<Utc>, DateTime<Utc>)>,
    aggregate: Option<(DateTime<Utc>, DateTime<Utc>)>,
    raw_trailing: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

fn dashboard_non_empty_utc_range(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    (start_utc < end_utc).then_some((start_utc, end_utc))
}

fn dashboard_unix_secs_to_utc(unix_secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(unix_secs.min(MAX_SUPPORTED_UNIX_SECS) as i64, 0)
        .expect("clamped unix timestamp should be valid")
}

fn dashboard_utc_to_unix_secs(value: DateTime<Utc>) -> u64 {
    value.timestamp().max(0) as u64
}

fn push_postgres_usage_excluded_status_codes(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    status_codes: &[u16],
) {
    if status_codes.is_empty() {
        return;
    }
    builder.push(if *has_where { " AND " } else { " WHERE " });
    *has_where = true;
    builder.push("(\"usage\".status_code IS NULL OR \"usage\".status_code NOT IN (");
    let mut separated = builder.separated(", ");
    for status_code in status_codes {
        separated.push_bind(i32::from(*status_code));
    }
    separated.push_unseparated("))");
}

fn dashboard_utc_midnight(value: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::<Utc>::from_naive_utc_and_offset(
        value
            .date_naive()
            .and_hms_opt(0, 0, 0)
            .expect("midnight should be valid"),
        Utc,
    )
}

fn dashboard_next_utc_midnight(value: DateTime<Utc>) -> DateTime<Utc> {
    let midnight = dashboard_utc_midnight(value);
    if value == midnight {
        midnight
    } else {
        midnight + chrono::Duration::days(1)
    }
}

fn dashboard_utc_hour(value: DateTime<Utc>) -> DateTime<Utc> {
    let hour_unix_secs = value.timestamp().div_euclid(3600) * 3600;
    DateTime::<Utc>::from_timestamp(hour_unix_secs, 0).expect("hour-aligned timestamp is valid")
}

fn dashboard_next_utc_hour(value: DateTime<Utc>) -> DateTime<Utc> {
    let hour_utc = dashboard_utc_hour(value);
    if value == hour_utc {
        hour_utc
    } else {
        hour_utc + chrono::Duration::hours(1)
    }
}

fn split_aggregate_range(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    cutoff_utc: DateTime<Utc>,
    next_boundary: fn(DateTime<Utc>) -> DateTime<Utc>,
    floor_boundary: fn(DateTime<Utc>) -> DateTime<Utc>,
) -> AggregateRangeSplit {
    if start_utc >= end_utc {
        return AggregateRangeSplit::default();
    }

    let aggregate_start = next_boundary(start_utc);
    let aggregate_end = floor_boundary(end_utc).min(cutoff_utc);

    if aggregate_start < aggregate_end {
        let leading_end = aggregate_start.min(end_utc);
        AggregateRangeSplit {
            raw_leading: dashboard_non_empty_utc_range(start_utc, leading_end),
            aggregate: dashboard_non_empty_utc_range(aggregate_start, aggregate_end),
            raw_trailing: dashboard_non_empty_utc_range(aggregate_end, end_utc),
        }
    } else {
        AggregateRangeSplit {
            raw_leading: dashboard_non_empty_utc_range(start_utc, end_utc),
            aggregate: None,
            raw_trailing: None,
        }
    }
}

fn split_dashboard_daily_aggregate_range(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    cutoff_utc: DateTime<Utc>,
) -> AggregateRangeSplit {
    split_aggregate_range(
        start_utc,
        end_utc,
        cutoff_utc,
        dashboard_next_utc_midnight,
        dashboard_utc_midnight,
    )
}

fn split_dashboard_hourly_aggregate_range(
    start_utc: DateTime<Utc>,
    end_utc: DateTime<Utc>,
    cutoff_utc: DateTime<Utc>,
) -> AggregateRangeSplit {
    split_aggregate_range(
        start_utc,
        end_utc,
        cutoff_utc,
        dashboard_next_utc_hour,
        dashboard_utc_hour,
    )
}

async fn merge_split_range<Acc, Part, FRaw, FutRaw, FAgg, FutAgg>(
    split: AggregateRangeSplit,
    mut acc: Acc,
    mut absorb: impl FnMut(&mut Acc, Part),
    mut fetch_raw: FRaw,
    fetch_agg: FAgg,
) -> Result<Acc, DataLayerError>
where
    FRaw: FnMut(DateTime<Utc>, DateTime<Utc>) -> FutRaw,
    FutRaw: std::future::Future<Output = Result<Part, DataLayerError>>,
    FAgg: FnOnce(DateTime<Utc>, DateTime<Utc>) -> FutAgg,
    FutAgg: std::future::Future<Output = Result<Part, DataLayerError>>,
{
    if let Some((start, end)) = split.raw_leading {
        absorb(&mut acc, fetch_raw(start, end).await?);
    }
    if let Some((start, end)) = split.aggregate {
        absorb(&mut acc, fetch_agg(start, end).await?);
    }
    if let Some((start, end)) = split.raw_trailing {
        absorb(&mut acc, fetch_raw(start, end).await?);
    }
    Ok(acc)
}

fn dashboard_aggregate_schema_mismatch_message(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    let references_dashboard_aggregate = [
        "stats_summary",
        "stats_daily",
        "stats_user_daily",
        "stats_daily_model_provider",
        "stats_user_daily_model_provider",
        "cutoff_date",
        "effective_input_tokens",
        "total_input_context",
        "response_time_sum_ms",
        "response_time_samples",
    ]
    .iter()
    .any(|pattern| message.contains(pattern));
    if !references_dashboard_aggregate {
        return false;
    }

    message.contains("does not exist")
        || message.contains("unknown column")
        || message.contains("no column named")
        || message.contains("error occurred while decoding column")
        || message.contains("is not compatible with sql type")
        || message.contains("unexpected null")
}

fn dashboard_should_fallback_to_raw_on_aggregate_error(err: &DataLayerError) -> bool {
    dashboard_aggregate_schema_mismatch_message(&err.to_string())
}

fn absorb_dashboard_summary(
    target: &mut StoredUsageDashboardSummary,
    part: &StoredUsageDashboardSummary,
) {
    target.total_requests = target.total_requests.saturating_add(part.total_requests);
    target.input_tokens = target.input_tokens.saturating_add(part.input_tokens);
    target.effective_input_tokens = target
        .effective_input_tokens
        .saturating_add(part.effective_input_tokens);
    target.output_tokens = target.output_tokens.saturating_add(part.output_tokens);
    target.total_tokens = target.total_tokens.saturating_add(part.total_tokens);
    target.cache_creation_tokens = target
        .cache_creation_tokens
        .saturating_add(part.cache_creation_tokens);
    target.cache_read_tokens = target
        .cache_read_tokens
        .saturating_add(part.cache_read_tokens);
    target.total_input_context = target
        .total_input_context
        .saturating_add(part.total_input_context);
    target.cache_creation_cost_usd += part.cache_creation_cost_usd;
    target.cache_read_cost_usd += part.cache_read_cost_usd;
    target.total_cost_usd += part.total_cost_usd;
    target.actual_total_cost_usd += part.actual_total_cost_usd;
    target.error_requests = target.error_requests.saturating_add(part.error_requests);
    target.response_time_sum_ms += part.response_time_sum_ms;
    target.response_time_samples = target
        .response_time_samples
        .saturating_add(part.response_time_samples);
}

fn absorb_dashboard_stats_summary(
    target: &mut StoredUsageDashboardStatsSummary,
    part: StoredUsageDashboardStatsSummary,
) {
    absorb_dashboard_summary(&mut target.usage, &part.usage);
    absorb_usage_cost_savings_summary(&mut target.cost_savings, part.cost_savings);
}

fn absorb_dashboard_provider_counts(
    target: &mut BTreeMap<String, u64>,
    rows: Vec<StoredUsageDashboardProviderCount>,
) {
    for row in rows {
        let entry = target.entry(row.provider_name).or_default();
        *entry = entry.saturating_add(row.request_count);
    }
}

fn finalize_dashboard_provider_counts(
    grouped: BTreeMap<String, u64>,
) -> Vec<StoredUsageDashboardProviderCount> {
    let mut items = grouped
        .into_iter()
        .map(
            |(provider_name, request_count)| StoredUsageDashboardProviderCount {
                provider_name,
                request_count,
            },
        )
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .request_count
            .cmp(&left.request_count)
            .then_with(|| left.provider_name.cmp(&right.provider_name))
    });
    items
}

fn decode_dashboard_summary_row(
    row: &PgRow,
) -> Result<StoredUsageDashboardSummary, DataLayerError> {
    Ok(StoredUsageDashboardSummary {
        total_requests: pg_u64(row, "total_requests")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        effective_input_tokens: pg_u64(row, "effective_input_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        total_tokens: pg_u64(row, "total_tokens")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        total_input_context: pg_u64(row, "total_input_context")?,
        cache_creation_cost_usd: pg_f64(row, "cache_creation_cost_usd")?,
        cache_read_cost_usd: pg_f64(row, "cache_read_cost_usd")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        actual_total_cost_usd: pg_f64(row, "actual_total_cost_usd")?,
        error_requests: pg_u64(row, "error_requests")?,
        response_time_sum_ms: pg_f64(row, "response_time_sum_ms")?,
        response_time_samples: pg_u64(row, "response_time_samples")?,
    })
}

fn finalize_dashboard_daily_breakdown_rows(
    mut items: Vec<StoredUsageDashboardDailyBreakdownRow>,
) -> Vec<StoredUsageDashboardDailyBreakdownRow> {
    items.sort_by(|left, right| {
        left.date
            .cmp(&right.date)
            .then_with(|| {
                right
                    .total_cost_usd
                    .partial_cmp(&left.total_cost_usd)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| left.model.cmp(&right.model))
            .then_with(|| left.provider.cmp(&right.provider))
    });
    items
}

fn decode_dashboard_daily_breakdown_row(
    row: &PgRow,
) -> Result<StoredUsageDashboardDailyBreakdownRow, DataLayerError> {
    Ok(StoredUsageDashboardDailyBreakdownRow {
        date: pg_str(row, "date")?,
        model: pg_str(row, "model")?,
        provider: pg_str(row, "provider")?,
        requests: pg_u64(row, "requests")?,
        total_tokens: pg_u64(row, "total_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        response_time_sum_ms: pg_f64(row, "response_time_sum_ms")?,
        response_time_samples: pg_u64(row, "response_time_samples")?,
    })
}

fn absorb_usage_breakdown_rows(
    target: &mut BTreeMap<String, StoredUsageBreakdownSummaryRow>,
    rows: Vec<StoredUsageBreakdownSummaryRow>,
) {
    for row in rows {
        let group_key = row.group_key.clone();
        let entry =
            target
                .entry(group_key.clone())
                .or_insert_with(|| StoredUsageBreakdownSummaryRow {
                    group_key,
                    ..Default::default()
                });
        entry.request_count = entry.request_count.saturating_add(row.request_count);
        entry.input_tokens = entry.input_tokens.saturating_add(row.input_tokens);
        entry.total_tokens = entry.total_tokens.saturating_add(row.total_tokens);
        entry.output_tokens = entry.output_tokens.saturating_add(row.output_tokens);
        entry.effective_input_tokens = entry
            .effective_input_tokens
            .saturating_add(row.effective_input_tokens);
        entry.total_input_context = entry
            .total_input_context
            .saturating_add(row.total_input_context);
        entry.cache_creation_tokens = entry
            .cache_creation_tokens
            .saturating_add(row.cache_creation_tokens);
        entry.cache_creation_ephemeral_5m_tokens = entry
            .cache_creation_ephemeral_5m_tokens
            .saturating_add(row.cache_creation_ephemeral_5m_tokens);
        entry.cache_creation_ephemeral_1h_tokens = entry
            .cache_creation_ephemeral_1h_tokens
            .saturating_add(row.cache_creation_ephemeral_1h_tokens);
        entry.cache_read_tokens = entry
            .cache_read_tokens
            .saturating_add(row.cache_read_tokens);
        entry.total_cost_usd += row.total_cost_usd;
        entry.actual_total_cost_usd += row.actual_total_cost_usd;
        entry.success_count = entry.success_count.saturating_add(row.success_count);
        entry.response_time_sum_ms += row.response_time_sum_ms;
        entry.response_time_samples = entry
            .response_time_samples
            .saturating_add(row.response_time_samples);
        entry.overall_response_time_sum_ms += row.overall_response_time_sum_ms;
        entry.overall_response_time_samples = entry
            .overall_response_time_samples
            .saturating_add(row.overall_response_time_samples);
    }
}

fn finalize_usage_breakdown_rows(
    grouped: BTreeMap<String, StoredUsageBreakdownSummaryRow>,
) -> Vec<StoredUsageBreakdownSummaryRow> {
    let mut items = grouped.into_values().collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .request_count
            .cmp(&left.request_count)
            .then_with(|| left.group_key.cmp(&right.group_key))
    });
    items
}

fn absorb_usage_audit_aggregation_rows(
    target: &mut BTreeMap<String, StoredUsageAuditAggregation>,
    rows: Vec<StoredUsageAuditAggregation>,
) {
    for row in rows {
        let group_key = row.group_key.clone();
        let entry =
            target
                .entry(group_key.clone())
                .or_insert_with(|| StoredUsageAuditAggregation {
                    group_key,
                    display_name: row.display_name.clone(),
                    secondary_name: row.secondary_name.clone(),
                    request_count: 0,
                    total_tokens: 0,
                    output_tokens: 0,
                    effective_input_tokens: 0,
                    total_input_context: 0,
                    cache_creation_tokens: 0,
                    cache_creation_ephemeral_5m_tokens: 0,
                    cache_creation_ephemeral_1h_tokens: 0,
                    cache_read_tokens: 0,
                    total_cost_usd: 0.0,
                    actual_total_cost_usd: 0.0,
                    avg_response_time_ms: None,
                    success_count: row.success_count.map(|_| 0),
                });

        if entry.display_name.is_none() {
            entry.display_name = row.display_name;
        }
        if entry.secondary_name.is_none() {
            entry.secondary_name = row.secondary_name;
        }

        let existing_request_count = entry.request_count;
        let next_request_count = row.request_count;
        entry.request_count = entry.request_count.saturating_add(row.request_count);
        entry.total_tokens = entry.total_tokens.saturating_add(row.total_tokens);
        entry.output_tokens = entry.output_tokens.saturating_add(row.output_tokens);
        entry.effective_input_tokens = entry
            .effective_input_tokens
            .saturating_add(row.effective_input_tokens);
        entry.total_input_context = entry
            .total_input_context
            .saturating_add(row.total_input_context);
        entry.cache_creation_tokens = entry
            .cache_creation_tokens
            .saturating_add(row.cache_creation_tokens);
        entry.cache_creation_ephemeral_5m_tokens = entry
            .cache_creation_ephemeral_5m_tokens
            .saturating_add(row.cache_creation_ephemeral_5m_tokens);
        entry.cache_creation_ephemeral_1h_tokens = entry
            .cache_creation_ephemeral_1h_tokens
            .saturating_add(row.cache_creation_ephemeral_1h_tokens);
        entry.cache_read_tokens = entry
            .cache_read_tokens
            .saturating_add(row.cache_read_tokens);
        entry.total_cost_usd += row.total_cost_usd;
        entry.actual_total_cost_usd += row.actual_total_cost_usd;
        entry.success_count = match (entry.success_count, row.success_count) {
            (Some(left), Some(right)) => Some(left.saturating_add(right)),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
        entry.avg_response_time_ms = match (entry.avg_response_time_ms, row.avg_response_time_ms) {
            (Some(left), Some(right)) if entry.request_count > 0 => Some(
                ((left * existing_request_count as f64) + (right * next_request_count as f64))
                    / entry.request_count as f64,
            ),
            (Some(left), _) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
    }
}

fn finalize_usage_audit_aggregation_rows(
    grouped: BTreeMap<String, StoredUsageAuditAggregation>,
    limit: usize,
) -> Vec<StoredUsageAuditAggregation> {
    let mut items = grouped.into_values().collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .request_count
            .cmp(&left.request_count)
            .then_with(|| left.group_key.cmp(&right.group_key))
    });
    items.truncate(limit);
    items
}

fn decode_usage_breakdown_summary_row(
    row: &PgRow,
) -> Result<StoredUsageBreakdownSummaryRow, DataLayerError> {
    Ok(StoredUsageBreakdownSummaryRow {
        group_key: pg_str(row, "group_key")?,
        request_count: pg_u64(row, "request_count")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        total_tokens: pg_u64(row, "total_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        effective_input_tokens: pg_u64(row, "effective_input_tokens")?,
        total_input_context: pg_u64(row, "total_input_context")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_creation_ephemeral_5m_tokens: pg_u64(row, "cache_creation_ephemeral_5m_tokens")?,
        cache_creation_ephemeral_1h_tokens: pg_u64(row, "cache_creation_ephemeral_1h_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        actual_total_cost_usd: pg_f64(row, "actual_total_cost_usd")?,
        success_count: pg_u64(row, "success_count")?,
        response_time_sum_ms: pg_f64(row, "response_time_sum_ms")?,
        response_time_samples: pg_u64(row, "response_time_samples")?,
        overall_response_time_sum_ms: pg_f64(row, "overall_response_time_sum_ms")?,
        overall_response_time_samples: pg_u64(row, "overall_response_time_samples")?,
    })
}

fn decode_usage_audit_aggregation_row(
    row: &PgRow,
) -> Result<StoredUsageAuditAggregation, DataLayerError> {
    Ok(StoredUsageAuditAggregation {
        group_key: pg_str(row, "group_key")?,
        display_name: pg_opt_str(row, "display_name")?,
        secondary_name: pg_opt_str(row, "secondary_name")?,
        request_count: pg_u64(row, "request_count")?,
        total_tokens: pg_u64(row, "total_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        effective_input_tokens: pg_u64(row, "effective_input_tokens")?,
        total_input_context: pg_u64(row, "total_input_context")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_creation_ephemeral_5m_tokens: pg_u64(row, "cache_creation_ephemeral_5m_tokens")?,
        cache_creation_ephemeral_1h_tokens: pg_u64(row, "cache_creation_ephemeral_1h_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        actual_total_cost_usd: pg_f64(row, "actual_total_cost_usd")?,
        avg_response_time_ms: pg_opt_f64(row, "avg_response_time_ms")?,
        success_count: pg_opt_u64(row, "success_count")?,
    })
}

fn absorb_usage_audit_summary(target: &mut StoredUsageAuditSummary, row: StoredUsageAuditSummary) {
    target.total_requests = target.total_requests.saturating_add(row.total_requests);
    target.input_tokens = target.input_tokens.saturating_add(row.input_tokens);
    target.output_tokens = target.output_tokens.saturating_add(row.output_tokens);
    target.recorded_total_tokens = target
        .recorded_total_tokens
        .saturating_add(row.recorded_total_tokens);
    target.cache_creation_tokens = target
        .cache_creation_tokens
        .saturating_add(row.cache_creation_tokens);
    target.cache_creation_ephemeral_5m_tokens = target
        .cache_creation_ephemeral_5m_tokens
        .saturating_add(row.cache_creation_ephemeral_5m_tokens);
    target.cache_creation_ephemeral_1h_tokens = target
        .cache_creation_ephemeral_1h_tokens
        .saturating_add(row.cache_creation_ephemeral_1h_tokens);
    target.cache_read_tokens = target
        .cache_read_tokens
        .saturating_add(row.cache_read_tokens);
    target.total_cost_usd += row.total_cost_usd;
    target.actual_total_cost_usd += row.actual_total_cost_usd;
    target.cache_creation_cost_usd += row.cache_creation_cost_usd;
    target.cache_read_cost_usd += row.cache_read_cost_usd;
    target.total_response_time_ms += row.total_response_time_ms;
    target.error_requests = target.error_requests.saturating_add(row.error_requests);
}

fn absorb_usage_cache_hit_summary(
    target: &mut StoredUsageCacheHitSummary,
    row: StoredUsageCacheHitSummary,
) {
    target.total_requests = target.total_requests.saturating_add(row.total_requests);
    target.cache_hit_requests = target
        .cache_hit_requests
        .saturating_add(row.cache_hit_requests);
}

fn decode_usage_cache_hit_summary_row(
    row: &PgRow,
) -> Result<StoredUsageCacheHitSummary, DataLayerError> {
    Ok(StoredUsageCacheHitSummary {
        total_requests: pg_u64(row, "total_requests")?,
        cache_hit_requests: pg_u64(row, "cache_hit_requests")?,
    })
}

fn absorb_usage_cache_affinity_hit_summary(
    target: &mut StoredUsageCacheAffinityHitSummary,
    row: StoredUsageCacheAffinityHitSummary,
) {
    target.total_requests = target.total_requests.saturating_add(row.total_requests);
    target.requests_with_cache_hit = target
        .requests_with_cache_hit
        .saturating_add(row.requests_with_cache_hit);
    target.input_tokens = target.input_tokens.saturating_add(row.input_tokens);
    target.cache_read_tokens = target
        .cache_read_tokens
        .saturating_add(row.cache_read_tokens);
    target.cache_creation_tokens = target
        .cache_creation_tokens
        .saturating_add(row.cache_creation_tokens);
    target.total_input_context = target
        .total_input_context
        .saturating_add(row.total_input_context);
    target.cache_read_cost_usd += row.cache_read_cost_usd;
    target.cache_creation_cost_usd += row.cache_creation_cost_usd;
}

fn decode_usage_cache_affinity_hit_summary_row(
    row: &PgRow,
) -> Result<StoredUsageCacheAffinityHitSummary, DataLayerError> {
    Ok(StoredUsageCacheAffinityHitSummary {
        total_requests: pg_u64(row, "total_requests")?,
        requests_with_cache_hit: pg_u64(row, "requests_with_cache_hit")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        total_input_context: pg_u64(row, "total_input_context")?,
        cache_read_cost_usd: pg_f64(row, "cache_read_cost_usd")?,
        cache_creation_cost_usd: pg_f64(row, "cache_creation_cost_usd")?,
    })
}

fn absorb_usage_settled_cost_summary(
    target: &mut StoredUsageSettledCostSummary,
    row: StoredUsageSettledCostSummary,
) {
    target.total_cost_usd += row.total_cost_usd;
    target.total_requests = target.total_requests.saturating_add(row.total_requests);
    target.input_tokens = target.input_tokens.saturating_add(row.input_tokens);
    target.output_tokens = target.output_tokens.saturating_add(row.output_tokens);
    target.cache_creation_tokens = target
        .cache_creation_tokens
        .saturating_add(row.cache_creation_tokens);
    target.cache_read_tokens = target
        .cache_read_tokens
        .saturating_add(row.cache_read_tokens);
    target.first_finalized_at_unix_secs = match (
        target.first_finalized_at_unix_secs,
        row.first_finalized_at_unix_secs,
    ) {
        (Some(existing), Some(candidate)) => Some(existing.min(candidate)),
        (None, candidate) => candidate,
        (existing, None) => existing,
    };
    target.last_finalized_at_unix_secs = match (
        target.last_finalized_at_unix_secs,
        row.last_finalized_at_unix_secs,
    ) {
        (Some(existing), Some(candidate)) => Some(existing.max(candidate)),
        (None, candidate) => candidate,
        (existing, None) => existing,
    };
}

fn decode_usage_settled_cost_row(
    row: &PgRow,
) -> Result<StoredUsageSettledCostSummary, DataLayerError> {
    Ok(StoredUsageSettledCostSummary {
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        total_requests: pg_u64(row, "total_requests")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        first_finalized_at_unix_secs: pg_opt_u64(row, "first_finalized_at_unix_secs")?,
        last_finalized_at_unix_secs: pg_opt_u64(row, "last_finalized_at_unix_secs")?,
    })
}

fn absorb_usage_cost_savings_summary(
    target: &mut StoredUsageCostSavingsSummary,
    row: StoredUsageCostSavingsSummary,
) {
    target.cache_read_tokens = target
        .cache_read_tokens
        .saturating_add(row.cache_read_tokens);
    target.cache_read_cost_usd += row.cache_read_cost_usd;
    target.cache_creation_cost_usd += row.cache_creation_cost_usd;
    target.estimated_full_cost_usd += row.estimated_full_cost_usd;
}

fn decode_usage_cost_savings_row(
    row: &PgRow,
) -> Result<StoredUsageCostSavingsSummary, DataLayerError> {
    Ok(StoredUsageCostSavingsSummary {
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        cache_read_cost_usd: pg_f64(row, "cache_read_cost_usd")?,
        cache_creation_cost_usd: pg_f64(row, "cache_creation_cost_usd")?,
        estimated_full_cost_usd: pg_f64(row, "estimated_full_cost_usd")?,
    })
}

fn decode_usage_audit_summary_row(row: &PgRow) -> Result<StoredUsageAuditSummary, DataLayerError> {
    Ok(StoredUsageAuditSummary {
        total_requests: pg_u64(row, "total_requests")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        recorded_total_tokens: pg_u64(row, "recorded_total_tokens")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_creation_ephemeral_5m_tokens: pg_u64(row, "cache_creation_ephemeral_5m_tokens")?,
        cache_creation_ephemeral_1h_tokens: pg_u64(row, "cache_creation_ephemeral_1h_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        actual_total_cost_usd: pg_f64(row, "actual_total_cost_usd")?,
        cache_creation_cost_usd: pg_f64(row, "cache_creation_cost_usd")?,
        cache_read_cost_usd: pg_f64(row, "cache_read_cost_usd")?,
        total_response_time_ms: pg_f64(row, "total_response_time_ms")?,
        error_requests: pg_u64(row, "error_requests")?,
    })
}

fn decode_usage_error_distribution_row(
    row: &PgRow,
) -> Result<StoredUsageErrorDistributionRow, DataLayerError> {
    Ok(StoredUsageErrorDistributionRow {
        date: pg_str(row, "date")?,
        error_category: pg_str(row, "error_category")?,
        count: pg_u64(row, "count")?,
    })
}

fn absorb_usage_error_distribution_rows(
    target: &mut BTreeMap<(String, String), u64>,
    rows: Vec<StoredUsageErrorDistributionRow>,
) {
    for row in rows {
        let key = (row.date, row.error_category);
        let entry = target.entry(key).or_default();
        *entry = entry.saturating_add(row.count);
    }
}

fn finalize_usage_error_distribution_rows(
    grouped: BTreeMap<(String, String), u64>,
) -> Vec<StoredUsageErrorDistributionRow> {
    let mut items = grouped
        .into_iter()
        .map(
            |((date, error_category), count)| StoredUsageErrorDistributionRow {
                date,
                error_category,
                count,
            },
        )
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        left.date
            .cmp(&right.date)
            .then_with(|| right.count.cmp(&left.count))
            .then_with(|| left.error_category.cmp(&right.error_category))
    });
    items
}

fn decode_usage_performance_percentiles_row(
    row: &PgRow,
) -> Result<StoredUsagePerformancePercentilesRow, DataLayerError> {
    Ok(StoredUsagePerformancePercentilesRow {
        date: pg_str(row, "date")?,
        p50_response_time_ms: pg_opt_u64(row, "p50_response_time_ms")?,
        p90_response_time_ms: pg_opt_u64(row, "p90_response_time_ms")?,
        p99_response_time_ms: pg_opt_u64(row, "p99_response_time_ms")?,
        p50_first_byte_time_ms: pg_opt_u64(row, "p50_first_byte_time_ms")?,
        p90_first_byte_time_ms: pg_opt_u64(row, "p90_first_byte_time_ms")?,
        p99_first_byte_time_ms: pg_opt_u64(row, "p99_first_byte_time_ms")?,
    })
}

fn decode_usage_provider_performance_summary(
    row: &PgRow,
) -> Result<StoredUsageProviderPerformanceSummary, DataLayerError> {
    Ok(StoredUsageProviderPerformanceSummary {
        request_count: pg_u64(row, "request_count")?,
        success_count: pg_u64(row, "success_count")?,
        avg_output_tps: pg_opt_f64(row, "avg_output_tps")?,
        avg_first_byte_time_ms: pg_opt_f64(row, "avg_first_byte_time_ms")?,
        avg_response_time_ms: pg_opt_f64(row, "avg_response_time_ms")?,
        p90_response_time_ms: pg_opt_u64(row, "p90_response_time_ms")?,
        p99_response_time_ms: pg_opt_u64(row, "p99_response_time_ms")?,
        p90_first_byte_time_ms: pg_opt_u64(row, "p90_first_byte_time_ms")?,
        p99_first_byte_time_ms: pg_opt_u64(row, "p99_first_byte_time_ms")?,
        tps_sample_count: pg_u64(row, "tps_sample_count")?,
        response_time_sample_count: pg_u64(row, "response_time_sample_count")?,
        first_byte_sample_count: pg_u64(row, "first_byte_sample_count")?,
        slow_request_count: pg_u64(row, "slow_request_count")?,
    })
}

fn decode_usage_provider_performance_provider_row(
    row: &PgRow,
) -> Result<StoredUsageProviderPerformanceProviderRow, DataLayerError> {
    Ok(StoredUsageProviderPerformanceProviderRow {
        provider_id: pg_str(row, "provider_id")?,
        provider: pg_str(row, "provider")?,
        request_count: pg_u64(row, "request_count")?,
        success_count: pg_u64(row, "success_count")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        avg_output_tps: pg_opt_f64(row, "avg_output_tps")?,
        avg_first_byte_time_ms: pg_opt_f64(row, "avg_first_byte_time_ms")?,
        avg_response_time_ms: pg_opt_f64(row, "avg_response_time_ms")?,
        p90_response_time_ms: pg_opt_u64(row, "p90_response_time_ms")?,
        p99_response_time_ms: pg_opt_u64(row, "p99_response_time_ms")?,
        p90_first_byte_time_ms: pg_opt_u64(row, "p90_first_byte_time_ms")?,
        p99_first_byte_time_ms: pg_opt_u64(row, "p99_first_byte_time_ms")?,
        tps_sample_count: pg_u64(row, "tps_sample_count")?,
        response_time_sample_count: pg_u64(row, "response_time_sample_count")?,
        first_byte_sample_count: pg_u64(row, "first_byte_sample_count")?,
        slow_request_count: pg_u64(row, "slow_request_count")?,
    })
}

fn decode_usage_provider_performance_timeline_row(
    row: &PgRow,
) -> Result<StoredUsageProviderPerformanceTimelineRow, DataLayerError> {
    Ok(StoredUsageProviderPerformanceTimelineRow {
        date: pg_str(row, "date")?,
        provider_id: pg_str(row, "provider_id")?,
        provider: pg_str(row, "provider")?,
        request_count: pg_u64(row, "request_count")?,
        success_count: pg_u64(row, "success_count")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        avg_output_tps: pg_opt_f64(row, "avg_output_tps")?,
        avg_first_byte_time_ms: pg_opt_f64(row, "avg_first_byte_time_ms")?,
        avg_response_time_ms: pg_opt_f64(row, "avg_response_time_ms")?,
        slow_request_count: pg_u64(row, "slow_request_count")?,
    })
}

fn push_usage_provider_performance_text_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    column: &'static str,
    value: &Option<String>,
) {
    let Some(value) = value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    builder
        .push(" AND NULLIF(BTRIM(COALESCE(")
        .push(column)
        .push(", '')), '') = ")
        .push_bind(value.to_string());
}

fn push_usage_provider_performance_filters(
    builder: &mut QueryBuilder<'_, Postgres>,
    query: &UsageProviderPerformanceQuery,
) {
    push_usage_provider_performance_text_filter(
        builder,
        r#""usage".provider_id"#,
        &query.provider_id,
    );
    push_usage_provider_performance_text_filter(builder, r#""usage".model"#, &query.model);
    push_usage_provider_performance_text_filter(
        builder,
        r#""usage".api_format"#,
        &query.api_format,
    );
    push_usage_provider_performance_text_filter(
        builder,
        r#""usage".endpoint_kind"#,
        &query.endpoint_kind,
    );
    if let Some(is_stream) = query.is_stream {
        builder
            .push(r#" AND "usage".is_stream = "#)
            .push_bind(is_stream);
    }
}

fn decode_usage_time_series_bucket_row(
    row: &PgRow,
) -> Result<StoredUsageTimeSeriesBucket, DataLayerError> {
    Ok(StoredUsageTimeSeriesBucket {
        bucket_key: pg_str(row, "bucket_key")?,
        total_requests: pg_u64(row, "total_requests")?,
        input_tokens: pg_u64(row, "input_tokens")?,
        output_tokens: pg_u64(row, "output_tokens")?,
        cache_creation_tokens: pg_u64(row, "cache_creation_tokens")?,
        cache_read_tokens: pg_u64(row, "cache_read_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
        total_response_time_ms: pg_f64(row, "total_response_time_ms")?,
    })
}

fn absorb_usage_time_series_buckets(
    target: &mut BTreeMap<String, StoredUsageTimeSeriesBucket>,
    buckets: Vec<StoredUsageTimeSeriesBucket>,
) {
    for bucket in buckets {
        let entry = target.entry(bucket.bucket_key.clone()).or_insert_with(|| {
            StoredUsageTimeSeriesBucket {
                bucket_key: bucket.bucket_key.clone(),
                ..Default::default()
            }
        });
        entry.total_requests = entry.total_requests.saturating_add(bucket.total_requests);
        entry.input_tokens = entry.input_tokens.saturating_add(bucket.input_tokens);
        entry.output_tokens = entry.output_tokens.saturating_add(bucket.output_tokens);
        entry.cache_creation_tokens = entry
            .cache_creation_tokens
            .saturating_add(bucket.cache_creation_tokens);
        entry.cache_read_tokens = entry
            .cache_read_tokens
            .saturating_add(bucket.cache_read_tokens);
        entry.total_cost_usd += bucket.total_cost_usd;
        entry.total_response_time_ms += bucket.total_response_time_ms;
    }
}

fn finalize_usage_time_series_buckets(
    grouped: BTreeMap<String, StoredUsageTimeSeriesBucket>,
) -> Vec<StoredUsageTimeSeriesBucket> {
    grouped.into_values().collect()
}

fn decode_usage_leaderboard_row(
    row: &PgRow,
) -> Result<StoredUsageLeaderboardSummary, DataLayerError> {
    Ok(StoredUsageLeaderboardSummary {
        group_key: pg_str(row, "group_key")?,
        legacy_name: pg_opt_str(row, "legacy_name")?,
        request_count: pg_u64(row, "request_count")?,
        total_tokens: pg_u64(row, "total_tokens")?,
        total_cost_usd: pg_f64(row, "total_cost_usd")?,
    })
}

fn absorb_usage_leaderboard_rows(
    target: &mut BTreeMap<String, StoredUsageLeaderboardSummary>,
    rows: Vec<StoredUsageLeaderboardSummary>,
) {
    for row in rows {
        let entry =
            target
                .entry(row.group_key.clone())
                .or_insert_with(|| StoredUsageLeaderboardSummary {
                    group_key: row.group_key.clone(),
                    ..Default::default()
                });
        if entry.legacy_name.is_none() {
            entry.legacy_name = row.legacy_name.clone();
        }
        entry.request_count = entry.request_count.saturating_add(row.request_count);
        entry.total_tokens = entry.total_tokens.saturating_add(row.total_tokens);
        entry.total_cost_usd += row.total_cost_usd;
    }
}

fn finalize_usage_leaderboard_rows(
    grouped: BTreeMap<String, StoredUsageLeaderboardSummary>,
) -> Vec<StoredUsageLeaderboardSummary> {
    grouped.into_values().collect()
}

async fn fetch_usage_leaderboard_query<'q>(
    query: Query<'q, Postgres, PgArguments>,
    pool: &PgPool,
) -> Result<Vec<StoredUsageLeaderboardSummary>, DataLayerError> {
    let mut rows = query.fetch(pool);
    let mut items = Vec::new();
    while let Some(row) = rows.try_next().await.map_postgres_err()? {
        items.push(decode_usage_leaderboard_row(&row)?);
    }
    Ok(items)
}
const RESET_STALE_VOID_USAGE_SQL: &str = include_str!("queries/reset_stale_void_usage_sql.sql");
const RESET_STALE_VOID_USAGE_SETTLEMENT_SNAPSHOT_SQL: &str =
    include_str!("queries/reset_stale_void_usage_settlement_snapshot_sql.sql");
const LOCK_USAGE_REQUEST_ID_SQL: &str = include_str!("queries/lock_usage_request_id_sql.sql");
const LOCK_USAGE_REQUEST_IDS_SQL: &str = r#"
SELECT pg_advisory_xact_lock(lock_id)
FROM (
  SELECT DISTINCT hashtext(request_id)::BIGINT AS lock_id
  FROM UNNEST($1::TEXT[]) AS request_ids(request_id)
) AS usage_locks
ORDER BY lock_id
"#;
const FIND_USAGE_PROVIDER_CONTRIBUTIONS_SQL: &str = r#"
SELECT
  u.request_id,
  u.provider_api_key_id,
  CAST(EXTRACT(EPOCH FROM u.created_at) AS BIGINT) AS created_at_unix_secs
FROM "usage" AS u
WHERE u.request_id = ANY($1)
"#;
const UPSERT_USAGE_ROUTING_SNAPSHOT_SQL: &str =
    include_str!("queries/upsert_usage_routing_snapshot_sql.sql");
const UPSERT_USAGE_HTTP_AUDIT_SQL: &str = include_str!("queries/upsert_usage_http_audit_sql.sql");
const UPSERT_USAGE_BODY_BLOB_SQL: &str = include_str!("queries/upsert_usage_body_blob_sql.sql");
const UPSERT_USAGE_SETTLEMENT_PRICING_SNAPSHOT_SQL: &str =
    include_str!("queries/upsert_usage_settlement_pricing_snapshot_sql.sql");

const FIND_BY_REQUEST_ID_SQL: &str = include_str!("queries/find_by_request_id_sql.sql");

const SUMMARIZE_TOTAL_TOKENS_BY_API_KEY_IDS_SQL: &str =
    include_str!("queries/summarize_total_tokens_by_api_key_ids_sql.sql");

const SUMMARIZE_USAGE_TOTALS_BY_USER_IDS_SQL: &str =
    include_str!("queries/summarize_usage_totals_by_user_ids_sql.sql");

const APPLY_API_KEY_USAGE_DELTA_SQL: &str =
    include_str!("queries/apply_api_key_usage_delta_sql.sql");

const APPLY_GLOBAL_MODEL_USAGE_DELTA_SQL: &str =
    include_str!("queries/apply_global_model_usage_delta_sql.sql");

const APPLY_PROVIDER_API_KEY_USAGE_DELTA_SQL: &str =
    include_str!("queries/apply_provider_api_key_usage_delta_sql.sql");

const INSERT_USAGE_COUNTER_DELTA_SQL: &str = r#"
INSERT INTO usage_counter_deltas (
  id,
  request_id,
  kind,
  target_id,
  target_tunnel_generation,
  request_count_delta,
  total_requests_delta,
  success_count_delta,
  error_count_delta,
  total_tokens_delta,
  total_cost_usd_delta,
  total_response_time_ms_delta,
  last_used_at_unix_secs,
  last_used_ip,
  candidate_last_used_at_unix_secs,
  removed_last_used_at_unix_secs,
  usage_created_at_unix_secs
) VALUES (
  $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17
)
"#;
const INSERT_USAGE_COUNTER_DELTAS_PREFIX_SQL: &str = r#"
INSERT INTO usage_counter_deltas (
  id,
  request_id,
  kind,
  target_id,
  target_tunnel_generation,
  request_count_delta,
  total_requests_delta,
  success_count_delta,
  error_count_delta,
  total_tokens_delta,
  total_cost_usd_delta,
  total_response_time_ms_delta,
  last_used_at_unix_secs,
  last_used_ip,
  candidate_last_used_at_unix_secs,
  removed_last_used_at_unix_secs,
  usage_created_at_unix_secs
) "#;
const USAGE_COUNTER_DELTA_INSERT_BINDS_PER_ROW: usize = 17;
const USAGE_COUNTER_DELTA_INSERT_BATCH_SIZE: usize =
    u16::MAX as usize / USAGE_COUNTER_DELTA_INSERT_BINDS_PER_ROW;

const CLAIM_USAGE_COUNTER_DELTAS_SQL: &str = r#"
WITH claimed AS (
  SELECT id
  FROM usage_counter_deltas
  WHERE processed_at IS NULL
  ORDER BY created_at ASC, id ASC
  LIMIT $1
  FOR UPDATE SKIP LOCKED
)
SELECT
  delta.id,
  delta.kind,
  delta.target_id,
  delta.target_tunnel_generation,
  delta.request_count_delta,
  delta.total_requests_delta,
  delta.success_count_delta,
  delta.error_count_delta,
  delta.total_tokens_delta,
  delta.total_cost_usd_delta,
  delta.total_response_time_ms_delta,
  delta.last_used_at_unix_secs,
  delta.last_used_ip,
  delta.candidate_last_used_at_unix_secs,
  delta.removed_last_used_at_unix_secs,
  delta.usage_created_at_unix_secs
FROM usage_counter_deltas AS delta
JOIN claimed ON claimed.id = delta.id
ORDER BY delta.created_at ASC, delta.id ASC
"#;

const READ_USAGE_COUNTER_HEALTH_SQL: &str = r#"
SELECT
  (
    SELECT COUNT(*)::BIGINT
    FROM usage_counter_deltas
    WHERE processed_at IS NULL
  ) AS pending_rows,
  (
    SELECT COUNT(*)::BIGINT
    FROM usage_counter_deltas
    WHERE processed_at IS NOT NULL
  ) AS processed_rows,
  (
    SELECT CAST(EXTRACT(EPOCH FROM MIN(created_at)) AS BIGINT)
    FROM usage_counter_deltas
    WHERE processed_at IS NULL
  ) AS oldest_pending_created_at_unix_secs,
  (
    SELECT CAST(EXTRACT(EPOCH FROM MAX(processed_at)) AS BIGINT)
    FROM usage_counter_deltas
    WHERE processed_at IS NOT NULL
  ) AS latest_processed_at_unix_secs
"#;

const READ_PENDING_USAGE_COUNTER_DELTAS_BY_KIND_SQL: &str = r#"
SELECT kind, COUNT(*)::BIGINT AS pending_rows
FROM usage_counter_deltas
WHERE processed_at IS NULL
GROUP BY kind
ORDER BY kind ASC
"#;

// Frequent metrics must not count the unbounded processed history. Grouping the pending partial
// index once provides exact per-kind counts; the repository derives the exact total and global
// oldest timestamp from those disjoint groups.
const READ_USAGE_COUNTER_PENDING_HEALTH_SQL: &str = r#"
SELECT
  kind,
  COUNT(*)::BIGINT AS pending_rows,
  CAST(EXTRACT(EPOCH FROM MIN(created_at)) AS BIGINT)
    AS oldest_pending_created_at_unix_secs
FROM usage_counter_deltas
WHERE processed_at IS NULL
GROUP BY kind
ORDER BY kind ASC
"#;

const MARK_USAGE_COUNTER_DELTAS_PROCESSED_SQL: &str = r#"
UPDATE usage_counter_deltas
SET processed_at = NOW()
WHERE id = ANY($1::TEXT[])
"#;
const DELETE_PROCESSED_USAGE_COUNTER_DELTAS_SQL: &str = r#"
WITH doomed AS (
  SELECT id
  FROM usage_counter_deltas
  WHERE processed_at IS NOT NULL
    AND processed_at < TO_TIMESTAMP($1::double precision)
  ORDER BY processed_at ASC, created_at ASC, id ASC
  LIMIT $2
)
DELETE FROM usage_counter_deltas AS delta
USING doomed
WHERE delta.id = doomed.id
"#;
const TRY_LOCK_USAGE_COUNTER_FLUSH_SQL: &str =
    "SELECT pg_try_advisory_xact_lock(hashtext('usage_counter_flush')::BIGINT) AS locked";

const USAGE_COUNTER_KIND_API_KEY: &str = "api_key";
const USAGE_COUNTER_KIND_PROVIDER_API_KEY: &str = "provider_api_key";
const USAGE_COUNTER_KIND_MODEL: &str = "model";
const USAGE_COUNTER_KIND_PROVIDER_MONTHLY: &str = "provider_monthly";
const USAGE_COUNTER_KIND_MANAGEMENT_TOKEN: &str = "management_token";
const USAGE_COUNTER_KIND_API_KEY_LAST_USED: &str = "api_key_last_used";

const APPLY_PROVIDER_MONTHLY_USAGE_DELTA_SQL: &str = r#"
UPDATE providers
SET
  monthly_used_usd = COALESCE(monthly_used_usd, 0) + $2,
  updated_at = NOW()
WHERE id = $1
"#;

const APPLY_MANAGEMENT_TOKEN_COUNTER_DELTA_SQL: &str = r#"
UPDATE management_tokens
SET
  usage_count = COALESCE(usage_count, 0) + GREATEST($2::bigint, 0),
  last_used_at = CASE
    WHEN $3::double precision IS NULL THEN last_used_at
    ELSE GREATEST(COALESCE(last_used_at, TO_TIMESTAMP(0)), TO_TIMESTAMP($3::double precision))
  END,
  last_used_ip = COALESCE($4, last_used_ip),
  updated_at = NOW()
WHERE id = $1
"#;

const APPLY_API_KEY_LAST_USED_DELTA_SQL: &str = r#"
UPDATE api_keys
SET last_used_at = GREATEST(COALESCE(last_used_at, TO_TIMESTAMP(0)), TO_TIMESTAMP($2::double precision))
WHERE id = $1
"#;

const LIST_USAGE_AUDITS_PREFIX: &str = include_str!("queries/list_usage_audits_prefix.sql");
fn push_postgres_usage_where(builder: &mut QueryBuilder<'_, Postgres>, has_where: &mut bool) {
    builder.push(if *has_where { " AND " } else { " WHERE " });
    *has_where = true;
}

fn push_postgres_usage_client_family_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    client_family: Option<&str>,
) {
    let Some(client_family) = client_family
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return;
    };

    push_postgres_usage_where(builder, has_where);
    builder
        .push("LOWER(COALESCE(NULLIF(BTRIM(\"usage\".request_metadata->'client_session_affinity'->>'client_family'), ''), NULLIF(BTRIM(\"usage\".request_metadata->>'client_family'), ''))) = ")
        .push_bind(client_family.to_ascii_lowercase());
}

fn push_postgres_usage_websocket_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    is_websocket: Option<bool>,
) {
    let Some(is_websocket) = is_websocket else {
        return;
    };

    push_postgres_usage_where(builder, has_where);
    builder
        .push("LOWER(COALESCE(\"usage\".request_metadata->>'websocket_mode', 'false')) = ")
        .push_bind(if is_websocket { "true" } else { "false" });
}

fn push_postgres_usage_exclude_unknown_filter(
    builder: &mut QueryBuilder<'_, Postgres>,
    has_where: &mut bool,
    exclude_unknown_model_or_provider: bool,
) {
    if !exclude_unknown_model_or_provider {
        return;
    }

    push_postgres_usage_where(builder, has_where);
    builder.push(
        "(lower(BTRIM(COALESCE(\"usage\".model, ''))) NOT IN ('unknown', 'unknow') \
AND lower(BTRIM(COALESCE(\"usage\".provider_name, ''))) NOT IN ('unknown', 'unknow'))",
    );
}

const USAGE_PROVIDER_IDENTITY_FILTER_SQL: &str = r#" AND (
      (
        BTRIM(COALESCE("usage".provider_id, '')) <> ''
        AND lower(BTRIM(COALESCE("usage".provider_id, ''))) NOT IN ('unknown', 'unknow', 'pending')
      )
      OR (
        BTRIM(COALESCE("usage".provider_name, '')) <> ''
        AND lower(BTRIM(COALESCE("usage".provider_name, ''))) NOT IN ('unknown', 'unknow', 'pending')
      )
    )"#;
const USAGE_RAW_PROVIDER_GROUP_KEY_SQL: &str = r#"CASE
      WHEN BTRIM(COALESCE("usage".provider_id, '')) = ''
        OR lower(BTRIM(COALESCE("usage".provider_id, ''))) IN ('unknown', 'unknow', 'pending')
      THEN BTRIM("usage".provider_name)
      ELSE BTRIM("usage".provider_id)
    END"#;
const USAGE_RAW_PROVIDER_DISPLAY_NAME_SQL: &str = r#"CASE
      WHEN BTRIM(COALESCE("usage".provider_name, '')) = ''
        OR lower(BTRIM(COALESCE("usage".provider_name, ''))) IN ('unknown', 'unknow', 'pending')
      THEN NULL
      ELSE BTRIM("usage".provider_name)
    END"#;
const USAGE_PROVIDER_IDENTITY_SOURCE_SQL: &str = r#"CASE
      WHEN BTRIM(COALESCE("usage".provider_id, '')) <> ''
        AND lower(BTRIM(COALESCE("usage".provider_id, ''))) NOT IN ('unknown', 'unknow', 'pending')
      THEN 'provider_id'
      WHEN BTRIM(COALESCE("usage".provider_name, '')) <> ''
        AND lower(BTRIM(COALESCE("usage".provider_name, ''))) NOT IN ('unknown', 'unknow', 'pending')
      THEN 'legacy_name'
      ELSE NULL
    END"#;
const USAGE_PROVIDER_IDENTITY_JOIN_SQL: &str = r#"  LEFT JOIN providers AS provider_by_id
    ON BTRIM(COALESCE("usage".provider_id, '')) <> ''
   AND lower(BTRIM(COALESCE("usage".provider_id, ''))) NOT IN ('unknown', 'unknow', 'pending')
   AND provider_by_id.id = BTRIM("usage".provider_id)"#;
const USAGE_RESOLVED_PROVIDER_GROUP_KEY_SQL: &str = r#"COALESCE(
      provider_by_id.id,
      CASE
        WHEN BTRIM(COALESCE("usage".provider_id, '')) = ''
          OR lower(BTRIM(COALESCE("usage".provider_id, ''))) IN ('unknown', 'unknow', 'pending')
        THEN NULL
        ELSE BTRIM("usage".provider_id)
      END,
      CASE
        WHEN BTRIM(COALESCE("usage".provider_name, '')) = ''
          OR lower(BTRIM(COALESCE("usage".provider_name, ''))) IN ('unknown', 'unknow', 'pending')
        THEN NULL
        ELSE BTRIM("usage".provider_name)
      END
    )"#;
const USAGE_RESOLVED_PROVIDER_DISPLAY_NAME_SQL: &str = r#"COALESCE(
      provider_by_id.name,
      CASE
        WHEN BTRIM(COALESCE("usage".provider_name, '')) = ''
          OR lower(BTRIM(COALESCE("usage".provider_name, ''))) IN ('unknown', 'unknow', 'pending')
        THEN NULL
        ELSE BTRIM("usage".provider_name)
      END
    )"#;

struct UsageAuditAggregationSqlFragments {
    provider_identity_join: &'static str,
    provider_group_key_expr: &'static str,
    provider_display_name_expr: &'static str,
    filtered_extra_where: &'static str,
    group_key_expr: &'static str,
    display_name_expr: &'static str,
    secondary_name_expr: &'static str,
    aggregate_display_name_expr: &'static str,
    aggregate_secondary_name_expr: &'static str,
    avg_response_time_expr: &'static str,
    success_count_expr: &'static str,
}

fn usage_audit_aggregation_sql_fragments(
    group_by: UsageAuditAggregationGroupBy,
) -> UsageAuditAggregationSqlFragments {
    match group_by {
        UsageAuditAggregationGroupBy::Model => UsageAuditAggregationSqlFragments {
            provider_identity_join: "",
            provider_group_key_expr: USAGE_RAW_PROVIDER_GROUP_KEY_SQL,
            provider_display_name_expr: USAGE_RAW_PROVIDER_DISPLAY_NAME_SQL,
            filtered_extra_where: "",
            group_key_expr: "model",
            display_name_expr: "NULL::varchar",
            secondary_name_expr: "NULL::varchar",
            aggregate_display_name_expr: "NULL::varchar",
            aggregate_secondary_name_expr: "NULL::varchar",
            avg_response_time_expr: "NULL::DOUBLE PRECISION",
            success_count_expr: "NULL::BIGINT",
        },
        UsageAuditAggregationGroupBy::Provider => UsageAuditAggregationSqlFragments {
            provider_identity_join: USAGE_PROVIDER_IDENTITY_JOIN_SQL,
            provider_group_key_expr: USAGE_RESOLVED_PROVIDER_GROUP_KEY_SQL,
            provider_display_name_expr: USAGE_RESOLVED_PROVIDER_DISPLAY_NAME_SQL,
            filtered_extra_where: "",
            group_key_expr: "provider_group_key",
            display_name_expr: "provider_display_name",
            secondary_name_expr: "provider_identity_source",
            aggregate_display_name_expr: "MAX(display_name)",
            aggregate_secondary_name_expr: "CASE WHEN COUNT(*) FILTER (WHERE secondary_name = 'provider_id') > 0 THEN 'provider_id' WHEN COUNT(*) FILTER (WHERE secondary_name = 'legacy_name') > 0 THEN 'legacy_name' ELSE NULL END",
            avg_response_time_expr: "AVG(response_time_ms::DOUBLE PRECISION)",
            success_count_expr: "COALESCE(SUM(success_flag), 0)::BIGINT",
        },
        UsageAuditAggregationGroupBy::ApiFormat => UsageAuditAggregationSqlFragments {
            provider_identity_join: "",
            provider_group_key_expr: USAGE_RAW_PROVIDER_GROUP_KEY_SQL,
            provider_display_name_expr: USAGE_RAW_PROVIDER_DISPLAY_NAME_SQL,
            filtered_extra_where: "",
            group_key_expr: "api_format_group_key",
            display_name_expr: "NULL::varchar",
            secondary_name_expr: "NULL::varchar",
            aggregate_display_name_expr: "NULL::varchar",
            aggregate_secondary_name_expr: "NULL::varchar",
            avg_response_time_expr: "AVG(response_time_ms::DOUBLE PRECISION)",
            success_count_expr: "NULL::BIGINT",
        },
        UsageAuditAggregationGroupBy::User => UsageAuditAggregationSqlFragments {
            provider_identity_join: "",
            provider_group_key_expr: USAGE_RAW_PROVIDER_GROUP_KEY_SQL,
            provider_display_name_expr: USAGE_RAW_PROVIDER_DISPLAY_NAME_SQL,
            filtered_extra_where: " AND \"usage\".user_id IS NOT NULL",
            group_key_expr: "user_id",
            display_name_expr: "NULL::varchar",
            secondary_name_expr: "NULL::varchar",
            aggregate_display_name_expr: "NULL::varchar",
            aggregate_secondary_name_expr: "NULL::varchar",
            avg_response_time_expr: "NULL::DOUBLE PRECISION",
            success_count_expr: "NULL::BIGINT",
        },
    }
}

struct UsageLeaderboardSqlFragments {
    filtered_extra_where: &'static str,
    group_key_expr: &'static str,
    legacy_name_expr: &'static str,
}

fn usage_leaderboard_sql_fragments(
    group_by: UsageLeaderboardGroupBy,
) -> UsageLeaderboardSqlFragments {
    match group_by {
        UsageLeaderboardGroupBy::Model => UsageLeaderboardSqlFragments {
            filtered_extra_where: "",
            group_key_expr: "\"usage\".model",
            legacy_name_expr: "NULL::varchar",
        },
        UsageLeaderboardGroupBy::User => UsageLeaderboardSqlFragments {
            filtered_extra_where: " AND \"usage\".user_id IS NOT NULL",
            group_key_expr: "\"usage\".user_id",
            legacy_name_expr: "NULLIF(BTRIM(\"usage\".username), '')",
        },
        UsageLeaderboardGroupBy::ApiKey => UsageLeaderboardSqlFragments {
            filtered_extra_where: " AND \"usage\".api_key_id IS NOT NULL",
            group_key_expr: "\"usage\".api_key_id",
            legacy_name_expr: "NULLIF(BTRIM(\"usage\".api_key_name), '')",
        },
    }
}

fn push_usage_user_scope(
    builder: &mut QueryBuilder<'_, Postgres>,
    column: &str,
    user_id: Option<&str>,
    user_ids: Option<&[String]>,
) {
    if let Some(user_id) = user_id {
        builder
            .push(" AND ")
            .push(column)
            .push(" = ")
            .push_bind(user_id.to_string());
    }
    if let Some(user_ids) = user_ids {
        if user_ids.is_empty() {
            builder.push(" AND FALSE");
        } else {
            builder.push(" AND ").push(column).push(" IN (");
            let mut separated = builder.separated(", ");
            for user_id in user_ids {
                separated.push_bind(user_id.clone());
            }
            separated.push_unseparated(")");
        }
    }
}

const UPSERT_SQL: &str = include_str!("queries/upsert_sql.sql");
const UPSERT_FIRST_BYTE_SQL: &str = include_str!("queries/upsert_first_byte_sql.sql");
const PENDING_USAGE_BATCH_SIZE: usize = 128;
const INSERT_PENDING_USAGE_BATCH_PREFIX_SQL: &str = r#"
INSERT INTO "usage" (
  id,
  request_id,
  user_id,
  api_key_id,
  username,
  api_key_name,
  provider_name,
  model,
  target_model,
  provider_id,
  provider_endpoint_id,
  provider_api_key_id,
  request_type,
  api_format,
  api_family,
  endpoint_kind,
  endpoint_api_format,
  provider_api_family,
  provider_endpoint_kind,
  is_stream,
  upstream_is_stream,
  input_tokens,
  output_tokens,
  total_tokens,
  input_output_total_tokens,
  input_context_tokens,
  cache_creation_input_tokens,
  cache_creation_input_tokens_5m,
  cache_creation_input_tokens_1h,
  cache_read_input_tokens,
  cache_creation_cost_usd,
  cache_read_cost_usd,
  output_price_per_1m,
  total_cost_usd,
  actual_total_cost_usd,
  status_code,
  error_message,
  error_category,
  response_time_ms,
  first_byte_time_ms,
  status,
  billing_status,
  request_headers,
  request_body,
  request_body_compressed,
  provider_request_headers,
  provider_request_body,
  provider_request_body_compressed,
  response_headers,
  response_body,
  response_body_compressed,
  client_response_headers,
  client_response_body,
  client_response_body_compressed,
  request_metadata,
  finalized_at,
  created_at,
  updated_at_unix_secs
)
"#;
const UPSERT_FIRST_BYTE_BATCH_PREFIX_SQL: &str = r#"
INSERT INTO "usage" (
  id,
  request_id,
  user_id,
  api_key_id,
  provider_name,
  model,
  target_model,
  provider_id,
  provider_endpoint_id,
  provider_api_key_id,
  request_type,
  api_format,
  api_family,
  endpoint_kind,
  endpoint_api_format,
  provider_api_family,
  provider_endpoint_kind,
  is_stream,
  upstream_is_stream,
  status_code,
  response_time_ms,
  first_byte_time_ms,
  status,
  billing_status,
  request_metadata,
  created_at,
  updated_at_unix_secs
)
"#;

const SELECT_STALE_PENDING_USAGE_BATCH_SQL: &str = r#"
SELECT
  usage.request_id,
  COALESCE(usage_settlement_snapshots.billing_status, usage.billing_status) AS billing_status
FROM usage
LEFT JOIN usage_settlement_snapshots
  ON usage_settlement_snapshots.request_id = usage.request_id
WHERE usage.status IN ('pending', 'streaming')
  AND usage.created_at < $1
ORDER BY usage.created_at ASC, usage.request_id ASC
LIMIT $2
FOR UPDATE OF usage SKIP LOCKED
"#;

const SELECT_COMPLETED_PENDING_REQUEST_IDS_SQL: &str = r#"
SELECT DISTINCT request_id
FROM request_candidates
WHERE request_id = ANY($1)
  AND (
    status = 'streaming'
    OR (
      status = 'success'
      AND COALESCE(extra_data->>'stream_completed', 'false') = 'true'
    )
  )
"#;

const UPDATE_RECOVERED_STALE_USAGE_SQL: &str = r#"
UPDATE usage
SET status = 'completed',
    status_code = 200,
    error_message = NULL,
    error_category = NULL
WHERE request_id = $1
"#;

const SELECT_LATEST_FAILED_CANDIDATE_FOR_STALE_REQUESTS_SQL: &str = r#"
SELECT DISTINCT ON (request_id)
  request_id,
  status_code
FROM request_candidates
WHERE request_id = ANY($1)
  AND status IN ('failed', 'cancelled')
ORDER BY request_id,
         COALESCE(finished_at, started_at, created_at) DESC,
         retry_index DESC,
         candidate_index DESC,
         created_at DESC
"#;

const UPDATE_FAILED_STALE_USAGE_SQL: &str = r#"
UPDATE usage
SET status = 'failed',
    status_code = $2,
    error_message = NULL,
    error_category = $3
WHERE request_id = $1
"#;

const UPDATE_FAILED_VOID_STALE_USAGE_SQL: &str = r#"
WITH updated_usage AS (
    UPDATE usage
    SET status = 'failed',
        status_code = $3,
        error_message = NULL,
        error_category = $4,
        billing_status = 'void',
        finalized_at = $2,
        total_cost_usd = 0,
        request_cost_usd = 0,
        actual_total_cost_usd = 0,
        actual_request_cost_usd = 0
    WHERE request_id = $1
    RETURNING request_id
)
INSERT INTO usage_settlement_snapshots (
    request_id,
    billing_status,
    finalized_at
)
SELECT request_id, 'void', $2
FROM updated_usage
ON CONFLICT (request_id)
DO UPDATE SET
    billing_status = EXCLUDED.billing_status,
    finalized_at = COALESCE(
        usage_settlement_snapshots.finalized_at,
        EXCLUDED.finalized_at
    ),
    updated_at = NOW()
"#;

const UPDATE_RECOVERED_STREAMING_CANDIDATES_SQL: &str = r#"
UPDATE request_candidates
SET status = 'success',
    finished_at = $2
WHERE request_id = $1
  AND status = 'streaming'
"#;

const UPDATE_FAILED_PENDING_CANDIDATES_SQL: &str = r#"
UPDATE request_candidates
SET status = 'failed',
    finished_at = $2,
    error_type = 'internal',
    error_message = NULL
WHERE request_id = $1
  AND status IN ('pending', 'streaming')
"#;

#[derive(Debug, Clone)]
pub struct SqlxUsageReadRepository {
    pool: PgPool,
    tx_runner: PostgresTransactionRunner,
    overview_projection_reads: bool,
}

#[derive(Debug)]
struct PreparedFirstByteUsage {
    usage: UpsertUsageRecord,
    request_metadata_json: Option<String>,
    response_time_ms: Option<i32>,
    first_byte_time_ms: Option<i32>,
    created_at_unix_ms: Option<f64>,
    updated_at_unix_secs: i64,
}

type PartitionedFirstByteUsages = (Vec<PreparedFirstByteUsage>, Vec<(usize, UpsertUsageRecord)>);

#[derive(Debug)]
struct PreparedPendingUsage {
    usage: UpsertUsageRecord,
    prepared: PreparedUsageUpsert,
    input_tokens: i32,
    output_tokens: i32,
    total_tokens: i32,
    input_output_total_tokens: i32,
    input_context_tokens: i32,
    cache_creation_input_tokens: i32,
    cache_creation_ephemeral_5m_input_tokens: i32,
    cache_creation_ephemeral_1h_input_tokens: i32,
    cache_read_input_tokens: i32,
    response_time_ms: Option<i32>,
    first_byte_time_ms: Option<i32>,
    routing_candidate_index: Option<i32>,
    finalized_at_unix_secs: Option<f64>,
    created_at_unix_ms: Option<f64>,
    updated_at_unix_secs: i64,
}

#[derive(Debug)]
struct InsertedPendingUsage {
    request_id: String,
    provider_api_key_id: Option<String>,
    created_at_unix_secs: u64,
}

impl PreparedPendingUsage {
    fn try_from_usage(usage: UpsertUsageRecord) -> Result<Self, DataLayerError> {
        usage.validate()?;
        if usage.status != "pending" || usage.billing_status != "pending" {
            return Err(DataLayerError::InvalidInput(
                "pending usage batch requires pending status with pending billing".to_string(),
            ));
        }

        // Prepare captures before the accounting sanitizer removes HTTP bodies/headers/states.
        let (usage, prepared) = prepare_usage_for_persistence(usage);
        let prepared = prepared?;
        let input_tokens = usage
            .input_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let output_tokens = usage
            .output_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let cache_creation_input_tokens = usage
            .cache_creation_input_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let cache_creation_ephemeral_5m_input_tokens = usage
            .cache_creation_ephemeral_5m_input_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let cache_creation_ephemeral_1h_input_tokens = usage
            .cache_creation_ephemeral_1h_input_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let cache_read_input_tokens = usage
            .cache_read_input_tokens
            .map(to_i32)
            .transpose()?
            .unwrap_or_default();
        let categorized_cache_creation_tokens = checked_pending_usage_sum(&[
            cache_creation_ephemeral_5m_input_tokens,
            cache_creation_ephemeral_1h_input_tokens,
        ])?;
        let effective_cache_creation_tokens = if cache_creation_input_tokens == 0 {
            categorized_cache_creation_tokens
        } else {
            cache_creation_input_tokens
        };
        let input_output_total_tokens = checked_pending_usage_sum(&[input_tokens, output_tokens])?;
        let input_context_tokens = checked_pending_usage_sum(&[
            input_tokens,
            effective_cache_creation_tokens,
            cache_read_input_tokens,
        ])?;
        let total_tokens = match usage.total_tokens {
            Some(value) => to_i32(value)?,
            None => checked_pending_usage_sum(&[
                input_tokens,
                output_tokens,
                effective_cache_creation_tokens,
                cache_read_input_tokens,
            ])?,
        };
        let response_time_ms = usage.response_time_ms.map(to_i32).transpose()?;
        let first_byte_time_ms = usage.first_byte_time_ms.map(to_i32).transpose()?;
        let routing_candidate_index = prepared
            .routing_snapshot
            .candidate_index
            .map(to_i32)
            .transpose()?;
        let finalized_at_unix_secs = usage.finalized_at_unix_secs.map(|value| value as f64);
        let created_at_unix_ms = usage.created_at_unix_ms.map(|value| value as f64);
        let updated_at_unix_secs = i64::try_from(usage.updated_at_unix_secs).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "usage.updated_at_unix_secs out of range: {}",
                usage.updated_at_unix_secs
            ))
        })?;

        Ok(Self {
            usage,
            prepared,
            input_tokens,
            output_tokens,
            total_tokens,
            input_output_total_tokens,
            input_context_tokens,
            cache_creation_input_tokens,
            cache_creation_ephemeral_5m_input_tokens,
            cache_creation_ephemeral_1h_input_tokens,
            cache_read_input_tokens,
            response_time_ms,
            first_byte_time_ms,
            routing_candidate_index,
            finalized_at_unix_secs,
            created_at_unix_ms,
            updated_at_unix_secs,
        })
    }
}

fn checked_pending_usage_sum(values: &[i32]) -> Result<i32, DataLayerError> {
    let value = values
        .iter()
        .try_fold(0_i64, |total, value| total.checked_add(i64::from(*value)))
        .ok_or_else(|| {
            DataLayerError::UnexpectedValue("pending usage token total overflowed".to_string())
        })?;
    i32::try_from(value).map_err(|_| {
        DataLayerError::UnexpectedValue(format!(
            "pending usage token total exceeds integer range: {value}"
        ))
    })
}

impl PreparedFirstByteUsage {
    fn try_from_usage(usage: UpsertUsageRecord) -> Result<Self, DataLayerError> {
        usage.validate()?;
        if usage.status != "streaming" || usage.billing_status != "pending" {
            return Err(DataLayerError::InvalidInput(
                "first-byte usage upsert requires streaming status with pending billing"
                    .to_string(),
            ));
        }

        let usage = sanitize_usage_for_persistence(usage);
        let request_metadata_json = json_bind_text(usage.request_metadata.as_ref())?;
        let response_time_ms = usage.response_time_ms.map(to_i32).transpose()?;
        let first_byte_time_ms = usage.first_byte_time_ms.map(to_i32).transpose()?;
        let created_at_unix_ms = usage.created_at_unix_ms.map(|value| value as f64);
        let updated_at_unix_secs = i64::try_from(usage.updated_at_unix_secs).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "usage.updated_at_unix_secs out of range: {}",
                usage.updated_at_unix_secs
            ))
        })?;

        Ok(Self {
            usage,
            request_metadata_json,
            response_time_ms,
            first_byte_time_ms,
            created_at_unix_ms,
            updated_at_unix_secs,
        })
    }
}

fn partition_first_byte_usages(
    usages: Vec<UpsertUsageRecord>,
) -> Result<PartitionedFirstByteUsages, DataLayerError> {
    let mut request_id_counts = BTreeMap::<String, usize>::new();
    for usage in &usages {
        *request_id_counts
            .entry(usage.request_id.clone())
            .or_default() += 1;
    }

    let mut batch_rows = Vec::new();
    let mut fallback_rows = Vec::new();
    for (sequence, usage) in usages.into_iter().enumerate() {
        let original_usage = usage.clone();
        let prepared = PreparedFirstByteUsage::try_from_usage(usage)?;
        if request_id_counts
            .get(&prepared.usage.request_id)
            .copied()
            .unwrap_or_default()
            == 1
        {
            batch_rows.push(prepared);
        } else {
            // Duplicate rows are replayed through the canonical upsert, which owns the
            // persistence sanitizer. Keep the original metadata here so replay semantics remain
            // lossless up to that boundary.
            fallback_rows.push((sequence, original_usage));
        }
    }
    Ok((batch_rows, fallback_rows))
}

impl SqlxUsageReadRepository {
    pub fn new(pool: PgPool) -> Self {
        let tx_runner = PostgresTransactionRunner::new(pool.clone());
        let overview_projection_reads = !std::env::var("AETHER_OVERVIEW_PROJECTION_READS")
            .is_ok_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "false" | "0" | "off"
                )
            });
        Self {
            pool,
            tx_runner,
            overview_projection_reads,
        }
    }

    pub fn with_overview_projection_reads(mut self, enabled: bool) -> Self {
        self.overview_projection_reads = enabled;
        self
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn transaction_runner(&self) -> &PostgresTransactionRunner {
        &self.tx_runner
    }
}

mod counters_repo;
mod dashboard_reads_repo;
mod dashboard_repo;
mod metrics_repo;
mod records_repo;
mod series_repo;
mod summaries_repo;
mod totals_repo;
mod writes_repo;

impl SqlxUsageReadRepository {
    pub async fn summarize_usage_daily_actual_cost_rollups(
        &self,
        query: &UsageDailyActualCostRollupQuery,
    ) -> Result<Vec<StoredUsageDailyActualCostRollup>, DataLayerError> {
        if query.finalized_from_unix_secs >= query.finalized_until_unix_secs {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            r#"
SELECT u.user_id,
       u.api_key_id,
       CASE
         WHEN (u.request_metadata->>'api_key_is_standalone') IN ('true', 'false')
         THEN (u.request_metadata->>'api_key_is_standalone')::boolean
         ELSE FALSE
       END AS api_key_is_standalone,
       SUM(CAST(u.actual_total_cost_usd AS DOUBLE PRECISION)) AS actual_total_cost_usd
FROM "usage" AS u
WHERE u.status = 'completed'
  AND u.finalized_at >= TO_TIMESTAMP($1::double precision)
  AND u.finalized_at < TO_TIMESTAMP($2::double precision)
  AND u.api_key_id IS NOT NULL
  AND BTRIM(u.api_key_id) <> ''
  AND CAST(u.actual_total_cost_usd AS DOUBLE PRECISION) > 0
GROUP BY u.user_id, u.api_key_id, 3
"#,
        )
        .bind(query.finalized_from_unix_secs as f64)
        .bind(query.finalized_until_unix_secs as f64)
        .fetch_all(&self.pool)
        .await
        .map_postgres_err()?;
        rows.into_iter()
            .map(|row| {
                Ok(StoredUsageDailyActualCostRollup {
                    user_id: row.try_get("user_id").map_postgres_err()?,
                    api_key_id: row.try_get("api_key_id").map_postgres_err()?,
                    api_key_is_standalone: row
                        .try_get("api_key_is_standalone")
                        .map_postgres_err()?,
                    actual_total_cost_usd: row
                        .try_get("actual_total_cost_usd")
                        .map_postgres_err()?,
                })
            })
            .collect()
    }
}

impl SqlxUsageReadRepository {
    pub fn supports_first_byte_usage_fast_path(&self) -> bool {
        true
    }

    pub fn supports_first_byte_usage_batch(&self) -> bool {
        true
    }

    pub fn supports_pending_usage_batch(&self) -> bool {
        true
    }

    pub async fn preview_usage_cleanup(
        &self,
        window: &UsageCleanupWindow,
        targets: UsageCleanupTargets,
        mode: UsageCleanupExecutionMode,
    ) -> Result<crate::contracts::repository::usage::UsageCleanupPreviewCounts, DataLayerError>
    {
        cleanup::preview_usage_cleanup_impl(&self.pool, window, targets, mode).await
    }
}

struct StalePendingUsageRow {
    request_id: String,
    billing_status: String,
}

struct FailedCandidateCleanupInfo {
    status_code: Option<u16>,
}

fn resolve_stale_pending_status_code(candidate: Option<&FailedCandidateCleanupInfo>) -> u16 {
    candidate
        .and_then(|info| info.status_code)
        .unwrap_or(if candidate.is_some() { 502 } else { 504 })
}

async fn find_usage_by_request_id_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_id: &str,
) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
    sqlx::query(FIND_BY_REQUEST_ID_SQL)
        .bind(request_id)
        .fetch_optional(&mut **tx)
        .await
        .map_postgres_err()?
        .map(|row| map_usage_row(&row, false))
        .transpose()
}

async fn lock_usage_request_id_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_id: &str,
) -> Result<(), DataLayerError> {
    sqlx::query(LOCK_USAGE_REQUEST_ID_SQL)
        .bind(request_id)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn lock_usage_request_ids_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_ids: &[String],
) -> Result<(), DataLayerError> {
    if request_ids.is_empty() {
        return Ok(());
    }
    debug_assert!(request_ids.windows(2).all(|ids| ids[0] < ids[1]));
    sqlx::query(LOCK_USAGE_REQUEST_IDS_SQL)
        .bind(request_ids)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn lock_and_find_usage_provider_contributions_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_ids: &[String],
) -> Result<BTreeMap<String, InsertedPendingUsage>, DataLayerError> {
    if request_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    // Keep locking and reading in separate statements. Under READ COMMITTED, a statement that
    // waits for an advisory lock retains its earlier snapshot and cannot safely read the row that
    // the lock holder just committed.
    lock_usage_request_ids_in_tx(tx, request_ids).await?;
    let rows = sqlx::query(FIND_USAGE_PROVIDER_CONTRIBUTIONS_SQL)
        .bind(request_ids)
        .fetch_all(&mut **tx)
        .await
        .map_postgres_err()?;
    let mut contributions = BTreeMap::new();
    for row in rows {
        let request_id = row.try_get::<String, _>("request_id").map_postgres_err()?;
        let created_at_unix_secs = row
            .try_get::<i64, _>("created_at_unix_secs")
            .map_postgres_err()?;
        contributions.insert(
            request_id.clone(),
            InsertedPendingUsage {
                request_id,
                provider_api_key_id: row.try_get("provider_api_key_id").map_postgres_err()?,
                created_at_unix_secs: u64::try_from(created_at_unix_secs).map_err(|_| {
                    DataLayerError::UnexpectedValue(format!(
                        "first-byte existing usage created_at is negative: {created_at_unix_secs}"
                    ))
                })?,
            },
        );
    }
    Ok(contributions)
}

fn pending_provider_api_key_contribution(
    usage: &InsertedPendingUsage,
) -> Option<ProviderApiKeyUsageContribution> {
    let key_id = usage
        .provider_api_key_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_string();
    Some(ProviderApiKeyUsageContribution {
        key_id,
        request_count: 1,
        success_count: 0,
        error_count: 0,
        total_tokens: 0,
        total_cost_usd: 0.0,
        total_response_time_ms: 0,
        last_used_at_unix_secs: Some(usage.created_at_unix_secs),
        usage_created_at_unix_secs: Some(usage.created_at_unix_secs),
    })
}

#[derive(Debug, Clone, PartialEq)]
struct ProviderApiKeyUsageTransition {
    request_id: String,
    key_id: String,
    delta: ProviderApiKeyUsageDelta,
}

fn first_byte_provider_contribution_transitions(
    before: Option<&InsertedPendingUsage>,
    after: &InsertedPendingUsage,
) -> Vec<ProviderApiKeyUsageTransition> {
    let request_id = after.request_id.as_str();
    let before_contribution = before.and_then(pending_provider_api_key_contribution);
    let after_contribution = pending_provider_api_key_contribution(after);
    let mut transitions = Vec::with_capacity(2);

    match (before_contribution.as_ref(), after_contribution.as_ref()) {
        (Some(before), Some(after)) if before.key_id == after.key_id => {
            let delta = ProviderApiKeyUsageDelta::between(before, after);
            if !delta.is_noop() {
                transitions.push(ProviderApiKeyUsageTransition {
                    request_id: request_id.to_string(),
                    key_id: after.key_id.clone(),
                    delta,
                });
            }
        }
        _ => {
            if let Some(before) = before_contribution.as_ref() {
                let delta = ProviderApiKeyUsageDelta::removal(before);
                if !delta.is_noop() {
                    transitions.push(ProviderApiKeyUsageTransition {
                        request_id: request_id.to_string(),
                        key_id: before.key_id.clone(),
                        delta,
                    });
                }
            }
            if let Some(after) = after_contribution.as_ref() {
                let delta = ProviderApiKeyUsageDelta::addition(after);
                if !delta.is_noop() {
                    transitions.push(ProviderApiKeyUsageTransition {
                        request_id: request_id.to_string(),
                        key_id: after.key_id.clone(),
                        delta,
                    });
                }
            }
        }
    }
    transitions
}

fn prepare_first_byte_provider_contribution_transitions(
    before: &BTreeMap<String, InsertedPendingUsage>,
    updated: &[InsertedPendingUsage],
) -> Result<Vec<PreparedUsageCounterDeltaInsert>, DataLayerError> {
    let mut prepared = Vec::with_capacity(updated.len());
    for after in updated {
        for transition in
            first_byte_provider_contribution_transitions(before.get(&after.request_id), after)
        {
            let input = UsageCounterDeltaInsert {
                request_id: &transition.request_id,
                kind: USAGE_COUNTER_KIND_PROVIDER_API_KEY,
                target_id: &transition.key_id,
                target_tunnel_generation: None,
                request_count_delta: transition.delta.request_count,
                total_requests_delta: 0,
                success_count_delta: transition.delta.success_count,
                error_count_delta: transition.delta.error_count,
                total_tokens_delta: transition.delta.total_tokens,
                total_cost_usd_delta: transition.delta.total_cost_usd,
                total_response_time_ms_delta: transition.delta.total_response_time_ms,
                last_used_at_unix_secs: None,
                last_used_ip: None,
                candidate_last_used_at_unix_secs: transition.delta.candidate_last_used_at_unix_secs,
                removed_last_used_at_unix_secs: transition.delta.removed_last_used_at_unix_secs,
                usage_created_at_unix_secs: transition.delta.usage_created_at_unix_secs,
            };
            if let Some(input) = prepare_usage_counter_delta_insert(input)? {
                prepared.push(input);
            }
        }
    }
    Ok(prepared)
}

async fn enqueue_first_byte_provider_contribution_transition_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    before: Option<&InsertedPendingUsage>,
    after: &InsertedPendingUsage,
) -> Result<(), DataLayerError> {
    for transition in first_byte_provider_contribution_transitions(before, after) {
        enqueue_provider_api_key_usage_delta_in_tx(
            tx,
            &transition.request_id,
            &transition.key_id,
            &transition.delta,
        )
        .await?;
    }
    Ok(())
}

fn map_inserted_pending_usage(
    row: PgRow,
    context: &str,
) -> Result<InsertedPendingUsage, DataLayerError> {
    let created_at_unix_secs = row
        .try_get::<i64, _>("created_at_unix_secs")
        .map_postgres_err()?;
    Ok(InsertedPendingUsage {
        request_id: row.try_get("request_id").map_postgres_err()?,
        provider_api_key_id: row.try_get("provider_api_key_id").map_postgres_err()?,
        created_at_unix_secs: u64::try_from(created_at_unix_secs).map_err(|_| {
            DataLayerError::UnexpectedValue(format!(
                "{context} created_at is negative: {created_at_unix_secs}"
            ))
        })?,
    })
}

struct UsageCounterDeltaRow {
    id: String,
    kind: String,
    target_id: String,
    request_count_delta: i64,
    total_requests_delta: i64,
    success_count_delta: i64,
    error_count_delta: i64,
    total_tokens_delta: i64,
    total_cost_usd_delta: f64,
    total_response_time_ms_delta: i64,
    last_used_at_unix_secs: Option<u64>,
    last_used_ip: Option<String>,
    candidate_last_used_at_unix_secs: Option<u64>,
    removed_last_used_at_unix_secs: Option<u64>,
    usage_created_at_unix_secs: Option<u64>,
}

#[derive(Default)]
struct UsageCounterDeltaAggregates {
    api_keys: BTreeMap<String, ApiKeyUsageDelta>,
    provider_api_keys: BTreeMap<String, ProviderApiKeyUsageDelta>,
    models: BTreeMap<String, ModelUsageDelta>,
    provider_monthly: BTreeMap<String, f64>,
    management_tokens: BTreeMap<String, ManagementTokenCounterDelta>,
    api_key_last_used: BTreeMap<String, ApiKeyLastUsedDelta>,
}

impl UsageCounterDeltaAggregates {
    fn from_rows(rows: &[UsageCounterDeltaRow]) -> Result<Self, DataLayerError> {
        let mut aggregates = Self::default();
        for row in rows {
            if !row.total_cost_usd_delta.is_finite() {
                return Err(DataLayerError::UnexpectedValue(format!(
                    "usage_counter_deltas.total_cost_usd_delta is not finite for {}",
                    row.id
                )));
            }
            match row.kind.as_str() {
                USAGE_COUNTER_KIND_API_KEY => {
                    let entry = aggregates
                        .api_keys
                        .entry(row.target_id.clone())
                        .or_default();
                    entry.total_requests += row.total_requests_delta;
                    entry.total_tokens += row.total_tokens_delta;
                    entry.total_cost_usd += row.total_cost_usd_delta;
                    merge_optional_max(
                        &mut entry.candidate_last_used_at_unix_secs,
                        row.candidate_last_used_at_unix_secs,
                    );
                    merge_optional_max(
                        &mut entry.removed_last_used_at_unix_secs,
                        row.removed_last_used_at_unix_secs,
                    );
                }
                USAGE_COUNTER_KIND_PROVIDER_API_KEY => {
                    let entry = aggregates
                        .provider_api_keys
                        .entry(row.target_id.clone())
                        .or_default();
                    entry.request_count += row.request_count_delta;
                    entry.success_count += row.success_count_delta;
                    entry.error_count += row.error_count_delta;
                    entry.total_tokens += row.total_tokens_delta;
                    entry.total_cost_usd += row.total_cost_usd_delta;
                    entry.total_response_time_ms += row.total_response_time_ms_delta;
                    merge_optional_max(
                        &mut entry.candidate_last_used_at_unix_secs,
                        row.candidate_last_used_at_unix_secs,
                    );
                    merge_optional_max(
                        &mut entry.removed_last_used_at_unix_secs,
                        row.removed_last_used_at_unix_secs,
                    );
                    merge_optional_max(
                        &mut entry.usage_created_at_unix_secs,
                        row.usage_created_at_unix_secs,
                    );
                }
                USAGE_COUNTER_KIND_MODEL => {
                    let entry = aggregates.models.entry(row.target_id.clone()).or_default();
                    entry.request_count += row.request_count_delta;
                }
                USAGE_COUNTER_KIND_PROVIDER_MONTHLY => {
                    let entry = aggregates
                        .provider_monthly
                        .entry(row.target_id.clone())
                        .or_default();
                    *entry += row.total_cost_usd_delta;
                }
                USAGE_COUNTER_KIND_MANAGEMENT_TOKEN => {
                    let entry = aggregates
                        .management_tokens
                        .entry(row.target_id.clone())
                        .or_insert(ManagementTokenCounterDelta {
                            token_id: row.target_id.clone(),
                            usage_count_delta: 0,
                            last_used_at_unix_secs: None,
                            last_used_ip: None,
                        });
                    entry.usage_count_delta += row.request_count_delta;
                    merge_latest_optional_timestamp_with_value(
                        &mut entry.last_used_at_unix_secs,
                        &mut entry.last_used_ip,
                        row.last_used_at_unix_secs,
                        row.last_used_ip.clone(),
                    );
                }
                USAGE_COUNTER_KIND_API_KEY_LAST_USED => {
                    let Some(last_used_at_unix_secs) = row.last_used_at_unix_secs else {
                        continue;
                    };
                    let entry = aggregates
                        .api_key_last_used
                        .entry(row.target_id.clone())
                        .or_insert(ApiKeyLastUsedDelta {
                            api_key_id: row.target_id.clone(),
                            last_used_at_unix_secs,
                        });
                    if last_used_at_unix_secs > entry.last_used_at_unix_secs {
                        entry.last_used_at_unix_secs = last_used_at_unix_secs;
                    }
                }
                other => {
                    return Err(DataLayerError::UnexpectedValue(format!(
                        "unknown usage counter delta kind: {other}"
                    )));
                }
            }
        }
        Ok(aggregates)
    }
}

fn merge_optional_max(target: &mut Option<u64>, value: Option<u64>) {
    if let Some(value) = value {
        if target.is_none_or(|current| value > current) {
            *target = Some(value);
        }
    }
}

fn merge_latest_optional_timestamp_with_value(
    target_timestamp: &mut Option<u64>,
    target_value: &mut Option<String>,
    timestamp: Option<u64>,
    value: Option<String>,
) {
    let Some(timestamp) = timestamp else {
        return;
    };
    if target_timestamp.is_none_or(|current| timestamp >= current) {
        *target_timestamp = Some(timestamp);
        if value
            .as_deref()
            .map(str::trim)
            .is_some_and(|v| !v.is_empty())
        {
            *target_value = value;
        }
    }
}

fn optional_unix_secs_to_i64(
    field_name: &str,
    value: Option<u64>,
) -> Result<Option<i64>, DataLayerError> {
    value
        .map(|value| {
            i64::try_from(value).map_err(|_| {
                DataLayerError::UnexpectedValue(format!("{field_name} exceeds i64: {value}"))
            })
        })
        .transpose()
}

fn optional_i64_to_unix_secs(
    field_name: &str,
    value: Option<i64>,
) -> Result<Option<u64>, DataLayerError> {
    value
        .map(|value| {
            u64::try_from(value).map_err(|_| {
                DataLayerError::UnexpectedValue(format!("{field_name} is negative: {value}"))
            })
        })
        .transpose()
}

async fn enqueue_api_key_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_id: &str,
    api_key_id: &str,
    delta: &ApiKeyUsageDelta,
) -> Result<(), DataLayerError> {
    if api_key_id.trim().is_empty() || delta.is_noop() {
        return Ok(());
    }
    let total_cost_usd_delta = if delta.total_cost_usd.is_finite() {
        delta.total_cost_usd
    } else {
        0.0
    };
    insert_usage_counter_delta_in_tx(
        tx,
        UsageCounterDeltaInsert {
            request_id,
            kind: USAGE_COUNTER_KIND_API_KEY,
            target_id: api_key_id,
            target_tunnel_generation: None,
            request_count_delta: 0,
            total_requests_delta: delta.total_requests,
            success_count_delta: 0,
            error_count_delta: 0,
            total_tokens_delta: delta.total_tokens,
            total_cost_usd_delta,
            total_response_time_ms_delta: 0,
            last_used_at_unix_secs: None,
            last_used_ip: None,
            candidate_last_used_at_unix_secs: delta.candidate_last_used_at_unix_secs,
            removed_last_used_at_unix_secs: delta.removed_last_used_at_unix_secs,
            usage_created_at_unix_secs: None,
        },
    )
    .await
}

async fn enqueue_model_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_id: &str,
    model: &str,
    delta: &ModelUsageDelta,
) -> Result<(), DataLayerError> {
    if model.trim().is_empty() || delta.is_noop() {
        return Ok(());
    }
    insert_usage_counter_delta_in_tx(
        tx,
        UsageCounterDeltaInsert {
            request_id,
            kind: USAGE_COUNTER_KIND_MODEL,
            target_id: model,
            target_tunnel_generation: None,
            request_count_delta: delta.request_count,
            total_requests_delta: 0,
            success_count_delta: 0,
            error_count_delta: 0,
            total_tokens_delta: 0,
            total_cost_usd_delta: 0.0,
            total_response_time_ms_delta: 0,
            last_used_at_unix_secs: None,
            last_used_ip: None,
            candidate_last_used_at_unix_secs: None,
            removed_last_used_at_unix_secs: None,
            usage_created_at_unix_secs: None,
        },
    )
    .await
}

async fn enqueue_provider_api_key_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    request_id: &str,
    key_id: &str,
    delta: &ProviderApiKeyUsageDelta,
) -> Result<(), DataLayerError> {
    if key_id.trim().is_empty() || delta.is_noop() {
        return Ok(());
    }
    let total_cost_usd_delta = if delta.total_cost_usd.is_finite() {
        delta.total_cost_usd
    } else {
        0.0
    };
    insert_usage_counter_delta_in_tx(
        tx,
        UsageCounterDeltaInsert {
            request_id,
            kind: USAGE_COUNTER_KIND_PROVIDER_API_KEY,
            target_id: key_id,
            target_tunnel_generation: None,
            request_count_delta: delta.request_count,
            total_requests_delta: 0,
            success_count_delta: delta.success_count,
            error_count_delta: delta.error_count,
            total_tokens_delta: delta.total_tokens,
            total_cost_usd_delta,
            total_response_time_ms_delta: delta.total_response_time_ms,
            last_used_at_unix_secs: None,
            last_used_ip: None,
            candidate_last_used_at_unix_secs: delta.candidate_last_used_at_unix_secs,
            removed_last_used_at_unix_secs: delta.removed_last_used_at_unix_secs,
            usage_created_at_unix_secs: delta.usage_created_at_unix_secs,
        },
    )
    .await
}

struct UsageCounterDeltaInsert<'a> {
    request_id: &'a str,
    kind: &'a str,
    target_id: &'a str,
    target_tunnel_generation: Option<&'a str>,
    request_count_delta: i64,
    total_requests_delta: i64,
    success_count_delta: i64,
    error_count_delta: i64,
    total_tokens_delta: i64,
    total_cost_usd_delta: f64,
    total_response_time_ms_delta: i64,
    last_used_at_unix_secs: Option<u64>,
    last_used_ip: Option<&'a str>,
    candidate_last_used_at_unix_secs: Option<u64>,
    removed_last_used_at_unix_secs: Option<u64>,
    usage_created_at_unix_secs: Option<u64>,
}

#[derive(Debug)]
struct PreparedUsageCounterDeltaInsert {
    id: String,
    request_id: String,
    kind: String,
    target_id: String,
    target_tunnel_generation: Option<String>,
    request_count_delta: i64,
    total_requests_delta: i64,
    success_count_delta: i64,
    error_count_delta: i64,
    total_tokens_delta: i64,
    total_cost_usd_delta: f64,
    total_response_time_ms_delta: i64,
    last_used_at_unix_secs: Option<i64>,
    last_used_ip: Option<String>,
    candidate_last_used_at_unix_secs: Option<i64>,
    removed_last_used_at_unix_secs: Option<i64>,
    usage_created_at_unix_secs: Option<i64>,
}

fn prepare_usage_counter_delta_insert(
    input: UsageCounterDeltaInsert<'_>,
) -> Result<Option<PreparedUsageCounterDeltaInsert>, DataLayerError> {
    let request_id = input.request_id.trim();
    let target_id = input.target_id.trim();
    if request_id.is_empty() || target_id.is_empty() {
        return Ok(None);
    }
    let candidate_last_used_at_unix_secs = optional_unix_secs_to_i64(
        "usage counter candidate_last_used_at_unix_secs",
        input.candidate_last_used_at_unix_secs,
    )?;
    let removed_last_used_at_unix_secs = optional_unix_secs_to_i64(
        "usage counter removed_last_used_at_unix_secs",
        input.removed_last_used_at_unix_secs,
    )?;
    let usage_created_at_unix_secs = optional_unix_secs_to_i64(
        "usage counter usage_created_at_unix_secs",
        input.usage_created_at_unix_secs,
    )?;
    let last_used_at_unix_secs = optional_unix_secs_to_i64(
        "usage counter last_used_at_unix_secs",
        input.last_used_at_unix_secs,
    )?;
    let total_cost_usd_delta = if input.total_cost_usd_delta.is_finite() {
        input.total_cost_usd_delta
    } else {
        0.0
    };

    Ok(Some(PreparedUsageCounterDeltaInsert {
        id: Uuid::new_v4().to_string(),
        request_id: request_id.to_string(),
        kind: input.kind.to_string(),
        target_id: target_id.to_string(),
        target_tunnel_generation: input
            .target_tunnel_generation
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        request_count_delta: input.request_count_delta,
        total_requests_delta: input.total_requests_delta,
        success_count_delta: input.success_count_delta,
        error_count_delta: input.error_count_delta,
        total_tokens_delta: input.total_tokens_delta,
        total_cost_usd_delta,
        total_response_time_ms_delta: input.total_response_time_ms_delta,
        last_used_at_unix_secs,
        last_used_ip: input
            .last_used_ip
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        candidate_last_used_at_unix_secs,
        removed_last_used_at_unix_secs,
        usage_created_at_unix_secs,
    }))
}

async fn insert_usage_counter_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    input: UsageCounterDeltaInsert<'_>,
) -> Result<(), DataLayerError> {
    let Some(input) = prepare_usage_counter_delta_insert(input)? else {
        return Ok(());
    };

    sqlx::query(INSERT_USAGE_COUNTER_DELTA_SQL)
        .bind(input.id)
        .bind(input.request_id)
        .bind(input.kind)
        .bind(input.target_id)
        .bind(input.target_tunnel_generation)
        .bind(input.request_count_delta)
        .bind(input.total_requests_delta)
        .bind(input.success_count_delta)
        .bind(input.error_count_delta)
        .bind(input.total_tokens_delta)
        .bind(input.total_cost_usd_delta)
        .bind(input.total_response_time_ms_delta)
        .bind(input.last_used_at_unix_secs)
        .bind(input.last_used_ip)
        .bind(input.candidate_last_used_at_unix_secs)
        .bind(input.removed_last_used_at_unix_secs)
        .bind(input.usage_created_at_unix_secs)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn insert_usage_counter_deltas_batch_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    inputs: &[PreparedUsageCounterDeltaInsert],
) -> Result<(), DataLayerError> {
    for chunk in inputs.chunks(USAGE_COUNTER_DELTA_INSERT_BATCH_SIZE) {
        let mut builder = QueryBuilder::<Postgres>::new(INSERT_USAGE_COUNTER_DELTAS_PREFIX_SQL);
        builder.push_values(chunk, |mut values, input| {
            values
                .push_bind(input.id.clone())
                .push_bind(input.request_id.clone())
                .push_bind(input.kind.clone())
                .push_bind(input.target_id.clone())
                .push_bind(input.target_tunnel_generation.clone())
                .push_bind(input.request_count_delta)
                .push_bind(input.total_requests_delta)
                .push_bind(input.success_count_delta)
                .push_bind(input.error_count_delta)
                .push_bind(input.total_tokens_delta)
                .push_bind(input.total_cost_usd_delta)
                .push_bind(input.total_response_time_ms_delta)
                .push_bind(input.last_used_at_unix_secs)
                .push_bind(input.last_used_ip.clone())
                .push_bind(input.candidate_last_used_at_unix_secs)
                .push_bind(input.removed_last_used_at_unix_secs)
                .push_bind(input.usage_created_at_unix_secs);
        });
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
    }
    Ok(())
}

async fn claim_usage_counter_deltas_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    batch_size: i64,
) -> Result<Vec<UsageCounterDeltaRow>, DataLayerError> {
    let rows = sqlx::query(CLAIM_USAGE_COUNTER_DELTAS_SQL)
        .bind(batch_size)
        .fetch_all(&mut **tx)
        .await
        .map_postgres_err()?;
    rows.iter().map(map_usage_counter_delta_row).collect()
}

async fn try_lock_usage_counter_flush_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
) -> Result<bool, DataLayerError> {
    sqlx::query_scalar::<_, bool>(TRY_LOCK_USAGE_COUNTER_FLUSH_SQL)
        .fetch_one(&mut **tx)
        .await
        .map_postgres_err()
}

fn map_usage_counter_delta_row(row: &PgRow) -> Result<UsageCounterDeltaRow, DataLayerError> {
    Ok(UsageCounterDeltaRow {
        id: row.try_get::<String, _>("id").map_postgres_err()?,
        kind: row.try_get::<String, _>("kind").map_postgres_err()?,
        target_id: row.try_get::<String, _>("target_id").map_postgres_err()?,
        request_count_delta: row
            .try_get::<i64, _>("request_count_delta")
            .map_postgres_err()?,
        total_requests_delta: row
            .try_get::<i64, _>("total_requests_delta")
            .map_postgres_err()?,
        success_count_delta: row
            .try_get::<i64, _>("success_count_delta")
            .map_postgres_err()?,
        error_count_delta: row
            .try_get::<i64, _>("error_count_delta")
            .map_postgres_err()?,
        total_tokens_delta: row
            .try_get::<i64, _>("total_tokens_delta")
            .map_postgres_err()?,
        total_cost_usd_delta: row
            .try_get::<f64, _>("total_cost_usd_delta")
            .map_postgres_err()?,
        total_response_time_ms_delta: row
            .try_get::<i64, _>("total_response_time_ms_delta")
            .map_postgres_err()?,
        last_used_at_unix_secs: optional_i64_to_unix_secs(
            "usage_counter_deltas.last_used_at_unix_secs",
            row.try_get::<Option<i64>, _>("last_used_at_unix_secs")
                .map_postgres_err()?,
        )?,
        last_used_ip: row
            .try_get::<Option<String>, _>("last_used_ip")
            .map_postgres_err()?,
        candidate_last_used_at_unix_secs: optional_i64_to_unix_secs(
            "usage_counter_deltas.candidate_last_used_at_unix_secs",
            row.try_get::<Option<i64>, _>("candidate_last_used_at_unix_secs")
                .map_postgres_err()?,
        )?,
        removed_last_used_at_unix_secs: optional_i64_to_unix_secs(
            "usage_counter_deltas.removed_last_used_at_unix_secs",
            row.try_get::<Option<i64>, _>("removed_last_used_at_unix_secs")
                .map_postgres_err()?,
        )?,
        usage_created_at_unix_secs: optional_i64_to_unix_secs(
            "usage_counter_deltas.usage_created_at_unix_secs",
            row.try_get::<Option<i64>, _>("usage_created_at_unix_secs")
                .map_postgres_err()?,
        )?,
    })
}

async fn mark_usage_counter_deltas_processed_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    row_ids: &[String],
) -> Result<(), DataLayerError> {
    if row_ids.is_empty() {
        return Ok(());
    }
    sqlx::query(MARK_USAGE_COUNTER_DELTAS_PROCESSED_SQL)
        .bind(row_ids)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn cleanup_processed_usage_counter_deltas_with_pool(
    pool: &PgPool,
    cutoff_unix_secs: u64,
    batch_size: usize,
) -> Result<usize, DataLayerError> {
    if batch_size == 0 {
        return Ok(0);
    }
    let cutoff = i64::try_from(cutoff_unix_secs).map_err(|_| {
        DataLayerError::InvalidInput(format!(
            "usage counter cleanup cutoff exceeds i64: {cutoff_unix_secs}"
        ))
    })?;
    let limit = i64::try_from(batch_size).map_err(|_| {
        DataLayerError::InvalidInput(format!(
            "usage counter cleanup batch size is out of range: {batch_size}"
        ))
    })?;

    let deleted = sqlx::query(DELETE_PROCESSED_USAGE_COUNTER_DELTAS_SQL)
        .bind(cutoff)
        .bind(limit)
        .execute(pool)
        .await
        .map_postgres_err()?
        .rows_affected();
    Ok(usize::try_from(deleted).unwrap_or(usize::MAX))
}

async fn apply_api_key_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    api_key_id: &str,
    delta: &ApiKeyUsageDelta,
) -> Result<(), DataLayerError> {
    if api_key_id.trim().is_empty() {
        return Ok(());
    }
    if delta.is_noop() {
        return Ok(());
    }

    let total_cost_usd_delta = if delta.total_cost_usd.is_finite() {
        delta.total_cost_usd
    } else {
        0.0
    };

    sqlx::query(APPLY_API_KEY_USAGE_DELTA_SQL)
        .bind(api_key_id)
        .bind(delta.total_requests)
        .bind(delta.total_tokens)
        .bind(total_cost_usd_delta)
        .bind(
            delta
                .candidate_last_used_at_unix_secs
                .map(|value| value as f64),
        )
        .bind(
            delta
                .removed_last_used_at_unix_secs
                .map(|value| value as f64),
        )
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn apply_global_model_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    model: &str,
    delta: &ModelUsageDelta,
) -> Result<(), DataLayerError> {
    if model.trim().is_empty() {
        return Ok(());
    }
    if delta.is_noop() {
        return Ok(());
    }

    sqlx::query(APPLY_GLOBAL_MODEL_USAGE_DELTA_SQL)
        .bind(model)
        .bind(delta.request_count)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn apply_provider_api_key_main_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    key_id: &str,
    delta: &ProviderApiKeyUsageDelta,
) -> Result<(), DataLayerError> {
    if key_id.trim().is_empty() {
        return Ok(());
    }
    if delta.is_noop() {
        return Ok(());
    }

    let total_cost_usd_delta = if delta.total_cost_usd.is_finite() {
        delta.total_cost_usd
    } else {
        0.0
    };

    sqlx::query(APPLY_PROVIDER_API_KEY_USAGE_DELTA_SQL)
        .bind(key_id)
        .bind(delta.request_count)
        .bind(delta.success_count)
        .bind(delta.error_count)
        .bind(delta.total_tokens)
        .bind(total_cost_usd_delta)
        .bind(delta.total_response_time_ms)
        .bind(
            delta
                .candidate_last_used_at_unix_secs
                .map(|value| value as f64),
        )
        .bind(
            delta
                .removed_last_used_at_unix_secs
                .map(|value| value as f64),
        )
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn apply_provider_monthly_usage_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    provider_id: &str,
    total_cost_usd_delta: f64,
) -> Result<(), DataLayerError> {
    if provider_id.trim().is_empty() || total_cost_usd_delta == 0.0 {
        return Ok(());
    }
    if !total_cost_usd_delta.is_finite() {
        return Err(DataLayerError::UnexpectedValue(format!(
            "providers.monthly_used_usd delta is not finite for {provider_id}"
        )));
    }

    sqlx::query(APPLY_PROVIDER_MONTHLY_USAGE_DELTA_SQL)
        .bind(provider_id)
        .bind(total_cost_usd_delta)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn apply_management_token_counter_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    token_id: &str,
    delta: &ManagementTokenCounterDelta,
) -> Result<(), DataLayerError> {
    if delta.is_noop() || token_id.trim().is_empty() {
        return Ok(());
    }
    let last_used_at = delta.last_used_at_unix_secs.map(|value| value as f64);

    sqlx::query(APPLY_MANAGEMENT_TOKEN_COUNTER_DELTA_SQL)
        .bind(token_id)
        .bind(delta.usage_count_delta)
        .bind(last_used_at)
        .bind(delta.last_used_ip.as_deref())
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

async fn apply_api_key_last_used_delta_in_tx(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    api_key_id: &str,
    delta: &ApiKeyLastUsedDelta,
) -> Result<(), DataLayerError> {
    if delta.is_noop() || api_key_id.trim().is_empty() {
        return Ok(());
    }

    sqlx::query(APPLY_API_KEY_LAST_USED_DELTA_SQL)
        .bind(api_key_id)
        .bind(delta.last_used_at_unix_secs as f64)
        .execute(&mut **tx)
        .await
        .map_postgres_err()?;
    Ok(())
}

// Build the usage read model from the split storage layout.
//
// Query projections already prefer the newer audit/snapshot owners and only fall back to
// deprecated `public.usage` mirror columns for historical rows that predate the split schema.
//
// Some read paths intentionally project only the core usage fields. For the newer adjunct
// audit/snapshot columns, treat a missing projection the same as SQL NULL so older callers and
// partial rollouts do not fail the whole read.
fn row_try_get_optional<T>(
    row: &sqlx::postgres::PgRow,
    column: &str,
) -> Result<Option<T>, DataLayerError>
where
    for<'r> T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    match row.try_get::<Option<T>, _>(column) {
        Ok(value) => Ok(value),
        Err(sqlx::Error::ColumnNotFound(_)) => Ok(None),
        Err(error) => Err(postgres_error(error)),
    }
}

fn map_usage_row(
    row: &sqlx::postgres::PgRow,
    resolve_compressed_bodies: bool,
) -> Result<StoredRequestUsageAudit, DataLayerError> {
    let mut usage = StoredRequestUsageAudit::new(
        row.try_get("id").map_postgres_err()?,
        row.try_get("request_id").map_postgres_err()?,
        row.try_get("user_id").map_postgres_err()?,
        row.try_get("api_key_id").map_postgres_err()?,
        row.try_get("username").map_postgres_err()?,
        row.try_get("api_key_name").map_postgres_err()?,
        row.try_get("provider_name").map_postgres_err()?,
        row.try_get("model").map_postgres_err()?,
        row.try_get("target_model").map_postgres_err()?,
        row.try_get("provider_id").map_postgres_err()?,
        row.try_get("provider_endpoint_id").map_postgres_err()?,
        row.try_get("provider_api_key_id").map_postgres_err()?,
        row.try_get("request_type").map_postgres_err()?,
        row.try_get("api_format").map_postgres_err()?,
        row.try_get("api_family").map_postgres_err()?,
        row.try_get("endpoint_kind").map_postgres_err()?,
        row.try_get("endpoint_api_format").map_postgres_err()?,
        row.try_get("provider_api_family").map_postgres_err()?,
        row.try_get("provider_endpoint_kind").map_postgres_err()?,
        row.try_get("is_stream").map_postgres_err()?,
        row.try_get("input_tokens").map_postgres_err()?,
        row.try_get("output_tokens").map_postgres_err()?,
        row.try_get("total_tokens").map_postgres_err()?,
        row.try_get("total_cost_usd").map_postgres_err()?,
        row.try_get("actual_total_cost_usd").map_postgres_err()?,
        row.try_get("status_code").map_postgres_err()?,
        row.try_get("error_message").map_postgres_err()?,
        row.try_get("error_category").map_postgres_err()?,
        row.try_get("response_time_ms").map_postgres_err()?,
        row.try_get("first_byte_time_ms").map_postgres_err()?,
        row.try_get("status").map_postgres_err()?,
        row.try_get("billing_status").map_postgres_err()?,
        row.try_get("created_at_unix_ms").map_postgres_err()?,
        row.try_get("updated_at_unix_secs").map_postgres_err()?,
        row.try_get("finalized_at_unix_secs").map_postgres_err()?,
    )?;
    usage.cache_creation_input_tokens = row
        .try_get::<Option<i32>, _>("cache_creation_input_tokens")
        .map_postgres_err()?
        .map(|value| to_u64(value, "usage.cache_creation_input_tokens"))
        .transpose()?
        .unwrap_or_default();
    usage.cache_creation_ephemeral_5m_input_tokens = row
        .try_get::<Option<i32>, _>("cache_creation_ephemeral_5m_input_tokens")
        .map_postgres_err()?
        .map(|value| to_u64(value, "usage.cache_creation_ephemeral_5m_input_tokens"))
        .transpose()?
        .unwrap_or_default();
    usage.cache_creation_ephemeral_1h_input_tokens = row
        .try_get::<Option<i32>, _>("cache_creation_ephemeral_1h_input_tokens")
        .map_postgres_err()?
        .map(|value| to_u64(value, "usage.cache_creation_ephemeral_1h_input_tokens"))
        .transpose()?
        .unwrap_or_default();
    usage.cache_read_input_tokens = row
        .try_get::<Option<i32>, _>("cache_read_input_tokens")
        .map_postgres_err()?
        .map(|value| to_u64(value, "usage.cache_read_input_tokens"))
        .transpose()?
        .unwrap_or_default();
    usage.cache_creation_cost_usd = row
        .try_get::<f64, _>("cache_creation_cost_usd")
        .map_postgres_err()?;
    usage.cache_read_cost_usd = row
        .try_get::<f64, _>("cache_read_cost_usd")
        .map_postgres_err()?;
    usage.output_price_per_1m = row.try_get("output_price_per_1m").map_postgres_err()?;
    usage.client_family = row
        .try_get::<Option<String>, _>("client_family")
        .map_postgres_err()?;
    usage.request_headers = row.try_get("request_headers").map_postgres_err()?;
    let request_body = usage_json_column(
        row,
        "request_body",
        "request_body_compressed",
        resolve_compressed_bodies,
    )?;
    usage.provider_request_headers = row.try_get("provider_request_headers").map_postgres_err()?;
    let provider_request_body = usage_json_column(
        row,
        "provider_request_body",
        "provider_request_body_compressed",
        resolve_compressed_bodies,
    )?;
    usage.response_headers = row.try_get("response_headers").map_postgres_err()?;
    let response_body = usage_json_column(
        row,
        "response_body",
        "response_body_compressed",
        resolve_compressed_bodies,
    )?;
    usage.client_response_headers = row.try_get("client_response_headers").map_postgres_err()?;
    let client_response_body = usage_json_column(
        row,
        "client_response_body",
        "client_response_body_compressed",
        resolve_compressed_bodies,
    )?;
    let request_metadata: Option<Value> = row.try_get("request_metadata").map_postgres_err()?;
    let http_audit_refs = UsageHttpAuditRefs {
        request_body_ref: row_try_get_optional(row, "http_request_body_ref")?,
        provider_request_body_ref: row_try_get_optional(row, "http_provider_request_body_ref")?,
        response_body_ref: row_try_get_optional(row, "http_response_body_ref")?,
        client_response_body_ref: row_try_get_optional(row, "http_client_response_body_ref")?,
    };
    let http_audit_states = UsageHttpAuditStates {
        request_body_state: row_try_get_optional::<String>(row, "http_request_body_state")?
            .as_deref()
            .and_then(parse_usage_body_capture_state),
        provider_request_body_state: row_try_get_optional::<String>(
            row,
            "http_provider_request_body_state",
        )?
        .as_deref()
        .and_then(parse_usage_body_capture_state),
        response_body_state: row_try_get_optional::<String>(row, "http_response_body_state")?
            .as_deref()
            .and_then(parse_usage_body_capture_state),
        client_response_body_state: row_try_get_optional::<String>(
            row,
            "http_client_response_body_state",
        )?
        .as_deref()
        .and_then(parse_usage_body_capture_state),
    };
    let routing_snapshot = usage_routing_snapshot_from_row(row)?;
    let settlement_pricing_snapshot = usage_settlement_pricing_snapshot_from_row(row)?;
    usage.request_body = request_body.value;
    usage.provider_request_body = provider_request_body.value;
    usage.response_body = response_body.value;
    usage.client_response_body = client_response_body.value;
    let request_metadata_object = request_metadata.as_ref().and_then(Value::as_object);
    usage.request_body_ref = resolved_read_usage_body_ref(
        None,
        request_metadata_object,
        &usage.request_id,
        UsageBodyField::RequestBody,
        request_body.has_compressed_storage,
        http_audit_refs.request_body_ref.as_deref(),
    );
    usage.provider_request_body_ref = resolved_read_usage_body_ref(
        None,
        request_metadata_object,
        &usage.request_id,
        UsageBodyField::ProviderRequestBody,
        provider_request_body.has_compressed_storage,
        http_audit_refs.provider_request_body_ref.as_deref(),
    );
    usage.response_body_ref = resolved_read_usage_body_ref(
        None,
        request_metadata_object,
        &usage.request_id,
        UsageBodyField::ResponseBody,
        response_body.has_compressed_storage,
        http_audit_refs.response_body_ref.as_deref(),
    );
    usage.client_response_body_ref = resolved_read_usage_body_ref(
        None,
        request_metadata_object,
        &usage.request_id,
        UsageBodyField::ClientResponseBody,
        client_response_body.has_compressed_storage,
        http_audit_refs.client_response_body_ref.as_deref(),
    );
    usage.request_body_state = http_audit_states.request_body_state;
    usage.provider_request_body_state = http_audit_states.provider_request_body_state;
    usage.response_body_state = http_audit_states.response_body_state;
    usage.client_response_body_state = http_audit_states.client_response_body_state;
    usage.candidate_id = routing_snapshot.candidate_id.clone();
    usage.candidate_index = routing_snapshot.candidate_index;
    usage.key_name = routing_snapshot.key_name.clone();
    usage.planner_kind = routing_snapshot.planner_kind.clone();
    usage.route_family = routing_snapshot.route_family.clone();
    usage.route_kind = routing_snapshot.route_kind.clone();
    usage.execution_path = routing_snapshot.execution_path.clone();
    usage.local_execution_runtime_miss_reason =
        routing_snapshot.local_execution_runtime_miss_reason.clone();
    usage.request_metadata = attach_usage_settlement_pricing_snapshot_metadata(
        request_metadata,
        &settlement_pricing_snapshot,
    );
    Ok(usage)
}

fn shallow_usage_body_projection_sql(sql: &str) -> String {
    let replacements = [
        ("\"usage\".request_body,", "NULL::json AS request_body,"),
        (
            "\"usage\".request_body_compressed,",
            "CASE WHEN \"usage\".request_body_compressed IS NULL THEN NULL ELSE ''::bytea END AS request_body_compressed,",
        ),
        (
            "\"usage\".provider_request_body,",
            "NULL::json AS provider_request_body,",
        ),
        (
            "\"usage\".provider_request_body_compressed,",
            "CASE WHEN \"usage\".provider_request_body_compressed IS NULL THEN NULL ELSE ''::bytea END AS provider_request_body_compressed,",
        ),
        ("\"usage\".response_body,", "NULL::json AS response_body,"),
        (
            "\"usage\".response_body_compressed,",
            "CASE WHEN \"usage\".response_body_compressed IS NULL THEN NULL ELSE ''::bytea END AS response_body_compressed,",
        ),
        (
            "\"usage\".client_response_body,",
            "NULL::json AS client_response_body,",
        ),
        (
            "\"usage\".client_response_body_compressed,",
            "CASE WHEN \"usage\".client_response_body_compressed IS NULL THEN NULL ELSE ''::bytea END AS client_response_body_compressed,",
        ),
    ];

    replacements
        .into_iter()
        .fold(sql.to_string(), |current, (from, to)| {
            current.replace(from, to)
        })
}

fn to_i32(value: u64) -> Result<i32, DataLayerError> {
    i32::try_from(value).map_err(|_| {
        DataLayerError::UnexpectedValue(format!("invalid usage integer value: {value}"))
    })
}

fn to_u64(value: i32, field_name: &str) -> Result<u64, DataLayerError> {
    u64::try_from(value)
        .map_err(|_| DataLayerError::UnexpectedValue(format!("invalid {field_name}: {value}")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UsageBodyStorage {
    inline_json: Option<String>,
    detached_blob_bytes: Option<Vec<u8>>,
}

impl UsageBodyStorage {
    fn has_detached_blob(&self) -> bool {
        self.detached_blob_bytes.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct UsageBodyColumn {
    value: Option<Value>,
    has_compressed_storage: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UsageHttpAuditRefs {
    request_body_ref: Option<String>,
    provider_request_body_ref: Option<String>,
    response_body_ref: Option<String>,
    client_response_body_ref: Option<String>,
}

impl UsageHttpAuditRefs {
    fn any_present(&self) -> bool {
        self.request_body_ref.is_some()
            || self.provider_request_body_ref.is_some()
            || self.response_body_ref.is_some()
            || self.client_response_body_ref.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UsageHttpAuditStates {
    request_body_state: Option<UsageBodyCaptureState>,
    provider_request_body_state: Option<UsageBodyCaptureState>,
    response_body_state: Option<UsageBodyCaptureState>,
    client_response_body_state: Option<UsageBodyCaptureState>,
}

impl UsageHttpAuditStates {
    fn any_present(&self) -> bool {
        self.request_body_state.is_some()
            || self.provider_request_body_state.is_some()
            || self.response_body_state.is_some()
            || self.client_response_body_state.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UsageHttpAuditHeaders<'a> {
    request_headers_json: Option<&'a str>,
    provider_request_headers_json: Option<&'a str>,
    response_headers_json: Option<&'a str>,
    client_response_headers_json: Option<&'a str>,
}

impl UsageHttpAuditHeaders<'_> {
    fn any_present(&self) -> bool {
        self.request_headers_json.is_some()
            || self.provider_request_headers_json.is_some()
            || self.response_headers_json.is_some()
            || self.client_response_headers_json.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct UsageRoutingSnapshot {
    candidate_id: Option<String>,
    candidate_index: Option<u64>,
    key_name: Option<String>,
    planner_kind: Option<String>,
    route_family: Option<String>,
    route_kind: Option<String>,
    execution_path: Option<String>,
    local_execution_runtime_miss_reason: Option<String>,
    selected_provider_id: Option<String>,
    selected_endpoint_id: Option<String>,
    selected_provider_api_key_id: Option<String>,
}

impl UsageRoutingSnapshot {
    fn has_metadata_fields(&self) -> bool {
        self.candidate_id.is_some()
            || self.candidate_index.is_some()
            || self.key_name.is_some()
            || self.planner_kind.is_some()
            || self.route_family.is_some()
            || self.route_kind.is_some()
            || self.execution_path.is_some()
            || self.local_execution_runtime_miss_reason.is_some()
    }

    fn any_present(&self) -> bool {
        self.has_metadata_fields()
            || self.selected_provider_id.is_some()
            || self.selected_endpoint_id.is_some()
            || self.selected_provider_api_key_id.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct UsageSettlementPricingSnapshot {
    billing_status: Option<String>,
    billing_snapshot_schema_version: Option<String>,
    billing_snapshot_status: Option<String>,
    settlement_snapshot_schema_version: Option<String>,
    settlement_snapshot: Option<Value>,
    billing_dimensions: Option<Value>,
    billing_input_tokens: Option<i64>,
    billing_effective_input_tokens: Option<i64>,
    billing_output_tokens: Option<i64>,
    billing_cache_creation_tokens: Option<i64>,
    billing_cache_creation_5m_tokens: Option<i64>,
    billing_cache_creation_1h_tokens: Option<i64>,
    billing_cache_read_tokens: Option<i64>,
    billing_total_input_context: Option<i64>,
    billing_cache_creation_cost_usd: Option<f64>,
    billing_cache_read_cost_usd: Option<f64>,
    billing_total_cost_usd: Option<f64>,
    billing_actual_total_cost_usd: Option<f64>,
    billing_pricing_source: Option<String>,
    billing_rule_id: Option<String>,
    billing_rule_version: Option<String>,
    rate_multiplier: Option<f64>,
    input_price_per_1m: Option<f64>,
    output_price_per_1m: Option<f64>,
    cache_creation_price_per_1m: Option<f64>,
    cache_read_price_per_1m: Option<f64>,
    price_per_request: Option<f64>,
}

impl UsageSettlementPricingSnapshot {
    fn any_present(&self) -> bool {
        self.billing_status.is_some()
            || self.billing_snapshot_schema_version.is_some()
            || self.billing_snapshot_status.is_some()
            || self.settlement_snapshot_schema_version.is_some()
            || self.settlement_snapshot.is_some()
            || self.billing_dimensions.is_some()
            || self.billing_input_tokens.is_some()
            || self.billing_effective_input_tokens.is_some()
            || self.billing_output_tokens.is_some()
            || self.billing_cache_creation_tokens.is_some()
            || self.billing_cache_creation_5m_tokens.is_some()
            || self.billing_cache_creation_1h_tokens.is_some()
            || self.billing_cache_read_tokens.is_some()
            || self.billing_total_input_context.is_some()
            || self.billing_cache_creation_cost_usd.is_some()
            || self.billing_cache_read_cost_usd.is_some()
            || self.billing_total_cost_usd.is_some()
            || self.billing_actual_total_cost_usd.is_some()
            || self.billing_pricing_source.is_some()
            || self.billing_rule_id.is_some()
            || self.billing_rule_version.is_some()
            || self.rate_multiplier.is_some()
            || self.input_price_per_1m.is_some()
            || self.output_price_per_1m.is_some()
            || self.cache_creation_price_per_1m.is_some()
            || self.cache_read_price_per_1m.is_some()
            || self.price_per_request.is_some()
    }
}

#[derive(Debug)]
struct PreparedUsageUpsert {
    request_headers_json: Option<String>,
    provider_request_headers_json: Option<String>,
    response_headers_json: Option<String>,
    client_response_headers_json: Option<String>,
    request_body_storage: UsageBodyStorage,
    provider_request_body_storage: UsageBodyStorage,
    response_body_storage: UsageBodyStorage,
    client_response_body_storage: UsageBodyStorage,
    http_audit_refs: UsageHttpAuditRefs,
    http_audit_states: UsageHttpAuditStates,
    http_audit_capture_mode: &'static str,
    routing_snapshot: UsageRoutingSnapshot,
    settlement_pricing_snapshot: UsageSettlementPricingSnapshot,
    request_metadata_value: Option<Value>,
    request_metadata_json: Option<String>,
    replace_client_request_body_facts: bool,
    replace_provider_request_body_facts: bool,
    clear_request_body: bool,
    clear_provider_request_body: bool,
    clear_response_body: bool,
    clear_client_response_body: bool,
}

fn request_body_capture_replaces_derived_facts(
    request_body: Option<&Value>,
    request_body_state: Option<UsageBodyCaptureState>,
) -> bool {
    // A typed capture state belongs to the incoming request snapshot. Metadata derived before a
    // body was externalized, truncated, disabled, or found unavailable is authoritative when
    // present; its absence must clear facts from an older candidate instead of falling through to
    // PostgreSQL's sparse-upsert COALESCE behavior.
    if request_body_state.is_some() {
        return true;
    }

    let Some(request_body) = request_body else {
        return false;
    };

    !request_body.as_object().is_some_and(|body| {
        body.get("truncated").and_then(Value::as_bool) == Some(true)
            && body.get("reason").and_then(Value::as_str) == Some("body_capture_limit_exceeded")
    })
}

fn clear_previous_request_body_facts(
    previous_metadata: Option<&Value>,
    clear_client_request_body_facts: bool,
    clear_provider_request_body_facts: bool,
) -> Value {
    let mut metadata = previous_metadata
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if clear_client_request_body_facts {
        metadata.remove(REQUESTED_REASONING_EFFORT_METADATA_KEY);
        metadata.remove("request_body_ref");
    }
    if clear_provider_request_body_facts {
        metadata.remove(PROVIDER_REASONING_EFFORT_METADATA_KEY);
        metadata.remove(PROVIDER_SERVICE_TIER_METADATA_KEY);
        metadata.remove(PROVIDER_CACHE_TTL_MINUTES_METADATA_KEY);
        metadata.remove("provider_request_body_ref");
    }
    // Keep an explicit empty object as a tombstone. Binding SQL NULL here would make the upsert's
    // COALESCE retain the previous candidate's request-derived facts.
    Value::Object(metadata)
}

fn retain_previous_request_audit_metadata(
    previous_metadata: Option<&Value>,
    preserve_client_request_body_facts: bool,
) -> Value {
    let Some(previous_metadata) = previous_metadata.and_then(Value::as_object) else {
        return Value::Object(Map::new());
    };
    let mut retained = Map::new();
    for key in [
        "trace_id",
        "client_ip",
        "user_agent",
        "client_family",
        "client_requested_stream",
        "client_session_affinity",
        "api_key_is_standalone",
        "request_path",
        "request_query_string",
        "request_path_and_query",
        ROUTING_GROUP_BILLING_MULTIPLIER_METADATA_KEY,
        BILLING_MULTIPLIER_SNAPSHOT_METADATA_KEY,
        ROUTING_GROUP_ID_METADATA_KEY,
        ROUTING_GROUP_NAME_METADATA_KEY,
    ] {
        if let Some(value) = previous_metadata.get(key) {
            retained.insert(key.to_string(), value.clone());
        }
    }
    if preserve_client_request_body_facts {
        for key in [REQUESTED_REASONING_EFFORT_METADATA_KEY, "request_body_ref"] {
            if let Some(value) = previous_metadata.get(key) {
                retained.insert(key.to_string(), value.clone());
            }
        }
    }
    Value::Object(retained)
}

fn usage_capture_update_allowed(
    previous_usage: Option<(&str, &str)>,
    incoming_status: &str,
) -> bool {
    let Some((previous_status, previous_billing_status)) = previous_usage else {
        return true;
    };
    if previous_billing_status != "pending" {
        return false;
    }

    let previous_is_terminal = matches!(previous_status, "completed" | "failed" | "cancelled");
    let incoming_is_non_terminal = matches!(incoming_status, "pending" | "streaming");
    if previous_is_terminal && incoming_is_non_terminal {
        return false;
    }

    !(previous_status == "streaming" && incoming_status == "pending")
}

fn prepare_usage_body_storage(value: Option<&Value>) -> Result<UsageBodyStorage, DataLayerError> {
    let Some(value) = value else {
        return Ok(UsageBodyStorage {
            inline_json: None,
            detached_blob_bytes: None,
        });
    };
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    if MAX_INLINE_USAGE_BODY_BYTES == 0 {
        // Coalesce serde's punctuation/escape writes without allocating a full JSON buffer.
        let mut writer = BufWriter::with_capacity(8 * 1024, &mut encoder);
        serde_json::to_writer(&mut writer, value).map_err(|err| {
            let operation = if err.is_io() { "compress" } else { "serialize" };
            DataLayerError::UnexpectedValue(format!("failed to {operation} usage json: {err}"))
        })?;
        writer.into_inner().map_err(|err| {
            DataLayerError::UnexpectedValue(format!("failed to compress usage json: {err}"))
        })?;
    } else {
        let bytes = serde_json::to_vec(value).map_err(|err| {
            DataLayerError::UnexpectedValue(format!("failed to serialize usage json: {err}"))
        })?;
        if bytes.len() == MAX_INLINE_USAGE_BODY_BYTES {
            return Ok(UsageBodyStorage {
                inline_json: Some(String::from_utf8(bytes).map_err(|err| {
                    DataLayerError::UnexpectedValue(format!(
                        "failed to encode inline usage body as utf-8: {err}"
                    ))
                })?),
                detached_blob_bytes: None,
            });
        }
        encoder.write_all(&bytes).map_err(|err| {
            DataLayerError::UnexpectedValue(format!("failed to compress usage json: {err}"))
        })?;
    }
    let detached_blob_bytes = encoder.finish().map_err(|err| {
        DataLayerError::UnexpectedValue(format!("failed to finish usage json compression: {err}"))
    })?;
    Ok(UsageBodyStorage {
        inline_json: None,
        detached_blob_bytes: Some(detached_blob_bytes),
    })
}

fn usage_body_capture_state_for_storage(
    incoming_state: Option<UsageBodyCaptureState>,
    storage: &UsageBodyStorage,
    body_ref: Option<&str>,
) -> Option<UsageBodyCaptureState> {
    if matches!(
        incoming_state,
        Some(
            UsageBodyCaptureState::Disabled
                | UsageBodyCaptureState::Unavailable
                | UsageBodyCaptureState::None
        )
    ) {
        return incoming_state;
    }
    if storage.has_detached_blob() || body_ref.is_some() {
        return Some(UsageBodyCaptureState::Reference);
    }
    incoming_state
}

fn json_bind_text(value: Option<&Value>) -> Result<Option<String>, DataLayerError> {
    value
        .map(|value| {
            serde_json::to_string(value).map_err(|err| {
                DataLayerError::UnexpectedValue(format!("failed to serialize usage json: {err}"))
            })
        })
        .transpose()
}

fn project_usage_request_metadata(
    value: Option<Value>,
    preserve_empty_tombstone: bool,
) -> Option<Value> {
    let projected = sanitize_usage_request_metadata(value);
    if preserve_empty_tombstone && projected.is_none() {
        Some(Value::Object(Map::new()))
    } else {
        projected
    }
}

fn prepare_usage_for_persistence(
    mut usage: UpsertUsageRecord,
) -> (
    UpsertUsageRecord,
    Result<PreparedUsageUpsert, DataLayerError>,
) {
    // Capture controls and accounting metadata have different sanitizers. Move the
    // large payloads out before copying the metadata needed by both projections.
    let request_body = usage.request_body.take();
    let provider_request_body = usage.provider_request_body.take();
    let response_body = usage.response_body.take();
    let client_response_body = usage.client_response_body.take();
    let request_headers = usage.request_headers.take();
    let provider_request_headers = usage.provider_request_headers.take();
    let response_headers = usage.response_headers.take();
    let client_response_headers = usage.client_response_headers.take();
    let mut capture = usage.clone();
    capture.request_body = request_body;
    capture.provider_request_body = provider_request_body;
    capture.response_body = response_body;
    capture.client_response_body = client_response_body;
    capture.request_headers = request_headers;
    capture.provider_request_headers = provider_request_headers;
    capture.response_headers = response_headers;
    capture.client_response_headers = client_response_headers;
    capture.capture_retention = std::mem::take(&mut usage.capture_retention);
    let capture = sanitize_usage_capture_controls_for_persistence(capture);
    let prepared = prepare_usage_upsert_context(&capture);
    (sanitize_usage_for_persistence(usage), prepared)
}

fn prepare_usage_upsert_context(
    usage: &UpsertUsageRecord,
) -> Result<PreparedUsageUpsert, DataLayerError> {
    let replace_client_request_body_facts = request_body_capture_replaces_derived_facts(
        usage.request_body.as_ref(),
        usage.request_body_state,
    );
    let replace_provider_request_body_facts = request_body_capture_replaces_derived_facts(
        usage.provider_request_body.as_ref(),
        usage.provider_request_body_state,
    );
    let clear_request_body = usage.request_body_state == Some(UsageBodyCaptureState::None);
    let clear_provider_request_body =
        usage.provider_request_body_state == Some(UsageBodyCaptureState::None);
    let clear_response_body = usage.response_body_state == Some(UsageBodyCaptureState::None);
    let clear_client_response_body =
        usage.client_response_body_state == Some(UsageBodyCaptureState::None);
    // A typed `none` marker wins over residual values left on a reused event by an earlier
    // candidate. Do not serialize those values or recreate their detached references.
    let request_body = (!clear_request_body)
        .then_some(usage.request_body.as_ref())
        .flatten();
    let provider_request_body = (!clear_provider_request_body)
        .then_some(usage.provider_request_body.as_ref())
        .flatten();
    let response_body = (!clear_response_body)
        .then_some(usage.response_body.as_ref())
        .flatten();
    let client_response_body = (!clear_client_response_body)
        .then_some(usage.client_response_body.as_ref())
        .flatten();
    let request_body_ref = (!clear_request_body)
        .then_some(usage.request_body_ref.as_deref())
        .flatten();
    let provider_request_body_ref = (!clear_provider_request_body)
        .then_some(usage.provider_request_body_ref.as_deref())
        .flatten();
    let response_body_ref = (!clear_response_body)
        .then_some(usage.response_body_ref.as_deref())
        .flatten();
    let client_response_body_ref = (!clear_client_response_body)
        .then_some(usage.client_response_body_ref.as_deref())
        .flatten();
    let request_headers_json = json_bind_text(usage.request_headers.as_ref())?;
    let request_body_storage = prepare_usage_body_storage(request_body)?;
    let provider_request_headers_json = json_bind_text(usage.provider_request_headers.as_ref())?;
    let provider_request_body_storage = prepare_usage_body_storage(provider_request_body)?;
    let response_headers_json = json_bind_text(usage.response_headers.as_ref())?;
    let response_body_storage = prepare_usage_body_storage(response_body)?;
    let client_response_headers_json = json_bind_text(usage.client_response_headers.as_ref())?;
    let client_response_body_storage = prepare_usage_body_storage(client_response_body)?;
    let http_audit_refs = UsageHttpAuditRefs {
        request_body_ref: resolved_write_usage_body_ref(
            request_body_ref,
            &usage.request_id,
            UsageBodyField::RequestBody,
            request_body_storage.has_detached_blob(),
            None,
        ),
        provider_request_body_ref: resolved_write_usage_body_ref(
            provider_request_body_ref,
            &usage.request_id,
            UsageBodyField::ProviderRequestBody,
            provider_request_body_storage.has_detached_blob(),
            None,
        ),
        response_body_ref: resolved_write_usage_body_ref(
            response_body_ref,
            &usage.request_id,
            UsageBodyField::ResponseBody,
            response_body_storage.has_detached_blob(),
            None,
        ),
        client_response_body_ref: resolved_write_usage_body_ref(
            client_response_body_ref,
            &usage.request_id,
            UsageBodyField::ClientResponseBody,
            client_response_body_storage.has_detached_blob(),
            None,
        ),
    };
    let http_audit_states = UsageHttpAuditStates {
        request_body_state: usage_body_capture_state_for_storage(
            usage.request_body_state,
            &request_body_storage,
            http_audit_refs.request_body_ref.as_deref(),
        ),
        provider_request_body_state: usage_body_capture_state_for_storage(
            usage.provider_request_body_state,
            &provider_request_body_storage,
            http_audit_refs.provider_request_body_ref.as_deref(),
        ),
        response_body_state: usage_body_capture_state_for_storage(
            usage.response_body_state,
            &response_body_storage,
            http_audit_refs.response_body_ref.as_deref(),
        ),
        client_response_body_state: usage_body_capture_state_for_storage(
            usage.client_response_body_state,
            &client_response_body_storage,
            http_audit_refs.client_response_body_ref.as_deref(),
        ),
    };
    let mut request_metadata_value = prepare_request_metadata_for_body_storage(
        usage.request_metadata.clone(),
        [
            (
                UsageBodyField::RequestBody,
                &request_body_storage,
                request_body,
                request_body_ref,
            ),
            (
                UsageBodyField::ProviderRequestBody,
                &provider_request_body_storage,
                provider_request_body,
                provider_request_body_ref,
            ),
            (
                UsageBodyField::ResponseBody,
                &response_body_storage,
                response_body,
                response_body_ref,
            ),
            (
                UsageBodyField::ClientResponseBody,
                &client_response_body_storage,
                client_response_body,
                client_response_body_ref,
            ),
        ],
    );
    if request_metadata_value.is_some() && (clear_request_body || clear_provider_request_body) {
        request_metadata_value = Some(clear_previous_request_body_facts(
            request_metadata_value.as_ref(),
            clear_request_body,
            clear_provider_request_body,
        ));
    }
    // The raw event is used above to build the capture and billing snapshots, but only the
    // allow-listed metadata may reach the accounting row.  Keep an explicit empty object when a
    // body `none` marker cleared the last derived fact: PostgreSQL's sparse upsert uses COALESCE
    // and would otherwise resurrect the previous candidate's provider metadata from NULL.
    let preserve_empty_metadata_tombstone =
        (clear_request_body || clear_provider_request_body) && request_metadata_value.is_some();
    request_metadata_value =
        project_usage_request_metadata(request_metadata_value, preserve_empty_metadata_tombstone);
    let http_audit_capture_mode = usage_http_audit_capture_mode(
        &http_audit_refs,
        [
            request_body,
            provider_request_body,
            response_body,
            client_response_body,
        ],
    );
    let routing_snapshot =
        usage_routing_snapshot_from_usage(usage, request_metadata_value.as_ref());
    let settlement_pricing_snapshot =
        usage_settlement_pricing_snapshot_from_usage(usage, request_metadata_value.as_ref())?;
    let request_metadata_json = json_bind_text(request_metadata_value.as_ref())?;

    Ok(PreparedUsageUpsert {
        request_headers_json,
        provider_request_headers_json,
        response_headers_json,
        client_response_headers_json,
        request_body_storage,
        provider_request_body_storage,
        response_body_storage,
        client_response_body_storage,
        http_audit_refs,
        http_audit_states,
        http_audit_capture_mode,
        routing_snapshot,
        settlement_pricing_snapshot,
        request_metadata_value,
        request_metadata_json,
        replace_client_request_body_facts,
        replace_provider_request_body_facts,
        clear_request_body,
        clear_provider_request_body,
        clear_response_body,
        clear_client_response_body,
    })
}

fn usage_body_capture_state_bind_text(
    value: Option<UsageBodyCaptureState>,
) -> Option<&'static str> {
    value.map(UsageBodyCaptureState::as_str)
}

fn parse_usage_body_capture_state(value: &str) -> Option<UsageBodyCaptureState> {
    match value.trim() {
        "none" => Some(UsageBodyCaptureState::None),
        "inline" => Some(UsageBodyCaptureState::Inline),
        "reference" => Some(UsageBodyCaptureState::Reference),
        "truncated" => Some(UsageBodyCaptureState::Truncated),
        "disabled" => Some(UsageBodyCaptureState::Disabled),
        "unavailable" => Some(UsageBodyCaptureState::Unavailable),
        _ => None,
    }
}

fn resolved_read_usage_body_ref(
    explicit_ref: Option<&str>,
    metadata: Option<&serde_json::Map<String, Value>>,
    request_id: &str,
    field: UsageBodyField,
    has_compressed_storage: bool,
    http_audit_ref: Option<&str>,
) -> Option<String> {
    explicit_ref
        .and_then(|body_ref| canonical_usage_body_ref_for(body_ref, request_id, field))
        .or_else(|| {
            http_audit_ref
                .and_then(|body_ref| canonical_usage_body_ref_for(body_ref, request_id, field))
        })
        .or_else(|| has_compressed_storage.then(|| usage_body_ref(request_id, field)))
        .or_else(|| metadata_usage_body_ref_value(metadata, request_id, field))
}

fn resolved_write_usage_body_ref(
    explicit_ref: Option<&str>,
    request_id: &str,
    field: UsageBodyField,
    has_compressed_storage: bool,
    http_audit_ref: Option<&str>,
) -> Option<String> {
    explicit_ref
        .and_then(|body_ref| canonical_usage_body_ref_for(body_ref, request_id, field))
        .or_else(|| has_compressed_storage.then(|| usage_body_ref(request_id, field)))
        .or_else(|| {
            http_audit_ref
                .and_then(|body_ref| canonical_usage_body_ref_for(body_ref, request_id, field))
        })
}

fn metadata_ref_value(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<String> {
    metadata
        .and_then(|object| object.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn metadata_usage_body_ref_value(
    metadata: Option<&serde_json::Map<String, Value>>,
    request_id: &str,
    field: UsageBodyField,
) -> Option<String> {
    metadata_ref_value(metadata, field.as_ref_key())
        .and_then(|body_ref| canonical_usage_body_ref_for(&body_ref, request_id, field))
}

fn metadata_number_value(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<f64> {
    metadata
        .and_then(|object| object.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn metadata_u64_value(metadata: Option<&serde_json::Map<String, Value>>, key: &str) -> Option<u64> {
    metadata.and_then(|object| {
        object.get(key).and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_i64().and_then(|number| u64::try_from(number).ok()))
        })
    })
}

fn billing_snapshot_object(
    metadata: Option<&serde_json::Map<String, Value>>,
) -> Option<&serde_json::Map<String, Value>> {
    metadata
        .and_then(|object| object.get("billing_snapshot"))
        .and_then(Value::as_object)
}

fn billing_snapshot_string_value(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<String> {
    billing_snapshot_object(metadata)
        .and_then(|snapshot| snapshot.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn billing_snapshot_resolved_number(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<f64> {
    billing_snapshot_object(metadata)
        .and_then(|snapshot| snapshot.get("resolved_variables"))
        .and_then(Value::as_object)
        .and_then(|variables| variables.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn settlement_snapshot_object(
    metadata: Option<&serde_json::Map<String, Value>>,
) -> Option<&serde_json::Map<String, Value>> {
    metadata
        .and_then(|object| object.get("settlement_snapshot"))
        .and_then(Value::as_object)
}

fn settlement_snapshot_schema_version(
    metadata: Option<&serde_json::Map<String, Value>>,
) -> Option<String> {
    metadata_ref_value(metadata, "settlement_snapshot_schema_version").or_else(|| {
        settlement_snapshot_object(metadata)
            .and_then(|snapshot| snapshot.get("schema_version"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn settlement_snapshot_value(metadata: Option<&serde_json::Map<String, Value>>) -> Option<Value> {
    metadata
        .and_then(|object| object.get("settlement_snapshot"))
        .cloned()
}

fn settlement_snapshot_child_value<'a>(
    metadata: Option<&'a serde_json::Map<String, Value>>,
    child: &str,
) -> Option<&'a Value> {
    settlement_snapshot_object(metadata).and_then(|snapshot| snapshot.get(child))
}

fn settlement_snapshot_child_object<'a>(
    metadata: Option<&'a serde_json::Map<String, Value>>,
    child: &str,
) -> Option<&'a serde_json::Map<String, Value>> {
    settlement_snapshot_child_value(metadata, child).and_then(Value::as_object)
}

fn metadata_or_snapshot_dimensions(
    metadata: Option<&serde_json::Map<String, Value>>,
) -> Option<Value> {
    metadata
        .and_then(|object| object.get("billing_dimensions"))
        .cloned()
        .or_else(|| settlement_snapshot_child_value(metadata, "resolved_dimensions").cloned())
        .or_else(|| {
            billing_snapshot_object(metadata)
                .and_then(|snapshot| snapshot.get("resolved_dimensions"))
                .cloned()
        })
}

fn json_i64_value(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))
}

fn billing_dimension_i64(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<i64> {
    metadata_or_snapshot_dimensions(metadata)
        .and_then(|dimensions| dimensions.get(key).and_then(json_i64_value))
        .filter(|value| *value >= 0)
}

fn settlement_snapshot_number(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<f64> {
    settlement_snapshot_object(metadata)
        .and_then(|snapshot| snapshot.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn billing_snapshot_number(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<f64> {
    billing_snapshot_object(metadata)
        .and_then(|snapshot| snapshot.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn settlement_cost_breakdown_number(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<f64> {
    settlement_snapshot_child_object(metadata, "cost_breakdown")
        .or_else(|| {
            billing_snapshot_object(metadata)
                .and_then(|snapshot| snapshot.get("cost_breakdown"))
                .and_then(Value::as_object)
        })
        .and_then(|breakdown| breakdown.get(key))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn settlement_cache_creation_cost(
    metadata: Option<&serde_json::Map<String, Value>>,
) -> Option<f64> {
    let keys = [
        "cache_creation_uncategorized_cost",
        "cache_creation_ephemeral_5m_cost",
        "cache_creation_ephemeral_1h_cost",
        "cache_creation_cost",
    ];
    let mut found = false;
    let total = keys.into_iter().fold(0.0, |sum, key| {
        if let Some(value) = settlement_cost_breakdown_number(metadata, key) {
            found = true;
            sum + value
        } else {
            sum
        }
    });
    found.then_some(total)
}

fn settlement_snapshot_nested_string(
    metadata: Option<&serde_json::Map<String, Value>>,
    child: &str,
    key: &str,
) -> Option<String> {
    settlement_snapshot_child_object(metadata, child)
        .and_then(|object| object.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn billing_snapshot_string_field(
    metadata: Option<&serde_json::Map<String, Value>>,
    key: &str,
) -> Option<String> {
    billing_snapshot_object(metadata)
        .and_then(|snapshot| snapshot.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn usage_http_audit_capture_mode(
    refs: &UsageHttpAuditRefs,
    body_values: [Option<&Value>; 4],
) -> &'static str {
    if refs.any_present() {
        return "ref_backed";
    }
    if body_values.iter().any(Option::is_some) {
        return "inline_legacy";
    }
    "none"
}

fn usage_routing_snapshot_from_usage(
    usage: &UpsertUsageRecord,
    metadata: Option<&Value>,
) -> UsageRoutingSnapshot {
    let object = metadata.and_then(Value::as_object);
    let mut snapshot = UsageRoutingSnapshot {
        candidate_id: usage
            .candidate_id
            .clone()
            .or_else(|| metadata_ref_value(object, "candidate_id")),
        candidate_index: usage
            .candidate_index
            .or_else(|| metadata_u64_value(object, "candidate_index")),
        key_name: usage
            .key_name
            .clone()
            .or_else(|| metadata_ref_value(object, "key_name")),
        planner_kind: usage
            .planner_kind
            .clone()
            .or_else(|| metadata_ref_value(object, "planner_kind")),
        route_family: usage
            .route_family
            .clone()
            .or_else(|| metadata_ref_value(object, "route_family")),
        route_kind: usage
            .route_kind
            .clone()
            .or_else(|| metadata_ref_value(object, "route_kind")),
        execution_path: usage
            .execution_path
            .clone()
            .or_else(|| metadata_ref_value(object, "execution_path")),
        local_execution_runtime_miss_reason: usage
            .local_execution_runtime_miss_reason
            .clone()
            .or_else(|| metadata_ref_value(object, "local_execution_runtime_miss_reason")),
        selected_provider_id: None,
        selected_endpoint_id: None,
        selected_provider_api_key_id: None,
    };
    if !snapshot.has_metadata_fields() {
        return snapshot;
    }

    snapshot.selected_provider_id = usage.provider_id.clone();
    snapshot.selected_endpoint_id = usage.provider_endpoint_id.clone();
    snapshot.selected_provider_api_key_id = usage.provider_api_key_id.clone();
    snapshot
}

fn usage_optional_i64(value: Option<u64>, field_name: &str) -> Result<Option<i64>, DataLayerError> {
    value
        .map(|value| {
            i64::try_from(value).map_err(|_| {
                DataLayerError::UnexpectedValue(format!(
                    "usage {field_name} exceeds bigint: {value}"
                ))
            })
        })
        .transpose()
}

fn usage_cache_creation_tokens_from_parts(
    uncategorized: Option<i64>,
    ephemeral_5m: Option<i64>,
    ephemeral_1h: Option<i64>,
) -> Option<i64> {
    let categorized = ephemeral_5m
        .unwrap_or_default()
        .saturating_add(ephemeral_1h.unwrap_or_default());
    match uncategorized {
        Some(0) if categorized > 0 => Some(categorized),
        Some(value) => Some(value),
        None if categorized > 0 => Some(categorized),
        None => None,
    }
}

fn usage_normalized_api_family(usage: &UpsertUsageRecord) -> String {
    usage
        .endpoint_api_format
        .as_deref()
        .or(usage.api_format.as_deref())
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn usage_effective_input_tokens(
    input_tokens: Option<i64>,
    cache_creation_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    api_family: &str,
) -> Option<i64> {
    let input_tokens = input_tokens?;
    let cache_creation_tokens = cache_creation_tokens.unwrap_or_default();
    let cache_read_tokens = cache_read_tokens.unwrap_or_default();
    if input_tokens > 0 {
        if api_family == "openai" && (cache_creation_tokens > 0 || cache_read_tokens > 0) {
            return Some(
                input_tokens
                    .saturating_sub(cache_creation_tokens)
                    .saturating_sub(cache_read_tokens),
            );
        }
        if matches!(api_family, "gemini" | "google") && cache_read_tokens > 0 {
            return Some(input_tokens.saturating_sub(cache_read_tokens));
        }
    }
    Some(input_tokens)
}

fn usage_total_input_context(
    input_tokens: Option<i64>,
    effective_input_tokens: Option<i64>,
    cache_creation_tokens: Option<i64>,
    cache_read_tokens: Option<i64>,
    api_family: &str,
) -> Option<i64> {
    if input_tokens.is_none()
        && effective_input_tokens.is_none()
        && cache_creation_tokens.is_none()
        && cache_read_tokens.is_none()
    {
        return None;
    }

    let input_tokens = input_tokens.unwrap_or_default();
    let effective_input_tokens = effective_input_tokens.unwrap_or(input_tokens);
    let cache_creation_tokens = cache_creation_tokens.unwrap_or_default();
    let cache_read_tokens = cache_read_tokens.unwrap_or_default();
    match api_family {
        "claude" | "anthropic" => Some(
            input_tokens
                .saturating_add(cache_creation_tokens)
                .saturating_add(cache_read_tokens),
        ),
        "openai" => Some(
            effective_input_tokens
                .saturating_add(cache_creation_tokens)
                .saturating_add(cache_read_tokens),
        ),
        "gemini" | "google" => Some(effective_input_tokens.saturating_add(cache_read_tokens)),
        _ => Some(
            input_tokens
                .saturating_add(cache_creation_tokens)
                .saturating_add(cache_read_tokens),
        ),
    }
}

fn usage_settlement_pricing_snapshot_from_usage(
    usage: &UpsertUsageRecord,
    metadata: Option<&Value>,
) -> Result<UsageSettlementPricingSnapshot, DataLayerError> {
    let object = metadata.and_then(Value::as_object);
    let billing_dimensions = metadata_or_snapshot_dimensions(object);
    let has_billing_dimensions = billing_dimensions.is_some();
    let usage_input_tokens = usage_optional_i64(usage.input_tokens, "input_tokens")?;
    let usage_output_tokens = usage_optional_i64(usage.output_tokens, "output_tokens")?;
    let usage_cache_creation_uncategorized_tokens = usage_optional_i64(
        usage.cache_creation_input_tokens,
        "cache_creation_input_tokens",
    )?;
    let usage_cache_creation_5m_tokens = usage_optional_i64(
        usage.cache_creation_ephemeral_5m_input_tokens,
        "cache_creation_ephemeral_5m_input_tokens",
    )?;
    let usage_cache_creation_1h_tokens = usage_optional_i64(
        usage.cache_creation_ephemeral_1h_input_tokens,
        "cache_creation_ephemeral_1h_input_tokens",
    )?;
    let usage_cache_read_tokens =
        usage_optional_i64(usage.cache_read_input_tokens, "cache_read_input_tokens")?;
    let usage_cache_creation_tokens = usage_cache_creation_tokens_from_parts(
        usage_cache_creation_uncategorized_tokens,
        usage_cache_creation_5m_tokens,
        usage_cache_creation_1h_tokens,
    );
    let billing_cache_creation_tokens = billing_dimension_i64(object, "cache_creation_tokens")
        .or_else(|| {
            usage_cache_creation_tokens_from_parts(
                billing_dimension_i64(object, "cache_creation_uncategorized_tokens"),
                billing_dimension_i64(object, "cache_creation_ephemeral_5m_tokens"),
                billing_dimension_i64(object, "cache_creation_ephemeral_1h_tokens"),
            )
        })
        .or(usage_cache_creation_tokens);
    let billing_cache_creation_5m_tokens =
        billing_dimension_i64(object, "cache_creation_ephemeral_5m_tokens")
            .or(usage_cache_creation_5m_tokens);
    let billing_cache_creation_1h_tokens =
        billing_dimension_i64(object, "cache_creation_ephemeral_1h_tokens")
            .or(usage_cache_creation_1h_tokens);
    let billing_input_tokens = billing_dimension_i64(object, "input_tokens").or(usage_input_tokens);
    let billing_output_tokens =
        billing_dimension_i64(object, "output_tokens").or(usage_output_tokens);
    let billing_cache_read_tokens =
        billing_dimension_i64(object, "cache_read_tokens").or(usage_cache_read_tokens);
    let api_family = usage_normalized_api_family(usage);
    let billing_effective_input_tokens = billing_dimension_i64(object, "effective_input_tokens")
        .or_else(|| {
            has_billing_dimensions
                .then(|| billing_dimension_i64(object, "input_tokens"))
                .flatten()
        })
        .or_else(|| {
            usage_effective_input_tokens(
                billing_input_tokens,
                billing_cache_creation_tokens,
                billing_cache_read_tokens,
                api_family.as_str(),
            )
        });
    let billing_total_input_context =
        billing_dimension_i64(object, "total_input_context").or_else(|| {
            usage_total_input_context(
                billing_input_tokens,
                billing_effective_input_tokens,
                billing_cache_creation_tokens,
                billing_cache_read_tokens,
                api_family.as_str(),
            )
        });
    let snapshot = UsageSettlementPricingSnapshot {
        billing_status: Some(usage.billing_status.clone()),
        billing_snapshot_schema_version: metadata_ref_value(
            object,
            "billing_snapshot_schema_version",
        )
        .or_else(|| billing_snapshot_string_value(object, "schema_version")),
        billing_snapshot_status: metadata_ref_value(object, "billing_snapshot_status")
            .or_else(|| billing_snapshot_string_value(object, "status")),
        settlement_snapshot_schema_version: settlement_snapshot_schema_version(object),
        settlement_snapshot: settlement_snapshot_value(object),
        billing_dimensions,
        billing_input_tokens,
        billing_effective_input_tokens,
        billing_output_tokens,
        billing_cache_creation_tokens,
        billing_cache_creation_5m_tokens,
        billing_cache_creation_1h_tokens,
        billing_cache_read_tokens,
        billing_total_input_context,
        billing_cache_creation_cost_usd: settlement_cache_creation_cost(object)
            .or(usage.cache_creation_cost_usd),
        billing_cache_read_cost_usd: settlement_cost_breakdown_number(object, "cache_read_cost")
            .or(usage.cache_read_cost_usd),
        billing_total_cost_usd: settlement_snapshot_number(object, "total_cost")
            .or_else(|| billing_snapshot_number(object, "total_cost"))
            .or(usage.total_cost_usd),
        billing_actual_total_cost_usd: settlement_snapshot_number(object, "actual_total_cost")
            .or(usage.actual_total_cost_usd),
        billing_pricing_source: settlement_snapshot_nested_string(
            object,
            "pricing_snapshot",
            "pricing_source",
        ),
        billing_rule_id: settlement_snapshot_nested_string(
            object,
            "billing_rule_snapshot",
            "rule_id",
        )
        .or_else(|| billing_snapshot_string_field(object, "rule_id")),
        billing_rule_version: settlement_snapshot_nested_string(
            object,
            "billing_rule_snapshot",
            "rule_version",
        ),
        rate_multiplier: metadata_number_value(object, "rate_multiplier"),
        input_price_per_1m: metadata_number_value(object, "input_price_per_1m")
            .or_else(|| billing_snapshot_resolved_number(object, "input_price_per_1m")),
        output_price_per_1m: metadata_number_value(object, "output_price_per_1m")
            .or_else(|| billing_snapshot_resolved_number(object, "output_price_per_1m"))
            .or(usage.output_price_per_1m),
        cache_creation_price_per_1m: metadata_number_value(object, "cache_creation_price_per_1m")
            .or_else(|| billing_snapshot_resolved_number(object, "cache_creation_price_per_1m")),
        cache_read_price_per_1m: metadata_number_value(object, "cache_read_price_per_1m")
            .or_else(|| billing_snapshot_resolved_number(object, "cache_read_price_per_1m")),
        price_per_request: metadata_number_value(object, "price_per_request")
            .or_else(|| billing_snapshot_resolved_number(object, "price_per_request")),
    };
    Ok(if snapshot.any_present() {
        snapshot
    } else {
        UsageSettlementPricingSnapshot::default()
    })
}

// Decode deprecated inline/compressed body columns from `public.usage`.
//
// New writes keep these columns empty by forcing body storage through `usage_body_blobs` and
// `usage_http_audits`; this helper exists only so older rows remain readable without backfill.
fn usage_json_column(
    row: &sqlx::postgres::PgRow,
    inline_column: &str,
    compressed_column: &str,
    resolve_compressed: bool,
) -> Result<UsageBodyColumn, DataLayerError> {
    let inline = row
        .try_get::<Option<Value>, _>(inline_column)
        .map_postgres_err()?;
    if inline.is_some() {
        return Ok(UsageBodyColumn {
            value: inline,
            has_compressed_storage: false,
        });
    }
    let compressed = row
        .try_get::<Option<Vec<u8>>, _>(compressed_column)
        .map_postgres_err()?;
    let has_compressed_storage = compressed.is_some();
    let value = if resolve_compressed {
        compressed
            .map(|bytes| inflate_usage_json_value(&bytes))
            .transpose()?
    } else {
        None
    };
    Ok(UsageBodyColumn {
        value,
        has_compressed_storage,
    })
}

fn inflate_usage_json_value(bytes: &[u8]) -> Result<Value, DataLayerError> {
    let json_bytes = read_decompressed_usage_json(GzDecoder::new(bytes))?;
    serde_json::from_slice(&json_bytes).map_err(|err| {
        DataLayerError::UnexpectedValue(format!("failed to parse decompressed usage json: {err}"))
    })
}

fn prepare_request_metadata_for_body_storage<const N: usize>(
    metadata: Option<Value>,
    body_fields: [(
        UsageBodyField,
        &UsageBodyStorage,
        Option<&Value>,
        Option<&str>,
    ); N],
) -> Option<Value> {
    let mut metadata = match metadata {
        Some(Value::Object(object)) => object,
        Some(value) => {
            let mut object = Map::new();
            object.insert("request_metadata".to_string(), value);
            object
        }
        None => Map::new(),
    };
    let should_replace = !metadata.is_empty()
        || body_fields.iter().any(|(_, storage, value, explicit_ref)| {
            storage.has_detached_blob() || value.is_some() || explicit_ref.is_some()
        });
    if !should_replace {
        return None;
    }

    for (field, storage, value, explicit_ref) in body_fields {
        if storage.has_detached_blob() || value.is_some() || explicit_ref.is_some() {
            let ref_key = field.as_ref_key();
            metadata.remove(ref_key);
        }
    }

    Some(Value::Object(metadata))
}

async fn sync_usage_body_blob_storage<'e, E>(
    executor: E,
    request_id: &str,
    field: UsageBodyField,
    value: Option<&Value>,
    storage: &UsageBodyStorage,
    clear_existing: bool,
) -> Result<(), DataLayerError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let body_ref = usage_body_ref(request_id, field);
    if clear_existing {
        sqlx::query(DELETE_USAGE_BODY_BLOB_SQL)
            .bind(&body_ref)
            .execute(executor)
            .await
            .map_postgres_err()?;
    } else if let Some(payload_gzip) = storage.detached_blob_bytes.as_ref() {
        sqlx::query(UPSERT_USAGE_BODY_BLOB_SQL)
            .bind(&body_ref)
            .bind(request_id)
            .bind(field.as_storage_field())
            .bind(payload_gzip)
            .execute(executor)
            .await
            .map_postgres_err()?;
    } else if value.is_some() {
        sqlx::query(DELETE_USAGE_BODY_BLOB_SQL)
            .bind(&body_ref)
            .execute(executor)
            .await
            .map_postgres_err()?;
    }
    Ok(())
}

async fn sync_usage_http_audit_storage<'e, E>(
    executor: E,
    request_id: &str,
    headers: &UsageHttpAuditHeaders<'_>,
    refs: &UsageHttpAuditRefs,
    states: &UsageHttpAuditStates,
    body_capture_mode: &str,
) -> Result<(), DataLayerError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    if !headers.any_present()
        && !refs.any_present()
        && !states.any_present()
        && body_capture_mode == "none"
    {
        return Ok(());
    }

    sqlx::query(UPSERT_USAGE_HTTP_AUDIT_SQL)
        .bind(request_id)
        .bind(headers.request_headers_json)
        .bind(headers.provider_request_headers_json)
        .bind(headers.response_headers_json)
        .bind(headers.client_response_headers_json)
        .bind(refs.request_body_ref.as_deref())
        .bind(refs.provider_request_body_ref.as_deref())
        .bind(refs.response_body_ref.as_deref())
        .bind(refs.client_response_body_ref.as_deref())
        .bind(usage_body_capture_state_bind_text(
            states.request_body_state,
        ))
        .bind(usage_body_capture_state_bind_text(
            states.provider_request_body_state,
        ))
        .bind(usage_body_capture_state_bind_text(
            states.response_body_state,
        ))
        .bind(usage_body_capture_state_bind_text(
            states.client_response_body_state,
        ))
        .bind(body_capture_mode)
        .execute(executor)
        .await
        .map_postgres_err()?;

    Ok(())
}

async fn sync_usage_routing_snapshot_storage<'e, E>(
    executor: E,
    request_id: &str,
    snapshot: &UsageRoutingSnapshot,
    replace_existing: bool,
) -> Result<(), DataLayerError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    if !snapshot.any_present() && !replace_existing {
        return Ok(());
    }

    sqlx::query(UPSERT_USAGE_ROUTING_SNAPSHOT_SQL)
        .bind(request_id)
        .bind(snapshot.candidate_id.as_deref())
        .bind(snapshot.candidate_index.map(to_i32).transpose()?)
        .bind(snapshot.key_name.as_deref())
        .bind(snapshot.planner_kind.as_deref())
        .bind(snapshot.route_family.as_deref())
        .bind(snapshot.route_kind.as_deref())
        .bind(snapshot.execution_path.as_deref())
        .bind(snapshot.local_execution_runtime_miss_reason.as_deref())
        .bind(snapshot.selected_provider_id.as_deref())
        .bind(snapshot.selected_endpoint_id.as_deref())
        .bind(snapshot.selected_provider_api_key_id.as_deref())
        .bind(replace_existing)
        .execute(executor)
        .await
        .map_postgres_err()?;

    Ok(())
}

async fn sync_usage_settlement_pricing_snapshot_storage<'e, E>(
    executor: E,
    request_id: &str,
    snapshot: &UsageSettlementPricingSnapshot,
    replace_existing: bool,
) -> Result<(), DataLayerError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    if !snapshot.any_present() && !replace_existing {
        return Ok(());
    }

    sqlx::query(UPSERT_USAGE_SETTLEMENT_PRICING_SNAPSHOT_SQL)
        .bind(request_id)
        .bind(snapshot.billing_status.as_deref().unwrap_or("pending"))
        .bind(snapshot.billing_snapshot_schema_version.as_deref())
        .bind(snapshot.billing_snapshot_status.as_deref())
        .bind(snapshot.settlement_snapshot_schema_version.as_deref())
        .bind(snapshot.settlement_snapshot.as_ref())
        .bind(snapshot.billing_dimensions.as_ref())
        .bind(snapshot.billing_input_tokens)
        .bind(snapshot.billing_effective_input_tokens)
        .bind(snapshot.billing_output_tokens)
        .bind(snapshot.billing_cache_creation_tokens)
        .bind(snapshot.billing_cache_creation_5m_tokens)
        .bind(snapshot.billing_cache_creation_1h_tokens)
        .bind(snapshot.billing_cache_read_tokens)
        .bind(snapshot.billing_total_input_context)
        .bind(snapshot.billing_cache_creation_cost_usd)
        .bind(snapshot.billing_cache_read_cost_usd)
        .bind(snapshot.billing_total_cost_usd)
        .bind(snapshot.billing_actual_total_cost_usd)
        .bind(snapshot.billing_pricing_source.as_deref())
        .bind(snapshot.billing_rule_id.as_deref())
        .bind(snapshot.billing_rule_version.as_deref())
        .bind(snapshot.rate_multiplier)
        .bind(snapshot.input_price_per_1m)
        .bind(snapshot.output_price_per_1m)
        .bind(snapshot.cache_creation_price_per_1m)
        .bind(snapshot.cache_read_price_per_1m)
        .bind(snapshot.price_per_request)
        .bind(replace_existing)
        .execute(executor)
        .await
        .map_postgres_err()?;

    Ok(())
}

fn maybe_insert_string_value(metadata: &mut Map<String, Value>, key: &str, value: Option<&str>) {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return;
    };
    if metadata.contains_key(key) {
        return;
    }
    metadata.insert(key.to_string(), Value::String(value.to_string()));
}

fn maybe_insert_number_value(metadata: &mut Map<String, Value>, key: &str, value: Option<f64>) {
    let Some(value) = value.filter(|value| value.is_finite()) else {
        return;
    };
    if metadata.contains_key(key) {
        return;
    }
    let Some(number) = serde_json::Number::from_f64(value) else {
        return;
    };
    metadata.insert(key.to_string(), Value::Number(number));
}

fn usage_routing_snapshot_from_row(
    row: &sqlx::postgres::PgRow,
) -> Result<UsageRoutingSnapshot, DataLayerError> {
    Ok(UsageRoutingSnapshot {
        candidate_id: row_try_get_optional(row, "routing_candidate_id")?,
        candidate_index: row_try_get_optional::<i32>(row, "routing_candidate_index")?
            .map(|value| to_u64(value, "usage_routing_snapshots.candidate_index"))
            .transpose()?,
        key_name: row_try_get_optional(row, "routing_key_name")?,
        planner_kind: row_try_get_optional(row, "routing_planner_kind")?,
        route_family: row_try_get_optional(row, "routing_route_family")?,
        route_kind: row_try_get_optional(row, "routing_route_kind")?,
        execution_path: row_try_get_optional(row, "routing_execution_path")?,
        local_execution_runtime_miss_reason: row_try_get_optional(
            row,
            "routing_local_execution_runtime_miss_reason",
        )?,
        selected_provider_id: None,
        selected_endpoint_id: None,
        selected_provider_api_key_id: None,
    })
}

fn usage_settlement_pricing_snapshot_from_row(
    row: &sqlx::postgres::PgRow,
) -> Result<UsageSettlementPricingSnapshot, DataLayerError> {
    Ok(UsageSettlementPricingSnapshot {
        billing_status: None,
        billing_snapshot_schema_version: row_try_get_optional(
            row,
            "settlement_billing_snapshot_schema_version",
        )?,
        billing_snapshot_status: row_try_get_optional(row, "settlement_billing_snapshot_status")?,
        settlement_snapshot_schema_version: row_try_get_optional(
            row,
            "settlement_snapshot_schema_version",
        )?,
        settlement_snapshot: row_try_get_optional(row, "settlement_snapshot")?,
        billing_dimensions: row_try_get_optional(row, "settlement_billing_dimensions")?,
        billing_input_tokens: row_try_get_optional(row, "settlement_billing_input_tokens")?,
        billing_effective_input_tokens: row_try_get_optional(
            row,
            "settlement_billing_effective_input_tokens",
        )?,
        billing_output_tokens: row_try_get_optional(row, "settlement_billing_output_tokens")?,
        billing_cache_creation_tokens: row_try_get_optional(
            row,
            "settlement_billing_cache_creation_tokens",
        )?,
        billing_cache_creation_5m_tokens: row_try_get_optional(
            row,
            "settlement_billing_cache_creation_5m_tokens",
        )?,
        billing_cache_creation_1h_tokens: row_try_get_optional(
            row,
            "settlement_billing_cache_creation_1h_tokens",
        )?,
        billing_cache_read_tokens: row_try_get_optional(
            row,
            "settlement_billing_cache_read_tokens",
        )?,
        billing_total_input_context: row_try_get_optional(
            row,
            "settlement_billing_total_input_context",
        )?,
        billing_cache_creation_cost_usd: row_try_get_optional(
            row,
            "settlement_billing_cache_creation_cost_usd",
        )?,
        billing_cache_read_cost_usd: row_try_get_optional(
            row,
            "settlement_billing_cache_read_cost_usd",
        )?,
        billing_total_cost_usd: row_try_get_optional(row, "settlement_billing_total_cost_usd")?,
        billing_actual_total_cost_usd: row_try_get_optional(
            row,
            "settlement_billing_actual_total_cost_usd",
        )?,
        billing_pricing_source: row_try_get_optional(row, "settlement_billing_pricing_source")?,
        billing_rule_id: row_try_get_optional(row, "settlement_billing_rule_id")?,
        billing_rule_version: row_try_get_optional(row, "settlement_billing_rule_version")?,
        rate_multiplier: row_try_get_optional(row, "settlement_rate_multiplier")?,
        input_price_per_1m: row_try_get_optional(row, "settlement_input_price_per_1m")?,
        output_price_per_1m: row_try_get_optional(row, "settlement_output_price_per_1m")?,
        cache_creation_price_per_1m: row_try_get_optional(
            row,
            "settlement_cache_creation_price_per_1m",
        )?,
        cache_read_price_per_1m: row_try_get_optional(row, "settlement_cache_read_price_per_1m")?,
        price_per_request: row_try_get_optional(row, "settlement_price_per_request")?,
    })
}

fn attach_usage_settlement_pricing_snapshot_metadata(
    metadata: Option<Value>,
    snapshot: &UsageSettlementPricingSnapshot,
) -> Option<Value> {
    if !snapshot.any_present() {
        return metadata;
    }

    let mut metadata = match metadata {
        Some(Value::Object(object)) => object,
        Some(value) => return Some(value),
        None => Map::new(),
    };
    maybe_insert_string_value(
        &mut metadata,
        "billing_snapshot_schema_version",
        snapshot.billing_snapshot_schema_version.as_deref(),
    );
    maybe_insert_string_value(
        &mut metadata,
        "billing_snapshot_status",
        snapshot.billing_snapshot_status.as_deref(),
    );
    maybe_insert_string_value(
        &mut metadata,
        "settlement_snapshot_schema_version",
        snapshot.settlement_snapshot_schema_version.as_deref(),
    );
    if !metadata.contains_key("settlement_snapshot") {
        if let Some(value) = snapshot.settlement_snapshot.clone() {
            metadata.insert("settlement_snapshot".to_string(), value);
        }
    }
    if !metadata.contains_key("billing_dimensions") {
        if let Some(value) = snapshot.billing_dimensions.clone() {
            metadata.insert("billing_dimensions".to_string(), value);
        }
    }
    maybe_insert_number_value(&mut metadata, "rate_multiplier", snapshot.rate_multiplier);
    maybe_insert_number_value(
        &mut metadata,
        "input_price_per_1m",
        snapshot.input_price_per_1m,
    );
    maybe_insert_number_value(
        &mut metadata,
        "output_price_per_1m",
        snapshot.output_price_per_1m,
    );
    maybe_insert_number_value(
        &mut metadata,
        "cache_creation_price_per_1m",
        snapshot.cache_creation_price_per_1m,
    );
    maybe_insert_number_value(
        &mut metadata,
        "cache_read_price_per_1m",
        snapshot.cache_read_price_per_1m,
    );
    maybe_insert_number_value(
        &mut metadata,
        "price_per_request",
        snapshot.price_per_request,
    );
    (!metadata.is_empty()).then_some(Value::Object(metadata))
}

fn usage_body_sql_columns(field: UsageBodyField) -> (&'static str, &'static str) {
    match field {
        UsageBodyField::RequestBody => ("request_body", "request_body_compressed"),
        UsageBodyField::ProviderRequestBody => {
            ("provider_request_body", "provider_request_body_compressed")
        }
        UsageBodyField::ResponseBody => ("response_body", "response_body_compressed"),
        UsageBodyField::ClientResponseBody => {
            ("client_response_body", "client_response_body_compressed")
        }
    }
}
