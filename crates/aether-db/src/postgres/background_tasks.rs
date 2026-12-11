//! Background task runs and their event log.
//!
//! Every run and event is sanitized both before it is written and after it is
//! read, so diagnostics persisted by older versions never leak through the API.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use ts_rs::TS;

use crate::serde_time::{unix_rfc3339, unix_rfc3339_opt};
use crate::DataLayerError;

const BACKGROUND_TASK_DEFAULT_ERROR_CODE: &str = "background_task_failed";
const BACKGROUND_TASK_UNCLASSIFIED_EVENT: &str = "unclassified_event";
const MAX_BACKGROUND_TASK_METADATA_FIELDS: usize = 48;
const SAFE_BACKGROUND_TASK_METADATA_FIELDS: &[&str] = &[
    "bytes",
    "created_count",
    "deleted_endpoints",
    "deleted_keys",
    "error_code",
    "failed",
    "partition",
    "replaced_count",
    "stage",
    "status",
    "success",
    "total",
    "total_endpoints",
    "total_keys",
    "trigger",
];

macro_rules! text_enum {
    ($name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[serde(try_from = "String")]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub fn as_database(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = DataLayerError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value.trim().to_ascii_lowercase().as_str() {
                    $($text => Ok(Self::$variant),)+
                    other => Err(DataLayerError::UnexpectedValue(format!(
                        concat!("unsupported ", stringify!($name), ": {}"),
                        other
                    ))),
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = DataLayerError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }
    };
}

text_enum!(BackgroundTaskKind {
    Scheduled = "scheduled",
    Daemon = "daemon",
    OnDemand = "on_demand",
    FireAndForget = "fire_and_forget",
});

text_enum!(BackgroundTaskStatus {
    Queued = "queued",
    Running = "running",
    Retrying = "retrying",
    Succeeded = "succeeded",
    Failed = "failed",
    Cancelled = "cancelled",
    Skipped = "skipped",
});

/// A run row. Serializes as the admin detail view; `payload`, `result` and
/// `error_message` hold only sanitized metadata and error codes.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize, TS)]
pub struct BackgroundTaskRun {
    pub id: String,
    pub task_key: String,
    #[sqlx(try_from = "String")]
    pub kind: BackgroundTaskKind,
    pub trigger: String,
    #[sqlx(try_from = "String")]
    pub status: BackgroundTaskStatus,
    pub attempt: i32,
    pub max_attempts: i32,
    /// Never persisted (see `sanitize`).
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub owner_instance: Option<String>,
    pub progress_percent: i32,
    /// Never persisted (see `sanitize`).
    #[serde(skip_serializing)]
    #[ts(skip)]
    pub progress_message: Option<String>,
    #[serde(rename = "payload")]
    pub payload_json: Option<Value>,
    #[serde(rename = "result")]
    pub result_json: Option<Value>,
    pub error_message: Option<String>,
    pub cancel_requested: bool,
    pub created_by: Option<String>,
    #[serde(rename = "created_at", serialize_with = "unix_rfc3339")]
    #[ts(type = "string")]
    pub created_at_unix_secs: i64,
    #[serde(rename = "started_at", serialize_with = "unix_rfc3339_opt")]
    #[ts(type = "string | null")]
    pub started_at_unix_secs: Option<i64>,
    #[serde(rename = "finished_at", serialize_with = "unix_rfc3339_opt")]
    #[ts(type = "string | null")]
    pub finished_at_unix_secs: Option<i64>,
    #[serde(rename = "updated_at", serialize_with = "unix_rfc3339")]
    #[ts(type = "string")]
    pub updated_at_unix_secs: i64,
}

impl BackgroundTaskRun {
    pub fn sanitize(&mut self) {
        self.owner_instance = None;
        self.created_by = sanitize_background_task_actor(self.created_by.take());
        self.progress_message = None;
        self.payload_json = sanitize_background_task_metadata(self.payload_json.take());
        self.result_json = sanitize_background_task_metadata(self.result_json.take());
        self.error_message =
            sanitize_background_task_error_code(self.status, self.error_message.take());
    }

    fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize, TS)]
