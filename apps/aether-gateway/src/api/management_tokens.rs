//! Management tokens: scoped bearer credentials for automation.
//!
//! Admins manage every token under `/api/admin/management-tokens` (only from
//! an interactive session, never with a token); users manage their own under
//! `/api/me/management-tokens`, where writes require a full admin role.
//! Plaintext secrets appear once, in no-store responses.

use aether_db::management_tokens::{
    ManagementToken, ManagementTokenFields, ManagementTokenSecret, ManagementTokenUser,
};
use axum::extract::{FromRequestParts, State};
use axum::handler::Handler;
use axum::http::{header, request::Parts, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use super::admin::{AdminContext, AdminRouteSpec, AdminRoutes};
use super::http::{de, ApiError, ApiResult, Json, JsonBody, Paging, Path, Query};
use super::public::{LocalUser, PublicRouteSpec, PublicRoutes};
use crate::control::{
    management_token_permission_catalog, management_token_permission_mode,
    normalize_assignable_management_token_permissions, ManagementTokenPermissionCatalog,
    ManagementTokenPermissionMode,
};
use crate::handlers::shared::{generate_gateway_secret_plaintext, parse_json_ip_rules};
use crate::AppState;

const NOT_FOUND: &str = "Management Token 不存在";
const USER_INTERNAL: &str = "服务暂不可用，请稍后重试";
const DEFAULT_MAX_PER_USER: i64 = 20;

const fn admin(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("management_tokens_manage", kind, "admin:management_tokens")
}
const fn me(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("users_me", kind, "user:self")
}

/// Contract types exported to `frontend/src/api/types`.
pub(crate) const API_TYPES: &[super::types::Export] = &[
    ManagementTokenPage::export_all,
    IssuedManagementToken::export_all,
    ManagementTokenInput::export_all,
    ManagementTokenPermissionCatalog::export_all,
];

pub(crate) fn admin_routes(routes: AdminRoutes) -> AdminRoutes {
    const ROOT: &str = "/api/admin/management-tokens";
    const TOKEN: &str = "/api/admin/management-tokens/{token_id}";
    routes
        .get(
            "/api/admin/management-tokens/permissions",
            admin("permissions_catalog"),
            |_: SessionAdmin| async { Json(management_token_permission_catalog()) },
        )
        .get(ROOT, admin("list_tokens"), admin_list)
        .post(ROOT, admin("create_token"), admin_create)
        .get(TOKEN, admin("get_token"), admin_get)
        .patch(TOKEN, admin("update_token"), admin_update)
        .delete(TOKEN, admin("delete_token"), admin_delete)
        .post(
            "/api/admin/management-tokens/{token_id}/regenerate",
            admin("regenerate_token"),
            admin_regenerate,
        )
}

pub(crate) fn user_routes(routes: PublicRoutes) -> PublicRoutes {
    use MethodFilter as M;
    const ROOT: &str = "/api/me/management-tokens";
    const TOKEN: &str = "/api/me/management-tokens/{token_id}";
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
            M::PATCH,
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
}

// ---- shared ----------------------------------------------------------------

/// A token as the console shows it; `user` (the owner) is filled for admins only.
#[derive(Serialize, TS)]
struct ManagementTokenView {
    #[serde(flatten)]
    token: ManagementToken,
    token_display: String,
    permission_mode: ManagementTokenPermissionMode,
    user: Option<ManagementTokenUser>,
}

fn view(token: ManagementToken, with_user: bool) -> ManagementTokenView {
    ManagementTokenView {
        token_display: token.token_display(),
        permission_mode: management_token_permission_mode(token.permissions.as_ref()),
        user: with_user.then(|| token.user.clone()),
        token,
    }
}

#[derive(Serialize, TS)]
struct TokenQuota {
    used: i64,
    max: i64,
}

/// `quota` is the caller's own limit, on `/api/me` only.
#[derive(Serialize, TS)]
struct ManagementTokenPage {
    items: Vec<ManagementTokenView>,
    total: i64,
    quota: Option<TokenQuota>,
}

/// A created or regenerated token: `secret` is the plaintext, shown only here.
#[derive(Serialize, TS)]
struct IssuedManagementToken {
    secret: String,
    token: ManagementTokenView,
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

fn issued(status: StatusCode, secret: String, token: ManagementTokenView) -> Response {
    let mut response = (status, Json(IssuedManagementToken { secret, token })).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Create (`name` required; omitted `permissions` grant every assignable
/// permission) or partial update. In updates an absent field stays unchanged,
/// and `null` or `""` clears `description`, `allowed_ips` and `expires_at`.
/// `is_active` applies to updates only.
#[derive(Deserialize, TS)]
struct ManagementTokenInput {
    #[ts(optional)]
    name: Option<String>,
    #[serde(default, deserialize_with = "de::present")]
    #[ts(optional, type = "string | null")]
    description: Option<Option<String>>,
    #[serde(default, deserialize_with = "de::present")]
    #[ts(optional, type = "Array<string> | null")]
    allowed_ips: Option<Option<Vec<String>>>,
    #[ts(optional)]
    permissions: Option<Vec<String>>,
    #[serde(default, deserialize_with = "de::present")]
    #[ts(optional, type = "string | null")]
    expires_at: Option<Option<String>>,
    #[ts(optional)]
    is_active: Option<bool>,
}

impl JsonBody for ManagementTokenInput {
    const INVALID: &'static str = "输入验证失败";
}

impl ManagementTokenInput {
    fn fields(&self, create: bool) -> ApiResult<ManagementTokenFields> {
        let invalid = || ApiError::bad_request(Self::INVALID);
        let bad_request = ApiError::bad_request;
        let cleared = |value: &Option<String>| value.clone().filter(|text| !text.is_empty());
        if let Some(name) = &self.name {
            if !(1..=100).contains(&name.chars().count()) {
                return Err(invalid());
            }
        } else if create {
            return Err(invalid());
        }
        if let Some(Some(text)) = &self.description {
            if text.chars().count() > 500 {
                return Err(invalid());
            }
        }
        let allowed_ips = match &self.allowed_ips {
            Some(Some(rules)) => {
                Some(parse_json_ip_rules(Some(&json!(rules))).map_err(bad_request)?)
            }
            Some(None) => Some(None),
            None => create.then_some(None),
        };
        let permissions = match (&self.permissions, create) {
            (None, false) => None,
            (permissions, _) => Some(
                normalize_assignable_management_token_permissions(
                    permissions.as_ref().map(|keys| json!(keys)).as_ref(),
                )
                .map_err(bad_request)?,
            ),
        };
        let expires_at = match &self.expires_at {
            None => None,
            Some(raw) => Some(cleared(raw).map(|raw| parse_expires_at(&raw)).transpose()?),
        };
        Ok(ManagementTokenFields {
            name: self.name.clone(),
            description: self.description.as_ref().map(cleared),
            allowed_ips,
            permissions,
            expires_at,
        })
    }
}

/// A future instant, RFC 3339 or naive (UTC) `YYYY-MM-DDTHH:MM[:SS[.f]]`, kept to the second.
fn parse_expires_at(raw: &str) -> ApiResult<DateTime<Utc>> {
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
    #[serde(flatten)]
    paging: Paging,
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
    user_id: Option<String>,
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

/// Applies a partial update to `existing`, scoped to `owner` when given.
async fn update_token(
    state: &AppState,
    existing: ManagementToken,
    owner: Option<&str>,
    input: &ManagementTokenInput,
    write_error: fn(aether_db::DataLayerError) -> ApiError,
) -> ApiResult<ManagementToken> {
    let fields = input.fields(false)?;
    let tokens = state.db()?.management_tokens();
    let mut token = match is_noop(&fields) {
        true => existing,
        false => tokens
            .update(&existing.id, owner, &fields)
            .await
            .map_err(write_error)?
            .ok_or_else(|| ApiError::not_found(NOT_FOUND))?,
    };
    if let Some(active) = input.is_active.filter(|active| *active != token.is_active) {
        token = tokens
            .set_active(&token.id, owner, active)
            .await
            .map_err(write_error)?
            .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    }
    Ok(token)
}

async fn admin_list(
    State(state): State<AppState>,
    _: SessionAdmin,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<ManagementTokenPage>> {
    let (items, total) = state
        .db()?
        .management_tokens()
        .list(
            query.user_id.as_deref(),
            query.is_active,
            query.paging.limit,
            query.paging.offset,
        )
        .await?;
    Ok(Json(ManagementTokenPage {
        items: items.into_iter().map(|token| view(token, true)).collect(),
        total,
        quota: None,
    }))
}

async fn admin_create(
    State(state): State<AppState>,
    SessionAdmin(admin): SessionAdmin,
    Json(input): Json<ManagementTokenInput>,
) -> ApiResult<Response> {
    let fields = input.fields(true)?;
    let user_id = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| crate::GatewayError::Internal("admin principal missing".into()))?;
    let (plaintext, secret) = new_secret();
    let token = state
        .db()?
        .management_tokens()
        .create(&user_id, &secret, &fields)
        .await
        .map_err(ApiError::from_write)?;
    Ok(issued(StatusCode::CREATED, plaintext, view(token, true)))
}

async fn admin_get(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<Json<ManagementTokenView>> {
    Ok(Json(view(find(&state, &id).await?, true)))
}

async fn admin_update(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
    Json(input): Json<ManagementTokenInput>,
) -> ApiResult<Json<ManagementTokenView>> {
    let existing = find(&state, &id).await?;
    let token = update_token(&state, existing, None, &input, ApiError::from_write).await?;
    Ok(Json(view(token, true)))
}

async fn admin_delete(
    State(state): State<AppState>,
    _: SessionAdmin,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    match state.db()?.management_tokens().delete(&id, None).await? {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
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
    Ok(issued(StatusCode::OK, plaintext, view(token, true)))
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
) -> ApiResult<Json<ManagementTokenPage>> {
    let (items, total) = state
        .db()?
        .management_tokens()
        .list(
            Some(&user.0.id),
            query.is_active,
            query.paging.limit,
            query.paging.offset,
        )
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?;
    Ok(Json(ManagementTokenPage {
        items: items.into_iter().map(|token| view(token, false)).collect(),
        total,
        quota: Some(TokenQuota {
            used: total,
            max: max_per_user(),
        }),
    }))
}

async fn user_create(
    State(state): State<AppState>,
    user: LocalUser,
    Json(input): Json<ManagementTokenInput>,
) -> ApiResult<Response> {
    require_writer(&user, "创建")?;
    let fields = input.fields(true)?;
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
    Ok(issued(StatusCode::CREATED, plaintext, view(token, false)))
}

async fn user_get(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Json<ManagementTokenView>> {
    Ok(Json(view(find_own(&state, &user, &id).await?, false)))
}

async fn user_update(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
    Json(input): Json<ManagementTokenInput>,
) -> ApiResult<Json<ManagementTokenView>> {
    require_writer(&user, "管理")?;
    let existing = find_own(&state, &user, &id).await?;
    let owner = Some(user.0.id.as_str());
    let token = update_token(&state, existing, owner, &input, user_write_error).await?;
    Ok(Json(view(token, false)))
}

async fn user_delete(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_writer(&user, "管理")?;
    let deleted = state
        .db()?
        .management_tokens()
        .delete(&id, Some(&user.0.id))
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?;
    match deleted {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
}

async fn user_regenerate(
    State(state): State<AppState>,
    user: LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    require_writer(&user, "管理")?;
    let (plaintext, secret) = new_secret();
    let token = state
        .db()?
        .management_tokens()
        .regenerate(&id, Some(&user.0.id), &secret)
        .await
        .map_err(ApiError::masked(USER_INTERNAL))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(issued(StatusCode::OK, plaintext, view(token, false)))
}
