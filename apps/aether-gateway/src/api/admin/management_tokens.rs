//! `/api/admin/management-tokens`: scoped API tokens for automation. Only
//! interactive admin sessions may manage tokens.

use aether_db::repository::management_tokens::{
    CreateManagementTokenRecord, ManagementTokenListQuery, RegenerateManagementTokenSecret,
    StoredManagementTokenUserSummary, UpdateManagementTokenRecord,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::http;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::support::{admin_route_not_found, bad_request, not_found, AdminPath, AdminResult};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::control::{
    management_token_permission_catalog_payload, normalize_assignable_management_token_permissions,
};
use crate::handlers::shared::{
    build_management_token_payload, generate_gateway_secret_plaintext, parse_json_ip_rules,
    query_param_optional_bool, query_param_value,
};
use crate::{AppState, LocalMutationOutcome};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("management_tokens_manage", kind, "admin:management_tokens")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const ROOT: &str = "/api/admin/management-tokens/";
    const TOKEN: &str = "/api/admin/management-tokens/{token_id}/";
    routes
        .get(
            "/api/admin/management-tokens/permissions/catalog/",
            spec("permissions_catalog"),
            permissions_catalog,
        )
        .get(ROOT, spec("list_tokens"), list_tokens)
        .post(ROOT, spec("create_token"), create_token)
        .get(TOKEN, spec("get_token"), get_token)
        .put(TOKEN, spec("update_token"), update_token)
        .delete(TOKEN, spec("delete_token"), delete_token)
        .post(
            "/api/admin/management-tokens/{token_id}/regenerate",
            spec("regenerate_token"),
            regenerate_token,
        )
        .patch(
            "/api/admin/management-tokens/{token_id}/status",
            spec("toggle_status"),
            toggle_status,
        )
}

/// Tokens may not manage tokens; only interactive admin sessions can.
fn reject_token_principal(admin: &AdminContext) -> Option<Response> {
    admin
        .principal()
        .and_then(|principal| principal.management_token_id.as_deref())
        .map(|_| {
            super::support::detail_response(
                http::StatusCode::FORBIDDEN,
                "不允许使用 Management Token 管理其他 Token，请使用管理员会话认证",
            )
        })
}

fn mutation_response(outcome: LocalMutationOutcome<Response>) -> Response {
    match outcome {
        LocalMutationOutcome::Applied(response) => response,
        LocalMutationOutcome::Invalid(detail) => bad_request(detail),
        LocalMutationOutcome::Unavailable => admin_management_token_read_only_response(),
        LocalMutationOutcome::NotFound => token_not_found(),
    }
}

const ADMIN_MANAGEMENT_TOKEN_PREFIX: &str = "ae";
const ADMIN_MANAGEMENT_TOKEN_SEPARATOR: &str = "-";
const ADMIN_MANAGEMENT_TOKEN_DISPLAY_PREFIX_LEN: usize = 10;

fn token_not_found() -> Response {
    not_found("Management Token 不存在")
}

fn admin_management_token_read_only_response() -> Response {
    (
        http::StatusCode::CONFLICT,
        Json(json!({
            "detail": "Management Token 本地写入仓库不可用",
            "error_code": "read_only_mode",
        })),
    )
        .into_response()
}

fn admin_management_token_secret_response(mut response: Response) -> Response {
    response.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    response
}

fn admin_management_token_internal_error_response(
    trace_id: &str,
    event_name: &'static str,
    error: impl std::fmt::Debug,
) -> Response {
    tracing::error!(
        event_name,
        trace_id,
        error = %crate::error::redact_error_debug(&error),
        "management token operation failed"
    );
    (
        http::StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({
            "detail": "Management Token 服务暂不可用，请稍后重试",
            "trace_id": trace_id,
        })),
    )
        .into_response()
}

#[derive(Debug, Clone)]
struct AdminManagementTokenCreateInput {
    name: String,
    description: Option<String>,
    allowed_ips: Option<serde_json::Value>,
    permissions: serde_json::Value,
    expires_at_unix_secs: Option<u64>,
}

