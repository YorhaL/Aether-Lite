//! `/api/users/me`: the signed-in user's profile, password, sessions,
//! preferences and API keys. Keys locked by an admin are read-only here.

use std::collections::BTreeMap;

use aether_db::repository::auth::{
    CreateUserApiKeyRecord, UpdateApiKeyRoutingGroupSelection, UpdateUserApiKeyBasicRecord,
};
use aether_db::repository::users::{StoredUserPreferenceRecord, StoredUserSessionRecord};
use aether_db::routing_groups::Lookup;
use axum::extract::{FromRequestParts, State};
use axum::http::{header, request::Parts, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter as M;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::admin::api_keys::{key_display, new_key, unix_iso};
use super::admin::users::{check_limits, password_policy, reveal, validate_password};
use super::http::{de, ApiError, Json, JsonBody, Path, Query};
use super::public::{PublicContext, PublicRouteSpec, PublicRoutes};
use crate::data::GatewayAuthApiKeyExportRecord;
use crate::handlers::public::{
    auth_email_is_verified, build_auth_json_response, build_auth_refresh_cookie_clear_header,
    consume_auth_email_registration_proof, resolve_authenticated_local_user,
    PUBLIC_CAPABILITY_DEFINITIONS,
};
use crate::handlers::shared::{
    normalize_feature_settings, normalize_ip_rules, normalize_optional_api_key_concurrent_limit,
};
use crate::routing::selection::routing_group_is_user_visible;
use crate::AppState;

const INVALID: &str = "请求数据验证失败";
const KEY_NOT_FOUND: &str = "API密钥不存在";
const SESSION_NOT_FOUND: &str = "会话不存在";
const ROUTING_GROUP_ID: &str = "routing_group_id";

const fn me(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("users_me", kind, "user:self")
}

pub(crate) fn routes(routes: PublicRoutes) -> PublicRoutes {
    const SESSION: &str = "/api/users/me/sessions/{session_id}/";
    const KEYS: &str = "/api/users/me/api-keys";
    const KEY: &str = "/api/users/me/api-keys/{key_id}/";
    routes
        .handle(M::PUT, "/api/users/me", me("update_detail"), update_profile)
        .handle(
            M::PATCH,
            "/api/users/me/password",
            me("password"),
            change_password,
        )
        .handle(
            M::GET,
            "/api/users/me/sessions",
            me("sessions"),
            no_store(list_sessions),
        )
        .handle(
            M::DELETE,
            "/api/users/me/sessions/others",
            me("sessions_others_delete"),
            revoke_other_sessions,
        )
        .handle(
            M::PATCH,
            "/api/users/me/sessions/others",
            me("session_update"),
            |state, session, body| rename_session(state, session, Path("others".into()), body),
        )
        .handle(M::PATCH, SESSION, me("session_update"), rename_session)
        .handle(M::DELETE, SESSION, me("session_delete"), revoke_session)
        .handle(
            M::GET,
            "/api/users/me/preferences",
            me("preferences"),
            preferences,
        )
        .handle(
            M::PUT,
            "/api/users/me/preferences",
            me("preferences_update"),
            update_preferences,
        )
        .handle(
            M::GET,
            "/api/users/me/model-capabilities",
            me("model_capabilities"),
            model_capabilities,
        )
        .handle(
            M::PUT,
            "/api/users/me/model-capabilities",
            me("model_capabilities_update"),
            update_model_capabilities,
        )
        .handle(M::GET, KEYS, me("api_keys_list"), list_keys)
        .handle(M::POST, KEYS, me("api_keys_create"), no_store(create_key))
        .handle(M::GET, KEY, me("api_key_detail"), no_store(key_detail))
        .handle(M::PUT, KEY, me("api_key_update"), update_key)
        .handle(M::PATCH, KEY, me("api_key_patch"), toggle_key)
        .handle(M::DELETE, KEY, me("api_key_delete"), delete_key)
        .handle(
            M::PUT,
            "/api/users/me/api-keys/{key_id}/providers/",
            me("api_key_providers_update"),
            update_key_providers,
        )
        .handle(
            M::PUT,
            "/api/users/me/api-keys/{key_id}/capabilities/",
            me("api_key_capabilities_update"),
            update_key_capabilities,
        )
}

// ---- errors and extractors -----------------------------------------------------

/// User-facing errors: client errors keep their `{"detail"}`; server-side
/// failures are logged and answered with a generic detail.
pub(crate) struct UserError(ApiError);

pub(crate) type UserResult<T> = Result<T, UserError>;

impl<E: Into<ApiError>> From<E> for UserError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for UserError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            ApiError::Detail(status, _) if !status.is_server_error() => None,
            ApiError::Detail(status, _) => Some(*status),
            ApiError::Gateway(error) => {
                tracing::error!(
                    event_name = "public_api_internal_error",
                    error = %crate::error::redact_error_debug(error),
                    "internal public API error hidden from client"
                );
                Some(StatusCode::INTERNAL_SERVER_ERROR)
            }
            ApiError::Response(_) => None,
        };
        match status {
            Some(status) => (
                status,
                axum::Json(json!({ "detail": "服务暂不可用，请稍后重试" })),
            )
                .into_response(),
            None => self.0.into_response(),
        }
    }
}

