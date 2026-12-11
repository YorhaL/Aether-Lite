//! Management tokens: scoped bearer credentials for automation.
//!
//! Admins manage every token under `/api/admin/management-tokens` (only from
//! an interactive session, never with a token); users manage their own under
//! `/api/me/management-tokens`, where writes require a full admin role.
//! Plaintext secrets appear once, in no-store responses.

use aether_db::management_tokens::{
    ManagementToken, ManagementTokenFields, ManagementTokenSecret, ManagementTokenUser,
};
use axum::body::Bytes;
use axum::extract::{FromRequestParts, State};
use axum::handler::Handler;
use axum::http::{header, request::Parts, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::admin::{AdminContext, AdminRouteSpec, AdminRoutes};
use super::http::{de, ApiError, ApiResult, Json, Path, Query};
use super::public::{LocalUser, PublicRouteSpec, PublicRoutes};
use crate::control::{
    management_token_permission_catalog_payload, management_token_permission_mode_and_summary,
    normalize_assignable_management_token_permissions,
};
use crate::handlers::shared::{generate_gateway_secret_plaintext, parse_json_ip_rules};
use crate::AppState;

const NOT_FOUND: &str = "Management Token 不存在";
const INVALID: &str = "输入验证失败";
const USER_INTERNAL: &str = "服务暂不可用，请稍后重试";
const DEFAULT_MAX_PER_USER: i64 = 20;

const fn admin(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("management_tokens_manage", kind, "admin:management_tokens")
}
const fn me(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("users_me", kind, "user:self")
}

pub(crate) fn admin_routes(routes: AdminRoutes) -> AdminRoutes {
    const ROOT: &str = "/api/admin/management-tokens/";
    const TOKEN: &str = "/api/admin/management-tokens/{token_id}/";
    routes
        .get(
            "/api/admin/management-tokens/permissions/catalog/",
            admin("permissions_catalog"),
            |_: SessionAdmin| async { Json(management_token_permission_catalog_payload()) },
        )
        .get(ROOT, admin("list_tokens"), admin_list)
        .post(ROOT, admin("create_token"), admin_create)
        .get(TOKEN, admin("get_token"), admin_get)
        .put(TOKEN, admin("update_token"), admin_update)
        .delete(TOKEN, admin("delete_token"), admin_delete)
        .post(
            "/api/admin/management-tokens/{token_id}/regenerate",
            admin("regenerate_token"),
            admin_regenerate,
        )
        .patch(
            "/api/admin/management-tokens/{token_id}/status",
            admin("toggle_status"),
            admin_toggle,
        )
}

pub(crate) fn user_routes(routes: PublicRoutes) -> PublicRoutes {
    use MethodFilter as M;
    const ROOT: &str = "/api/me/management-tokens/";
    const TOKEN: &str = "/api/me/management-tokens/{token_id}/";
    routes
        .handle(
            M::GET,
            ROOT,
            me("management_tokens_list"),
            no_store(user_list),
        )
        .handle(
            M::POST,
            ROOT,
            me("management_tokens_create"),
            no_store(user_create),
        )
        .handle(
            M::GET,
            TOKEN,
            me("management_token_detail"),
            no_store(user_get),
        )
        .handle(
            M::PUT,
            TOKEN,
            me("management_token_update"),
            no_store(user_update),
        )
        .handle(
            M::DELETE,
            TOKEN,
            me("management_token_delete"),
            no_store(user_delete),
        )
        .handle(
            M::POST,
            "/api/me/management-tokens/{token_id}/regenerate",
            me("management_token_regenerate"),
            no_store(user_regenerate),
        )
        .handle(
            M::PATCH,
            "/api/me/management-tokens/{token_id}/status",
            me("management_token_toggle"),
            no_store(user_toggle),
        )
}

// ---- shared ----------------------------------------------------------------

/// Response view; `user` is shown to admins only.
#[derive(Serialize)]
struct TokenView<'a> {
    #[serde(flatten)]
    token: &'a ManagementToken,
    token_display: String,
    permission_mode: &'static str,
    permission_summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<&'a ManagementTokenUser>,
}

