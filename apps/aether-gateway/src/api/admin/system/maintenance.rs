//! System maintenance: `/api/admin/system/cleanup*` and asynchronous
//! `/api/admin/system/purge/*` tasks.

use std::time::Instant;

use aether_db::repository::usage::UsageCleanupTargets;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{self, Response};
use axum::response::IntoResponse;
use axum::Json;
use serde_json::json;
use url::form_urlencoded;

use super::super::support::AdminResult;
use super::super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::attach_admin_audit_response;
use crate::maintenance::{AdminCleanupTaskKind, ManualUsageCleanupMode, ManualUsageCleanupOptions};
use crate::{AppState, GatewayError};

type Body = axum::body::Body;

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
    PURGE_TASKS.iter().fold(
        routes,
        |routes, &(kind, path, task_kind, action, object_type, object_id)| {
            routes.post(
                path,
                spec(kind),
                move |State(state): State<AppState>| async move {
                    start_purge(state, task_kind, action, object_type, object_id).await
                },
            )
        },
    )
}

async fn start_purge(
    state: AppState,
    task_kind: AdminCleanupTaskKind,
    action: &'static str,
    object_type: &'static str,
    object_id: &'static str,
) -> AdminResult {
    let task = crate::maintenance::start_admin_system_purge_task(state, task_kind).await?;
    Ok(attach_admin_audit_response(
        Json(json!({ "message": task.message.clone(), "task": task })).into_response(),
        "admin_system_purge_task_started",
        action,
        object_type,
        object_id,
    ))
}

async fn cleanup(State(state): State<AppState>) -> AdminResult {
    Ok(attach_admin_audit_response(
        Json(build_admin_system_cleanup_payload(&state).await?).into_response(),
        "admin_system_cleanup_completed",
        "cleanup_system_data",
        "system_cleanup",
        "global",
    ))
}

async fn cleanup_runs(State(state): State<AppState>) -> AdminResult {
    let records = crate::maintenance::list_admin_cleanup_run_records(&state.data)
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    Ok(Json(json!({ "items": records })).into_response())
}

async fn manual_usage_cleanup(
    State(state): State<AppState>,
    admin: AdminContext,
    body: Bytes,
) -> AdminResult {
    build_manual_usage_cleanup_response(&state, &admin, &body).await
}

async fn manual_usage_cleanup_preview(
    State(state): State<AppState>,
    admin: AdminContext,
) -> AdminResult {
    build_manual_usage_cleanup_preview_response(&state, admin.query_string()).await
}

async fn build_admin_system_cleanup_payload(
    state: &AppState,
) -> Result<serde_json::Value, GatewayError> {
    let started_at_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
    let started_at = Instant::now();
    let summary = state.run_admin_system_cleanup_once().await?;
    let cleaned = json!({
        "request_candidates": summary.request_candidates_deleted,
        "pending_failed": summary.pending_failed,
        "pending_recovered": summary.pending_recovered,
        "usage_body_externalized": summary.usage.body_externalized,
        "usage_legacy_body_refs_migrated": summary.usage.legacy_body_refs_migrated,
        "usage_body_cleaned": summary.usage.body_cleaned,
        "usage_header_cleaned": summary.usage.header_cleaned,
        "usage_keys_cleaned": summary.usage.keys_cleaned,
        "usage_records_deleted": summary.usage.records_deleted,
    });
    let total = summary
        .request_candidates_deleted
        .saturating_add(summary.pending_failed)
        .saturating_add(summary.pending_recovered)
        .saturating_add(summary.usage.body_externalized)
        .saturating_add(summary.usage.legacy_body_refs_migrated)
        .saturating_add(summary.usage.body_cleaned)
        .saturating_add(summary.usage.header_cleaned)
        .saturating_add(summary.usage.keys_cleaned)
        .saturating_add(summary.usage.records_deleted);

    crate::maintenance::record_completed_cleanup_run(
        &state.data,
        "system_cleanup",
        "manual",
        started_at_unix_secs,
        started_at,
        cleaned.clone(),
        format!("系统清理已执行，影响 {total} 项"),
    )
    .await;

    Ok(json!({
        "message": format!("系统清理已执行，影响 {} 项", total),
        "cleaned": cleaned,
    }))
}