fn bad(detail: impl Into<std::borrow::Cow<'static, str>>) -> UserError {
    UserError(ApiError::bad_request(detail))
}

fn not_found(detail: &'static str) -> UserError {
    UserError(ApiError::not_found(detail))
}

/// The signed-in local user and the session the request came with.
pub(crate) struct Session {
    pub(crate) user: aether_db::repository::users::StoredUserAuthRecord,
    pub(crate) id: String,
}

impl FromRequestParts<AppState> for Session {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let PublicContext(context) = PublicContext::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let auth = resolve_authenticated_local_user(state, &context, &parts.headers).await?;
        Ok(Self {
            user: auth.user,
            id: auth.session_id,
        })
    }
}

/// Responses (errors included) that must never be cached.
fn no_store<H: axum::handler::Handler<T, AppState>, T: 'static>(
    handler: H,
) -> impl axum::handler::Handler<T, AppState> {
    async fn mark(mut response: Response) -> Response {
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        response
    }
    handler.layer(axum::middleware::map_response(mark))
}

/// A JSON object body (`missing` when there is none).
fn object(
    body: &[u8],
    missing: &'static str,
    invalid: &'static str,
) -> UserResult<Map<String, Value>> {
    if body.is_empty() {
        return Err(bad(missing));
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(bad(invalid)),
    }
}

// ---- profile and password ------------------------------------------------------

#[derive(Deserialize)]
struct ProfileBody {
    email: Option<String>,
    email_verification_token: Option<String>,
    username: Option<String>,
    #[serde(default, deserialize_with = "de::present")]
    feature_settings: Option<Option<Value>>,
}

async fn update_profile(
    State(state): State<AppState>,
    session: Session,
    body: axum::body::Bytes,
) -> UserResult<Json<Value>> {
    if body.is_empty() {
        return Err(bad("缺少请求体"));
    }
    let body: ProfileBody = serde_json::from_slice(&body).map_err(|_| bad(INVALID))?;
    let user = &session.user;
    let email = body.email.filter(|value| !value.is_empty());
    let username = body.username.filter(|value| !value.is_empty());
    let token = body
        .email_verification_token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let email_changed = email
        .as_deref()
        .is_some_and(|e| user.email.as_deref() != Some(e));
    let feature_settings = body
        .feature_settings
        .map(normalize_feature_settings)
        .transpose()
        .map_err(bad)?;
    let users = state.db()?.users();
    if let Some(email) = email.as_deref() {
        let owner = users.find_user_auth_by_email(email).await?;
        if owner.is_some_and(|owner| owner.id != user.id) {
            return Err(bad("邮箱已被使用"));
        }
    }
    let new_email = email.as_deref().unwrap_or_default();
    if email_changed {
        let token = token.ok_or_else(|| bad("修改邮箱前请先完成新邮箱验证"))?;
        if !auth_email_is_verified(&state, new_email, token).await? {
            return Err(bad("邮箱验证凭据无效或已过期，请重新验证"));
        }
    }
    if let Some(username) = username.as_deref() {
        let owner = users.find_user_auth_by_username(username).await?;
        if owner.is_some_and(|owner| owner.id != user.id) {
            return Err(bad("用户名已被使用"));
        }
    }
    if let Some(token) = token.filter(|_| email_changed) {
        if !consume_auth_email_registration_proof(&state, new_email, token).await? {
            return Err(UserError(ApiError::Detail(
                StatusCode::CONFLICT,
                "邮箱验证凭据已被使用，请重新验证".into(),
            )));
        }
    }
    state
        .update_local_auth_user_profile(
            &user.id,
            email.is_some(),
            email,
            email_changed.then_some(true),
            username,
        )
        .await?
        .ok_or_else(|| UserError(ApiError::unavailable("用户资料存储暂不可用")))?;
    if let Some(settings) = feature_settings {
        state
            .update_user_feature_settings(&user.id, settings)
            .await?;
    }
    Ok(Json(json!({ "message": "个人信息更新成功" })))
}

#[derive(Deserialize)]
struct PasswordBody {
    #[serde(default, alias = "current_password")]
    old_password: Option<String>,
    new_password: String,
}

