//! System maintenance: `/api/admin/system/cleanup*` and asynchronous
//! `/api/admin/system/purge/*` tasks.

use std::sync::Arc;
use std::time::Instant;

use aether_db::repository::usage::UsageCleanupTargets;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};

use super::super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, Query};
use crate::handlers::shared::attach_admin_audit_response;
use crate::maintenance::{
    AdminCleanupTaskKind, ManualUsageCleanupError, ManualUsageCleanupMode as Mode,
    ManualUsageCleanupOptions,
};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

/// `(route kind, path, task kind, audit action, audit object type, audit object id)`
const PURGE_TASKS: &[(&str, &str, AdminCleanupTaskKind, &str, &str, &str)] = &[
    (
        "purge_config",
        "/api/admin/system/purge/config",
        AdminCleanupTaskKind::Config,
        "purge_system_config_async",
        "system_config",
        "global",
    ),
    (
        "purge_users",
        "/api/admin/system/purge/users",
        AdminCleanupTaskKind::Users,
        "purge_non_admin_users_async",
        "users",
        "non_admin",
    ),
    (
        "purge_usage",
        "/api/admin/system/purge/usage",
        AdminCleanupTaskKind::Usage,
        "purge_usage_records_async",
        "usage",
        "all",
    ),
    (
        "purge_request_bodies",
        "/api/admin/system/purge/request-bodies",
        AdminCleanupTaskKind::RequestBodies,
        "purge_request_bodies_async",
        "request_bodies",
        "all",
    ),
    (
        "purge_request_bodies_task",
        "/api/admin/system/purge/request-bodies/task",
        AdminCleanupTaskKind::RequestBodies,
        "purge_request_bodies_async",
        "request_bodies",
        "all",
    ),
    (
        "purge_stats",
        "/api/admin/system/purge/stats",
        AdminCleanupTaskKind::Stats,
        "purge_stats_async",
        "stats",
        "all",
    ),
];

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    let routes = routes
        .post("/api/admin/system/cleanup", spec("cleanup"), cleanup)
        .get(
            "/api/admin/system/cleanup/runs",
            spec("cleanup_runs"),
            cleanup_runs,
        )
        .post(
            "/api/admin/system/cleanup/usage/manual",
            spec("cleanup_usage_manual"),
            manual_usage_cleanup,
        )
        .get(
            "/api/admin/system/cleanup/usage/preview",
            spec("cleanup_usage_preview"),
            manual_usage_cleanup_preview,
        );
    PURGE_TASKS
        .iter()
        .fold(routes, |routes, &(kind, path, task, action, object, id)| {
            routes.post(
                path,
                spec(kind),
                move |State(state): State<AppState>| async move {
                    let task =
                        crate::maintenance::start_admin_system_purge_task(state, task).await?;
                    let body = json!({ "message": task.message.clone(), "task": task });
                    ApiResult::Ok(audited(
                        body,
                        "admin_system_purge_task_started",
                        action,
                        object,
                        id,
                    ))
                },
            )
        })
}

fn audited(
    body: Value,
    event: &'static str,
    action: &'static str,
    kind: &'static str,
    id: &str,
) -> Response {
    attach_admin_audit_response(axum::Json(body).into_response(), event, action, kind, id)
}

async fn cleanup(State(state): State<AppState>) -> ApiResult<Response> {
    let started_at_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
    let started_at = Instant::now();
    let summary = crate::maintenance::run_admin_system_cleanup_once(&state.data).await?;
    let usage = &summary.usage;
    let counts = [
        ("request_candidates", summary.request_candidates_deleted),
        ("pending_failed", summary.pending_failed),
        ("pending_recovered", summary.pending_recovered),
        ("usage_body_externalized", usage.body_externalized),
        (
            "usage_legacy_body_refs_migrated",
            usage.legacy_body_refs_migrated,
        ),
        ("usage_body_cleaned", usage.body_cleaned),
        ("usage_header_cleaned", usage.header_cleaned),
        ("usage_keys_cleaned", usage.keys_cleaned),
        ("usage_records_deleted", usage.records_deleted),
    ];
    let total = counts
        .iter()
        .fold(0usize, |total, (_, count)| total.saturating_add(*count));
    let cleaned: Map<String, Value> = counts
        .iter()
        .map(|(key, count)| ((*key).into(), json!(count)))
        .collect();
    let message = format!("系统清理已执行，影响 {total} 项");
    crate::maintenance::record_completed_cleanup_run(
        &state.data,
        "system_cleanup",
        "manual",
        started_at_unix_secs,
        started_at,
        json!(cleaned),
        message.clone(),
    )
    .await;
    Ok(audited(
        json!({ "message": message, "cleaned": cleaned }),
        "admin_system_cleanup_completed",
        "cleanup_system_data",
        "system_cleanup",
        "global",
    ))
}