fn view(token: &ManagementToken, with_user: bool) -> TokenView<'_> {
    let (permission_mode, permission_summary) =
        management_token_permission_mode_and_summary(token.permissions.as_ref());
    TokenView {
        token,
        token_display: token.token_display(),
        permission_mode,
        permission_summary,
        user: with_user.then_some(&token.user),
    }
}

fn toggled(token: &ManagementToken, with_user: bool) -> Json<Value> {
    let state = if token.is_active { "启用" } else { "禁用" };
    Json(json!({ "message": format!("Token 已{state}"), "data": view(token, with_user) }))
}

/// A new plaintext secret and what is stored of it.
fn new_secret() -> (String, ManagementTokenSecret) {
    let plaintext = generate_gateway_secret_plaintext("ae", "-");
    let secret = ManagementTokenSecret {
        hash: format!("{:x}", Sha256::digest(plaintext.as_bytes())),
        prefix: (!plaintext.is_empty()).then(|| plaintext.chars().take(10).collect()),
    };
    (plaintext, secret)
}

fn secret_response(
    status: StatusCode,
    message: &str,
    plaintext: String,
    data: TokenView,
) -> Response {
    let body = json!({ "message": message, "token": plaintext, "data": data });
    let mut response = (status, axum::Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Parses a create (`create = true`: `name` required) or update body. In
/// updates `null` (and `""` for description/expires_at) clears a field.
fn parse_fields(body: &[u8], create: bool) -> ApiResult<ManagementTokenFields> {
    let invalid = || ApiError::bad_request(INVALID);
    let payload: Map<String, Value> = serde_json::from_slice(body).map_err(|_| invalid())?;
    let bad_request = ApiError::bad_request;
    let mut fields = ManagementTokenFields::default();
    match payload.get("name") {
        Some(Value::String(name)) if (1..=100).contains(&name.chars().count()) => {
            fields.name = Some(name.clone())
        }
        None | Some(Value::Null) if !create => {}
        _ => return Err(invalid()),
    }
    match payload.get("description") {
        None => {}
        Some(Value::Null) => fields.description = (!create).then_some(None),
        Some(Value::String(text)) if text.chars().count() <= 500 => {
            fields.description = Some((create || !text.is_empty()).then(|| text.clone()))
        }
        Some(_) => return Err(invalid()),
    }
    let ip_rules = |value| parse_json_ip_rules(value).map_err(bad_request);
    fields.allowed_ips = match (payload.get("allowed_ips"), create) {
        (value, true) => Some(ip_rules(value)?),
        (None, false) => None,
        (Some(Value::Null), false) => Some(None),
        (Some(value), false) => ip_rules(Some(value))?.map(Some),
    };
    if create || payload.contains_key("permissions") {
        let permissions =
            normalize_assignable_management_token_permissions(payload.get("permissions"));
        fields.permissions = Some(permissions.map_err(bad_request)?);
    }
    fields.expires_at = match payload.get("expires_at") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(raw)) if raw.trim().is_empty() => Some(None),
        Some(value) => Some(Some(parse_expires_at(value)?)),
    };
    Ok(fields)
}

/// A future instant, RFC 3339 or naive (UTC) `YYYY-MM-DDTHH:MM[:SS[.f]]`, kept to the second.
fn parse_expires_at(value: &Value) -> ApiResult<DateTime<Utc>> {
    let Value::String(raw) = value else {
        return Err(ApiError::bad_request("expires_at 必须是字符串或 null"));
    };
    let raw = raw.trim();
    let parsed = DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .or_else(|_| {
            [
                "%Y-%m-%dT%H:%M:%S%.f",
                "%Y-%m-%dT%H:%M:%S",
                "%Y-%m-%dT%H:%M",
            ]
            .iter()
            .find_map(|format| NaiveDateTime::parse_from_str(raw, format).ok())
            .map(|value| value.and_utc())
            .ok_or(())
        })
        .ok()
        .and_then(|value| DateTime::from_timestamp(value.timestamp(), 0))
        .ok_or_else(|| ApiError::bad_request(format!("无效的时间格式: {raw}")))?;
    if parsed <= Utc::now() {
        return Err(ApiError::bad_request("过期时间必须在未来"));
    }
    Ok(parsed)
}