async fn change_password(
    State(state): State<AppState>,
    session: Session,
    body: axum::body::Bytes,
) -> UserResult<Response> {
    if body.is_empty() {
        return Err(bad("缺少请求体"));
    }
    let body: PasswordBody = serde_json::from_slice(&body).map_err(|_| bad(INVALID))?;
    let current = session
        .user
        .password_hash
        .as_deref()
        .filter(|hash| !hash.is_empty());
    if let Some(current) = current {
        let old = body
            .old_password
            .as_deref()
            .ok_or_else(|| bad("请输入当前密码"))?;
        if !bcrypt::verify(old, current).unwrap_or(false) {
            return Err(bad("旧密码错误"));
        }
        if bcrypt::verify(&body.new_password, current).unwrap_or(false) {
            return Err(bad("新密码不能与当前密码相同"));
        }
    }
    validate_password(&body.new_password, &password_policy(&state).await?).map_err(bad)?;
    let hash = bcrypt::hash(&body.new_password, bcrypt::DEFAULT_COST)
        .map_err(|error| crate::GatewayError::Internal(error.to_string()))?;
    let changed = state
        .db()?
        .users()
        .change_local_auth_password_and_revoke_sessions(
            &session.user.id,
            &session.id,
            current,
            hash,
            chrono::Utc::now(),
        )
        .await?;
    state.invalidate_auth_context_cache();
    let clear_cookie = Some(build_auth_refresh_cookie_clear_header());
    if !changed {
        return Ok(build_auth_json_response(
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "detail": "服务暂不可用，请稍后重试" }),
            clear_cookie,
        ));
    }
    let action = if current.is_some() {
        "修改"
    } else {
        "设置"
    };
    Ok(build_auth_json_response(
        StatusCode::OK,
        json!({ "message": format!("密码{action}成功") }),
        clear_cookie,
    ))
}

// ---- sessions -----------------------------------------------------------------

fn session_view(session: &StoredUserSessionRecord, current: &str) -> Value {
    let iso = |at: Option<chrono::DateTime<chrono::Utc>>| {
        at.map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    };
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
        "created_at": iso(session.created_at.or(session.updated_at).or(session.last_seen_at)),
        "is_current": session.id == current,
        "revoked_at": iso(session.revoked_at),
        "revoke_reason": session.revoke_reason,
    })
}

async fn list_sessions(
    State(state): State<AppState>,
    session: Session,
) -> UserResult<Json<Vec<Value>>> {
    let sessions = state
        .db()?
        .users()
        .list_user_sessions(&session.user.id)
        .await?;
    Ok(Json(
        sessions
            .iter()
            .map(|s| session_view(s, &session.id))
            .collect(),
    ))
}

/// A live session of the caller.
async fn live_session(
    state: &AppState,
    user_id: &str,
    id: &str,
) -> UserResult<StoredUserSessionRecord> {
    let found = state.db()?.users().find_user_session(user_id, id).await?;
    found
        .filter(|s| !s.is_revoked() && !s.is_expired(chrono::Utc::now()))
        .ok_or_else(|| not_found(SESSION_NOT_FOUND))
}

async fn revoke_other_sessions(
    State(state): State<AppState>,
    session: Session,
) -> UserResult<Json<Value>> {
    let users = state.db()?.users();
    let now = chrono::Utc::now();
    let mut revoked = 0_u64;
    for other in users.list_user_sessions(&session.user.id).await? {
        if other.id != session.id
            && users
                .revoke_user_session(&session.user.id, &other.id, now, "logout_other_sessions")
                .await?
        {
            revoked += 1;
        }
    }
    Ok(Json(
        json!({ "message": "其他设备已退出登录", "revoked_count": revoked }),
    ))
}

async fn revoke_session(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
) -> UserResult<Json<Value>> {
    live_session(&state, &session.user.id, &id).await?;
    let revoked = state
        .db()?
        .users()
        .revoke_user_session(
            &session.user.id,
            &id,
            chrono::Utc::now(),
            "user_session_revoked",
        )
        .await?;
    match revoked {
        true => Ok(Json(json!({ "message": "设备已退出登录" }))),
        false => Err(not_found(SESSION_NOT_FOUND)),
    }
}

#[derive(Deserialize)]
struct LabelBody {
    device_label: String,
}

impl JsonBody for LabelBody {
    const INVALID: &'static str = INVALID;
}

