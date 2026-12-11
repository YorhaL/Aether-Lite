//! `/api/admin/users`: accounts, their sessions and API keys, and batch actions.
//!
//! A management token needs `admin:users:admin` to touch any admin-console
//! account and `admin:wallets:write|admin` to adjust balances; the last
//! active full admin can be neither demoted, disabled nor deleted.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::admission::{
    AdmissionPolicyDocument, AdmissionScopeKind, SYSTEM_ADMISSION_POLICY_SUBJECT,
};
use aether_db::repository::users::{
    StoredUserAuthRecord, StoredUserExportRow, UserExportListQuery, UserExportSortBy,
    UserExportSortOrder,
};
use aether_db::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdjustWalletBalanceInput,
    AdminUserWalletBalanceBatchUserOutcome, PrepareAdminUserWalletBalanceBatchInput,
    PrepareAdminUserWalletBalanceBatchOutcome, WalletLookupKey,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::api_keys::{key_display, new_key, unix_iso};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::control::management_token_principal_has_permission;
use crate::data::GatewayUserGroup;
use crate::handlers::shared::{
    attach_admin_audit_response, decrypt_or_migrate_auth_api_key_secret,
    mark_sensitive_admin_response_no_store, normalize_ip_rules,
    normalize_optional_api_key_concurrent_limit,
};
use crate::roles::{can_access_admin_console, is_full_admin_role};
use crate::AppState;

pub(crate) use crate::handlers::shared::normalize_feature_settings as normalize_admin_feature_settings;

const INVALID: &str = "请求数据验证失败";
const USER_NOT_FOUND: &str = "用户不存在";
const KEY_NOT_FOUND: &str = "API Key不存在或不属于该用户";

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("users_manage", kind, "admin:users")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const USERS: &str = "/api/admin/users/";
    const USER: &str = "/api/admin/users/{user_id}";
    const SESSIONS: &str = "/api/admin/users/{user_id}/sessions";
    const KEYS: &str = "/api/admin/users/{user_id}/api-keys";
    const KEY: &str = "/api/admin/users/{user_id}/api-keys/{key_id}";
    routes
        .get(USERS, spec("list_users"), list)
        .post(USERS, spec("create_user"), create)
        .post(
            "/api/admin/users/resolve-selection/",
            spec("resolve_user_selection"),
            resolve_selection,
        )
        .post(
            "/api/admin/users/batch-action/",
            spec("batch_action_users"),
            batch_action,
        )
        .get(USER, spec("get_user"), detail)
        .put(USER, spec("update_user"), update)
        .delete(USER, spec("delete_user"), delete)
        .get(SESSIONS, spec("list_user_sessions"), list_sessions)
        .delete(SESSIONS, spec("delete_user_sessions"), revoke_sessions)
        .delete(
            "/api/admin/users/{user_id}/sessions/{session_id}",
            spec("delete_user_session"),
            revoke_session,
        )
        .get(KEYS, spec("list_user_api_keys"), list_keys)
        .post(KEYS, spec("create_user_api_key"), create_key)
        .put(KEY, spec("update_user_api_key"), update_key)
        .delete(KEY, spec("delete_user_api_key"), delete_key)
        .patch(
            "/api/admin/users/{user_id}/api-keys/{key_id}/lock",
            spec("lock_user_api_key"),
            lock_key,
        )
        .get(
            "/api/admin/users/{user_id}/api-keys/{key_id}/full-key",
            spec("reveal_user_api_key"),
            reveal_key,
        )
}

// ---- validation (shared with user groups, API keys and system import) -------

pub(crate) fn normalize_admin_user_string_list(
    values: Option<Vec<String>>,
    field: &str,
) -> Result<Option<Vec<String>>, String> {
    let Some(values) = values else {
        return Ok(None);
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for value in values {
        let value = value.trim();
        if value.is_empty() {
            return Err(format!("{field} 不能为空"));
        }
        if seen.insert(value.to_string()) {
            out.push(value.to_string());
        }
    }
    Ok(Some(out))
}

/// Canonical `family:kind` endpoint signatures.
pub(crate) fn normalize_admin_user_api_formats(
    values: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, String> {
    let Some(values) = normalize_admin_user_string_list(values, "allowed_api_formats")? else {
        return Ok(None);
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for value in values {
        let canonical = value
            .split_once(':')
            .filter(|(family, kind)| !family.trim().is_empty() && !kind.trim().is_empty())
            .and_then(|_| crate::api::ai::normalize_admin_endpoint_signature(&value))
            .ok_or_else(|| format!("allowed_api_formats 格式无效: {value}"))?
            .to_string();
        if seen.insert(canonical.clone()) {
            out.push(canonical);
        }
    }
    Ok(Some(out))
}

pub(crate) fn normalize_admin_user_ip_rules(
    values: Option<Vec<String>>,
) -> Result<Option<Vec<String>>, String> {
    normalize_ip_rules(values)
}

pub(crate) fn normalize_admin_list_policy_mode(value: &str) -> Result<String, String> {
    let mode = value.trim().to_ascii_lowercase();
    match mode.as_str() {
        "inherit" | "unrestricted" | "specific" | "deny_all" => Ok(mode),
        _ => Err("权限列表模式不合法".to_string()),
    }
}

pub(crate) fn normalize_admin_rate_limit_policy_mode(value: &str) -> Result<String, String> {
    let mode = value.trim().to_ascii_lowercase();
    match mode.as_str() {
        "inherit" | "system" | "custom" => Ok(mode),
        _ => Err("限速模式不合法".to_string()),
    }
}

pub(crate) fn hash_admin_user_api_key(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

pub(super) fn string_list(
    values: Option<Vec<String>>,
    field: &str,
) -> ApiResult<Option<Vec<String>>> {
    normalize_admin_user_string_list(values, field).map_err(ApiError::bad_request)
}

pub(super) fn api_formats(values: Option<Vec<String>>) -> ApiResult<Option<Vec<String>>> {
    normalize_admin_user_api_formats(values).map_err(ApiError::bad_request)
}

pub(super) fn list_mode(value: &str) -> ApiResult<String> {
    normalize_admin_list_policy_mode(value).map_err(ApiError::bad_request)
}

pub(super) fn rate_mode(value: &str) -> ApiResult<String> {
    normalize_admin_rate_limit_policy_mode(value).map_err(ApiError::bad_request)
}

pub(super) fn normalized_ids(values: Vec<String>) -> Vec<String> {
    crate::state::trimmed_unique(&values)
}

fn bad<T>(result: Result<T, String>) -> ApiResult<T> {
    result.map_err(ApiError::bad_request)
}

fn email(value: &str) -> ApiResult<Option<String>> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() {
        return Ok(None);
    }
    let valid = regex::Regex::new(r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$")
        .map_err(|error| crate::GatewayError::Internal(error.to_string()))?
        .is_match(&value);
    valid
        .then_some(Some(value))
        .ok_or_else(|| ApiError::bad_request("邮箱格式无效"))
}

fn username(value: &str) -> ApiResult<String> {
    let value = value.trim();
    let detail = match value.len() {
        0 => "用户名不能为空",
        1..=2 => "用户名长度至少为3个字符",
        31.. => "用户名长度不能超过30个字符",
        _ if !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')) =>
        {
            "用户名只能包含字母、数字、下划线、连字符和点号"
        }
        _ => return Ok(value.to_string()),
    };
    Err(ApiError::bad_request(detail))
}

fn role(value: Option<&str>) -> Result<String, String> {
    let value = value.map(str::trim).filter(|value| !value.is_empty());
    crate::roles::normalize_assignable_user_role(value.unwrap_or("user"))
        .map(str::to_string)
        .ok_or_else(|| "角色参数不合法".to_string())
}

/// The configured `password_policy_level`: `weak` (default), `medium` or `strong`.
pub(crate) async fn password_policy(state: &AppState) -> Result<String, crate::GatewayError> {
    let policy = state
        .read_system_config_json_value("password_policy_level")
        .await?;
    let policy = policy
        .as_ref()
        .and_then(Value::as_str)
        .map(|v| v.trim().to_ascii_lowercase());
    Ok(match policy.as_deref() {
        Some(level @ ("medium" | "strong")) => level.to_string(),
        _ => "weak".to_string(),
    })
}

/// Validates against the configured policy and hashes.
async fn hash_password(state: &AppState, password: &str) -> ApiResult<String> {
    bad(validate_password(password, &password_policy(state).await?))?;
    bcrypt::hash(password, bcrypt::DEFAULT_COST)
        .map_err(|_| ApiError::bad_request("密码长度不能超过72字节"))
}

pub(crate) fn validate_password(password: &str, policy: &str) -> Result<(), String> {
    let has = |test: fn(&char) -> bool| password.chars().any(|ch| test(&ch));
    let min = if matches!(policy, "medium" | "strong") {
        8
    } else {
        6
    };
    let failed = if password.is_empty() {
        Some("密码不能为空".to_string())
    } else if password.len() > 72 {
        Some("密码长度不能超过72字节".to_string())
    } else if password.chars().count() < min {
        Some(format!("密码长度至少为{min}个字符"))
    } else {
        let rules: &[(fn(&char) -> bool, &str)] = match policy {
            "medium" => &[
                (char::is_ascii_alphabetic, "密码必须包含至少一个字母"),
                (char::is_ascii_digit, "密码必须包含至少一个数字"),
            ],
            "strong" => &[
                (char::is_ascii_uppercase, "密码必须包含至少一个大写字母"),
                (char::is_ascii_lowercase, "密码必须包含至少一个小写字母"),
                (char::is_ascii_digit, "密码必须包含至少一个数字"),
                (
                    |ch| r#"!@#$%^&*()_+-=[]{};:'",.<>?/\|`~"#.contains(*ch),
                    "密码必须包含至少一个特殊字符",
                ),
            ],
            _ => &[],
        };
        rules
            .iter()
            .find(|(test, _)| !has(*test))
            .map(|(_, detail)| detail.to_string())
    };
    failed.map_or(Ok(()), Err)
}

/// Per-user policy columns are retired in favour of user groups.
fn reject_retired_policy_fields(object: &Map<String, Value>) -> ApiResult<()> {
    const RETIRED: &[&str] = &[
        "allowed_providers",
        "allowed_providers_mode",
        "allowed_api_formats",
        "allowed_api_formats_mode",
        "allowed_models",
        "allowed_models_mode",
        "rate_limit",
        "rate_limit_mode",
    ];
    match RETIRED.iter().find(|field| object.contains_key(**field)) {
        Some(field) => Err(ApiError::bad_request(format!(
            "{field} 已停用，请通过用户分组管理访问权限"
        ))),
        None => Ok(()),
    }
}

/// A JSON object body checked for retired fields, then typed.
fn object_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> ApiResult<(Map<String, Value>, T)> {
    let Ok(Value::Object(object)) = serde_json::from_slice(body) else {
        return Err(ApiError::bad_request(INVALID));
    };
    reject_retired_policy_fields(&object)?;
    let typed = serde_json::from_value(Value::Object(object.clone()))
        .map_err(|_| ApiError::bad_request(INVALID))?;
    Ok((object, typed))
}

// ---- permissions --------------------------------------------------------------

fn token_may(admin: &AdminContext, permission: &str) -> bool {
    admin
        .decision()
        .is_some_and(|decision| management_token_principal_has_permission(decision, permission))
}

fn permission_denied(admin: &AdminContext, wallet: bool) -> ApiError {
    let mut body = json!({
        "detail": "management token permission denied",
        "route_family": admin.route_family(),
        "route_kind": admin.route_kind(),
        "request_path": admin.path(),
    });
    let (event, target) = if wallet {
        body["required_permissions"] = json!(["admin:wallets:write", "admin:wallets:admin"]);
        body["permission_mode"] = json!("any_of");
        (
            "admin_user_wallet_balance_permission_denied",
            "admin_user_wallet_balance",
        )
    } else {
        body["required_permission"] = json!("admin:users:admin");
        ("admin_user_account_permission_denied", "admin_user_account")
    };
    let actor = admin
        .principal()
        .and_then(|principal| principal.management_token_id.as_deref())
        .unwrap_or("unknown");
    ApiError::Response(attach_admin_audit_response(
        (StatusCode::FORBIDDEN, axum::Json(body)).into_response(),
        event,
        "permission_denied",
        target,
        actor,
    ))
}

/// Admin-console accounts are managed only with `admin:users:admin`.
fn require_account_admin(admin: &AdminContext, target_role: &str) -> ApiResult<()> {
    match can_access_admin_console(target_role) && !token_may(admin, "admin:users:admin") {
        true => Err(permission_denied(admin, false)),
        false => Ok(()),
    }
}

async fn find_user(state: &AppState, user_id: &str) -> ApiResult<StoredUserAuthRecord> {
    let user = state.db()?.users().find_user_auth_by_id(user_id).await?;
    user.ok_or_else(|| ApiError::not_found(USER_NOT_FOUND))
}

// ---- user views ---------------------------------------------------------------

/// Fields shared by auth records and export rows.
struct Account<'a> {
    id: &'a str,
    email: Option<&'a str>,
    username: &'a str,
    role: &'a str,
    lists: [(Option<&'a [String]>, &'a str); 3],
    is_active: bool,
}

impl<'a> From<&'a StoredUserAuthRecord> for Account<'a> {
    fn from(u: &'a StoredUserAuthRecord) -> Self {
        Self {
            id: &u.id,
            email: u.email.as_deref(),
            username: &u.username,
            role: &u.role,
            lists: [
                (u.allowed_providers.as_deref(), &u.allowed_providers_mode),
                (
                    u.allowed_api_formats.as_deref(),
                    &u.allowed_api_formats_mode,
                ),
                (u.allowed_models.as_deref(), &u.allowed_models_mode),
            ],
            is_active: u.is_active,
        }
    }
}

impl<'a> From<&'a StoredUserExportRow> for Account<'a> {
    fn from(u: &'a StoredUserExportRow) -> Self {
        Self {
            id: &u.id,
            email: u.email.as_deref(),
            username: &u.username,
            role: &u.role,
            lists: [
                (u.allowed_providers.as_deref(), &u.allowed_providers_mode),
                (
                    u.allowed_api_formats.as_deref(),
                    &u.allowed_api_formats_mode,
                ),
                (u.allowed_models.as_deref(), &u.allowed_models_mode),
            ],
            is_active: u.is_active,
        }
    }
}

#[derive(Default)]
struct Extras<'a> {
    rate_limit: Option<i32>,
    rate_limit_mode: Option<&'a str>,
    feature_settings: Option<&'a Value>,
    unlimited: bool,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    last_login_at: Option<chrono::DateTime<chrono::Utc>>,
    usage: Option<(u64, u64)>,
}