fn is_noop(fields: &ManagementTokenFields) -> bool {
    fields.name.is_none()
        && fields.description.is_none()
        && fields.allowed_ips.is_none()
        && fields.permissions.is_none()
        && fields.expires_at.is_none()
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default, deserialize_with = "de::lenient")]
    skip: Option<u64>,
    #[serde(default, deserialize_with = "de::lenient")]
    limit: Option<i64>,
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
    user_id: Option<String>,
}

impl ListQuery {
    /// `(skip, limit)`; an out-of-range limit falls back to 50.
    fn page(&self) -> (i64, i64) {
        let skip = self
            .skip
            .map_or(0, |skip| i64::try_from(skip).unwrap_or(i64::MAX));
        let limit = self.limit.filter(|limit| (1..=100).contains(limit));
        (skip, limit.unwrap_or(50))
    }
}

// ---- admin -------------------------------------------------------------------

/// An admin authenticated by an interactive session: tokens may not manage tokens.
struct SessionAdmin(AdminContext);

impl<S: Send + Sync> FromRequestParts<S> for SessionAdmin {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let admin = AdminContext::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        match admin
            .principal()
            .and_then(|p| p.management_token_id.as_deref())
        {
            Some(_) => Err(ApiError::forbidden(
                "不允许使用 Management Token 管理其他 Token，请使用管理员会话认证",
            )
            .into_response()),
            None => Ok(Self(admin)),
        }
    }
}

async fn find(state: &AppState, id: &str) -> ApiResult<ManagementToken> {
    let token = state.db()?.management_tokens().find(id).await?;
    token.ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

async fn admin_list(
    State(state): State<AppState>,
    _: SessionAdmin,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let (skip, limit) = query.page();
    let tokens = state.db()?.management_tokens();
    let (items, total) = tokens
        .list(query.user_id.as_deref(), query.is_active, limit, skip)
        .await?;
    let items: Vec<_> = items.iter().map(|token| view(token, true)).collect();
    Ok(Json(
        json!({ "items": items, "total": total, "skip": skip, "limit": limit }),
    ))
}

async fn admin_create(
    State(state): State<AppState>,
    SessionAdmin(admin): SessionAdmin,
    body: Bytes,
) -> ApiResult<Response> {
    let fields = parse_fields(&body, true)?;
    let user_id = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| crate::GatewayError::Internal("admin principal missing".into()))?;
    let (plaintext, secret) = new_secret();
    let tokens = state.db()?.management_tokens();
    let token = tokens
        .create(&user_id, &secret, &fields)
        .await
        .map_err(ApiError::from_write)?;
    Ok(secret_response(
        StatusCode::CREATED,
        "Management Token 创建成功",
        plaintext,
        view(&token, true),
    ))
}

async fn admin_get(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let token = find(&state, &id).await?;
    Ok(Json(view(&token, true)).into_response())
}

async fn admin_update(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    find(&state, &id).await?;
    let fields = parse_fields(&body, false)?;
    let tokens = state.db()?.management_tokens();
    let updated = tokens
        .update(&id, None, &fields)
        .await
        .map_err(ApiError::from_write)?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(Json(
        json!({ "message": "更新成功", "data": view(&updated, true) }),
    ))
}

async fn admin_delete(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    match state.db()?.management_tokens().delete(&id, None).await? {
        true => Ok(Json(json!({ "message": "删除成功" }))),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
}

async fn admin_toggle(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let token = find(&state, &id).await?;
    let tokens = state.db()?.management_tokens();
    let updated = tokens.set_active(&id, None, !token.is_active).await?;
    let updated = updated.ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(toggled(&updated, true))
}

async fn admin_regenerate(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (plaintext, secret) = new_secret();
    let tokens = state.db()?.management_tokens();
    let token = tokens.regenerate(&id, None, &secret).await?;
    let token = token.ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(secret_response(
        StatusCode::OK,
        "Token 已重新生成",
        plaintext,
        view(&token, true),
    ))
}

// ---- self-service ------------------------------------------------------------

/// Every self-service token response, errors included, is `no-store`.
fn no_store<H: Handler<T, AppState>, T: 'static>(handler: H) -> impl Handler<T, AppState> {
    async fn mark(mut response: Response) -> Response {
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        response
    }
    handler.layer(axum::middleware::map_response(mark))
}