async fn rename_session(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    Json(body): Json<LabelBody>,
) -> UserResult<Json<Value>> {
    let label: String = body.device_label.trim().chars().take(120).collect();
    if label.is_empty() {
        return Err(bad("设备名称不能为空"));
    }
    let mut target = live_session(&state, &session.user.id, &id).await?;
    let now = chrono::Utc::now();
    let users = state.db()?.users();
    if !users
        .update_user_session_device_label(&session.user.id, &id, &label, now)
        .await?
    {
        return Err(not_found(SESSION_NOT_FOUND));
    }
    target.device_label = Some(label);
    target.updated_at = Some(now);
    Ok(Json(session_view(&target, &session.id)))
}

// ---- preferences ----------------------------------------------------------------

async fn read_preferences(
    state: &AppState,
    user_id: &str,
) -> UserResult<StoredUserPreferenceRecord> {
    let stored = state.db()?.users().read_user_preferences(user_id).await?;
    Ok(stored.unwrap_or_else(|| StoredUserPreferenceRecord::default_for_user(user_id)))
}

async fn preferences(State(state): State<AppState>, session: Session) -> UserResult<Json<Value>> {
    let p = read_preferences(&state, &session.user.id).await?;
    let mut view = json!({
        "avatar_url": p.avatar_url,
        "bio": p.bio,
        "default_provider_id": p.default_provider_id,
        "theme": p.theme,
        "language": p.language,
        "timezone": p.timezone,
        "allow_wallet_overage": p.allow_wallet_overage,
        "notifications": {
            "email": p.email_notifications,
            "usage_alerts": p.usage_alerts,
            "announcements": p.announcement_notifications,
        },
    });
    if session.user.role.eq_ignore_ascii_case("admin") {
        view["default_provider"] = json!(p.default_provider_name);
    }
    Ok(Json(view))
}

async fn update_preferences(
    State(state): State<AppState>,
    session: Session,
    body: axum::body::Bytes,
) -> UserResult<Json<Value>> {
    const INPUT: &str = "输入验证失败";
    let body = object(&body, "缺少请求体", INPUT)?;
    let mut p = read_preferences(&state, &session.user.id).await?;
    let text = |key: &str| match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        _ => Err(bad(INPUT)),
    };
    let flag = |key: &str| match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        _ => Err(bad(INPUT)),
    };
    if let Some(avatar) = text("avatar_url")? {
        p.avatar_url = Some(avatar);
    }
    if let Some(bio) = text("bio")? {
        p.bio = Some(bio);
    }
    let provider_id = match body.get("default_provider_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) if !id.trim().is_empty() => Some(id.trim().to_string()),
        Some(Value::Number(id)) => Some(id.to_string()),
        _ => return Err(bad(INPUT)),
    };
    if let Some(id) = provider_id {
        let name = state
            .data
            .find_active_provider_name(&id)
            .await?
            .ok_or_else(|| not_found("Provider not found or inactive"))?;
        p.default_provider_id = Some(id);
        p.default_provider_name = Some(name);
    }
    if let Some(theme) = text("theme")? {
        if !matches!(theme.as_str(), "light" | "dark" | "auto" | "system") {
            return Err(bad(
                "Invalid theme. Must be 'light', 'dark', 'auto', or 'system'",
            ));
        }
        p.theme = theme;
    }
    if let Some(language) = text("language")? {
        p.language = language;
    }
    if let Some(timezone) = text("timezone")? {
        p.timezone = timezone;
    }
    for (key, field) in [
        ("email_notifications", &mut p.email_notifications),
        ("usage_alerts", &mut p.usage_alerts),
        (
            "announcement_notifications",
            &mut p.announcement_notifications,
        ),
        ("allow_wallet_overage", &mut p.allow_wallet_overage),
    ] {
        if let Some(value) = flag(key)? {
            *field = value;
        }
    }
    state
        .write_user_preferences(&p)
        .await?
        .ok_or_else(|| UserError(ApiError::unavailable("用户偏好设置存储暂不可用")))?;
    Ok(Json(json!({ "message": "偏好设置更新成功" })))
}

/// Per-capability boolean switches the user may set.
fn check_capabilities(capabilities: &Map<String, Value>) -> Result<(), String> {
    for (name, value) in capabilities {
        let definition = PUBLIC_CAPABILITY_DEFINITIONS
            .iter()
            .find(|c| c.name == name);
        match definition {
            None => return Err(format!("未知的能力类型: {name}")),
            Some(c) if c.config_mode != "user_configurable" => {
                return Err(format!("能力 {name} 不支持用户配置"))
            }
            Some(_) if !value.is_boolean() => {
                return Err(format!("能力 {name} 的值必须是布尔类型"))
            }
            Some(_) => {}
        }
    }
    Ok(())
}

async fn model_capabilities(
    State(state): State<AppState>,
    session: Session,
) -> UserResult<Json<Value>> {
    let settings = state
        .read_user_model_capability_settings(&session.user.id)
        .await?;
    Ok(Json(
        json!({ "model_capability_settings": settings.unwrap_or_else(|| json!({})) }),
    ))
}

