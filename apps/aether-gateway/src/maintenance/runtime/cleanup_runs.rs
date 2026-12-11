//! Cleanup run history (the `admin_cleanup_run_history` system config) and
//! the asynchronous admin purge tasks that report into it.

use std::time::Instant;

use aether_db::system::{PurgeSummary, PurgeTarget};
use aether_db::DataLayerError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{info, warn};

use crate::data::GatewayDataState;
use crate::{AppState, GatewayError};

use super::{now_unix_secs, system_config_usize};

const CLEANUP_RUN_HISTORY_KEY: &str = "admin_cleanup_run_history";
const CLEANUP_RUN_HISTORY_LIMIT: usize = 50;
const REQUEST_BODY_PROGRESS_UPDATE_BATCHES: usize = 10;

pub(crate) const USAGE_CLEANUP_KIND: &str = "usage_cleanup";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AdminCleanupRunRecord {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) trigger: String,
    pub(crate) status: String,
    pub(crate) message: String,
    pub(crate) started_at_unix_secs: u64,
    pub(crate) completed_at_unix_secs: Option<u64>,
    pub(crate) duration_ms: Option<u64>,
    pub(crate) summary: Value,
    pub(crate) error: Option<String>,
}

fn elapsed_ms(started_at: Instant) -> u64 {
    started_at
        .elapsed()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

impl AdminCleanupRunRecord {
    fn new(
        kind: &str,
        trigger: &str,
        status: &str,
        message: String,
        started_at_unix_secs: u64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            kind: kind.into(),
            trigger: trigger.into(),
            status: status.into(),
            message,
            started_at_unix_secs,
            completed_at_unix_secs: None,
            duration_ms: None,
            summary: json!({}),
            error: None,
        }
    }

    /// The same run at a later state; `completed`/`failed` stamp the completion time.
    fn advanced(
        &self,
        status: &str,
        message: String,
        summary: Value,
        started_at: Instant,
        error: Option<String>,
    ) -> Self {
        Self {
            status: status.into(),
            message,
            completed_at_unix_secs: matches!(status, "completed" | "failed").then(now_unix_secs),
            duration_ms: Some(elapsed_ms(started_at)),
            summary,
            error,
            ..self.clone()
        }
    }
}

/// Stored error categories never carry backend details (connection strings, paths).
const ERROR_CATEGORIES: &[&str] = &[
    "invalid_configuration",
    "invalid_input",
    "postgres",
    "redis",
    "sql",
    "timed_out",
    "unexpected_value",
    "internal_error",
    "upstream_unavailable",
    "control_unavailable",
    "planning_timed_out",
    "admission_timed_out",
    "upstream_error",
    "request_rejected",
    "plan_usage_limited",
    "operation_rejected",
];

pub(super) fn cleanup_data_layer_error_category(error: &DataLayerError) -> &'static str {
    match error {
        DataLayerError::InvalidConfiguration(_) => "invalid_configuration",
        DataLayerError::InvalidInput(_) => "invalid_input",
        DataLayerError::Postgres(_) => "postgres",
        DataLayerError::Redis(_) => "redis",
        DataLayerError::Sql(_) => "sql",
        DataLayerError::TimedOut(_) => "timed_out",
        DataLayerError::UnexpectedValue(_) => "unexpected_value",
    }
}

fn cleanup_gateway_error_category(error: &GatewayError) -> &'static str {
    match error {
        GatewayError::UpstreamUnavailable { .. } => "upstream_unavailable",
        GatewayError::ControlUnavailable { .. } => "control_unavailable",
        GatewayError::LocalExecutionPlanningTimeout { .. } => "planning_timed_out",
        GatewayError::AdmissionTimeout { .. } => "admission_timed_out",
        GatewayError::Client { status, .. } if status.is_server_error() => "upstream_error",
        GatewayError::Client { .. } => "request_rejected",
        GatewayError::LastActiveAdminUpdateDenied | GatewayError::LastActiveAdminDeleteDenied => {
            "operation_rejected"
        }
        GatewayError::Internal(_) => "internal_error",
    }
}