fn iso(value: Option<chrono::DateTime<chrono::Utc>>) -> Option<String> {
    value.map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

fn user_view(
    account: Account,
    extras: Extras,
    groups: &[GatewayUserGroup],
    system: &AdmissionPolicyDocument,
) -> Value {
    let [providers, formats, models] = account.lists;
    let mut view = json!({
        "id": account.id,
        "email": account.email,
        "username": account.username,
        "role": account.role,
        "allowed_providers": providers.0,
        "allowed_providers_mode": providers.1,
        "allowed_api_formats": formats.0,
        "allowed_api_formats_mode": formats.1,
        "allowed_models": models.0,
        "allowed_models_mode": models.1,
        "rate_limit": extras.rate_limit,
        "rate_limit_mode": extras.rate_limit_mode.unwrap_or("system"),
        "feature_settings": extras.feature_settings,
        "unlimited": extras.unlimited,
        "is_active": account.is_active,
        "created_at": iso(extras.created_at),
        "updated_at": null,
        "last_login_at": iso(extras.last_login_at),
        "groups": groups.iter().map(|g| json!({ "id": g.id, "name": g.name })).collect::<Vec<_>>(),
        "effective_policy": effective_policy(account.lists, groups, system),
    });
    if let Some((requests, tokens)) = extras.usage {
        view["request_count"] = json!(requests);
        view["total_tokens"] = json!(tokens);
    }
    view
}

/// What the user can actually use, and which layer decided it.
fn effective_policy(
    lists: [(Option<&[String]>, &str); 3],
    groups: &[GatewayUserGroup],
    system: &AdmissionPolicyDocument,
) -> Value {
    let mut groups: Vec<&GatewayUserGroup> = groups.iter().collect();
    groups.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    let source = |has_user: bool, sources: usize, fallback: &'static str| match (has_user, sources)
    {
        (true, 0) => "user",
        (false, 1) => "group",
        (false, 0) => fallback,
        _ => "combined",
    };
    let payload = |mode: &str, value: Value, source: &str, sources: &[&GatewayUserGroup]| {
        let single = (sources.len() == 1).then(|| sources[0]);
        json!({
            "mode": mode,
            "value": value,
            "source": source,
            "group_id": single.map(|g| g.id.as_str()),
            "group_name": single.map(|g| g.name.as_str()),
            "group_ids": sources.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            "group_names": sources.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
        })
    };
    let restriction = |mode: &str, values: Option<&[String]>| match mode {
        "specific" => Some(values.unwrap_or_default().to_vec()),
        "deny_all" => Some(Vec::new()),
        _ => None,
    };
    let list = |index: usize| {
        let field = |g: &GatewayUserGroup| match index {
            0 => (
                g.allowed_providers_mode.clone(),
                g.allowed_providers.clone(),
            ),
            1 => (
                g.allowed_api_formats_mode.clone(),
                g.allowed_api_formats.clone(),
            ),
            _ => (g.allowed_models_mode.clone(), g.allowed_models.clone()),
        };
        let mut effective: Option<Vec<String>> = None;
        let mut intersect = |values: Vec<String>| {
            effective = Some(match effective.take() {
                Some(current) => current.into_iter().filter(|v| values.contains(v)).collect(),
                None => values,
            });
        };
        let mut sources = Vec::new();
        for group in &groups {
            let (mode, values) = field(group);
            if let Some(values) = restriction(&mode, values.as_deref()) {
                intersect(values);
                sources.push(*group);
            }
        }
        let (user_values, user_mode) = lists[index];
        let has_user = restriction(user_mode, user_values).map(intersect).is_some();
        let (mode, value) = match effective {
            Some(values) if values.is_empty() => ("deny_all", json!([])),
            Some(values) => ("specific", json!(values)),
            None => ("unrestricted", Value::Null),
        };
        payload(
            mode,
            value,
            source(has_user, sources.len(), "fallback"),
            &sources,
        )
    };
    let custom = |mode: &str| mode == "custom";
    let grant = groups
        .iter()
        .fold(AdmissionPolicyDocument::default(), |grant, g| {
            let document = AdmissionPolicyDocument::default()
                .with_requests_per_minute(
                    custom(&g.rate_limit_mode)
                        .then_some(g.rate_limit.unwrap_or(0).max(0).unsigned_abs()),
                )
                .with_daily_usage_limit_usd(
                    custom(&g.daily_usage_limit_mode)
                        .then_some(g.daily_usage_limit_usd.unwrap_or_default().max(0.0)),
                )
                .with_concurrent_requests(
                    custom(&g.concurrent_limit_mode)
                        .then_some(g.concurrent_limit.unwrap_or_default()),
                );
            grant.union_grants(&document)
        });
    let sources = |mode: fn(&GatewayUserGroup) -> &str| -> Vec<&GatewayUserGroup> {
        groups.iter().copied().filter(|g| custom(mode(g))).collect()
    };
    let limit = |sources: Vec<&GatewayUserGroup>, granted: Option<Value>, system: Value| {
        let fallback = source(false, sources.len(), "system");
        match granted {
            Some(value) => payload("custom", value, fallback, &sources),
            None => payload("system", system, fallback, &sources),
        }
    };
    let rate_sources = sources(|g| &g.rate_limit_mode);
    let rate = match (grant.requests_per_minute(), system.requests_per_minute()) {
        (Some(value), _) => payload(
            "custom",
            json!(value),
            source(false, rate_sources.len(), "fallback"),
            &rate_sources,
        ),
        (None, Some(value)) => payload("system", json!(value), "system", &rate_sources),
        (None, None) => payload(
            "system",
            Value::Null,
            source(false, rate_sources.len(), "fallback"),
            &rate_sources,
        ),
    };
    json!({
        "allowed_providers": list(0),
        "allowed_api_formats": list(1),
        "allowed_models": list(2),
        "rate_limit": rate,
        "daily_usage_limit_usd": limit(
            sources(|g| &g.daily_usage_limit_mode),
            grant.daily_usage_limit_usd().map(|v| json!(v)),
            json!(system.daily_usage_limit_usd().unwrap_or_default()),
        ),
        "concurrent_limit": limit(
            sources(|g| &g.concurrent_limit_mode),
            grant.concurrent_requests().map(|v| json!(v)),
            json!(system.concurrent_requests().unwrap_or_default()),
        ),
    })
}

async fn system_policy(state: &AppState) -> ApiResult<AdmissionPolicyDocument> {
    Ok(state
        .data
        .scoped_admission_document(AdmissionScopeKind::System, SYSTEM_ADMISSION_POLICY_SUBJECT)
        .await?)
}

/// The full account view as `GET /api/admin/users/{id}` returns it.
async fn account_view(state: &AppState, user: &StoredUserAuthRecord) -> ApiResult<Value> {
    let (wallet, export, groups, system) = tokio::try_join!(
        async { Ok::<_, ApiError>(state.find_wallet(WalletLookupKey::UserId(&user.id)).await?) },
        async { Ok::<_, ApiError>(state.data.find_export_user_by_id(&user.id).await?) },
        async {
            Ok::<_, ApiError>(
                state
                    .data
                    .user_groups_for_users(std::slice::from_ref(&user.id))
                    .await?,
            )
        },
        system_policy(state),
    )?;
    let extras = Extras {
        rate_limit: export.as_ref().and_then(|row| row.rate_limit),
        rate_limit_mode: export.as_ref().map(|row| row.rate_limit_mode.as_str()),
        feature_settings: export
            .as_ref()
            .and_then(|row| row.feature_settings.as_ref()),
        unlimited: wallet.is_some_and(|w| w.limit_mode.eq_ignore_ascii_case("unlimited")),
        created_at: user.created_at,
        last_login_at: user.last_login_at,
        usage: None,
    };
    Ok(user_view(
        user.into(),
        extras,
        groups.get(&user.id).map(Vec::as_slice).unwrap_or_default(),
        &system,
    ))
}

// ---- users --------------------------------------------------------------------

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default, deserialize_with = "de::lenient")]
    skip: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    limit: Option<usize>,
    role: Option<String>,
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
    search: Option<String>,
    group_id: Option<String>,
    sort_by: Option<String>,
    sort_order: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let skip = query.skip.unwrap_or(0);
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let query = UserExportListQuery {
        skip,
        limit,
        role: query.role.map(|role| role.to_ascii_lowercase()),
        is_active: query.is_active,
        search: query.search,
        group_id: query.group_id,
        sort_by: query
            .sort_by
            .and_then(|value| UserExportSortBy::parse(&value))
            .unwrap_or_default(),
        sort_order: query
            .sort_order
            .and_then(|value| UserExportSortOrder::parse(&value))
            .unwrap_or_default(),
    };
    let (rows, total) = tokio::try_join!(
        state.data.list_export_users_page(&query),
        state.data.count_export_users(&query),
    )?;
    let ids: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    let (auth, wallets, usage, groups, system) = tokio::try_join!(
        async { Ok::<_, ApiError>(state.data.list_user_auth_by_ids(&ids).await?) },
        async { Ok::<_, ApiError>(state.list_wallet_snapshots_by_user_ids(&ids).await?) },
        async {
            Ok::<_, ApiError>(
                state
                    .data
                    .list_usage_summary_totals_by_user_ids(&ids)
                    .await?,
            )
        },
        async { Ok::<_, ApiError>(state.data.user_groups_for_users(&ids).await?) },
        system_policy(&state),
    )?;
    let auth: BTreeMap<_, _> = auth.into_iter().map(|u| (u.id.clone(), u)).collect();
    let unlimited: BTreeSet<_> = wallets
        .into_iter()
        .filter(|w| w.limit_mode.eq_ignore_ascii_case("unlimited"))
        .filter_map(|w| w.user_id)
        .collect();
    let usage: BTreeMap<_, _> = usage
        .into_iter()
        .map(|u| (u.user_id, (u.request_count, u.total_tokens)))
        .collect();
    let items: Vec<Value> = rows
        .iter()
        .map(|row| {
            let user = auth.get(&row.id);
            let extras = Extras {
                rate_limit: row.rate_limit,
                rate_limit_mode: Some(&row.rate_limit_mode),
                feature_settings: row.feature_settings.as_ref(),
                unlimited: unlimited.contains(&row.id),
                created_at: user.and_then(|u| u.created_at),
                last_login_at: user.and_then(|u| u.last_login_at),
                usage: Some(usage.get(&row.id).copied().unwrap_or_default()),
            };
            let groups = groups.get(&row.id).map(Vec::as_slice);
            user_view(row.into(), extras, groups.unwrap_or_default(), &system)
        })
        .collect();
    let has_more = (skip as u64).saturating_add(items.len() as u64) < total;
    Ok(Json(json!({
        "items": items,
        "total": total,
        "skip": skip,
        "limit": limit,
        "has_more": has_more,
    })))
}