async fn update_model_capabilities(
    State(state): State<AppState>,
    session: Session,
    body: axum::body::Bytes,
) -> UserResult<Json<Value>> {
    let body = object(&body, "缺少请求体", "输入验证失败")?;
    let settings = body
        .get("model_capability_settings")
        .filter(|v| !v.is_null())
        .cloned();
    if let Some(settings) = &settings {
        let models = settings
            .as_object()
            .ok_or_else(|| bad("model_capability_settings 必须是对象类型"))?;
        for (model, capabilities) in models {
            let capabilities = capabilities
                .as_object()
                .ok_or_else(|| bad(format!("模型 {model} 的能力配置必须是对象类型")))?;
            check_capabilities(capabilities).map_err(bad)?;
        }
    }
    let persisted = state
        .update_user_model_capability_settings(&session.user.id, settings)
        .await?;
    Ok(Json(
        json!({ "message": "模型能力配置已更新", "model_capability_settings": persisted }),
    ))
}

// ---- API keys -------------------------------------------------------------------

fn routing_group_id(settings: Option<&Value>) -> Option<&str> {
    settings
        .and_then(|value| value.get(ROUTING_GROUP_ID))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Names of routing groups, loaded only when some key references one.
async fn group_names<'a>(
    state: &AppState,
    keys: impl IntoIterator<Item = &'a GatewayAuthApiKeyExportRecord>,
) -> BTreeMap<String, String> {
    let needed = keys
        .into_iter()
        .any(|key| routing_group_id(key.feature_settings.as_ref()).is_some());
    let Some(groups) = state.routing_groups().filter(|_| needed) else {
        return BTreeMap::new();
    };
    match groups.list_groups().await {
        Ok(groups) => groups.into_iter().map(|g| (g.id, g.name)).collect(),
        Err(error) => {
            tracing::warn!(?error, "API key routing group names unavailable");
            BTreeMap::new()
        }
    }
}

fn key_view(
    state: &AppState,
    key: &GatewayAuthApiKeyExportRecord,
    locked: bool,
    names: &BTreeMap<String, String>,
) -> Value {
    let group = routing_group_id(key.feature_settings.as_ref());
    json!({
        "id": key.api_key_id,
        "name": key.name,
        "key_display": key_display(state, key),
        "is_active": key.is_active,
        "is_locked": locked,
        "allowed_providers": key.allowed_providers,
        "ip_rules": key.ip_rules,
        "force_capabilities": key.force_capabilities,
        "feature_settings": key.feature_settings,
        "rate_limit": key.rate_limit,
        "daily_usage_limit_usd": key.daily_usage_limit_usd,
        "concurrent_limit": key.concurrent_limit,
        "total_requests": key.total_requests,
        "total_cost_usd": key.total_cost_usd,
        "last_used_at": unix_iso(key.last_used_at_unix_secs),
        "expires_at": unix_iso(key.expires_at_unix_secs),
        "created_at": unix_iso(key.created_at_unix_secs),
        "routing_group_id": group,
        "routing_group_name": group.and_then(|id| names.get(id)),
    })
}

async fn own_keys(
    state: &AppState,
    user_id: &str,
) -> UserResult<Vec<GatewayAuthApiKeyExportRecord>> {
    let mut keys = state
        .data
        .list_auth_api_key_export_records_by_user_ids(&[user_id.to_string()])
        .await?;
    keys.retain(|key| !key.is_standalone);
    keys.sort_by(|a, b| a.api_key_id.cmp(&b.api_key_id));
    Ok(keys)
}

async fn locked(
    state: &AppState,
    ids: &[String],
) -> UserResult<std::collections::BTreeSet<String>> {
    let snapshots = state.data.list_auth_api_key_snapshots_by_ids(ids).await?;
    Ok(snapshots
        .into_iter()
        .filter(|s| s.api_key_is_locked)
        .map(|s| s.api_key_id)
        .collect())
}

async fn list_keys(
    State(state): State<AppState>,
    session: Session,
) -> UserResult<Json<Vec<Value>>> {
    let keys = own_keys(&state, &session.user.id).await?;
    let ids: Vec<String> = keys.iter().map(|k| k.api_key_id.clone()).collect();
    let locked = locked(&state, &ids).await?;
    let names = group_names(&state, &keys).await;
    Ok(Json(
        keys.iter()
            .map(|k| key_view(&state, k, locked.contains(&k.api_key_id), &names))
            .collect(),
    ))
}

#[derive(Deserialize)]
struct DetailQuery {
    #[serde(default, deserialize_with = "de::flag")]
    include_key: Option<bool>,
}