fn require_writer(user: &LocalUser, action: &str) -> ApiResult<()> {
    match crate::roles::can_write_admin_console(&user.0.role) {
        true => Ok(()),
        false => Err(ApiError::forbidden(format!(
            "仅管理员可以{action} Management Token"
        ))),
    }
}

/// The caller's own token; other users' tokens are reported as missing.
async fn find_own(state: &AppState, user: &LocalUser, id: &str) -> ApiResult<ManagementToken> {
    let token = state.db()?.management_tokens().find(id).await;
    token
        .map_err(ApiError::masked(USER_INTERNAL))?
        .filter(|token| token.user_id == user.0.id)
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

/// Rejected input stays a 400; anything else is masked.
fn user_write_error(error: aether_db::DataLayerError) -> ApiError {
    match error {
        aether_db::DataLayerError::InvalidInput(detail) => ApiError::bad_request(detail),
        other => ApiError::masked(USER_INTERNAL)(other),
    }
}

fn max_per_user() -> i64 {
    std::env::var("MANAGEMENT_TOKEN_MAX_PER_USER")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_MAX_PER_USER)
}

async fn user_list(
    State(state): State<AppState>,
    user: LocalUser,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let (skip, limit) = query.page();
    let tokens = state.db()?.management_tokens();
    let (items, total) = tokens
        .list(Some(&user.0.id), query.is_active, limit, skip)
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?;
    let items: Vec<_> = items.iter().map(|token| view(token, false)).collect();
    Ok(Json(json!({
        "items": items,
        "total": total,
        "skip": skip,
        "limit": limit,
        "quota": { "used": total, "max": max_per_user() },
    })))
}

async fn user_create(
    State(state): State<AppState>,
    user: LocalUser,
    body: Bytes,
) -> ApiResult<Response> {
    require_writer(&user, "创建")?;
    let fields = parse_fields(&body, true)?;
    let tokens = state.db()?.management_tokens();
    let (_, owned) = tokens
        .list(Some(&user.0.id), None, 1, 0)
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?;
    let max = max_per_user();
    if owned >= max {
        return Err(ApiError::bad_request(format!(
            "已达到 Token 数量上限（{max}）"
        )));
    }
    let (plaintext, secret) = new_secret();
    // A duplicate name violates `uq_management_tokens_user_name` (400).
    let token = tokens
        .create(&user.0.id, &secret, &fields)
        .await
        .map_err(user_write_error)?;
    Ok(secret_response(
        StatusCode::CREATED,
        "Management Token 创建成功",
        plaintext,
        view(&token, false),
    ))
}

async fn user_get(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let token = find_own(&state, &user, &id).await?;
    Ok(Json(view(&token, false)).into_response())
}

async fn user_update(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    require_writer(&user, "管理")?;
    let existing = find_own(&state, &user, &id).await?;
    let fields = parse_fields(&body, false)?;
    let updated = match is_noop(&fields) {
        true => existing,
        false => state
            .db()?
            .management_tokens()
            .update(&id, Some(&user.0.id), &fields)
            .await
            .map_err(user_write_error)?
            .ok_or_else(|| ApiError::not_found(NOT_FOUND))?,
    };
    Ok(Json(
        json!({ "message": "更新成功", "data": view(&updated, false) }),
    ))
}

async fn user_delete(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_writer(&user, "管理")?;
    let tokens = state.db()?.management_tokens();
    let deleted = tokens
        .delete(&id, Some(&user.0.id))
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?;
    match deleted {
        true => Ok(Json(json!({ "message": "删除成功" }))),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
}

async fn user_toggle(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_writer(&user, "管理")?;
    let token = find_own(&state, &user, &id).await?;
    let tokens = state.db()?.management_tokens();
    let updated = tokens
        .set_active(&id, Some(&user.0.id), !token.is_active)
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(toggled(&updated, false))
}

async fn user_regenerate(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    require_writer(&user, "管理")?;
    let (plaintext, secret) = new_secret();
    let tokens = state.db()?.management_tokens();
    let token = tokens
        .regenerate(&id, Some(&user.0.id), &secret)
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(secret_response(
        StatusCode::OK,
        "Token 已重新生成",
        plaintext,
        view(&token, false),
    ))
}