async fn build_manual_usage_cleanup_response(
    state: &AppState,
    admin: &AdminContext,
    request_body: &[u8],
) -> Result<Response<Body>, GatewayError> {
    let options = match parse_manual_usage_cleanup_request(request_body) {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let actor_user_id = admin.principal().map(|principal| principal.user_id.clone());

    match crate::maintenance::start_manual_usage_cleanup_task(
        std::sync::Arc::clone(&state.data),
        options,
        actor_user_id,
    )
    .await
    {
        Ok(task) => {
            let payload = json!({
                "message": task.message,
                "mode": options.mode.as_str(),
                "requested_older_than_days": options.requested_older_than_days,
                "targets": options.targets,
                "task": task,
            });
            Ok(attach_admin_audit_response(
                Json(payload).into_response(),
                "admin_system_usage_cleanup_started",
                "manual_usage_cleanup",
                "usage_cleanup",
                "global",
            ))
        }
        Err(crate::maintenance::ManualUsageCleanupError::AlreadyRunning) => Ok((
            http::StatusCode::CONFLICT,
            Json(json!({
                "detail": "usage_cleanup_already_running",
                "message": "已有一次清理正在进行中，请稍后再试",
            })),
        )
            .into_response()),
        Err(crate::maintenance::ManualUsageCleanupError::DataLayer(err)) => {
            Err(GatewayError::Internal(err.to_string()))
        }
    }
}

async fn build_manual_usage_cleanup_preview_response(
    state: &AppState,
    query_string: Option<&str>,
) -> Result<Response<Body>, GatewayError> {
    let older_than_days = match parse_older_than_days_query(query_string) {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let options = match parse_manual_usage_cleanup_query_options(query_string, older_than_days) {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let preview = crate::maintenance::preview_manual_usage_cleanup(&state.data, options)
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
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
    }))
    .into_response())
}

fn parse_manual_usage_cleanup_request(
    body: &[u8],
) -> Result<ManualUsageCleanupOptions, Response<Body>> {
    if body.is_empty() {
        return Ok(ManualUsageCleanupOptions::policy());
    }
    let parsed: serde_json::Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(err) => {
            return Err((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": format!("请求体无效 JSON: {err}") })),
            )
                .into_response())
        }
    };
    let Some(object) = parsed.as_object() else {
        return Err(bad_manual_cleanup_request("请求体必须为 JSON 对象"));
    };
    parse_manual_usage_cleanup_options(
        object.get("mode").and_then(serde_json::Value::as_str),
        object.get("older_than_days"),
        object.get("targets"),
    )
}

fn parse_manual_usage_cleanup_query_options(
    query_string: Option<&str>,
    older_than_days: Option<u32>,
) -> Result<ManualUsageCleanupOptions, Response<Body>> {
    let mode = query_param(query_string, "mode");
    let targets = query_param(query_string, "targets").map(serde_json::Value::String);
    let older_value =
        older_than_days.map(|days| serde_json::Value::Number(serde_json::Number::from(days)));
    parse_manual_usage_cleanup_options(mode.as_deref(), older_value.as_ref(), targets.as_ref())
}