#[derive(Debug, Clone, Default)]
struct AdminManagementTokenUpdateInput {
    name: Option<String>,
    description: Option<String>,
    clear_description: bool,
    allowed_ips: Option<serde_json::Value>,
    clear_allowed_ips: bool,
    permissions: Option<serde_json::Value>,
    expires_at_unix_secs: Option<u64>,
    clear_expires_at: bool,
}

fn generate_admin_management_token_plaintext() -> String {
    generate_gateway_secret_plaintext(
        ADMIN_MANAGEMENT_TOKEN_PREFIX,
        ADMIN_MANAGEMENT_TOKEN_SEPARATOR,
    )
}

fn hash_admin_management_token(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn admin_management_token_prefix(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| {
        value
            .chars()
            .take(ADMIN_MANAGEMENT_TOKEN_DISPLAY_PREFIX_LEN)
            .collect()
    })
}

fn admin_parse_management_token_allowed_ips(
    value: Option<&serde_json::Value>,
) -> Result<Option<serde_json::Value>, String> {
    parse_json_ip_rules(value)
}

fn admin_parse_management_token_expires_at(
    value: &serde_json::Value,
) -> Result<Option<u64>, String> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(raw) => {
            let raw = raw.trim();
            if raw.is_empty() {
                return Ok(None);
            }
            let parsed = chrono::DateTime::parse_from_rfc3339(raw)
                .map(|value| value.with_timezone(&Utc))
                .or_else(|_| {
                    chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f")
                        .or_else(|_| {
                            chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S")
                        })
                        .or_else(|_| chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M"))
                        .map(|value| value.and_utc())
                })
                .map_err(|_| format!("无效的时间格式: {raw}"))?;
            let unix_secs = parsed.timestamp();
            if unix_secs <= Utc::now().timestamp() {
                return Err("过期时间必须在未来".to_string());
            }
            u64::try_from(unix_secs)
                .map(Some)
                .map_err(|_| format!("无效的时间格式: {raw}"))
        }
        _ => Err("expires_at 必须是字符串或 null".to_string()),
    }
}

fn admin_parse_management_token_create_input(
    request_body: &[u8],
) -> Result<AdminManagementTokenCreateInput, String> {
    let payload =
        serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(request_body)
            .map_err(|_| "输入验证失败".to_string())?;
    let name = match payload.get("name") {
        Some(serde_json::Value::String(value)) if (1..=100).contains(&value.chars().count()) => {
            value.clone()
        }
        _ => return Err("输入验证失败".to_string()),
    };
    let description = match payload.get("description") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(value)) if value.chars().count() <= 500 => {
            Some(value.clone())
        }
        _ => return Err("输入验证失败".to_string()),
    };
    let allowed_ips = admin_parse_management_token_allowed_ips(payload.get("allowed_ips"))?;
    let permissions =
        normalize_assignable_management_token_permissions(payload.get("permissions"))?;
    let expires_at_unix_secs = match payload.get("expires_at") {
        Some(value) => admin_parse_management_token_expires_at(value)?,
        None => None,
    };

    Ok(AdminManagementTokenCreateInput {
        name,
        description,
        allowed_ips,
        permissions,
        expires_at_unix_secs,
    })
}