async fn cleanup_runs(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let records = crate::maintenance::list_admin_cleanup_run_records(&state.data).await?;
    Ok(Json(json!({ "items": records })))
}

async fn manual_usage_cleanup(
    State(state): State<AppState>,
    admin: AdminContext,
    body: Bytes,
) -> ApiResult<Response> {
    let options = match body.is_empty() {
        true => ManualUsageCleanupOptions::policy(),
        false => {
            let body: Value = serde_json::from_slice(&body)
                .map_err(|err| ApiError::bad_request(format!("请求体无效 JSON: {err}")))?;
            let body = body
                .as_object()
                .ok_or_else(|| ApiError::bad_request("请求体必须为 JSON 对象"))?;
            let mode = body.get("mode").and_then(Value::as_str);
            parse_options(mode, body.get("older_than_days"), body.get("targets"))?
        }
    };
    let actor = admin.principal().map(|principal| principal.user_id.clone());
    match crate::maintenance::start_manual_usage_cleanup_task(
        Arc::clone(&state.data),
        options,
        actor,
    )
    .await
    {
        Ok(task) => Ok(audited(
            json!({
                "message": task.message,
                "mode": options.mode.as_str(),
                "requested_older_than_days": options.requested_older_than_days,
                "targets": options.targets,
                "task": task,
            }),
            "admin_system_usage_cleanup_started",
            "manual_usage_cleanup",
            "usage_cleanup",
            "global",
        )),
        Err(ManualUsageCleanupError::AlreadyRunning) => {
            let body = json!({
                "detail": "usage_cleanup_already_running",
                "message": "已有一次清理正在进行中，请稍后再试",
            });
            Ok((StatusCode::CONFLICT, axum::Json(body)).into_response())
        }
        Err(ManualUsageCleanupError::DataLayer(err)) => {
            Err(GatewayError::Internal(err.to_string()).into())
        }
    }
}

#[derive(Deserialize)]
struct PreviewQuery {
    #[serde(default, deserialize_with = "older_than_days")]
    older_than_days: Option<u32>,
    mode: Option<String>,
    targets: Option<String>,
}

fn older_than_days<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    de::checked(
        deserializer,
        |days| *days >= 1,
        "older_than_days 必须为正整数",
    )
    .map(Some)
}

async fn manual_usage_cleanup_preview(
    State(state): State<AppState>,
    Query(query): Query<PreviewQuery>,
) -> ApiResult<Json<Value>> {
    let options = parse_options(
        query.mode.as_deref(),
        query.older_than_days.map(Value::from).as_ref(),
        query.targets.map(Value::String).as_ref(),
    )?;
    let preview = crate::maintenance::preview_manual_usage_cleanup(&state.data, options).await?;
    Ok(Json(json!({
        "mode": preview.mode.as_str(),
        "requested_older_than_days": preview.requested_older_than_days,
        "targets": preview.targets,
        "effective_cutoffs": {
            "detail": preview.detail_cutoff,
            "compressed": preview.compressed_cutoff,
            "header": preview.header_cutoff,
            "log": preview.log_cutoff,
        },
        "counts": {
            "detail": preview.detail_count,
            "compressed": preview.compressed_count,
            "header": preview.header_count,
            "log": preview.log_count,
        },
    })))
}

