//! `/api/admin/tasks`: background task runs, events, cancellation and manual triggers.

use aether_db::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskListQuery, BackgroundTaskStatus, StoredBackgroundTaskRun,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use super::support::{bad_request, not_found, AdminPath, AdminResult};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::{
    attach_admin_audit_response, mark_sensitive_admin_response_no_store, query_param_value,
    unix_secs_to_rfc3339,
};
use crate::task_runtime::{self, set_cancel_signal, TASK_KEY_PROVIDER_DELETE};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("tasks_manage", kind, "admin:tasks")
}

const DEFAULT_PAGE_SIZE: usize = 20;
const DEFAULT_EVENTS_PAGE_SIZE: usize = 50;
const MAX_PAGE_SIZE: usize = 100;

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get("/api/admin/tasks/", spec("list_tasks"), list_tasks)
        .get("/api/admin/tasks/stats/", spec("stats"), task_stats)
        .get("/api/admin/tasks/{run_id}", spec("detail"), task_detail)
        .get(
            "/api/admin/tasks/{run_id}/events",
            spec("events"),
            task_events,
        )
        .post(
            "/api/admin/tasks/{run_id}/cancel",
            spec("cancel"),
            cancel_task,
        )
        .post(
            "/api/admin/tasks/{task_key}/trigger",
            spec("trigger"),
            trigger_task,
        )
}

fn task_not_found() -> Response {
    not_found("Task not found")
}

/// `(page, page_size, offset)` from `page`/`page_size` query parameters.
fn pagination(query: Option<&str>, default_page_size: usize) -> (usize, usize, usize) {
    let parse = |key| query_param_value(query, key).and_then(|value| value.parse::<usize>().ok());
    let page = parse("page").unwrap_or(1).max(1);
    let page_size = parse("page_size")
        .unwrap_or(default_page_size)
        .clamp(1, MAX_PAGE_SIZE);
    (page, page_size, (page - 1).saturating_mul(page_size))
}

/// List items only expose presence flags for payload/result/error, never their content.
fn task_list_item(run: &StoredBackgroundTaskRun) -> Value {
    json!({
        "id": run.id,
        "task_key": run.task_key,
        "kind": run.kind.as_database(),
        "trigger": run.trigger,
        "status": run.status.as_database(),
        "attempt": run.attempt,
        "max_attempts": run.max_attempts,
        "owner_instance": run.owner_instance,
        "progress_percent": run.progress_percent,
        "progress_message": run.progress_message,
        "has_payload": run.payload_json.is_some(),
        "has_result": run.result_json.is_some(),
        "has_error": run.error_message.is_some(),
        "cancel_requested": run.cancel_requested,
        "created_by": run.created_by,
        "created_at": unix_secs_to_rfc3339(run.created_at_unix_secs),
        "started_at": run.started_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "finished_at": run.finished_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "updated_at": unix_secs_to_rfc3339(run.updated_at_unix_secs),
    })
}

async fn list_tasks(State(state): State<AppState>, admin: AdminContext) -> AdminResult {
    let query = admin.query_string();
    let (page, page_size, offset) = pagination(query, DEFAULT_PAGE_SIZE);
    let kind = query_param_value(query, "kind")
        .map(|value| BackgroundTaskKind::from_database(&value))
        .transpose()
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    let status = query_param_value(query, "status")
        .map(|value| BackgroundTaskStatus::from_database(&value))
        .transpose()
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    let runs = state
        .list_background_task_runs(&BackgroundTaskListQuery {
            task_key_substring: query_param_value(query, "task_key"),
            kind,
            status,
            trigger: query_param_value(query, "trigger"),
            offset,
            limit: page_size,
        })
        .await?;
    let definitions = task_runtime::task_definitions()
        .iter()
        .map(|definition| {
            json!({
                "task_key": definition.key,
                "kind": definition.kind.as_str(),
                "trigger": definition.trigger,
                "max_attempts": definition.retry_policy.max_attempts,
                "singleton": definition.singleton,
                "persist_history": definition.persist_history,
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "items": runs.items.iter().map(task_list_item).collect::<Vec<_>>(),
        "total": runs.total,
        "page": page,
        "page_size": page_size,
        "pages": runs.total.div_ceil(page_size),
        "definitions": definitions,
    }))
    .into_response())
}

async fn task_stats(State(state): State<AppState>) -> AdminResult {
    let stats = state.summarize_background_task_runs().await?;
    Ok(Json(json!({
        "total": stats.total,
        "running_count": stats.running_count,
        "by_status": stats.by_status,
        "by_kind": stats.by_kind,
        "registered_tasks": task_runtime::task_definitions().len(),
    }))
    .into_response())
}