fn admin_parse_management_token_update_input(
    request_body: &[u8],
) -> Result<AdminManagementTokenUpdateInput, String> {
    let payload =
        serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(request_body)
            .map_err(|_| "输入验证失败".to_string())?;
    let mut input = AdminManagementTokenUpdateInput::default();

    if let Some(value) = payload.get("name") {
        match value {
            serde_json::Value::Null => {}
            serde_json::Value::String(value) if (1..=100).contains(&value.chars().count()) => {
                input.name = Some(value.clone());
            }
            _ => return Err("输入验证失败".to_string()),
        }
    }
    if let Some(value) = payload.get("description") {
        match value {
            serde_json::Value::Null => input.clear_description = true,
            serde_json::Value::String(value) if value.chars().count() <= 500 => {
                if value.is_empty() {
                    input.clear_description = true;
                } else {
                    input.description = Some(value.clone());
                }
            }
            _ => return Err("输入验证失败".to_string()),
        }
    }
    if let Some(value) = payload.get("allowed_ips") {
        if value.is_null() {
            input.clear_allowed_ips = true;
        } else {
            input.allowed_ips = admin_parse_management_token_allowed_ips(Some(value))?;
        }
    }
    if let Some(value) = payload.get("permissions") {
        input.permissions = Some(normalize_assignable_management_token_permissions(Some(
            value,
        ))?);
    }
    if let Some(value) = payload.get("expires_at") {
        if value.is_null() || value.as_str().is_some_and(|value| value.trim().is_empty()) {
            input.clear_expires_at = true;
        } else {
            input.expires_at_unix_secs = admin_parse_management_token_expires_at(value)?;
        }
    }

    Ok(input)
}

async fn admin_management_token_user_summary(
    state: &AppState,
    user_id: &str,
    trace_id: &str,
) -> Result<StoredManagementTokenUserSummary, Response> {
    let Some(user) = state.find_user_auth_by_id(user_id).await.map_err(|err| {
        admin_management_token_internal_error_response(
            trace_id,
            "admin_management_token_user_lookup_failed",
            err,
        )
    })?
    else {
        return Err((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": "管理员用户不存在" })),
        )
            .into_response());
    };
    StoredManagementTokenUserSummary::new(user.id, user.email, user.username, user.role).map_err(
        |err| {
            admin_management_token_internal_error_response(
                trace_id,
                "admin_management_token_user_summary_build_failed",
                err,
            )
        },
    )
}

async fn permissions_catalog(admin: AdminContext) -> Response {
    reject_token_principal(&admin)
        .unwrap_or_else(|| Json(management_token_permission_catalog_payload()).into_response())
}

async fn list_tokens(State(state): State<AppState>, admin: AdminContext) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_reader() {
        return Ok(admin_route_not_found(&admin));
    }
    let query = admin.query_string();
    let skip = query_param_value(query, "skip")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let limit = query_param_value(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| (1..=100).contains(value))
        .unwrap_or(50);
    let page = state
        .list_management_tokens(&ManagementTokenListQuery {
            user_id: query_param_value(query, "user_id"),
            is_active: query_param_optional_bool(query, "is_active"),
            offset: skip,
            limit,
        })
        .await?;
    let items = page
        .items
        .iter()
        .map(|item| build_management_token_payload(&item.token, Some(&item.user)))
        .collect::<Vec<_>>();
    Ok(
        Json(json!({ "items": items, "total": page.total, "skip": skip, "limit": limit }))
            .into_response(),
    )
}

async fn create_token(
    State(state): State<AppState>,
    admin: AdminContext,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_writer() {
        return Ok(admin_route_not_found(&admin));
    }
    let input = match admin_parse_management_token_create_input(&body) {
        Ok(value) => value,
        Err(detail) => return Ok(bad_request(detail)),
    };
    let Some(principal) = admin.principal() else {
        return Ok(admin_route_not_found(&admin));
    };
    let user =
        match admin_management_token_user_summary(&state, &principal.user_id, admin.trace_id())
            .await
        {
            Ok(value) => value,
            Err(response) => return Ok(response),
        };
    let raw_token = generate_admin_management_token_plaintext();
    let record = CreateManagementTokenRecord {
        id: Uuid::new_v4().to_string(),
        user_id: user.id.clone(),
        user,
        token_hash: hash_admin_management_token(&raw_token),
        token_prefix: admin_management_token_prefix(&raw_token),
        name: input.name,
        description: input.description,
        allowed_ips: input.allowed_ips,
        permissions: Some(input.permissions),
        expires_at_unix_secs: input.expires_at_unix_secs,
        is_active: true,
    };
    let outcome = state.create_management_token(&record).await?.map(|token| {
        admin_management_token_secret_response(
            (
                http::StatusCode::CREATED,
                Json(json!({
                    "message": "Management Token 创建成功",
                    "token": raw_token,
                    "data": build_management_token_payload(&token, Some(&record.user)),
                })),
            )
                .into_response(),
        )
    });
    Ok(mutation_response(outcome))
}

