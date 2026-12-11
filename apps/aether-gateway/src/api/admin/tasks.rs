//! `/api/admin/tasks`: background task runs, events, cancellation and manual triggers.

use aether_db::background_tasks::{
    BackgroundTaskEvent, BackgroundTaskFilter, BackgroundTaskKind, BackgroundTaskRun,
    BackgroundTaskStatus, BackgroundTaskSummary,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, Path, Query};
use crate::handlers::shared::{
    attach_admin_audit_response, mark_sensitive_admin_response_no_store,
};
use crate::task_runtime::{self, set_cancel_signal, TASK_KEY_PROVIDER_DELETE};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("tasks_manage", kind, "admin:tasks")
}

const MAX_PAGE_SIZE: i64 = 100;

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

fn task_not_found() -> ApiError {
    ApiError::not_found("Task not found")
}

/// Lenient `page`/`page_size`: malformed values fall back to defaults.
#[derive(Deserialize)]
struct Paging {
    #[serde(default, deserialize_with = "de::lenient")]
    page: Option<u64>,
    #[serde(default, deserialize_with = "de::lenient")]
    page_size: Option<u64>,
}

impl Paging {
    /// `(page, page_size, offset)`.
    fn resolve(&self, default_page_size: i64) -> (i64, i64, i64) {
        let clamp = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        let page = self.page.map_or(1, clamp).max(1);
        let page_size = self
            .page_size
            .map_or(default_page_size, clamp)
            .clamp(1, MAX_PAGE_SIZE);
        (page, page_size, (page - 1).saturating_mul(page_size))
    }
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(flatten)]
    paging: Paging,
    task_key: Option<String>,
    trigger: Option<String>,
    kind: Option<String>,
    status: Option<String>,
}

/// List items expose only presence flags for payload/result/error, never their content.
fn task_list_item(run: &BackgroundTaskRun) -> Value {
    let mut item = json!(run);
    if let Some(fields) = item.as_object_mut() {
        for (field, flag) in [
            ("payload", "has_payload"),
            ("result", "has_result"),
            ("error_message", "has_error"),
        ] {
            let present = fields.remove(field).is_some_and(|value| !value.is_null());
            fields.insert(flag.to_string(), Value::Bool(present));
        }
    }
    item
}

async fn list_tasks(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let (page, page_size, offset) = query.paging.resolve(20);
    // Unknown kinds/statuses have always been internal errors on this route.
    let filter = BackgroundTaskFilter {
        task_key: query.task_key,
        trigger: query.trigger,
        kind: query
            .kind
            .map(|kind| kind.parse::<BackgroundTaskKind>())
            .transpose()
            .map_err(ApiError::from)?,
        status: query
            .status
            .map(|status| status.parse::<BackgroundTaskStatus>())
            .transpose()
            .map_err(ApiError::from)?,
    };
    let (runs, total) = state
        .db()?
        .background_tasks()
        .list_runs(&filter, page_size, offset)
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
        "items": runs.iter().map(task_list_item).collect::<Vec<_>>(),
        "total": total,
        "page": page,
        "page_size": page_size,
        "pages": (total + page_size - 1) / page_size,
        "definitions": definitions,
    })))
}

#[derive(Serialize)]
struct Stats {
    #[serde(flatten)]
    summary: BackgroundTaskSummary,
    registered_tasks: usize,
}

async fn task_stats(State(state): State<AppState>) -> ApiResult<Json<Stats>> {
    Ok(Json(Stats {
        summary: state.db()?.background_tasks().summarize().await?,
        registered_tasks: task_runtime::task_definitions().len(),
    }))
}

async fn task_detail(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> ApiResult<Response> {
    let run = state.db()?.background_tasks().find_run(&run_id).await?;
    let run = run.ok_or_else(task_not_found)?;
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(run).into_response(),
            "admin_task_detail_viewed",
            "view_task_detail",
            "background_task",
            &run_id,
        ),
    ))
}

async fn task_events(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Query(paging): Query<Paging>,
) -> ApiResult<Response> {
    #[derive(Serialize)]
    struct Events {
        items: Vec<BackgroundTaskEvent>,
        page: i64,
        page_size: i64,
    }
    let (page, page_size, offset) = paging.resolve(50);
    let items = state
        .db()?
        .background_tasks()
        .list_events(&run_id, page_size, offset)
        .await?;
    Ok(mark_sensitive_admin_response_no_store(
        Json(Events {
            items,
            page,
            page_size,
        })
        .into_response(),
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
        return Err(task_not_found());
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

/// The task key is checked before the body is parsed; malformed bodies are internal errors.
async fn trigger_task(
    State(state): State<AppState>,
    Path(task_key): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    #[derive(Deserialize)]
    struct Trigger {
        provider_id: Option<Value>,
    }
    if task_key != TASK_KEY_PROVIDER_DELETE {
        return Err(ApiError::bad_request(format!(
            "Unsupported task_key: {task_key}"
        )));
    }
    let trigger: Trigger = match body.is_empty() {
        true => Trigger { provider_id: None },
        false => serde_json::from_slice(&body)
            .map_err(|err| GatewayError::Internal(format!("invalid json body: {err}")))?,
    };
    let provider_id = trigger
        .provider_id
        .as_ref()
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            GatewayError::Internal("admin task trigger provider delete requires provider_id".into())
        })?;
    let run_id = task_runtime::submit_provider_delete_task(&state, provider_id, Some("admin"))
        .await?
        .ok_or_else(|| ApiError::not_found("Provider 不存在"))?;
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
    use aether_db::background_tasks::{
        BackgroundTaskKind, BackgroundTaskRun, BackgroundTaskStatus,
    };
    use serde_json::json;

    #[test]
    fn task_list_item_exposes_only_presence_flags() {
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
        let item = task_list_item(&run);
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
