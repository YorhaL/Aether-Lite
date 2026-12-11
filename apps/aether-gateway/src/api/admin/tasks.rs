//! `/api/admin/tasks`: background task runs, their event log, and cancellation.

use aether_db::background_tasks::{
    BackgroundTaskEvent, BackgroundTaskFilter, BackgroundTaskKind, BackgroundTaskRun,
    BackgroundTaskStatus, BackgroundTaskSummary,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, Paging, Path, Query};
use crate::handlers::shared::{
    attach_admin_audit_response, mark_sensitive_admin_response_no_store,
};
use crate::task_runtime::{self, set_cancel_signal};
use crate::AppState;

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("tasks_manage", kind, "admin:tasks")
}

/// Events shown with a run; runs log a handful, this only bounds a runaway one.
const MAX_DETAIL_EVENTS: i64 = 200;

/// Contract types exported to `frontend/src/api/types`.
pub(crate) const API_TYPES: &[crate::api::types::Export] = &[
    TaskRunPage::export_all,
    TaskRunDetail::export_all,
    TaskStats::export_all,
];

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get("/api/admin/tasks", spec("list_tasks"), list_tasks)
        .get("/api/admin/tasks/stats", spec("stats"), task_stats)
        .get("/api/admin/tasks/{run_id}", spec("detail"), task_detail)
        .post(
            "/api/admin/tasks/{run_id}/cancel",
            spec("cancel"),
            cancel_task,
        )
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(flatten)]
    paging: Paging,
    task_key: Option<String>,
    trigger: Option<String>,
    kind: Option<BackgroundTaskKind>,
    status: Option<BackgroundTaskStatus>,
}

/// A run in the list: payload, result and error are reduced to presence flags.
#[derive(Debug, Serialize, TS)]
struct TaskRunSummary {
    id: String,
    task_key: String,
    kind: BackgroundTaskKind,
    trigger: String,
    status: BackgroundTaskStatus,
    attempt: i32,
    max_attempts: i32,
    progress_percent: i32,
    cancel_requested: bool,
    created_by: Option<String>,
    created_at: Option<DateTime<Utc>>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
    has_payload: bool,
    has_result: bool,
    has_error: bool,
}

fn rfc3339(unix_secs: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(unix_secs, 0)
}

impl From<BackgroundTaskRun> for TaskRunSummary {
    fn from(run: BackgroundTaskRun) -> Self {
        Self {
            created_at: rfc3339(run.created_at_unix_secs),
            started_at: run.started_at_unix_secs.and_then(rfc3339),
            finished_at: run.finished_at_unix_secs.and_then(rfc3339),
            has_payload: run.payload_json.is_some_and(|value| !value.is_null()),
            has_result: run.result_json.is_some_and(|value| !value.is_null()),
            has_error: run.error_message.is_some(),
            id: run.id,
            task_key: run.task_key,
            kind: run.kind,
            trigger: run.trigger,
            status: run.status,
            attempt: run.attempt,
            max_attempts: run.max_attempts,
            progress_percent: run.progress_percent,
            cancel_requested: run.cancel_requested,
            created_by: run.created_by,
        }
    }
}

#[derive(Serialize, TS)]
struct TaskRunPage {
    items: Vec<TaskRunSummary>,
    total: i64,
}

async fn list_tasks(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<TaskRunPage>> {
    let filter = BackgroundTaskFilter {
        task_key: query.task_key,
        trigger: query.trigger,
        kind: query.kind,
        status: query.status,
    };
    let (runs, total) = state
        .db()?
        .background_tasks()
        .list_runs(&filter, query.paging.limit, query.paging.offset)
        .await?;
    Ok(Json(TaskRunPage {
        items: runs.into_iter().map(TaskRunSummary::from).collect(),
        total,
    }))
}

#[derive(Serialize, TS)]
struct TaskStats {
    #[serde(flatten)]
    summary: BackgroundTaskSummary,
    registered_tasks: usize,
}

async fn task_stats(State(state): State<AppState>) -> ApiResult<Json<TaskStats>> {
    Ok(Json(TaskStats {
        summary: state.db()?.background_tasks().summarize().await?,
        registered_tasks: task_runtime::task_definitions().len(),
    }))
}

/// A run with its event log, oldest event first.
#[derive(Serialize, TS)]
struct TaskRunDetail {
    #[serde(flatten)]
    run: BackgroundTaskRun,
    events: Vec<BackgroundTaskEvent>,
}

async fn task_detail(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> ApiResult<Response> {
    let tasks = state.db()?.background_tasks();
    let run = tasks
        .find_run(&run_id)
        .await?
        .ok_or_else(|| ApiError::not_found("Task not found"))?;
    let events = tasks.list_events(&run_id, MAX_DETAIL_EVENTS, 0).await?;
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(TaskRunDetail { run, events }).into_response(),
            "admin_task_detail_viewed",
            "view_task_detail",
            "background_task",
            &run_id,
        ),
    ))
}

async fn cancel_task(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> ApiResult<Response> {
    let now = task_runtime::now_unix_secs();
    if !state
        .db()?
        .background_tasks()
        .request_cancel(&run_id, now)
        .await?
    {
        return Err(ApiError::not_found("Task not found"));
    }
    let _ = set_cancel_signal(&state, &run_id).await;
    task_runtime::append_event_with_logging(
        &state,
        &run_id,
        "cancel_requested",
        "cancel requested by admin",
        None,
    )
    .await;
    Ok(attach_admin_audit_response(
        StatusCode::NO_CONTENT.into_response(),
        "admin_task_cancel_requested",
        "cancel_task",
        "background_task",
        &run_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::TaskRunSummary;
    use aether_db::background_tasks::{
        BackgroundTaskKind, BackgroundTaskRun, BackgroundTaskStatus,
    };
    use serde_json::json;

    #[test]
    fn list_items_expose_only_presence_flags() {
        let run = BackgroundTaskRun {
            id: "run-1".into(),
            task_key: "provider.oauth.import".into(),
            kind: BackgroundTaskKind::OnDemand,
            trigger: "manual".into(),
            status: BackgroundTaskStatus::Failed,
            attempt: 1,
            max_attempts: 3,
            owner_instance: None,
            progress_percent: 100,
            progress_message: None,
            payload_json: Some(json!({"refresh_token": "secret-refresh-token"})),
            result_json: None,
            error_message: Some("secret-api-key".into()),
            cancel_requested: false,
            created_by: Some("admin".into()),
            created_at_unix_secs: 1,
            started_at_unix_secs: Some(2),
            finished_at_unix_secs: None,
            updated_at_unix_secs: 3,
        };
        let item = json!(TaskRunSummary::from(run));
        assert_eq!(item["status"], "failed");
        assert_eq!(item["kind"], "on_demand");
        assert_eq!(item["created_at"], "1970-01-01T00:00:01Z");
        assert_eq!(item["finished_at"], serde_json::Value::Null);
        assert_eq!(
            (
                item["has_payload"].clone(),
                item["has_result"].clone(),
                item["has_error"].clone()
            ),
            (json!(true), json!(false), json!(true))
        );
        let serialized = item.to_string();
        for hidden in ["\"payload\"", "\"result\"", "error_message", "secret-"] {
            assert!(
                !serialized.contains(hidden),
                "{hidden} leaked: {serialized}"
            );
        }
    }
}