async fn detail(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = find_user(&state, &user_id).await?;
    Ok(Json(account_view(&state, &user).await?))
}

/// The requested groups exist (after adding/removing the default group by role).
async fn checked_groups(
    state: &AppState,
    group_ids: &[String],
) -> ApiResult<Vec<GatewayUserGroup>> {
    if group_ids.is_empty() {
        return Ok(Vec::new());
    }
    let groups = state.data.list_user_groups_by_ids(group_ids).await?;
    match groups.len() == group_ids.len() {
        true => Ok(groups),
        false => Err(ApiError::bad_request("用户分组不存在")),
    }
}

#[derive(Deserialize)]
struct CreateBody {
    username: String,
    password: String,
    email: Option<String>,
    role: Option<String>,
    initial_balance_usd: Option<f64>,
    #[serde(default)]
    unlimited: bool,
    #[serde(default)]
    group_ids: Vec<String>,
    feature_settings: Option<Value>,
}

async fn create(State(state): State<AppState>, body: axum::body::Bytes) -> ApiResult<Response> {
    let (_, body): (_, CreateBody) = object_body(&body)?;
    let feature_settings = bad(normalize_admin_feature_settings(body.feature_settings))?;
    let email = body.email.as_deref().map(email).transpose()?.flatten();
    let username = username(&body.username)?;
    let role = bad(role(body.role.as_deref()))?;
    let password_hash = hash_password(&state, &body.password).await?;
    if body
        .initial_balance_usd
        .is_some_and(|value| !value.is_finite() || !(0.0..=10000.0).contains(&value))
    {
        return Err(ApiError::bad_request("初始额度必须在 0-10000 范围内"));
    }
    let group_ids = state
        .include_default_user_group_ids_for_role(&normalized_ids(body.group_ids), &role)
        .await?;
    let groups = checked_groups(&state, &group_ids).await?;
    let users = state.db()?.users();
    for (identifier, label) in [
        (email.as_deref(), "邮箱"),
        (Some(username.as_str()), "用户名"),
    ] {
        if let Some(identifier) = identifier {
            if users
                .find_user_auth_by_identifier(identifier)
                .await?
                .is_some()
            {
                return Err(ApiError::bad_request(format!(
                    "{label}已存在: {identifier}"
                )));
            }
        }
    }
    let balance = match (body.unlimited, body.initial_balance_usd) {
        (true, _) => 0.0,
        (false, Some(value)) => value,
        (false, None) => {
            let configured = state
                .read_system_config_json_value("default_user_initial_balance_usd")
                .await?;
            match configured {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(10.0),
                Some(Value::String(s)) => s.parse().unwrap_or(10.0),
                _ => 10.0,
            }
        }
    };
    let unavailable = || ApiError::unavailable("Database unavailable");
    let user = state
        .create_local_auth_user_with_settings(
            email,
            false,
            username,
            password_hash,
            role,
            None,
            None,
            None,
            None,
        )
        .await?
        .ok_or_else(unavailable)?;
    state
        .initialize_auth_user_wallet(&user.id, balance, body.unlimited)
        .await?
        .ok_or_else(unavailable)?;
    if !group_ids.is_empty() {
        state
            .replace_user_groups_for_user(&user.id, &group_ids)
            .await?;
    }
    let feature_settings = match feature_settings {
        Some(settings) => state
            .update_user_feature_settings(&user.id, Some(settings.clone()))
            .await?
            .or(Some(settings)),
        None => None,
    };
    let extras = Extras {
        feature_settings: feature_settings.as_ref(),
        unlimited: body.unlimited,
        created_at: user.created_at,
        last_login_at: user.last_login_at,
        ..Extras::default()
    };
    let view = user_view(
        (&user).into(),
        extras,
        &groups,
        &system_policy(&state).await?,
    );
    Ok(attach_admin_audit_response(
        Json(view).into_response(),
        "admin_user_created",
        "create_user",
        "user",
        &user.id,
    ))
}