async fn get_token(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(token_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_reader() {
        return Ok(admin_route_not_found(&admin));
    }
    Ok(
        match state.get_management_token_with_user(&token_id).await? {
            Some(token) => Json(build_management_token_payload(
                &token.token,
                Some(&token.user),
            ))
            .into_response(),
            None => token_not_found(),
        },
    )
}

async fn update_token(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(token_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_writer() {
        return Ok(admin_route_not_found(&admin));
    }
    let Some(existing) = state.get_management_token_with_user(&token_id).await? else {
        return Ok(token_not_found());
    };
    let input = match admin_parse_management_token_update_input(&body) {
        Ok(value) => value,
        Err(detail) => return Ok(bad_request(detail)),
    };
    let record = UpdateManagementTokenRecord {
        token_id: existing.token.id.clone(),
        name: input.name,
        description: input.description,
        clear_description: input.clear_description,
        allowed_ips: input.allowed_ips,
        clear_allowed_ips: input.clear_allowed_ips,
        permissions: input.permissions,
        expires_at_unix_secs: input.expires_at_unix_secs,
        clear_expires_at: input.clear_expires_at,
        is_active: None,
    };
    let outcome = state.update_management_token(&record).await?.map(|token| {
        Json(json!({
            "message": "更新成功",
            "data": build_management_token_payload(&token, Some(&existing.user)),
        }))
        .into_response()
    });
    Ok(mutation_response(outcome))
}

async fn delete_token(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(token_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_writer() {
        return Ok(admin_route_not_found(&admin));
    }
    let Some(existing) = state.get_management_token_with_user(&token_id).await? else {
        return Ok(token_not_found());
    };
    Ok(
        if state.delete_management_token(&existing.token.id).await? {
            Json(json!({ "message": "删除成功" })).into_response()
        } else {
            token_not_found()
        },
    )
}

async fn toggle_status(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(token_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_writer() {
        return Ok(admin_route_not_found(&admin));
    }
    let Some(existing) = state.get_management_token_with_user(&token_id).await? else {
        return Ok(token_not_found());
    };
    let Some(updated) = state
        .set_management_token_active(&existing.token.id, !existing.token.is_active)
        .await?
    else {
        return Ok(token_not_found());
    };
    Ok(Json(json!({
        "message": format!("Token 已{}", if updated.is_active { "启用" } else { "禁用" }),
        "data": build_management_token_payload(&updated, Some(&existing.user)),
    }))
    .into_response())
}

async fn regenerate_token(
    State(state): State<AppState>,
    admin: AdminContext,
    AdminPath(token_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = reject_token_principal(&admin) {
        return Ok(response);
    }
    if !state.has_management_token_writer() {
        return Ok(admin_route_not_found(&admin));
    }
    let Some(existing) = state.get_management_token_with_user(&token_id).await? else {
        return Ok(token_not_found());
    };
    let raw_token = generate_admin_management_token_plaintext();
    let mutation = RegenerateManagementTokenSecret {
        token_id: existing.token.id.clone(),
        token_hash: hash_admin_management_token(&raw_token),
        token_prefix: admin_management_token_prefix(&raw_token),
    };
    let outcome = state
        .regenerate_management_token_secret(&mutation)
        .await?
        .map(|token| {
            admin_management_token_secret_response(
                Json(json!({
                    "message": "Token 已重新生成",
                    "token": raw_token,
                    "data": build_management_token_payload(&token, Some(&existing.user)),
                }))
                .into_response(),
            )
        });
    Ok(mutation_response(outcome))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_management_token_responses_are_never_cacheable() {
        let response = admin_management_token_secret_response(
            Json(json!({ "token": "ae-secret" })).into_response(),
        );
        assert_eq!(
            response.headers().get(http::header::CACHE_CONTROL),
            Some(&http::HeaderValue::from_static("no-store"))
        );
    }
}