/// Validates a manual cleanup request. `older_than_days: 0` means "everything
/// before now", which may only target request bodies.
fn parse_options(
    raw_mode: Option<&str>,
    older_than_days: Option<&Value>,
    targets: Option<&Value>,
) -> ApiResult<ManualUsageCleanupOptions> {
    let bad = |detail: &'static str| ApiError::bad_request(detail);
    let (days, before_now) = match older_than_days.filter(|value| !value.is_null()) {
        None => (None, false),
        Some(value) => match value.as_u64() {
            None => return Err(bad("older_than_days 必须为非负整数")),
            Some(0) => (None, true),
            Some(days) => (
                Some(u32::try_from(days).map_err(|_| bad("older_than_days 必须为正整数"))?),
                false,
            ),
        },
    };
    let explicit_mode = raw_mode.map(str::trim).filter(|mode| !mode.is_empty());
    let mode = match explicit_mode {
        None if before_now => Mode::BeforeNow,
        None if days.is_some() => Mode::OlderThanDays,
        None | Some("policy") => Mode::Policy,
        Some("older_than_days") => Mode::OlderThanDays,
        Some("before_now") => Mode::BeforeNow,
        Some(_) => return Err(bad("mode 必须为 policy、older_than_days 或 before_now")),
    };
    match mode {
        Mode::OlderThanDays if days.is_none() => {
            return Err(bad("older_than_days 模式必须提供正整数天数"))
        }
        Mode::BeforeNow if days.is_some() => {
            return Err(bad("before_now 模式不能同时提供 older_than_days"))
        }
        _ if raw_mode.is_some() && before_now && mode != Mode::BeforeNow => {
            return Err(bad("older_than_days 为 0 时必须使用 before_now 模式"));
        }
        Mode::Policy if raw_mode.is_some() && days.is_some() => {
            return Err(bad("policy 模式不能同时提供 older_than_days"));
        }
        _ => {}
    }
    let targets = parse_targets(targets.filter(|value| !value.is_null()), mode)?;
    if !targets.any_selected() {
        return Err(bad("至少选择一个清理范围"));
    }
    if mode == Mode::BeforeNow && (targets.headers || targets.records || targets.expired_keys) {
        return Err(bad("清理当前时刻之前只允许选择详细请求体和压缩请求体"));
    }
    Ok(ManualUsageCleanupOptions {
        mode,
        requested_older_than_days: days,
        targets,
    })
}

/// A string array, or a comma-separated string; absent means the mode's default.
fn parse_targets(value: Option<&Value>, mode: Mode) -> ApiResult<UsageCleanupTargets> {
    let Some(value) = value else {
        return Ok(match mode {
            Mode::BeforeNow => UsageCleanupTargets::body_targets(),
            Mode::Policy | Mode::OlderThanDays => UsageCleanupTargets::all_policy_targets(),
        });
    };
    let not_strings = || ApiError::bad_request("targets 必须为字符串数组");
    let names: Vec<&str> = match value {
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().ok_or_else(not_strings))
            .collect::<Result<_, _>>()?,
        Value::String(raw) => raw
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .collect(),
        _ => return Err(not_strings()),
    };
    let mut targets = UsageCleanupTargets {
        detail_body: false,
        compressed_body: false,
        headers: false,
        records: false,
        expired_keys: false,
    };
    for name in names {
        match name {
            "detail_body" | "detail" | "raw_body" => targets.detail_body = true,
            "compressed_body" | "compressed" => targets.compressed_body = true,
            "headers" | "header" => targets.headers = true,
            "records" | "log" | "logs" => targets.records = true,
            "expired_keys" => targets.expired_keys = true,
            "all" => targets = UsageCleanupTargets::all_policy_targets(),
            _ => {
                return Err(ApiError::bad_request(
                    "targets 只能包含 detail_body、compressed_body、headers、records",
                ))
            }
        }
    }
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_cleanup_options() {
        let parse = |mode: Option<&str>, days: Value, targets: Value| {
            parse_options(mode, Some(&days), Some(&targets))
        };
        let policy = parse(None, Value::Null, Value::Null).ok();
        assert_eq!(
            policy.map(|o| (o.mode, o.targets)),
            Some((Mode::Policy, UsageCleanupTargets::all_policy_targets()))
        );
        let before_now = parse(None, json!(0), Value::Null).ok();
        assert_eq!(
            before_now.map(|o| (o.mode, o.targets)),
            Some((Mode::BeforeNow, UsageCleanupTargets::body_targets()))
        );
        let encoded = parse(
            Some("before_now"),
            Value::Null,
            json!("detail_body,compressed_body"),
        )
        .ok();
        assert_eq!(
            encoded.map(|o| o.targets),
            Some(UsageCleanupTargets::body_targets())
        );
        assert!(parse(Some("before_now"), Value::Null, json!(["headers"])).is_err());
        assert!(parse(Some("policy"), json!(3), Value::Null).is_err());
        assert!(parse(Some("older_than_days"), Value::Null, Value::Null).is_err());
    }
}