/// Maps stored errors (including legacy full messages) onto a category.
fn normalize_stored_cleanup_error(error: &str) -> &'static str {
    const LEGACY_PREFIXES: &[(&str, &str)] = &[
        ("invalid configuration:", "invalid_configuration"),
        ("invalid input:", "invalid_input"),
        ("postgres error:", "postgres"),
        ("redis error:", "redis"),
        ("sql error:", "sql"),
        ("operation timed out:", "timed_out"),
        ("unexpected database value:", "unexpected_value"),
    ];
    let error = error.trim();
    ERROR_CATEGORIES
        .iter()
        .find(|category| **category == error)
        .copied()
        .or_else(|| {
            LEGACY_PREFIXES
                .iter()
                .find(|(prefix, _)| error.starts_with(prefix))
                .map(|(_, category)| *category)
        })
        .unwrap_or("internal_error")
}

fn normalize_cleanup_run_record(mut record: AdminCleanupRunRecord) -> AdminCleanupRunRecord {
    record.error = record
        .error
        .as_deref()
        .map(|error| normalize_stored_cleanup_error(error).into());
    record
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdminCleanupTaskKind {
    Config,
    Users,
    RequestBodies,
    Usage,
    Stats,
}

impl AdminCleanupTaskKind {
    /// `(record kind, purge target, task name used in messages)`
    fn describe(self) -> (&'static str, Option<PurgeTarget>, &'static str) {
        match self {
            Self::Config => (
                "config_purge",
                Some(PurgeTarget::Config),
                "系统配置后台清空",
            ),
            Self::Users => (
                "users_purge",
                Some(PurgeTarget::Users),
                "非管理员用户后台清空",
            ),
            Self::RequestBodies => ("request_bodies", None, "请求/响应体后台清理"),
            Self::Usage => ("usage_purge", Some(PurgeTarget::Usage), "使用记录后台清空"),
            Self::Stats => ("stats_purge", Some(PurgeTarget::Stats), "统计聚合后台清空"),
        }
    }
}

pub(crate) async fn list_admin_cleanup_run_records(
    data: &GatewayDataState,
) -> Result<Vec<AdminCleanupRunRecord>, DataLayerError> {
    let stored = data
        .find_system_config_value(CLEANUP_RUN_HISTORY_KEY)
        .await?;
    let records = stored
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    Ok(records
        .filter_map(|item| serde_json::from_value(item.clone()).ok())
        .map(normalize_cleanup_run_record)
        .collect())
}

/// Starts (or returns the already running) purge task of `kind`.
pub(crate) async fn start_admin_system_purge_task(
    app: AppState,
    kind: AdminCleanupTaskKind,
) -> Result<AdminCleanupRunRecord, GatewayError> {
    let data = app.data.clone();
    let (record_kind, target, _) = kind.describe();
    let records = list_admin_cleanup_run_records(&data).await?;
    if let Some(running) = records
        .into_iter()
        .find(|record| record.kind == record_kind && record.status == "processing")
    {
        return Ok(running);
    }
    let (message, summary) = match kind {
        AdminCleanupTaskKind::RequestBodies => {
            let batch_size = system_config_usize(&data, "cleanup_batch_size", 1_000)
                .await?
                .max(1);
            let message = format!("请求/响应体后台清理已开始，每批 {batch_size} 条");
            (
                message,
                json!({ "batch_size": batch_size, "batches": 0, "cleaned": {} }),
            )
        }
        AdminCleanupTaskKind::Stats => (
            "统计聚合后台清空和重建已开始".into(),
            json!({ "deleted": {}, "rebuilt": {} }),
        ),
        _ => (
            format!("{}已开始", kind.describe().2),
            json!({ "deleted": {} }),
        ),
    };
    let mut record = AdminCleanupRunRecord::new(
        record_kind,
        "manual",
        "processing",
        message,
        now_unix_secs(),
    );
    record.summary = summary;
    record_admin_cleanup_run(&data, record.clone()).await?;
    match target {
        None => {
            let batch_size = record.summary["batch_size"].as_u64().unwrap_or(1) as usize;
            tokio::spawn(run_request_body_cleanup_task(
                data,
                record.clone(),
                batch_size,
            ));
        }
        Some(target) => {
            tokio::spawn(run_admin_system_purge_task(
                app,
                record.clone(),
                kind,
                target,
            ));
        }
    }
    Ok(record)
}

pub(crate) async fn record_completed_cleanup_run(
    data: &GatewayDataState,
    kind: &str,
    trigger: &str,
    started_at_unix_secs: u64,
    started_at: Instant,
    summary: Value,
    message: impl Into<String>,
) {
    let record = AdminCleanupRunRecord::new(
        kind,
        trigger,
        "processing",
        String::new(),
        started_at_unix_secs,
    )
    .advanced("completed", message.into(), summary, started_at, None);
    if let Err(err) = record_admin_cleanup_run(data, record).await {
        warn!(error = %err, kind, "failed to record cleanup run");
    }
}

pub(crate) async fn record_failed_cleanup_run(
    data: &GatewayDataState,
    kind: &str,
    trigger: &str,
    started_at_unix_secs: u64,
    started_at: Instant,
    error: &DataLayerError,
) {
    let category = Some(cleanup_data_layer_error_category(error).to_string());
    let record = AdminCleanupRunRecord::new(
        kind,
        trigger,
        "processing",
        String::new(),
        started_at_unix_secs,
    )
    .advanced(
        "failed",
        "清理执行失败".into(),
        json!({}),
        started_at,
        category,
    );
    if let Err(err) = record_admin_cleanup_run(data, record).await {
        warn!(error = %err, kind, "failed to record failed cleanup run");
    }
}

async fn record_or_warn(data: &GatewayDataState, record: AdminCleanupRunRecord, what: &str) {
    if let Err(err) = record_admin_cleanup_run(data, record).await {
        warn!(error = %err, "failed to record {what}");
    }
}

async fn run_request_body_cleanup_task(
    data: std::sync::Arc<GatewayDataState>,
    initial: AdminCleanupRunRecord,
    batch_size: usize,
) {
    let started_at = Instant::now();
    let mut total = PurgeSummary::default();
    let mut batches = 0usize;
    let summary = |total: &PurgeSummary, batches: usize| json!({ "batch_size": batch_size, "batches": batches, "cleaned": total.affected, "total": total.total() });
    loop {
        match data.purge_admin_request_bodies_batch(batch_size).await {
            Ok(batch) if batch.total() == 0 => break,
            Ok(batch) => {
                batches = batches.saturating_add(1);
                total.merge(&batch);
                if batches.is_multiple_of(REQUEST_BODY_PROGRESS_UPDATE_BATCHES) {
                    let message = format!(
                        "请求/响应体后台清理中，已处理 {batches} 批，影响 {} 行",
                        total.total()
                    );
                    let progress = initial.advanced(
                        "processing",
                        message,
                        summary(&total, batches),
                        started_at,
                        None,
                    );
                    record_or_warn(&data, progress, "request body cleanup progress").await;
                }
                tokio::task::yield_now().await;
            }
            Err(err) => {
                let category = Some(cleanup_data_layer_error_category(&err).to_string());
                let message = "请求/响应体后台清理失败".to_string();
                let failed = initial.advanced(
                    "failed",
                    message,
                    summary(&total, batches),
                    started_at,
                    category,
                );
                record_or_warn(&data, failed, "request body cleanup failure").await;
                warn!(error = %err, "request body cleanup task failed");
                return;
            }
        }
    }
    let message = format!(
        "请求/响应体后台清理完成，影响 {} 行，共 {batches} 批",
        total.total()
    );
    let completed = initial.advanced(
        "completed",
        message,
        summary(&total, batches),
        started_at,
        None,
    );
    record_or_warn(&data, completed, "request body cleanup completion").await;
    info!(
        event_name = "request_body_cleanup_task_completed",
        log_type = "ops",
        worker = "request_body_cleanup_task",
        batches,
        affected = total.total(),
        "gateway finished request body cleanup task"
    );
}

async fn run_admin_system_purge_task(
    app: AppState,
    initial: AdminCleanupRunRecord,
    kind: AdminCleanupTaskKind,
    target: PurgeTarget,
) {
    let started_at = Instant::now();
    let name = kind.describe().2;
    let record = match purge_once(&app, kind, target).await {
        Ok((summary, message)) => {
            info!(
                event_name = "admin_system_purge_task_completed",
                log_type = "ops",
                worker = "admin_system_purge_task",
                kind = ?kind,
                "gateway finished admin system purge task"
            );
            initial.advanced("completed", message, summary, started_at, None)
        }
        Err(err) => {
            warn!(error = %crate::error::redact_error_debug(&err), kind = ?kind, "admin system purge task failed");
            let category = Some(cleanup_gateway_error_category(&err).to_string());
            let message = match kind {
                AdminCleanupTaskKind::Stats => "统计聚合后台清空或重建失败".to_string(),
                _ => format!("{name}失败"),
            };
            initial.advanced("failed", message, json!({}), started_at, category)
        }
    };
    record_or_warn(&app.data, record, "admin system purge task result").await;
}

async fn purge_once(
    app: &AppState,
    kind: AdminCleanupTaskKind,
    target: PurgeTarget,
) -> Result<(Value, String), GatewayError> {
    let purge = app.purge_admin_system_data(target).await?;
    let deleted = purge.total();
    if kind != AdminCleanupTaskKind::Stats {
        let message = format!("{}完成，影响 {deleted} 行", kind.describe().2);
        return Ok((
            json!({ "deleted": purge.affected, "total": deleted }),
            message,
        ));
    }
    let rebuild = super::rebuild_admin_stats_once(&app.data).await?;
    let (hourly, daily) = (rebuild.hourly_buckets, rebuild.daily_buckets);
    let message = match rebuild.capped {
        true => format!(
            "统计聚合后台清空完成，已重建 {hourly} 个小时桶和 {daily} 个日桶，仍有历史统计待后台任务继续重建"
        ),
        false => format!(
            "统计聚合后台清空并重建完成，删除 {deleted} 行，重建 {hourly} 个小时桶和 {daily} 个日桶"
        ),
    };
    let summary = json!({
        "deleted": purge.affected,
        "rebuilt": { "hourly_buckets": hourly, "daily_buckets": daily, "capped": rebuild.capped },
        "total": deleted,
    });
    Ok((summary, message))
}

/// Upserts `record` (by id) at the head of the bounded history.
pub(crate) async fn record_admin_cleanup_run(
    data: &GatewayDataState,
    record: AdminCleanupRunRecord,
) -> Result<(), DataLayerError> {
    let record = normalize_cleanup_run_record(record);
    let mut records = list_admin_cleanup_run_records(data).await?;
    records.retain(|existing| existing.id != record.id);
    records.insert(0, record);
    records.truncate(CLEANUP_RUN_HISTORY_LIMIT);
    let value = serde_json::to_value(records).map_err(|err| {
        DataLayerError::UnexpectedValue(format!("invalid cleanup run history: {err}"))
    })?;
    data.upsert_system_config_entry(
        CLEANUP_RUN_HISTORY_KEY,
        &value,
        Some("最近的系统清理执行记录"),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_cleanup_errors_are_reduced_to_categories() {
        let error = DataLayerError::Postgres(
            "postgresql://admin:database-secret@db.internal/aether".into(),
        );
        assert_eq!(cleanup_data_layer_error_category(&error), "postgres");
        for (stored, category) in [
            (
                "postgres error: password=database-secret path=/srv/aether/private.db",
                "postgres",
            ),
            ("plan_usage_limited", "plan_usage_limited"),
            ("anything else", "internal_error"),
        ] {
            assert_eq!(normalize_stored_cleanup_error(stored), category);
        }
    }
}