fn parse_manual_usage_cleanup_options(
    raw_mode: Option<&str>,
    older_than_days: Option<&serde_json::Value>,
    targets_value: Option<&serde_json::Value>,
) -> Result<ManualUsageCleanupOptions, Response<Body>> {
    let (requested_older_than_days, requested_before_now) =
        parse_manual_cleanup_older_than_days(older_than_days)?;
    let mode =
        parse_manual_cleanup_mode(raw_mode, requested_older_than_days, requested_before_now)?;

    if mode == ManualUsageCleanupMode::OlderThanDays && requested_older_than_days.is_none() {
        return Err(bad_manual_cleanup_request(
            "older_than_days 模式必须提供正整数天数",
        ));
    }
    if mode == ManualUsageCleanupMode::BeforeNow && requested_older_than_days.is_some() {
        return Err(bad_manual_cleanup_request(
            "before_now 模式不能同时提供 older_than_days",
        ));
    }
    if raw_mode.is_some() && requested_before_now && mode != ManualUsageCleanupMode::BeforeNow {
        return Err(bad_manual_cleanup_request(
            "older_than_days 为 0 时必须使用 before_now 模式",
        ));
    }
    if raw_mode.is_some()
        && mode == ManualUsageCleanupMode::Policy
        && requested_older_than_days.is_some()
    {
        return Err(bad_manual_cleanup_request(
            "policy 模式不能同时提供 older_than_days",
        ));
    }

    let targets = parse_manual_cleanup_targets(targets_value, mode)?;
    if !targets.any_selected() {
        return Err(bad_manual_cleanup_request("至少选择一个清理范围"));
    }
    if mode == ManualUsageCleanupMode::BeforeNow
        && (targets.headers || targets.records || targets.expired_keys)
    {
        return Err(bad_manual_cleanup_request(
            "清理当前时刻之前只允许选择详细请求体和压缩请求体",
        ));
    }

    Ok(ManualUsageCleanupOptions {
        mode,
        requested_older_than_days,
        targets,
    })
}

fn parse_manual_cleanup_mode(
    raw_mode: Option<&str>,
    requested_older_than_days: Option<u32>,
    requested_before_now: bool,
) -> Result<ManualUsageCleanupMode, Response<Body>> {
    let Some(raw) = raw_mode.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(if requested_before_now {
            ManualUsageCleanupMode::BeforeNow
        } else if requested_older_than_days.is_some() {
            ManualUsageCleanupMode::OlderThanDays
        } else {
            ManualUsageCleanupMode::Policy
        });
    };
    match raw {
        "policy" => Ok(ManualUsageCleanupMode::Policy),
        "older_than_days" => Ok(ManualUsageCleanupMode::OlderThanDays),
        "before_now" => Ok(ManualUsageCleanupMode::BeforeNow),
        _ => Err(bad_manual_cleanup_request(
            "mode 必须为 policy、older_than_days 或 before_now",
        )),
    }
}

fn parse_manual_cleanup_older_than_days(
    value: Option<&serde_json::Value>,
) -> Result<(Option<u32>, bool), Response<Body>> {
    match value {
        None | Some(serde_json::Value::Null) => Ok((None, false)),
        Some(value) => {
            let Some(raw) = value.as_u64() else {
                return Err(bad_manual_cleanup_request("older_than_days 必须为非负整数"));
            };
            if raw == 0 {
                return Ok((None, true));
            }
            let days = u32::try_from(raw)
                .ok()
                .filter(|days| *days >= 1)
                .ok_or_else(|| bad_manual_cleanup_request("older_than_days 必须为正整数"))?;
            Ok((Some(days), false))
        }
    }
}