#[derive(Deserialize)]
struct UpdateBody {
    email: Option<String>,
    username: Option<String>,
    password: Option<String>,
    role: Option<String>,
    unlimited: Option<bool>,
    #[serde(default)]
    group_ids: Vec<String>,
    is_active: Option<bool>,
    #[serde(default, deserialize_with = "de::present")]
    feature_settings: Option<Option<Value>>,
}

async fn update(
    State(state): State<AppState>,
    admin: AdminContext,
    Path(user_id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    let existing = find_user(&state, &user_id).await?;
    let (object, body): (_, UpdateBody) = object_body(&body)?;
    let email_present = object.contains_key("email");
    let feature_settings = body
        .feature_settings
        .map(|settings| bad(normalize_admin_feature_settings(settings)))
        .transpose()?;
    let users = state.db()?.users();
    let email = body.email.as_deref().map(email).transpose()?.flatten();
    if let Some(email) = email.as_deref() {
        let owner = users.find_user_auth_by_email(email).await?;
        if owner.is_some_and(|owner| owner.id != user_id) {
            return Err(ApiError::bad_request(format!("邮箱已存在: {email}")));
        }
    }
    let username = body.username.as_deref().map(username).transpose()?;
    if let Some(username) = username.as_deref() {
        let owner = users.find_user_auth_by_username(username).await?;
        if owner.is_some_and(|owner| owner.id != user_id) {
            return Err(ApiError::bad_request(format!("用户名已存在: {username}")));
        }
    }
    let role = body
        .role
        .as_deref()
        .map(|r| bad(role(Some(r))))
        .transpose()?;
    let groups_present = object.contains_key("group_ids");
    let mutates = email.is_some()
        || username.is_some()
        || body.password.is_some()
        || role.is_some()
        || body.is_active.is_some()
        || groups_present
        || feature_settings.is_some()
        || body.unlimited.is_some();
    let promotes = role
        .as_deref()
        .is_some_and(|r| r != existing.role && can_access_admin_console(r));
    if mutates || promotes {
        require_account_admin(&admin, if promotes { "admin" } else { &existing.role })?;
    }
    let demotes = role.as_deref().is_some_and(|r| !is_full_admin_role(r));
    if existing.is_active
        && is_full_admin_role(&existing.role)
        && (demotes || body.is_active == Some(false))
        && users.count_active_admin_users().await? <= 1
    {
        return Err(ApiError::bad_request("不能降级或停用最后一个管理员账户"));
    }
    let group_ids = if groups_present {
        Some(normalized_ids(body.group_ids))
    } else if let Some(role) = role.as_deref() {
        let current: Vec<String> = state
            .list_user_groups_for_user(&user_id)
            .await?
            .into_iter()
            .map(|group| group.into_stored().id)
            .collect();
        Some(
            state
                .include_default_user_group_ids_for_role(&current, role)
                .await?,
        )
    } else {
        None
    };
    if let Some(group_ids) = group_ids.as_deref() {
        checked_groups(&state, group_ids).await?;
    }
    let password_hash = match body.password.as_deref() {
        Some(password) => Some(hash_password(&state, password).await?),
        None => None,
    };
    let missing = || ApiError::not_found(USER_NOT_FOUND);
    if email_present || username.is_some() {
        let changed_email = email.as_deref().is_some_and(|email| {
            existing
                .email
                .as_deref()
                .is_none_or(|old| !old.trim().eq_ignore_ascii_case(email.trim()))
        });
        state
            .update_local_auth_user_profile(
                &user_id,
                email_present,
                email,
                changed_email.then_some(false),
                username,
            )
            .await?
            .ok_or_else(missing)?;
    }
    if let Some(group_ids) = group_ids.as_deref() {
        state
            .replace_user_groups_for_user(&user_id, group_ids)
            .await?;
    }
    if let Some(hash) = password_hash {
        let now = chrono::Utc::now();
        if !state
            .reset_local_auth_user_password_and_revoke_sessions(&user_id, hash, now)
            .await?
        {
            return Err(missing());
        }
    }
    if role.is_some() || body.is_active.is_some() {
        state
            .update_local_auth_user_admin_fields(
                &user_id,
                role,
                false,
                None,
                false,
                None,
                false,
                None,
                false,
                None,
                body.is_active,
            )
            .await?
            .ok_or_else(missing)?;
    }
    if let Some(unlimited) = body.unlimited {
        set_wallet_unlimited(&state, &user_id, unlimited)
            .await?
            .ok_or_else(|| ApiError::unavailable("Admin user management data unavailable"))?;
    }
    if let Some(settings) = feature_settings {
        state
            .update_user_feature_settings(&user_id, settings)
            .await?;
    }
    let user = find_user(&state, &user_id).await?;
    Ok(attach_admin_audit_response(
        Json(account_view(&state, &user).await?).into_response(),
        "admin_user_updated",
        "update_user",
        "user",
        &user_id,
    ))
}

/// Switches the user's wallet limit mode, creating an empty wallet if needed.
async fn set_wallet_unlimited(
    state: &AppState,
    user_id: &str,
    unlimited: bool,
) -> Result<Option<()>, crate::GatewayError> {
    let mode = if unlimited { "unlimited" } else { "finite" };
    let wallet = match state.find_wallet(WalletLookupKey::UserId(user_id)).await? {
        Some(wallet) if wallet.limit_mode.eq_ignore_ascii_case(mode) => Some(wallet),
        Some(_) => {
            state
                .update_auth_user_wallet_limit_mode(user_id, mode)
                .await?
        }
        None => {
            state
                .initialize_auth_user_wallet(user_id, 0.0, unlimited)
                .await?
        }
    };
    Ok(wallet.map(|_| ()))
}

async fn delete(
    State(state): State<AppState>,
    admin: AdminContext,
    Path(user_id): Path<String>,
) -> ApiResult<Response> {
    let user = find_user(&state, &user_id).await?;
    require_account_admin(&admin, &user.role)?;
    if user.is_active
        && !user.is_deleted
        && user.role.eq_ignore_ascii_case("admin")
        && state.db()?.users().count_active_admin_users().await? <= 1
    {
        return Err(ApiError::bad_request("不能删除最后一个管理员账户"));
    }
    if !state.delete_local_auth_user(&user_id).await? {
        return Err(ApiError::not_found(USER_NOT_FOUND));
    }
    Ok(attach_admin_audit_response(
        Json(json!({ "message": "用户删除成功" })).into_response(),
        "admin_user_deleted",
        "delete_user",
        "user",
        &user_id,
    ))
}

// ---- sessions -----------------------------------------------------------------

async fn list_sessions(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<Vec<Value>>> {
    find_user(&state, &user_id).await?;
    let sessions = state.db()?.users().list_user_sessions(&user_id).await?;
    Ok(Json(
        sessions
            .iter()
            .map(|session| {
                let created = session
                    .created_at
                    .or(session.updated_at)
                    .or(session.last_seen_at)
                    .unwrap_or_else(chrono::Utc::now);
                json!({
                    "id": session.id,
                    "device_label": session.device_label.as_deref().unwrap_or("未知设备"),
                    "device_type": "unknown",
                    "browser_name": null,
                    "browser_version": null,
                    "os_name": null,
                    "os_version": null,
                    "device_model": null,
                    "ip_address": session.ip_address,
                    "last_seen_at": iso(session.last_seen_at),
                    "created_at": iso(Some(created)),
                    "is_current": false,
                    "revoked_at": iso(session.revoked_at),
                    "revoke_reason": session.revoke_reason,
                })
            })
            .collect(),
    ))
}

async fn revoke_session(
    State(state): State<AppState>,
    admin: AdminContext,
    Path((user_id, session_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let user = find_user(&state, &user_id).await?;
    require_account_admin(&admin, &user.role)?;
    let users = state.db()?.users();
    if users
        .find_user_session(&user_id, &session_id)
        .await?
        .is_none()
    {
        return Err(ApiError::not_found("会话不存在"));
    }
    let now = chrono::Utc::now();
    users
        .revoke_user_session(&user_id, &session_id, now, "admin_session_revoked")
        .await?;
    Ok(attach_admin_audit_response(
        Json(json!({ "message": "用户设备已强制下线" })).into_response(),
        "admin_user_session_deleted",
        "delete_user_session",
        "user_session",
        &session_id,
    ))
}

async fn revoke_sessions(
    State(state): State<AppState>,
    admin: AdminContext,
    Path(user_id): Path<String>,
) -> ApiResult<Response> {
    let user = find_user(&state, &user_id).await?;
    require_account_admin(&admin, &user.role)?;
    let now = chrono::Utc::now();
    let revoked = state
        .db()?
        .users()
        .revoke_all_user_sessions(&user_id, now, "admin_revoke_all_sessions")
        .await?;
    Ok(attach_admin_audit_response(
        Json(json!({ "message": "已强制下线该用户所有设备", "revoked_count": revoked }))
            .into_response(),
        "admin_user_sessions_deleted",
        "delete_user_sessions",
        "user",
        &user_id,
    ))
}

// ---- per-user API keys --------------------------------------------------------

fn key_view(
    state: &AppState,
    key: &crate::data::GatewayAuthApiKeyExportRecord,
    locked: bool,
) -> Value {
    json!({
        "id": key.api_key_id,
        "name": key.name,
        "key_display": key_display(state, key),
        "is_active": key.is_active,
        "is_locked": locked,
        "total_requests": key.total_requests,
        "total_cost_usd": key.total_cost_usd,
        "rate_limit": key.rate_limit,
        "daily_usage_limit_usd": key.daily_usage_limit_usd,
        "concurrent_limit": key.concurrent_limit,
        "ip_rules": key.ip_rules,
        "feature_settings": key.feature_settings,
        "expires_at": unix_iso(key.expires_at_unix_secs),
        "last_used_at": unix_iso(key.last_used_at_unix_secs),
        "created_at": unix_iso(key.created_at_unix_secs),
    })
}

async fn locked_ids(state: &AppState, ids: &[String]) -> ApiResult<BTreeSet<String>> {
    Ok(state
        .data
        .list_auth_api_key_snapshots_by_ids(ids)
        .await?
        .into_iter()
        .filter(|snapshot| snapshot.api_key_is_locked)
        .map(|snapshot| snapshot.api_key_id)
        .collect())
}

#[derive(Deserialize)]
struct KeysQuery {
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
}

async fn list_keys(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    Query(query): Query<KeysQuery>,
) -> ApiResult<Json<Value>> {
    let user = find_user(&state, &user_id).await?;
    let mut keys = state
        .data
        .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
        .await?;
    keys.retain(|key| query.is_active.is_none_or(|active| key.is_active == active));
    let ids: Vec<String> = keys.iter().map(|key| key.api_key_id.clone()).collect();
    let locked = locked_ids(&state, &ids).await?;
    let views: Vec<Value> = keys
        .iter()
        .map(|key| key_view(&state, key, locked.contains(&key.api_key_id)))
        .collect();
    Ok(Json(json!({
        "total": views.len(),
        "api_keys": views,
        "user_email": user.email,
        "username": user.username,
    })))
}

pub(super) fn key_name(name: Option<String>) -> ApiResult<Option<String>> {
    match name.as_deref().map(str::trim) {
        None => Ok(None),
        Some("") => Err(ApiError::bad_request("API密钥名称不能为空")),
        Some(name) => Ok(Some(name.chars().take(100).collect())),
    }
}

pub(super) fn default_key_name() -> String {
    format!("API Key {}", chrono::Utc::now().format("%Y%m%d%H%M%S"))
}

/// Request limits shared by every API key write.
pub(crate) fn check_limits(rate_limit: Option<i32>, daily: Option<f64>) -> ApiResult<()> {
    if rate_limit.is_some_and(|value| value < 0) {
        return Err(ApiError::bad_request("rate_limit 必须大于等于 0"));
    }
    if daily.is_some_and(|value| !value.is_finite() || value < 0.0) {
        return Err(ApiError::bad_request(
            "daily_usage_limit_usd 必须是大于等于 0 的有限数值",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct CreateKeyBody {
    name: Option<String>,
    allowed_providers: Option<Vec<String>>,
    allowed_api_formats: Option<Vec<String>>,
    allowed_models: Option<Vec<String>>,
    #[serde(alias = "allowed_ips")]
    ip_rules: Option<Vec<String>>,
    rate_limit: Option<i32>,
    daily_usage_limit_usd: Option<f64>,
    concurrent_limit: Option<i32>,
    expire_days: Option<i32>,
    expires_at: Option<String>,
    initial_balance_usd: Option<f64>,
    unlimited_balance: Option<bool>,
    is_standalone: Option<bool>,
    auto_delete_on_expiry: Option<bool>,
    feature_settings: Option<Value>,
}

impl JsonBody for CreateKeyBody {
    const INVALID: &'static str = INVALID;
}

async fn create_key(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    Json(body): Json<CreateKeyBody>,
) -> ApiResult<Response> {
    let user = find_user(&state, &user_id).await?;
    if body.allowed_api_formats.is_some()
        || body.allowed_models.is_some()
        || body.expire_days.is_some()
        || body.expires_at.is_some()
        || body.initial_balance_usd.is_some()
        || body.unlimited_balance == Some(true)
        || body.is_standalone == Some(true)
        || body.auto_delete_on_expiry == Some(true)
    {
        return Err(ApiError::bad_request(
            "当前仅支持 name、rate_limit、daily_usage_limit_usd、concurrent_limit、allowed_providers、ip_rules 字段",
        ));
    }
    let feature_settings = bad(normalize_admin_feature_settings(body.feature_settings))?;
    let name = key_name(body.name)?.unwrap_or_else(default_key_name);
    let providers = bad(normalize_admin_user_string_list(
        body.allowed_providers,
        "提供商ID",
    ))
    .map_err(|_| ApiError::bad_request("提供商ID不能为空"))?;
    let ip_rules = bad(normalize_ip_rules(body.ip_rules))?;
    let rate_limit = body.rate_limit.unwrap_or(0);
    check_limits(Some(rate_limit), body.daily_usage_limit_usd)?;
    let concurrent_limit = bad(normalize_optional_api_key_concurrent_limit(
        body.concurrent_limit,
    ))?;
    let key = new_key(&state, &user.id, false)?;
    let mut created = state
        .create_user_api_key(
            aether_db::repository::auth::CreateUserApiKeyRecord {
                user_id: user.id.clone(),
                api_key_id: key.id.clone(),
                key_hash: key.hash,
                key_encrypted: Some(key.encrypted),
                name: Some(name),
                allowed_providers: None,
                allowed_api_formats: None,
                allowed_models: None,
                ip_rules,
                rate_limit,
                concurrent_limit,
                force_capabilities: None,
                feature_settings: feature_settings.clone(),
                is_active: true,
                expires_at_unix_secs: None,
                auto_delete_on_expiry: false,
                total_requests: 0,
                total_tokens: 0,
                total_cost_usd: 0.0,
            },
            body.daily_usage_limit_usd,
        )
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin user management data unavailable"))?;
    if providers.is_some() {
        let updated = state
            .set_user_api_key_allowed_providers(&user.id, &key.id, providers)
            .await?;
        created = updated.unwrap_or(created);
    }
    if feature_settings.is_some() {
        let updated = state
            .set_user_api_key_feature_settings(&user.id, &key.id, feature_settings)
            .await?;
        created = updated.unwrap_or(created);
    }
    let body = json!({
        "id": created.api_key_id,
        "key": key.plaintext,
        "name": created.name,
        "key_display": key_display(&state, &created),
        "rate_limit": created.rate_limit,
        "daily_usage_limit_usd": created.daily_usage_limit_usd,
        "concurrent_limit": created.concurrent_limit,
        "ip_rules": created.ip_rules,
        "expires_at": unix_iso(created.expires_at_unix_secs),
        "last_used_at": unix_iso(created.last_used_at_unix_secs),
        "created_at": unix_iso(created.created_at_unix_secs),
        "feature_settings": created.feature_settings,
        "message": "API Key创建成功，请妥善保存完整密钥",
    });
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(body).into_response(),
            "admin_user_api_key_created",
            "create_user_api_key",
            "user_api_key",
            &created.api_key_id,
        ),
    ))
}

#[derive(Deserialize)]
struct UpdateKeyBody {
    name: Option<String>,
    rate_limit: Option<i32>,
    #[serde(default, deserialize_with = "de::present")]
    daily_usage_limit_usd: Option<Option<f64>>,
    concurrent_limit: Option<i32>,
    #[serde(default, deserialize_with = "de::present")]
    feature_settings: Option<Option<Value>>,
    #[serde(default, alias = "allowed_ips", deserialize_with = "de::present")]
    ip_rules: Option<Option<Vec<String>>>,
}

impl JsonBody for UpdateKeyBody {
    const INVALID: &'static str = INVALID;
}

async fn update_key(
    State(state): State<AppState>,
    Path((user_id, key_id)): Path<(String, String)>,
    Json(body): Json<UpdateKeyBody>,
) -> ApiResult<Response> {
    let feature_settings = body
        .feature_settings
        .map(|settings| bad(normalize_admin_feature_settings(settings)))
        .transpose()?;
    let name = key_name(body.name)?;
    check_limits(body.rate_limit, body.daily_usage_limit_usd.flatten())?;
    let concurrent_limit = bad(normalize_optional_api_key_concurrent_limit(
        body.concurrent_limit,
    ))?;
    let ip_rules = body
        .ip_rules
        .map(|rules| bad(normalize_ip_rules(rules)))
        .transpose()?;
    let updated = state
        .update_user_api_key_basic(
            aether_db::repository::auth::UpdateUserApiKeyBasicRecord {
                user_id,
                api_key_id: key_id.clone(),
                key_encrypted: None,
                key_encrypted_present: false,
                name_present: name.is_some(),
                name,
                rate_limit_present: body.rate_limit.is_some(),
                rate_limit: body.rate_limit,
                concurrent_limit_present: concurrent_limit.is_some(),
                concurrent_limit,
                feature_settings,
                routing_group_selection: None,
                ip_rules,
            },
            body.daily_usage_limit_usd,
        )
        .await?
        .ok_or_else(|| ApiError::not_found(KEY_NOT_FOUND))?;
    let locked = locked_ids(&state, std::slice::from_ref(&key_id)).await?;
    let mut view = key_view(&state, &updated, locked.contains(&key_id));
    view["message"] = json!("API Key更新成功");
    Ok(attach_admin_audit_response(
        Json(view).into_response(),
        "admin_user_api_key_updated",
        "update_user_api_key",
        "user_api_key",
        &key_id,
    ))
}

async fn delete_key(
    State(state): State<AppState>,
    Path((user_id, key_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    state.db()?;
    if !state.delete_user_api_key(&user_id, &key_id).await? {
        return Err(ApiError::not_found(KEY_NOT_FOUND));
    }
    Ok(attach_admin_audit_response(
        Json(json!({ "message": "API Key已删除" })).into_response(),
        "admin_user_api_key_deleted",
        "delete_user_api_key",
        "user_api_key",
        &key_id,
    ))
}

#[derive(Deserialize)]
struct LockBody {
    locked: Option<bool>,
}

async fn lock_key(
    State(state): State<AppState>,
    Path((user_id, key_id)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    let snapshot = state
        .data
        .list_auth_api_key_snapshots_by_ids(std::slice::from_ref(&key_id))
        .await?
        .into_iter()
        .find(|s| s.user_id == user_id && s.api_key_id == key_id && !s.api_key_is_standalone)
        .ok_or_else(|| ApiError::not_found(KEY_NOT_FOUND))?;
    let requested = match body.is_empty() {
        true => None,
        false => {
            serde_json::from_slice::<LockBody>(&body)
                .map_err(|_| ApiError::bad_request(INVALID))?
                .locked
        }
    };
    let locked = requested.unwrap_or(!snapshot.api_key_is_locked);
    if !state
        .set_user_api_key_locked(&user_id, &key_id, locked)
        .await?
    {
        return Err(ApiError::not_found(KEY_NOT_FOUND));
    }
    let message = if locked {
        "API密钥已锁定"
    } else {
        "API密钥已解锁"
    };
    Ok(attach_admin_audit_response(
        Json(json!({ "id": key_id, "is_locked": locked, "message": message })).into_response(),
        "admin_user_api_key_lock_toggled",
        "toggle_user_api_key_lock",
        "user_api_key",
        &key_id,
    ))
}

async fn reveal_key(
    State(state): State<AppState>,
    Path((user_id, key_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let record = state
        .data
        .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
        .await?
        .into_iter()
        .find(|record| record.api_key_id == key_id)
        .ok_or_else(|| ApiError::not_found(KEY_NOT_FOUND))?;
    let key = reveal(&state, &record).await?;
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(json!({ "key": key })).into_response(),
            "admin_user_api_key_revealed",
            "reveal_user_api_key",
            "user_api_key",
            &key_id,
        ),
    ))
}

/// The stored plaintext of a key, re-sealed with the current key if needed.
pub(crate) async fn reveal(
    state: &AppState,
    record: &aether_db::repository::auth::StoredAuthApiKeyExportRecord,
) -> ApiResult<String> {
    if record
        .key_encrypted
        .as_deref()
        .is_none_or(|c| c.trim().is_empty())
    {
        return Err(ApiError::bad_request("该密钥没有存储完整密钥信息"));
    }
    decrypt_or_migrate_auth_api_key_secret(state, record)
        .await
        .map_err(|_| {
            ApiError::Detail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "解密或校验密钥失败".into(),
            )
        })
}

// ---- batch selection and actions -----------------------------------------------

/// Serialized as-is into the wallet batch fingerprint: keep field names and order.
#[derive(Clone, Default, Deserialize, Serialize)]
struct Filters {
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    is_active: Option<bool>,
    #[serde(default)]
    group_id: Option<String>,
}

#[derive(Clone, Default, Serialize)]
struct Selection {
    user_ids: Vec<String>,
    group_ids: Vec<String>,
    filters: Option<Filters>,
    filters_scope_present: bool,
}

impl Selection {
    fn parse(value: Value) -> ApiResult<Self> {
        let Value::Object(map) = value else {
            return Err(ApiError::bad_request("selection 必须是对象"));
        };
        let ids = |field: &str| match map.get(field) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(value) => serde_json::from_value(value.clone())
                .map_err(|_| ApiError::bad_request(format!("{field} 必须是字符串数组"))),
        };
        let filters = match map.get("filters") {
            None | Some(Value::Null) => None,
            Some(value @ Value::Object(_)) => Some(
                serde_json::from_value(value.clone())
                    .map_err(|_| ApiError::bad_request("filters 参数不合法"))?,
            ),
            Some(_) => return Err(ApiError::bad_request("filters 必须是对象")),
        };
        Ok(Self {
            user_ids: ids("user_ids")?,
            group_ids: ids("group_ids")?,
            filters_scope_present: filters.is_some(),
            filters,
        })
    }
}

#[derive(Clone, Serialize)]
struct Item {
    user_id: String,
    username: String,
    email: Option<String>,
    role: String,
    is_active: bool,
    matched_by: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Warning {
    #[serde(rename = "type")]
    kind: String,
    group_id: Option<String>,
    message: String,
}

#[derive(Default)]
struct Resolved {
    items: Vec<Item>,
    missing: Vec<String>,
    warnings: Vec<Warning>,
}

async fn resolve(state: &AppState, selection: Selection) -> ApiResult<Resolved> {
    fn unavailable<E>(detail: &'static str) -> impl Fn(E) -> ApiError {
        move |_| ApiError::bad_request(detail)
    }
    let filters = selection.filters.map(|f| -> ApiResult<Filters> {
        let role = match f.role.as_deref().map(|r| r.trim().to_ascii_lowercase()) {
            Some(r) if r.is_empty() || r == "all" => None,
            Some(r) if crate::roles::normalize_assignable_user_role(&r).is_some() => Some(r),
            Some(_) => return Err(ApiError::bad_request("role 参数不合法")),
            None => None,
        };
        let trim = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        Ok(Filters {
            search: trim(f.search),
            role,
            is_active: f.is_active,
            group_id: trim(f.group_id),
        })
    });
    let filters = filters.transpose()?;
    let user_ids = normalized_ids(selection.user_ids);
    let group_ids = normalized_ids(selection.group_ids);
    if user_ids.is_empty() && group_ids.is_empty() && !selection.filters_scope_present {
        return Err(ApiError::bad_request(
            "至少需要选择一个用户、用户组或明确提供筛选条件",
        ));
    }
    let mut items: BTreeMap<String, Item> = BTreeMap::new();
    let mut add = |user_id: String, username, email, role, is_active, matched: String| {
        let item = items.entry(user_id.clone()).or_insert(Item {
            user_id,
            username,
            email,
            role,
            is_active,
            matched_by: Vec::new(),
        });
        if !item.matched_by.contains(&matched) {
            item.matched_by.push(matched);
        }
    };
    let mut resolved = Resolved::default();
    if !group_ids.is_empty() {
        let found: BTreeSet<String> = state
            .data
            .list_user_groups_by_ids(&group_ids)
            .await
            .map_err(unavailable("用户分组数据不可用"))?
            .into_iter()
            .map(|g| g.into_stored().id)
            .collect();
        let missing: Vec<&str> = group_ids
            .iter()
            .filter(|id| !found.contains(*id))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(ApiError::bad_request(format!(
                "用户分组不存在: {}",
                missing.join(", ")
            )));
        }
    }
    if !user_ids.is_empty() {
        let users = state
            .resolve_auth_user_summaries_by_ids(&user_ids)
            .await
            .map_err(unavailable("用户数据不可用"))?;
        for id in user_ids {
            match users.get(&id).filter(|u| !u.is_deleted).cloned() {
                Some(u) => add(
                    u.id,
                    u.username,
                    u.email,
                    u.role,
                    u.is_active,
                    "direct".into(),
                ),
                None => resolved.missing.push(id),
            }
        }
    }
    for group_id in &group_ids {
        let members = state
            .data
            .list_user_group_members(group_id)
            .await
            .map_err(unavailable("用户分组成员数据不可用"))?;
        let members: Vec<_> = members.into_iter().filter(|m| !m.is_deleted).collect();
        if members.is_empty() {
            resolved.warnings.push(Warning {
                kind: "empty_group".into(),
                group_id: Some(group_id.clone()),
                message: "分组内没有可操作用户".into(),
            });
        }
        for m in members {
            add(
                m.user_id,
                m.username,
                m.email,
                m.role,
                m.is_active,
                format!("group:{group_id}"),
            );
        }
    }
    if selection.filters_scope_present {
        let f = filters.unwrap_or_default();
        let query = UserExportListQuery {
            limit: 100_000,
            role: f.role.clone(),
            is_active: f.is_active,
            search: f.search.clone(),
            group_id: f.group_id.clone(),
            ..Default::default()
        };
        let users = state
            .data
            .list_export_users_page(&query)
            .await
            .map_err(unavailable("用户数据不可用"))?;
        let keywords: Vec<String> = f
            .search
            .unwrap_or_default()
            .to_ascii_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        for u in users {
            let text = format!("{} {}", u.username, u.email.as_deref().unwrap_or_default())
                .to_ascii_lowercase();
            let matches = f
                .role
                .as_deref()
                .is_none_or(|r| u.role.eq_ignore_ascii_case(r))
                && f.is_active.is_none_or(|active| u.is_active == active)
                && keywords.iter().all(|k| text.contains(k));
            if matches {
                add(
                    u.id,
                    u.username,
                    u.email,
                    u.role,
                    u.is_active,
                    "filter".into(),
                );
            }
        }
    }
    resolved.items = items.into_values().collect();
    resolved.items.sort_by(|a, b| {
        let key = |i: &Item| (i.username.to_ascii_lowercase(), i.user_id.clone());
        key(a).cmp(&key(b))
    });
    Ok(resolved)
}

async fn resolve_selection(
    State(state): State<AppState>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let selection = match body.is_empty() {
        true => Selection::default(),
        false => Selection::parse(
            serde_json::from_slice(&body)
                .map_err(|_| ApiError::bad_request("Invalid JSON request body"))?,
        )?,
    };
    let resolved = resolve(&state, selection).await?;
    Ok(Json(json!({
        "total": resolved.items.len(),
        "items": resolved.items,
        "warnings": resolved.warnings,
    })))
}

#[derive(Deserialize)]
struct BatchBody {
    selection: Value,
    action: String,
    payload: Option<Value>,
    idempotency_key: Option<String>,
}

#[derive(Default)]
struct Mutation {
    role: Option<String>,
    is_active: Option<bool>,
    unlimited: Option<bool>,
    /// Signed balance change.
    balance: Option<f64>,
    fields: Vec<&'static str>,
}

impl Mutation {
    fn parse(action: &str, payload: Option<Value>) -> ApiResult<Self> {
        let object = || match payload.clone() {
            Some(Value::Object(object)) => Ok(object),
            _ => Err(ApiError::bad_request("payload 必须是对象")),
        };
        let mutation = |fields| Self {
            fields,
            ..Self::default()
        };
        match action {
            "enable" | "disable" => Ok(Self {
                is_active: Some(action == "enable"),
                ..mutation(vec!["is_active"])
            }),
            "update_access_control" => {
                let payload = object()?;
                reject_retired_policy_fields(&payload)?;
                let Some(value) = payload.get("unlimited") else {
                    return Err(ApiError::bad_request(
                        "至少需要选择一个要修改的访问控制字段",
                    ));
                };
                let unlimited = value
                    .as_bool()
                    .ok_or_else(|| ApiError::bad_request("unlimited 必须是布尔值"))?;
                Ok(Self {
                    unlimited: Some(unlimited),
                    ..mutation(vec!["unlimited"])
                })
            }
            "update_role" => {
                let payload = object()?;
                let role_value = match payload.get("role") {
                    None => return Err(ApiError::bad_request("role 参数不能为空")),
                    Some(value) => value
                        .as_str()
                        .ok_or_else(|| ApiError::bad_request("role 参数不合法"))?
                        .trim(),
                };
                if role_value.is_empty() {
                    return Err(ApiError::bad_request("role 参数不能为空"));
                }
                Ok(Self {
                    role: Some(bad(role(Some(role_value)))?),
                    ..mutation(vec!["role"])
                })
            }
            "adjust_wallet_balance" => {
                let payload = object()?;
                let sign = match payload.get("operation").and_then(Value::as_str) {
                    Some("add") => 1.0,
                    Some("deduct") => -1.0,
                    _ => return Err(ApiError::bad_request("operation 必须为 add 或 deduct")),
                };
                let amount = payload
                    .get("amount")
                    .and_then(Value::as_f64)
                    .filter(|amount| amount.is_finite() && *amount > 0.0)
                    .ok_or_else(|| ApiError::bad_request("amount 必须为大于 0 的有限数字"))?;
                Ok(Self {
                    balance: Some(sign * amount),
                    ..mutation(vec!["wallet_balance"])
                })
            }
            _ => Err(ApiError::bad_request("不支持的批量操作")),
        }
    }

    fn touches_account(&self) -> bool {
        self.role.is_some() || self.is_active.is_some()
    }

    fn demotes(&self) -> bool {
        self.role
            .as_deref()
            .is_some_and(|role| !is_full_admin_role(role))
    }
}

/// Per-user results, in the order the batch was processed.
#[derive(Default)]
struct Outcome {
    success: usize,
    failures: Vec<Value>,
    completed: Vec<String>,
    uncertain: Vec<String>,
    unprocessed: Vec<String>,
    interrupted: bool,
}

impl Outcome {
    fn fail(&mut self, user_id: &str, reason: &str) {
        self.failures
            .push(json!({ "user_id": user_id, "reason": reason }));
    }

    fn succeed(&mut self, user_id: &str) {
        self.success += 1;
        self.completed.push(user_id.to_string());
    }

    /// Stops the batch at `current`; everything after it is left untouched.
    fn interrupt<'a>(
        &mut self,
        current: &str,
        uncertain: bool,
        reason: &str,
        rest: impl Iterator<Item = &'a str>,
    ) {
        self.fail(current, reason);
        let bucket = if uncertain {
            &mut self.uncertain
        } else {
            &mut self.unprocessed
        };
        bucket.push(current.to_string());
        for user_id in rest {
            self.fail(user_id, "因前序错误未执行");
            self.unprocessed.push(user_id.to_string());
        }
        self.interrupted = true;
    }

    fn response(self, action: &str, mutation: &Mutation, warnings: &[Warning]) -> Response {
        let failed = self.failures.len();
        let mut body = json!({
            "total": self.success + failed,
            "success": self.success,
            "failed": failed,
            "failures": self.failures,
            "warnings": warnings,
            "action": action,
            "modified_fields": mutation.fields,
            "interrupted": self.interrupted,
        });
        if self.interrupted {
            body["completed_user_ids"] = json!(self.completed);
            body["uncertain_user_ids"] = json!(self.uncertain);
            body["unprocessed_user_ids"] = json!(self.unprocessed);
        }
        attach_admin_audit_response(
            Json(body).into_response(),
            "admin_users_batch_action_executed",
            "batch_update_users",
            "user_batch",
            "users",
        )
    }
}

async fn batch_action(
    State(state): State<AppState>,
    admin: AdminContext,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    let invalid = || ApiError::bad_request("Invalid JSON request body");
    if body.is_empty() {
        return Err(invalid());
    }
    let body: BatchBody = serde_json::from_slice(&body).map_err(|_| invalid())?;
    let selection = Selection::parse(body.selection)?;
    let action = body.action.trim().to_ascii_lowercase();
    let mutation = Mutation::parse(&action, body.payload.clone())?;
    if let Some(amount) = mutation.balance {
        if !token_may(&admin, "admin:wallets:write") && !token_may(&admin, "admin:wallets:admin") {
            return Err(permission_denied(&admin, true));
        }
        let fingerprint =
            json!({ "selection": &selection, "action": &action, "payload": &body.payload });
        return wallet_batch(
            &state,
            &admin,
            selection,
            &action,
            &mutation,
            amount,
            body.idempotency_key,
            fingerprint,
        )
        .await;
    }
    let resolved = resolve(&state, selection).await?;
    let touches_admin = mutation
        .role
        .as_deref()
        .is_some_and(can_access_admin_console)
        || (mutation.touches_account()
            && resolved
                .items
                .iter()
                .any(|item| can_access_admin_console(&item.role)));
    if touches_admin && !token_may(&admin, "admin:users:admin") {
        return Err(permission_denied(&admin, false));
    }
    let users = state.db()?.users();
    let demotions = match mutation.demotes() {
        true => resolved
            .items
            .iter()
            .filter(|i| i.is_active && i.role.eq_ignore_ascii_case("admin"))
            .count() as u64,
        false => 0,
    };
    let active_admins = match demotions {
        0 => 0,
        _ => users.count_active_admin_users().await?,
    };
    let current_admin = admin
        .principal()
        .map(|principal| principal.user_id.as_str());
    let mut outcome = Outcome::default();
    for id in &resolved.missing {
        outcome.fail(id, "用户不存在或已删除");
    }
    for (index, item) in resolved.items.iter().enumerate() {
        let id = item.user_id.as_str();
        let rest = || {
            resolved.items[index + 1..]
                .iter()
                .map(|i| i.user_id.as_str())
        };
        match users.find_user_auth_by_id(id).await {
            Err(_) => {
                outcome.interrupt(
                    id,
                    false,
                    "读取用户状态失败，批次已中止，该用户未执行",
                    rest(),
                );
                break;
            }
            Ok(None) => {
                outcome.fail(id, "用户不存在或已删除");
                continue;
            }
            Ok(Some(_)) => {}
        }
        if mutation.demotes() && item.is_active && item.role.eq_ignore_ascii_case("admin") {
            if current_admin == Some(id) {
                outcome.fail(id, "不能降级当前管理员账户");
                continue;
            }
            if active_admins <= demotions {
                outcome.fail(id, "不能降级最后一个管理员账户");
                continue;
            }
        }
        if let Some(unlimited) = mutation.unlimited {
            let mode = if unlimited { "unlimited" } else { "finite" };
            let wallet = match state.find_wallet(WalletLookupKey::UserId(id)).await {
                Ok(wallet) => wallet,
                Err(_) => {
                    outcome.interrupt(
                        id,
                        false,
                        "读取用户钱包失败，批次已中止，该用户未执行",
                        rest(),
                    );
                    break;
                }
            };
            let applied = match wallet {
                Some(wallet) if wallet.limit_mode.eq_ignore_ascii_case(mode) => Ok(true),
                Some(_) => state
                    .update_auth_user_wallet_limit_mode(id, mode)
                    .await
                    .map(|w| w.is_some()),
                None => state
                    .initialize_auth_user_wallet(id, 0.0, unlimited)
                    .await
                    .map(|w| w.is_some()),
            };
            match applied {
                Ok(true) => {}
                Ok(false) => {
                    outcome.fail(id, "用户钱包不可用");
                    continue;
                }
                Err(_) => {
                    outcome.interrupt(
                        id,
                        true,
                        "用户钱包更新结果未确认，批次已中止，请核对钱包后再重试",
                        rest(),
                    );
                    break;
                }
            }
        }
        if mutation.touches_account() {
            let updated = state
                .update_local_auth_user_admin_fields(
                    id,
                    mutation.role.clone(),
                    false,
                    None,
                    false,
                    None,
                    false,
                    None,
                    false,
                    None,
                    mutation.is_active,
                )
                .await;
            match updated {
                Ok(Some(_)) => {}
                Ok(None) => {
                    outcome.fail(id, "用户不存在或已删除");
                    continue;
                }
                Err(_) => {
                    outcome.interrupt(
                        id,
                        true,
                        "用户更新结果未确认，批次已中止，请核对后再重试",
                        rest(),
                    );
                    break;
                }
            }
        }
        outcome.succeed(id);
    }
    Ok(outcome.response(&action, &mutation, &resolved.warnings))
}

/// Balance adjustments are idempotent per admin and key: a retried request
/// resumes the recorded batch instead of adjusting twice.
#[allow(clippy::too_many_arguments)]
async fn wallet_batch(
    state: &AppState,
    admin: &AdminContext,
    selection: Selection,
    action: &str,
    mutation: &Mutation,
    amount: f64,
    idempotency_key: Option<String>,
    fingerprint: Value,
) -> ApiResult<Response> {
    let key = idempotency_key
        .as_deref()
        .map(str::trim)
        .filter(|k| {
            !k.is_empty() && k.len() <= 128 && k.bytes().all(|b| (0x21..=0x7e).contains(&b))
        })
        .ok_or_else(|| ApiError::bad_request("余额批量操作必须提供有效的 idempotency_key"))?;
    let admin_id = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| permission_denied(admin, false))?;
    let fingerprint = serde_json::to_vec(&fingerprint)
        .map_err(|error| crate::GatewayError::Internal(error.to_string()))?;
    let fingerprint = format!("{:x}", Sha256::digest(fingerprint));
    let conflict = || {
        ApiError::Response(
            (
                StatusCode::CONFLICT,
                axum::Json(json!({
                    "detail": "idempotency_key was already used with a different request",
                    "error_code": "idempotency_key_conflict",
                })),
            )
                .into_response(),
        )
    };
    let batch = match state
        .get_admin_user_wallet_balance_batch(&admin_id, key, &fingerprint)
        .await?
    {
        Some(PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch)) => batch,
        Some(PrepareAdminUserWalletBalanceBatchOutcome::Conflict) => return Err(conflict()),
        None => {
            let resolved = resolve(state, selection).await?;
            let prepared = state
                .prepare_admin_user_wallet_balance_batch(PrepareAdminUserWalletBalanceBatchInput {
                    admin_user_id: admin_id.clone(),
                    idempotency_key: key.to_string(),
                    request_fingerprint: fingerprint.clone(),
                    target_user_ids: resolved.items.iter().map(|i| i.user_id.clone()).collect(),
                    missing_user_ids: resolved.missing,
                    warnings: resolved
                        .warnings
                        .iter()
                        .filter_map(|w| serde_json::to_value(w).ok())
                        .collect(),
                })
                .await?;
            match prepared {
                PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch) => batch,
                PrepareAdminUserWalletBalanceBatchOutcome::Conflict => return Err(conflict()),
            }
        }
    };
    let warnings: Vec<Warning> = serde_json::from_value(Value::Array(batch.warnings.clone()))
        .map_err(|error| crate::GatewayError::Internal(error.to_string()))?;
    let mut outcomes = batch.user_outcomes;
    let mut outcome = Outcome::default();
    for (user_id, result) in &outcomes {
        if matches!(result, AdminUserWalletBalanceBatchUserOutcome::Succeeded) {
            outcome.succeed(user_id);
        }
    }
    for user_id in &batch.missing_user_ids {
        outcome.fail(user_id, "用户不存在或已删除");
    }
    for (user_id, result) in &outcomes {
        if let AdminUserWalletBalanceBatchUserOutcome::Failed(reason) = result {
            outcome.fail(user_id, reason);
        }
    }
    let users = state.db()?.users();
    let targets = &batch.target_user_ids;
    for (index, id) in targets.iter().enumerate() {
        if outcomes.contains_key(id) {
            continue;
        }
        let pending: Vec<&str> = targets[index + 1..]
            .iter()
            .filter(|id| !outcomes.contains_key(*id))
            .map(String::as_str)
            .collect();
        let failure = match users.find_user_auth_by_id(id).await {
            Err(_) => {
                outcome.interrupt(
                    id,
                    false,
                    "读取用户状态失败，批次已中止，该用户未执行",
                    pending.into_iter(),
                );
                break;
            }
            Ok(None) => Some((
                "用户不存在或已删除",
                "记录用户状态失败，批次已中止，该用户未执行",
            )),
            Ok(Some(_)) => match state.find_wallet(WalletLookupKey::UserId(id)).await {
                Err(_) => {
                    outcome.interrupt(
                        id,
                        false,
                        "读取用户钱包失败，批次已中止，该用户未执行",
                        pending.into_iter(),
                    );
                    break;
                }
                Ok(None) => Some((
                    "用户钱包不可用",
                    "记录用户钱包状态失败，批次已中止，该用户未执行",
                )),
                Ok(Some(wallet)) => {
                    let adjusted = state
                        .adjust_admin_user_wallet_balance_batch_user(
                            AdjustWalletBalanceInBatchInput {
                                admin_user_id: admin_id.clone(),
                                idempotency_key: key.to_string(),
                                user_id: id.clone(),
                                adjustment: AdjustWalletBalanceInput {
                                    wallet_id: wallet.id,
                                    amount_usd: amount,
                                    clamp_deduction_to_available_balance: true,
                                    batch_context: None,
                                },
                            },
                        )
                        .await;
                    match adjusted {
                        Ok(result) => {
                            record(&mut outcome, id, &result);
                            outcomes.insert(id.clone(), result);
                        }
                        Err(_) => {
                            outcome.interrupt(
                                id,
                                true,
                                "余额调整结果未确认，批次已中止，请使用同一批次重试以核对结果",
                                pending.into_iter(),
                            );
                            break;
                        }
                    }
                    None
                }
            },
        };
        if let Some((reason, record_failed)) = failure {
            match state
                .record_admin_user_wallet_balance_batch_failure(&admin_id, key, id, reason)
                .await
            {
                Ok(result) => {
                    record(&mut outcome, id, &result);
                    outcomes.insert(id.clone(), result);
                }
                Err(_) => {
                    outcome.interrupt(id, false, record_failed, pending.into_iter());
                    break;
                }
            }
        }
    }
    Ok(outcome.response(action, mutation, &warnings))
}

fn record(outcome: &mut Outcome, user_id: &str, result: &AdminUserWalletBalanceBatchUserOutcome) {
    match result {
        AdminUserWalletBalanceBatchUserOutcome::Succeeded => outcome.succeed(user_id),
        AdminUserWalletBalanceBatchUserOutcome::Failed(reason) => outcome.fail(user_id, reason),
    }
}

impl AppState {
    /// Active (optionally also inactive) non-deleted members of a group; `None`
    /// when the group does not exist.
    pub(crate) async fn resolve_usage_user_group_member_ids(
        &self,
        group_id: &str,
        include_inactive: bool,
        exclude_admin: bool,
    ) -> Result<Option<Vec<String>>, crate::GatewayError> {
        if self.data.find_user_group_by_id(group_id).await?.is_none() {
            return Ok(None);
        }
        let members = self.data.list_user_group_members(group_id).await?;
        let ids: Vec<String> = members
            .into_iter()
            .filter(|m| !m.is_deleted && (include_inactive || m.is_active))
            .filter(|m| !exclude_admin || !m.role.eq_ignore_ascii_case("admin"))
            .map(|m| m.user_id)
            .collect();
        Ok(Some(crate::state::trimmed_unique(&ids)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(
        id: &str,
        rate: Option<u32>,
        daily: Option<f64>,
        concurrent: Option<u32>,
    ) -> GatewayUserGroup {
        let stored = aether_db::repository::users::StoredUserGroup {
            id: id.into(),
            name: id.into(),
            normalized_name: id.into(),
            description: None,
            priority: 0,
            allowed_providers: None,
            allowed_providers_mode: "inherit".into(),
            allowed_api_formats: None,
            allowed_api_formats_mode: "inherit".into(),
            allowed_models: None,
            allowed_models_mode: "inherit".into(),
            rate_limit: None,
            rate_limit_mode: "inherit".into(),
            created_at: None,
            updated_at: None,
        };
        let policy = AdmissionPolicyDocument::default()
            .with_requests_per_minute(rate)
            .with_daily_usage_limit_usd(daily)
            .with_concurrent_requests(concurrent);
        GatewayUserGroup::from_stored(stored, &policy).expect("group")
    }

    #[test]
    fn effective_limits_take_the_highest_group_grant_or_the_system_value() {
        let none: [(Option<&[String]>, &str); 3] = [(None, "unrestricted"); 3];
        let system = AdmissionPolicyDocument::default()
            .with_daily_usage_limit_usd(Some(12.5))
            .with_concurrent_requests(Some(8));
        // (groups, field, mode, value, source)
        let cases: Vec<(Vec<GatewayUserGroup>, &str, &str, Value, &str)> = vec![
            (
                vec![
                    group("a", Some(30), None, None),
                    group("b", Some(100), None, None),
                ],
                "rate_limit",
                "custom",
                json!(100),
                "combined",
            ),
            (
                vec![
                    group("a", Some(30), None, None),
                    group("b", Some(0), None, None),
                ],
                "rate_limit",
                "custom",
                json!(0),
                "combined",
            ),
            (vec![], "rate_limit", "system", Value::Null, "fallback"),
            (
                vec![],
                "daily_usage_limit_usd",
                "system",
                json!(12.5),
                "system",
            ),
            (
                vec![
                    group("a", None, Some(10.0), None),
                    group("b", None, Some(25.0), None),
                ],
                "daily_usage_limit_usd",
                "custom",
                json!(25.0),
                "combined",
            ),
            (vec![], "concurrent_limit", "system", json!(8), "system"),
            (
                vec![group("a", None, None, Some(3))],
                "concurrent_limit",
                "custom",
                json!(3),
                "group",
            ),
        ];
        for (groups, field, mode, value, source) in cases {
            let policy = &effective_policy(none, &groups, &system)[field];
            assert_eq!(
                (
                    policy["mode"].as_str(),
                    &policy["value"],
                    policy["source"].as_str()
                ),
                (Some(mode), &value, Some(source)),
                "{field}"
            );
        }
    }

    #[test]
    fn validates_passwords_by_policy_level() {
        for (password, policy, ok) in [
            ("abc12", "weak", false),
            ("abc123", "weak", true),
            ("abcdefgh", "medium", false),
            ("abcdefg1", "medium", true),
            ("Abcdefg1", "strong", false),
            ("Abcdef1!", "strong", true),
            (&"a".repeat(73), "weak", false),
        ] {
            assert_eq!(
                validate_password(password, policy).is_ok(),
                ok,
                "{password} / {policy}"
            );
        }
    }

    #[test]
    fn api_formats_are_canonicalized_and_unknown_ones_rejected() {
        let formats = normalize_admin_user_api_formats(Some(vec![
            " OPENAI:RESPONSES ".into(),
            "claude:messages".into(),
            "openai:responses".into(),
        ]));
        assert_eq!(
            formats,
            Ok(Some(vec![
                "openai:responses".into(),
                "claude:messages".into()
            ]))
        );
        for unsupported in [
            "claude",
            "unknown:chat",
            "openai:unknown",
            "gemini:generate",
        ] {
            assert!(normalize_admin_user_api_formats(Some(vec![unsupported.into()])).is_err());
        }
    }
}