async fn key_detail(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    Query(query): Query<DetailQuery>,
) -> UserResult<Json<Value>> {
    let keys = own_keys(&state, &session.user.id).await?;
    let key = keys
        .into_iter()
        .find(|k| k.api_key_id == id)
        .ok_or_else(|| not_found(KEY_NOT_FOUND))?;
    if query.include_key == Some(true) {
        return Ok(Json(json!({ "key": reveal(&state, &key).await? })));
    }
    let locked = locked(&state, std::slice::from_ref(&id)).await?;
    let names = group_names(&state, [&key]).await;
    Ok(Json(key_view(&state, &key, locked.contains(&id), &names)))
}

/// The caller's own, unlocked, non-standalone key.
async fn mutable_key(
    state: &AppState,
    user_id: &str,
    id: &str,
) -> UserResult<crate::data::auth::GatewayAuthApiKeySnapshot> {
    let now = chrono::Utc::now().timestamp().max(0).unsigned_abs();
    let snapshot = state
        .data
        .read_auth_api_key_snapshot(user_id, id, now)
        .await?;
    let snapshot = snapshot
        .filter(|s| !s.api_key_is_standalone)
        .ok_or_else(|| not_found(KEY_NOT_FOUND))?;
    if snapshot.api_key_is_locked {
        return Err(UserError(ApiError::forbidden(
            "该密钥已被管理员锁定，无法修改",
        )));
    }
    Ok(snapshot)
}

fn changed_concurrently() -> UserError {
    UserError(ApiError::Detail(
        StatusCode::CONFLICT,
        "API密钥已锁定或状态已发生变化，请刷新后重试".into(),
    ))
}

fn key_name(name: &str) -> UserResult<String> {
    match name.trim() {
        "" => Err(bad("API密钥名称不能为空")),
        name => Ok(name.chars().take(100).collect()),
    }
}

/// Validates a requested routing group: `Some(None)` clears it. A group that
/// became hidden stays valid for the key that already uses it.
async fn routing_group(
    state: &AppState,
    current: Option<&Value>,
    requested: Option<Option<String>>,
) -> UserResult<Option<Option<String>>> {
    let Some(Some(requested)) = requested else {
        return Ok(requested);
    };
    let id = requested.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(bad(
            "routing_group_id 必须是有效的策略分组 ID；跟随默认请传 null",
        ));
    }
    if routing_group_id(current) == Some(id) {
        return Ok(Some(Some(id.to_string())));
    }
    let Some(groups) = state.routing_groups() else {
        return Err(UserError(ApiError::unavailable("策略分组目录暂不可用")));
    };
    let group = groups.find_group(Lookup::Id(id.to_owned())).await?;
    match group.is_some_and(|g| g.enabled && routing_group_is_user_visible(&g)) {
        true => Ok(Some(Some(id.to_string()))),
        false => Err(bad("所选策略分组不存在或当前不可选")),
    }
}

/// Feature settings without the routing-group keys (those are set separately).
fn plain_features(value: Option<Value>) -> UserResult<Option<Value>> {
    let Some(Value::Object(mut settings)) = normalize_feature_settings(value).map_err(bad)? else {
        return Ok(None);
    };
    settings.remove(ROUTING_GROUP_ID);
    settings.remove("routing_group_name");
    Ok((!settings.is_empty()).then_some(Value::Object(settings)))
}

#[derive(Deserialize)]
struct CreateKeyBody {
    name: String,
    rate_limit: Option<i32>,
    daily_usage_limit_usd: Option<f64>,
    concurrent_limit: Option<i32>,
    feature_settings: Option<Value>,
    routing_group_id: Option<String>,
    #[serde(alias = "allowed_ips")]
    ip_rules: Option<Vec<String>>,
}

impl JsonBody for CreateKeyBody {
    const INVALID: &'static str = INVALID;
}