fn parse_manual_cleanup_targets(
    value: Option<&serde_json::Value>,
    mode: ManualUsageCleanupMode,
) -> Result<UsageCleanupTargets, Response<Body>> {
    let Some(value) = value else {
        return Ok(match mode {
            ManualUsageCleanupMode::BeforeNow => UsageCleanupTargets::body_targets(),
            ManualUsageCleanupMode::Policy | ManualUsageCleanupMode::OlderThanDays => {
                UsageCleanupTargets::all_policy_targets()
            }
        });
    };
    if value.is_null() {
        return Ok(match mode {
            ManualUsageCleanupMode::BeforeNow => UsageCleanupTargets::body_targets(),
            ManualUsageCleanupMode::Policy | ManualUsageCleanupMode::OlderThanDays => {
                UsageCleanupTargets::all_policy_targets()
            }
        });
    }

    let raw_targets = match value {
        serde_json::Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| bad_manual_cleanup_request("targets 必须为字符串数组"))
            })
            .collect::<Result<Vec<_>, _>>()?,
        serde_json::Value::String(raw) => raw
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect(),
        _ => return Err(bad_manual_cleanup_request("targets 必须为字符串数组")),
    };

    let mut targets = UsageCleanupTargets {
        detail_body: false,
        compressed_body: false,
        headers: false,
        records: false,
        expired_keys: false,
    };
    for raw in raw_targets {
        match raw.as_str() {
            "detail_body" | "detail" | "raw_body" => targets.detail_body = true,
            "compressed_body" | "compressed" => targets.compressed_body = true,
            "headers" | "header" => targets.headers = true,
            "records" | "log" | "logs" => targets.records = true,
            "expired_keys" => targets.expired_keys = true,
            "all" => targets = UsageCleanupTargets::all_policy_targets(),
            _ => {
                return Err(bad_manual_cleanup_request(
                    "targets 只能包含 detail_body、compressed_body、headers、records",
                ))
            }
        }
    }
    Ok(targets)
}

fn bad_manual_cleanup_request(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

fn query_param(query_string: Option<&str>, name: &str) -> Option<String> {
    let query = query_string.filter(|value| !value.is_empty())?;
    form_urlencoded::parse(query.as_bytes())
        .find_map(|(key, value)| (key == name && !value.is_empty()).then(|| value.into_owned()))
}

fn parse_older_than_days_query(query_string: Option<&str>) -> Result<Option<u32>, Response<Body>> {
    let Some(value) = query_param(query_string, "older_than_days") else {
        return Ok(None);
    };
    value
        .parse::<u32>()
        .ok()
        .filter(|days| *days >= 1)
        .map(Some)
        .ok_or_else(|| {
            (
                http::StatusCode::BAD_REQUEST,
                Json(json!({
                    "detail": "older_than_days 必须为正整数",
                })),
            )
                .into_response()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_cleanup_request_defaults_to_policy_targets() {
        let options = parse_manual_usage_cleanup_request(&[]).expect("default request is valid");

        assert_eq!(options.mode, ManualUsageCleanupMode::Policy);
        assert_eq!(options.requested_older_than_days, None);
        assert_eq!(options.targets, UsageCleanupTargets::all_policy_targets());
    }

    #[test]
    fn manual_cleanup_request_treats_zero_days_as_before_now_body_only() {
        let body = Bytes::from_static(br#"{"older_than_days":0}"#);

        let options =
            parse_manual_usage_cleanup_request(&body).expect("before-now request is valid");

        assert_eq!(options.mode, ManualUsageCleanupMode::BeforeNow);
        assert_eq!(options.requested_older_than_days, None);
        assert_eq!(options.targets, UsageCleanupTargets::body_targets());
    }

    #[test]
    fn manual_cleanup_request_rejects_before_now_headers() {
        let body = Bytes::from_static(br#"{"mode":"before_now","targets":["headers"]}"#);

        assert!(parse_manual_usage_cleanup_request(&body).is_err());
    }

    #[test]
    fn manual_cleanup_preview_query_decodes_comma_separated_targets() {
        let options = parse_manual_usage_cleanup_query_options(
            Some("mode=before_now&targets=detail_body%2Ccompressed_body"),
            None,
        )
        .expect("encoded targets query is valid");

        assert_eq!(options.mode, ManualUsageCleanupMode::BeforeNow);
        assert_eq!(options.targets, UsageCleanupTargets::body_targets());
    }

    #[test]
    fn manual_cleanup_request_rejects_non_object_body() {
        let body = Bytes::from_static(br#"[]"#);

        assert!(parse_manual_usage_cleanup_request(&body).is_err());
    }
}