async fn task_detail(
    State(state): State<AppState>,
    AdminPath(run_id): AdminPath<String>,
) -> AdminResult {
    let Some(run) = state.find_background_task_run(&run_id).await? else {
        return Ok(task_not_found());
    };
    let response = Json(json!({
        "id": run.id,
        "task_key": run.task_key,
        "kind": run.kind.as_database(),
        "trigger": run.trigger,
        "status": run.status.as_database(),
        "attempt": run.attempt,
        "max_attempts": run.max_attempts,
        "owner_instance": run.owner_instance,
        "progress_percent": run.progress_percent,
        "progress_message": run.progress_message,
        "payload": run.payload_json,
        "result": run.result_json,
        "error_message": run.error_message,
        "cancel_requested": run.cancel_requested,
        "created_by": run.created_by,
        "created_at": unix_secs_to_rfc3339(run.created_at_unix_secs),
        "started_at": run.started_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "finished_at": run.finished_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "updated_at": unix_secs_to_rfc3339(run.updated_at_unix_secs),
    }))
    .into_response();
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            response,
            "admin_task_detail_viewed",
            "view_task_detail",
            "background_task",
            &run_id,
        ),
    ))
}

async fn task_events(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(run_id): AdminPath<String>,
) -> AdminResult {
    let (page, page_size, offset) = pagination(admin.query_string(), DEFAULT_EVENTS_PAGE_SIZE);
    let events = state
        .list_background_task_events(&run_id, offset, page_size)
        .await?;
    let items = events
        .into_iter()
        .map(|event| {
            json!({
                "id": event.id,
                "run_id": event.run_id,
                "event_type": event.event_type,
                "message": event.message,
                "payload": event.payload_json,
                "created_at": unix_secs_to_rfc3339(event.created_at_unix_secs),
            })
        })
        .collect::<Vec<_>>();
    Ok(mark_sensitive_admin_response_no_store(
        Json(json!({ "items": items, "page": page, "page_size": page_size })).into_response(),
    ))
}

async fn cancel_task(
    State(state): State<AppState>,
    AdminPath(run_id): AdminPath<String>,
) -> AdminResult {
    let now = task_runtime::now_unix_secs();
    if !state
        .request_cancel_background_task_run(&run_id, now)
        .await?
    {
        return Ok(task_not_found());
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
        Json(json!({
            "id": run_id,
            "status": "cancel_requested",
            "message": "Task cancellation requested",
        }))
        .into_response(),
        "admin_task_cancel_requested",
        "cancel_task",
        "background_task",
        &run_id,
    ))
}

async fn trigger_task(
    State(state): State<AppState>,
    AdminPath(task_key): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if task_key != TASK_KEY_PROVIDER_DELETE {
        return Ok(bad_request(format!("Unsupported task_key: {task_key}")));
    }
    let payload = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(&body)
            .map_err(|err| GatewayError::Internal(format!("invalid json body: {err}")))?
    };
    let provider_id = payload
        .get("provider_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            GatewayError::Internal(
                "admin task trigger provider delete requires provider_id".to_string(),
            )
        })?;
    let Some(run_id) =
        task_runtime::submit_provider_delete_task(&state, provider_id, Some("admin")).await?
    else {
        return Ok(not_found("Provider 不存在"));
    };
    Ok(attach_admin_audit_response(
        Json(json!({ "task_key": task_key, "run_id": run_id, "status": "queued" })).into_response(),
        "admin_task_triggered",
        "trigger_task",
        "background_task",
        &task_key,
    ))
}

#[cfg(test)]
mod tests {
    use super::task_list_item;
    use aether_db::repository::background_tasks::{
        BackgroundTaskKind, BackgroundTaskStatus, StoredBackgroundTaskRun,
    };
    use serde_json::json;

    #[test]
    fn task_list_item_exposes_only_safe_diagnostic_presence_flags() {
        let run = StoredBackgroundTaskRun {
            id: "run-1".to_string(),
            task_key: "provider.oauth.import".to_string(),
            kind: BackgroundTaskKind::OnDemand,
            trigger: "manual".to_string(),
            status: BackgroundTaskStatus::Failed,
            attempt: 1,
            max_attempts: 3,
            owner_instance: Some("gateway-1".to_string()),
            progress_percent: 100,
            progress_message: Some("task failed".to_string()),
            payload_json: Some(json!({"refresh_token": "secret-refresh-token"})),
            result_json: Some(json!({"access_token": "secret-access-token"})),
            error_message: Some("upstream error containing secret-api-key".to_string()),
            cancel_requested: false,
            created_by: Some("admin".to_string()),
            created_at_unix_secs: 1,
            started_at_unix_secs: Some(2),
            finished_at_unix_secs: Some(3),
            updated_at_unix_secs: 3,
        };

        let item = task_list_item(&run);
        assert_eq!(item["status"], "failed");
        assert_eq!(item["has_payload"], true);
        assert_eq!(item["has_result"], true);
        assert_eq!(item["has_error"], true);
        for hidden in ["payload", "result", "error_message"] {
            assert!(item.get(hidden).is_none());
        }
        let serialized = item.to_string();
        for secret in [
            "secret-refresh-token",
            "secret-access-token",
            "secret-api-key",
        ] {
            assert!(!serialized.contains(secret));
        }
    }
}