async fn create_key(
    State(state): State<AppState>,
    session: Session,
    Json(body): Json<CreateKeyBody>,
) -> UserResult<Json<Value>> {
    let user_id = &session.user.id;
    let name = key_name(&body.name)?;
    let rate_limit = body.rate_limit.unwrap_or(0);
    check_limits(Some(rate_limit), body.daily_usage_limit_usd)?;
    let concurrent_limit =
        normalize_optional_api_key_concurrent_limit(body.concurrent_limit).map_err(bad)?;
    let group = routing_group(&state, None, Some(body.routing_group_id))
        .await?
        .flatten();
    let mut features = plain_features(body.feature_settings)?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    if let Some(group) = group {
        features.insert(ROUTING_GROUP_ID.to_string(), Value::String(group));
    }
    let ip_rules = normalize_ip_rules(body.ip_rules).map_err(bad)?;
    state.db()?;
    let key = new_key(&state, user_id, false)?;
    let created = state
        .create_user_api_key(
            CreateUserApiKeyRecord {
                user_id: user_id.clone(),
                api_key_id: key.id,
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
                feature_settings: (!features.is_empty()).then_some(Value::Object(features)),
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
        .ok_or_else(|| UserError(ApiError::unavailable("用户 API 密钥写入暂不可用")))?;
    let names = group_names(&state, [&created]).await;
    let mut view = key_view(&state, &created, false, &names);
    if let Some(view) = view.as_object_mut() {
        for field in ["allowed_providers", "force_capabilities", "expires_at"] {
            view.remove(field);
        }
        view.insert("key".into(), json!(key.plaintext));
        view.insert("message".into(), json!("API密钥创建成功"));
    }
    Ok(Json(view))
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
    #[serde(default, deserialize_with = "de::present")]
    routing_group_id: Option<Option<String>>,
    #[serde(default, alias = "allowed_ips", deserialize_with = "de::present")]
    ip_rules: Option<Option<Vec<String>>>,
}

impl JsonBody for UpdateKeyBody {
    const INVALID: &'static str = INVALID;
}

async fn update_key(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    Json(body): Json<UpdateKeyBody>,
) -> UserResult<Json<Value>> {
    let user_id = &session.user.id;
    let snapshot = mutable_key(&state, user_id, &id).await?;
    let name = body.name.as_deref().map(key_name).transpose()?;
    check_limits(body.rate_limit, body.daily_usage_limit_usd.flatten())?;
    let concurrent_limit =
        normalize_optional_api_key_concurrent_limit(body.concurrent_limit).map_err(bad)?;
    let current = match &body.routing_group_id {
        Some(Some(_)) => {
            state
                .read_auth_api_key_feature_settings(user_id, &id, false)
                .await?
        }
        _ => None,
    };
    let group = routing_group(&state, current.as_ref(), body.routing_group_id).await?;
    let feature_settings = body.feature_settings.map(plain_features).transpose()?;
    let ip_rules = body
        .ip_rules
        .map(normalize_ip_rules)
        .transpose()
        .map_err(bad)?;
    let updated = state
        .update_user_api_key_basic_if_unlocked(
            UpdateUserApiKeyBasicRecord {
                user_id: user_id.clone(),
                api_key_id: id.clone(),
                key_encrypted: None,
                key_encrypted_present: false,
                name_present: name.is_some(),
                name,
                rate_limit_present: body.rate_limit.is_some(),
                rate_limit: body.rate_limit,
                concurrent_limit_present: concurrent_limit.is_some(),
                concurrent_limit,
                feature_settings,
                routing_group_selection: Some(UpdateApiKeyRoutingGroupSelection {
                    group_id: group,
                }),
                ip_rules,
            },
            body.daily_usage_limit_usd,
        )
        .await?
        .ok_or_else(changed_concurrently)?;
    let names = group_names(&state, [&updated]).await;
    let mut view = key_view(&state, &updated, snapshot.api_key_is_locked, &names);
    if let Some(view) = view.as_object_mut() {
        for field in ["total_requests", "total_cost_usd"] {
            view.remove(field);
        }
    }
    view["message"] = json!("API密钥已更新");
    Ok(Json(view))
}

#[derive(Deserialize)]
struct ToggleBody {
    is_active: Option<bool>,
}

async fn toggle_key(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> UserResult<Json<Value>> {
    let snapshot = mutable_key(&state, &session.user.id, &id).await?;
    let requested = match body.is_empty() {
        true => None,
        false => {
            serde_json::from_slice::<ToggleBody>(&body)
                .map_err(|_| bad(INVALID))?
                .is_active
        }
    };
    let active = requested.unwrap_or(!snapshot.api_key_is_active);
    let updated = state
        .set_user_api_key_active_if_unlocked(&session.user.id, &id, active)
        .await?
        .ok_or_else(changed_concurrently)?;
    let verb = if updated.is_active {
        "启用"
    } else {
        "禁用"
    };
    Ok(Json(json!({
        "id": updated.api_key_id,
        "is_active": updated.is_active,
        "message": format!("API密钥已{verb}"),
    })))
}

async fn delete_key(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
) -> UserResult<Json<Value>> {
    mutable_key(&state, &session.user.id, &id).await?;
    match state
        .delete_user_api_key_if_unlocked(&session.user.id, &id)
        .await?
    {
        true => Ok(Json(json!({ "message": "API密钥已删除" }))),
        false => Err(changed_concurrently()),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ProviderRef {
    Id(String),
    Config { provider_id: String },
}

#[derive(Deserialize)]
struct ProvidersBody {
    allowed_providers: Option<Vec<ProviderRef>>,
    providers: Option<Vec<String>>,
}

impl JsonBody for ProvidersBody {
    const INVALID: &'static str = INVALID;
}

async fn update_key_providers(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    Json(body): Json<ProvidersBody>,
) -> UserResult<Json<Value>> {
    mutable_key(&state, &session.user.id, &id).await?;
    let requested = match (body.allowed_providers, body.providers) {
        (Some(refs), _) => Some(
            refs.into_iter()
                .map(|r| match r {
                    ProviderRef::Id(id) | ProviderRef::Config { provider_id: id } => id,
                })
                .collect(),
        ),
        (None, providers) => providers,
    };
    let requested = super::admin::users::normalize_admin_user_string_list(requested, "提供商ID")
        .map_err(|_| bad("提供商ID不能为空"))?;
    let providers = match requested {
        Some(requested) => Some(resolve_providers(&state, requested).await?),
        None => None,
    };
    let updated = state
        .set_user_api_key_allowed_providers_if_unlocked(&session.user.id, &id, providers)
        .await?
        .ok_or_else(changed_concurrently)?;
    Ok(Json(json!({
        "message": "API密钥可用提供商已更新",
        "allowed_providers": updated.allowed_providers,
    })))
}

/// Maps active provider ids or names (any case) to provider ids.
async fn resolve_providers(state: &AppState, requested: Vec<String>) -> UserResult<Vec<String>> {
    let providers = state.data.list_provider_catalog_providers(true).await?;
    let mut by_key = BTreeMap::new();
    for provider in providers {
        by_key.insert(provider.id.to_ascii_lowercase(), provider.id.clone());
        by_key.insert(provider.name.to_ascii_lowercase(), provider.id);
    }
    let mut resolved: Vec<String> = Vec::new();
    let mut invalid = Vec::new();
    for value in requested {
        match by_key.get(&value.to_ascii_lowercase()) {
            Some(id) if !resolved.contains(id) => resolved.push(id.clone()),
            Some(_) => {}
            None => invalid.push(value),
        }
    }
    match invalid.is_empty() {
        true => Ok(resolved),
        false => Err(bad(format!("无效的提供商ID: {}", invalid.join(", ")))),
    }
}

#[derive(Deserialize)]
struct CapabilitiesBody {
    force_capabilities: Option<Value>,
    capabilities: Option<Vec<String>>,
}

impl JsonBody for CapabilitiesBody {
    const INVALID: &'static str = INVALID;
}

async fn update_key_capabilities(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<String>,
    Json(body): Json<CapabilitiesBody>,
) -> UserResult<Json<Value>> {
    mutable_key(&state, &session.user.id, &id).await?;
    let capabilities = match body.capabilities {
        Some(names) => {
            let mut map = Map::new();
            for name in names {
                match name.trim() {
                    "" => return Err(bad("能力名称不能为空")),
                    name => map.insert(name.to_string(), Value::Bool(true)),
                };
            }
            Some(Value::Object(map))
        }
        None => body.force_capabilities.filter(|v| !v.is_null()),
    };
    if let Some(capabilities) = &capabilities {
        let map = capabilities
            .as_object()
            .ok_or_else(|| bad("force_capabilities 必须是对象类型"))?;
        check_capabilities(map).map_err(bad)?;
    }
    let updated = state
        .set_user_api_key_force_capabilities_if_unlocked(&session.user.id, &id, capabilities)
        .await?
        .ok_or_else(changed_concurrently)?;
    Ok(Json(json!({
        "message": "API密钥能力配置已更新",
        "force_capabilities": updated.force_capabilities,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_capabilities_must_be_known_configurable_booleans() {
        let configurable = PUBLIC_CAPABILITY_DEFINITIONS
            .iter()
            .find(|c| c.config_mode == "user_configurable")
            .map(|c| c.name);
        let Some(name) = configurable else { return };
        for (value, ok) in [
            (json!({ name: true }), true),
            (json!({ name: "yes" }), false),
            (json!({ "no_such_capability": true }), false),
        ] {
            let map = value.as_object().cloned().unwrap_or_default();
            assert_eq!(check_capabilities(&map).is_ok(), ok, "{value}");
        }
    }

    #[test]
    fn routing_group_keys_are_stripped_from_feature_settings() {
        let plain = plain_features(Some(json!({ "routing_group_id": "g", "x": 1 })));
        assert_eq!(plain.ok().flatten(), Some(json!({ "x": 1 })));
        let only_group = plain_features(Some(json!({ "routing_group_id": "g" })));
        assert_eq!(only_group.ok().flatten(), None);
    }
}