pub struct BackgroundTaskEvent {
    pub id: String,
    pub run_id: String,
    pub event_type: String,
    pub message: String,
    #[serde(rename = "payload")]
    pub payload_json: Option<Value>,
    #[serde(rename = "created_at", serialize_with = "unix_rfc3339")]
    #[ts(type = "string")]
    pub created_at_unix_secs: i64,
}

impl BackgroundTaskEvent {
    pub fn sanitize(&mut self) {
        self.event_type = sanitize_background_task_event_type(&self.event_type);
        self.message = self.event_type.clone();
        self.payload_json = sanitize_background_task_metadata(self.payload_json.take());
    }

    fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }
}

/// Optional run filters; `task_key` matches case-insensitively as a substring.
#[derive(Debug, Clone, Default)]
pub struct BackgroundTaskFilter {
    pub task_key: Option<String>,
    pub kind: Option<BackgroundTaskKind>,
    pub status: Option<BackgroundTaskStatus>,
    pub trigger: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
pub struct BackgroundTaskSummary {
    pub total: i64,
    pub running_count: i64,
    #[ts(as = "std::collections::BTreeMap<BackgroundTaskStatus, i64>")]
    pub by_status: std::collections::BTreeMap<String, i64>,
    #[ts(as = "std::collections::BTreeMap<BackgroundTaskKind, i64>")]
    pub by_kind: std::collections::BTreeMap<String, i64>,
}

const RUN_COLUMNS: &str = r#"id, task_key, kind, "trigger", status, attempt, max_attempts,
  owner_instance, progress_percent, progress_message, payload_json, result_json, error_message,
  cancel_requested, created_by, created_at_unix_secs, started_at_unix_secs, finished_at_unix_secs,
  updated_at_unix_secs"#;
const RUN_FILTER: &str = r#"($1::text IS NULL OR kind = $1) AND ($2::text IS NULL OR status = $2)
  AND ($3::text IS NULL OR "trigger" = $3) AND ($4::text IS NULL OR task_key ILIKE '%' || $4 || '%')"#;

fn bind_filter<'q, O>(
    query: sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    filter: &'q BackgroundTaskFilter,
) -> sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    query
        .bind(filter.kind.map(BackgroundTaskKind::as_database))
        .bind(filter.status.map(BackgroundTaskStatus::as_database))
        .bind(filter.trigger.as_deref())
        .bind(filter.task_key.as_deref())
}

#[derive(Debug, Clone)]
pub struct BackgroundTasks {
    pool: PgPool,
}

impl BackgroundTasks {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_run(&self, id: &str) -> Result<Option<BackgroundTaskRun>, DataLayerError> {
        let sql = format!("SELECT {RUN_COLUMNS} FROM background_task_runs WHERE id = $1");
        let run: Option<BackgroundTaskRun> = sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(run.map(BackgroundTaskRun::sanitized))
    }

    pub async fn list_runs(
        &self,
        filter: &BackgroundTaskFilter,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<BackgroundTaskRun>, i64), DataLayerError> {
        let count_sql = format!("SELECT COUNT(*) FROM background_task_runs WHERE {RUN_FILTER}");
        let (total,): (i64,) = bind_filter(sqlx::query_as(&count_sql), filter)
            .fetch_one(&self.pool)
            .await?;
        let sql = format!(
            "SELECT {RUN_COLUMNS} FROM background_task_runs WHERE {RUN_FILTER} \
             ORDER BY created_at_unix_secs DESC, updated_at_unix_secs DESC LIMIT $5 OFFSET $6"
        );
        let runs: Vec<BackgroundTaskRun> = bind_filter(sqlx::query_as(&sql), filter)
            .bind(limit.max(1))
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
        Ok((
            runs.into_iter().map(BackgroundTaskRun::sanitized).collect(),
            total,
        ))
    }

    pub async fn list_events(
        &self,
        run_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<BackgroundTaskEvent>, DataLayerError> {
        let events: Vec<BackgroundTaskEvent> = sqlx::query_as(
            "SELECT id, run_id, event_type, message, payload_json, created_at_unix_secs \
             FROM background_task_events WHERE run_id = $1 \
             ORDER BY created_at_unix_secs ASC, id ASC LIMIT $2 OFFSET $3",
        )
        .bind(run_id)
        .bind(limit.max(1))
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        Ok(events
            .into_iter()
            .map(BackgroundTaskEvent::sanitized)
            .collect())
    }

    pub async fn summarize(&self) -> Result<BackgroundTaskSummary, DataLayerError> {
        let groups: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT status, kind, COUNT(*) FROM background_task_runs GROUP BY status, kind",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut summary = BackgroundTaskSummary::default();
        for (status, kind, count) in groups {
            summary.total += count;
            if status == "running" {
                summary.running_count += count;
            }
            *summary.by_status.entry(status).or_default() += count;
            *summary.by_kind.entry(kind).or_default() += count;
        }
        Ok(summary)
    }

    pub async fn upsert_run(&self, run: &BackgroundTaskRun) -> Result<(), DataLayerError> {
        let mut run = run.clone();
        run.sanitize();
        if run.id.trim().is_empty()
            || run.task_key.trim().is_empty()
            || run.trigger.trim().is_empty()
        {
            return Err(DataLayerError::UnexpectedValue(
                "background task run identity is empty".into(),
            ));
        }
        if !(0..=100).contains(&run.progress_percent) {
            return Err(DataLayerError::UnexpectedValue(format!(
                "background task progress_percent out of range: {}",
                run.progress_percent
            )));
        }
        sqlx::query(&format!(
            r#"INSERT INTO background_task_runs ({RUN_COLUMNS})
VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
ON CONFLICT (id) DO UPDATE SET task_key = EXCLUDED.task_key, kind = EXCLUDED.kind,
  "trigger" = EXCLUDED."trigger", status = EXCLUDED.status, attempt = EXCLUDED.attempt,
  max_attempts = EXCLUDED.max_attempts, owner_instance = EXCLUDED.owner_instance,
  progress_percent = EXCLUDED.progress_percent, progress_message = EXCLUDED.progress_message,
  payload_json = EXCLUDED.payload_json, result_json = EXCLUDED.result_json,
  error_message = EXCLUDED.error_message, cancel_requested = EXCLUDED.cancel_requested,
  created_by = EXCLUDED.created_by, created_at_unix_secs = EXCLUDED.created_at_unix_secs,
  started_at_unix_secs = EXCLUDED.started_at_unix_secs,
  finished_at_unix_secs = EXCLUDED.finished_at_unix_secs,
  updated_at_unix_secs = EXCLUDED.updated_at_unix_secs"#
        ))
        .bind(&run.id)
        .bind(&run.task_key)
        .bind(run.kind.as_database())
        .bind(&run.trigger)
        .bind(run.status.as_database())
        .bind(run.attempt)
        .bind(run.max_attempts)
        .bind(&run.owner_instance)
        .bind(run.progress_percent)
        .bind(&run.progress_message)
        .bind(&run.payload_json)
        .bind(&run.result_json)
        .bind(&run.error_message)
        .bind(run.cancel_requested)
        .bind(&run.created_by)
        .bind(run.created_at_unix_secs)
        .bind(run.started_at_unix_secs)
        .bind(run.finished_at_unix_secs)
        .bind(run.updated_at_unix_secs)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Returns whether the run exists.
    pub async fn request_cancel(
        &self,
        id: &str,
        now_unix_secs: i64,
    ) -> Result<bool, DataLayerError> {
        let updated = sqlx::query(
            "UPDATE background_task_runs SET cancel_requested = TRUE, updated_at_unix_secs = $2 \
             WHERE id = $1",
        )
        .bind(id)
        .bind(now_unix_secs)
        .execute(&self.pool)
        .await?;
        Ok(updated.rows_affected() > 0)
    }

    pub async fn upsert_event(&self, event: &BackgroundTaskEvent) -> Result<(), DataLayerError> {
        let event = event.clone().sanitized();
        if [&event.id, &event.run_id, &event.event_type]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return Err(DataLayerError::UnexpectedValue(
                "background task event identity is empty".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO background_task_events \
               (id, run_id, event_type, message, payload_json, created_at_unix_secs) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (id) DO UPDATE SET run_id = EXCLUDED.run_id, \
               event_type = EXCLUDED.event_type, message = EXCLUDED.message, \
               payload_json = EXCLUDED.payload_json, \
               created_at_unix_secs = EXCLUDED.created_at_unix_secs",
        )
        .bind(&event.id)
        .bind(&event.run_id)
        .bind(&event.event_type)
        .bind(&event.message)
        .bind(&event.payload_json)
        .bind(event.created_at_unix_secs)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

fn sanitize_background_task_error_code(
    status: BackgroundTaskStatus,
    value: Option<String>,
) -> Option<String> {
    if status != BackgroundTaskStatus::Failed {
        return None;
    }
    let value = value?.trim().to_ascii_lowercase();
    let code = match value.as_str() {
        "background_task_failed" | "background_task_panicked" | "provider_delete_failed" => value,
        _ => BACKGROUND_TASK_DEFAULT_ERROR_CODE.to_string(),
    };
    Some(code)
}

fn sanitize_background_task_event_type(value: &str) -> String {
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "cancel_requested" | "failed" | "queued" | "running" | "skipped" | "succeeded"
        | "worker_boot" => value,
        _ => BACKGROUND_TASK_UNCLASSIFIED_EVENT.to_string(),
    }
}

fn sanitize_background_task_actor(value: Option<String>) -> Option<String> {
    let value = value?.trim().to_ascii_lowercase();
    matches!(value.as_str(), "admin" | "scheduler" | "system").then_some(value)
}

fn sanitize_background_task_metadata(value: Option<Value>) -> Option<Value> {
    let Value::Object(object) = value? else {
        return None;
    };
    let mut sanitized = serde_json::Map::new();
    for (key, value) in object.into_iter().take(MAX_BACKGROUND_TASK_METADATA_FIELDS) {
        let normalized_key = key.trim().to_ascii_lowercase();
        if !SAFE_BACKGROUND_TASK_METADATA_FIELDS.contains(&normalized_key.as_str()) {
            continue;
        }
        let Some(value) = sanitize_background_task_metadata_value(&normalized_key, value) else {
            continue;
        };
        sanitized.insert(normalized_key, value);
    }
    (!sanitized.is_empty()).then_some(Value::Object(sanitized))
}

fn sanitize_background_task_metadata_value(key: &str, value: Value) -> Option<Value> {
    match key {
        "bytes" | "created_count" | "deleted_endpoints" | "deleted_keys" | "failed"
        | "partition" | "replaced_count" | "success" | "total" | "total_endpoints"
        | "total_keys" => value.is_u64().then_some(value),
        "error_code" => value
            .as_str()
            .and_then(sanitize_background_task_metadata_error_code)
            .map(Value::String),
        "trigger" => sanitize_background_task_metadata_enum(value, &["manual", "scheduled"]),
        "status" => sanitize_background_task_metadata_enum(
            value,
            &[
                "cancelled",
                "completed",
                "failed",
                "pending",
                "processing",
                "queued",
                "running",
                "skipped",
                "succeeded",
            ],
        ),
        "stage" => sanitize_background_task_metadata_enum(
            value,
            &[
                "completed",
                "deleting_endpoints",
                "deleting_keys",
                "deleting_models",
                "deleting_provider",
                "disabling",
                "failed",
                "preparing",
                "queued",
                "skipped",
            ],
        ),
        _ => None,
    }
}

fn sanitize_background_task_metadata_enum(value: Value, allowed: &[&str]) -> Option<Value> {
    let value = value.as_str()?.trim().to_ascii_lowercase();
    allowed
        .contains(&value.as_str())
        .then_some(Value::String(value))
}

fn sanitize_background_task_metadata_error_code(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    Some(match value.as_str() {
        "background_task_failed" | "background_task_panicked" | "provider_delete_failed" => value,
        _ if value.is_empty() => return None,
        _ => BACKGROUND_TASK_DEFAULT_ERROR_CODE.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(status: BackgroundTaskStatus) -> BackgroundTaskRun {
        BackgroundTaskRun {
            id: "run-1".into(),
            task_key: "security-review".into(),
            kind: BackgroundTaskKind::OnDemand,
            trigger: "manual".into(),
            status,
            attempt: 1,
            max_attempts: 3,
            owner_instance: Some("gateway-a".into()),
            progress_percent: 50,
            progress_message: Some("Bearer secret-access-token".into()),
            payload_json: None,
            result_json: None,
            error_message: Some("upstream response included a credential".into()),
            cancel_requested: false,
            created_by: Some("admin@example.com".into()),
            created_at_unix_secs: 1,
            started_at_unix_secs: Some(2),
            finished_at_unix_secs: None,
            updated_at_unix_secs: 3,
        }
    }

    #[test]
    fn run_sanitization_keeps_only_allow_listed_metadata() {
        let mut failed = run(BackgroundTaskStatus::Failed);
        failed.payload_json = Some(json!({
            "provider_id": "provider-1",
            "partition": 7,
            "success": 1,
            "access_token": "secret-access-token",
            "provider_id ": "Bearer secret-access-token",
            "nested": {"refresh_token": "secret-refresh-token"},
        }));
        failed.result_json =
            Some(json!({"error_code": "raw-provider-error", "failed": 2, "token": "x"}));
        failed.sanitize();
        assert_eq!(failed.progress_message, None);
        assert_eq!(failed.owner_instance, None);
        assert_eq!(failed.created_by, None);
        assert_eq!(
            failed.payload_json,
            Some(json!({"partition": 7, "success": 1}))
        );
        assert_eq!(
            failed.result_json,
            Some(json!({"error_code": BACKGROUND_TASK_DEFAULT_ERROR_CODE, "failed": 2}))
        );
        assert_eq!(
            failed.error_message.as_deref(),
            Some(BACKGROUND_TASK_DEFAULT_ERROR_CODE)
        );

        let succeeded = run(BackgroundTaskStatus::Succeeded).sanitized();
        assert_eq!(succeeded.error_message, None);
    }

    #[test]
    fn event_sanitization_canonicalizes_type_message_and_payload() {
        let event = BackgroundTaskEvent {
            id: "event-1".into(),
            run_id: "run-1".into(),
            event_type: "provider returned secret-token".into(),
            message: "Authorization: Bearer secret-token".into(),
            payload_json: Some(json!({
                "bytes": 42,
                "error_code": "upstream said secret-token",
                "token": "secret-token",
            })),
            created_at_unix_secs: 4,
        }
        .sanitized();
        assert_eq!(event.event_type, BACKGROUND_TASK_UNCLASSIFIED_EVENT);
        assert_eq!(event.message, BACKGROUND_TASK_UNCLASSIFIED_EVENT);
        assert_eq!(
            event.payload_json,
            Some(json!({"bytes": 42, "error_code": BACKGROUND_TASK_DEFAULT_ERROR_CODE}))
        );
    }
}
