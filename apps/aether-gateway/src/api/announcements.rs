//! Announcements: admin management (`POST /api/announcements`,
//! `PUT|DELETE /api/announcements/{id}`), anonymous reads of what is visible
//! now, and per-user read state under `/api/announcements/users/me`.

use aether_db::announcements::{Announcement, AnnouncementFields, UserAnnouncementPage};
use axum::extract::State;
use axum::http::Uri;
use axum::routing::MethodFilter;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use super::admin::{AdminContext, AdminRouteSpec, AdminRoutes};
use super::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use super::public::{LocalUser, PublicRouteSpec, PublicRoutes};
use crate::{AppState, GatewayError};

const NOT_FOUND: &str = "Announcement not found";
const WRITE_UNAVAILABLE: &str = "公告写入暂不可用";
const INTERNAL: &str = "Service temporarily unavailable";

const fn admin(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("announcements_manage", kind, "admin:announcements")
}
const fn public(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("announcements", kind, "public:announcements")
}
const fn user(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("announcement_user", kind, "user:announcements")
}

pub(crate) fn admin_routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .post("/api/announcements/", admin("create_announcement"), create)
        .put(
            "/api/announcements/{announcement_id}",
            admin("update_announcement"),
            update,
        )
        .delete(
            "/api/announcements/{announcement_id}",
            admin("delete_announcement"),
            delete,
        )
}

pub(crate) fn public_routes(routes: PublicRoutes) -> PublicRoutes {
    use MethodFilter as M;
    routes
        .handle(M::GET, "/api/announcements/", public("list"), list)
        .handle(
            M::GET,
            "/api/announcements/active/",
            public("active"),
            active,
        )
        .handle(
            M::GET,
            "/api/announcements/{announcement_id}/",
            public("detail"),
            detail,
        )
        // Static segments shadow `{announcement_id}`; keep the legacy detail kind.
        .handle(
            M::GET,
            "/api/announcements/read-all/",
            public("detail"),
            || async { ApiError::not_found(NOT_FOUND) },
        )
        .handle(
            M::GET,
            "/api/announcements/users/me/",
            user("list"),
            user_list,
        )
        .handle(
            M::GET,
            "/api/announcements/users/me/unread-count/",
            user("unread_count"),
            unread_count,
        )
        .handle(
            M::GET,
            "/api/announcements/users/me/required-unread/",
            user("required_unread"),
            required_unread,
        )
        .handle(
            M::POST,
            "/api/announcements/read-all/",
            user("read_all"),
            read_all,
        )
        .handle(
            M::PATCH,
            "/api/announcements/{announcement_id}/read-status/",
            user("read_status"),
            read_status,
        )
}

// ---- admin ---------------------------------------------------------------

#[derive(Deserialize)]
struct AnnouncementBody {
    title: Option<String>,
    content: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    priority: Option<i32>,
    is_active: Option<bool>,
    is_pinned: Option<bool>,
    requires_ack: Option<bool>,
    start_time: Option<String>,
    end_time: Option<String>,
}

impl JsonBody for AnnouncementBody {
    const INVALID: &'static str = "请求体必须是合法的 JSON 对象";
}

impl AnnouncementBody {
    fn into_fields(self) -> ApiResult<AnnouncementFields> {
        Ok(AnnouncementFields {
            title: self.title,
            content: self.content,
            kind: self.kind,
            priority: self.priority,
            is_active: self.is_active,
            is_pinned: self.is_pinned,
            requires_ack: self.requires_ack,
            start_time: parse_time(self.start_time, "start_time")?,
            end_time: parse_time(self.end_time, "end_time")?,
        })
    }
}

/// RFC 3339, stored with second precision; blank means unset. A malformed
/// value has always been an internal error on these routes.
fn parse_time(value: Option<String>, field: &str) -> ApiResult<Option<DateTime<Utc>>> {
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };
    let parsed = DateTime::parse_from_rfc3339(value.trim())
        .map_err(|_| GatewayError::Internal(format!("{field} must be a valid RFC3339 datetime")))?;
    Ok(DateTime::from_timestamp(parsed.timestamp().max(0), 0))
}

async fn create(
    State(state): State<AppState>,
    admin: AdminContext,
    Json(body): Json<AnnouncementBody>,
) -> ApiResult<Json<Value>> {
    if body.title.is_none() || body.content.is_none() || body.kind.is_none() {
        return Err(ApiError::bad_request(AnnouncementBody::INVALID));
    }
    let author_id = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| GatewayError::Internal("admin principal missing".into()))?;
    let fields = body.into_fields()?;
    let created = state
        .db()?
        .announcements()
        .create(&author_id, &fields)
        .await?;
    let mut response = json!(created);
    response["message"] = json!("公告创建成功");
    Ok(Json(response))
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AnnouncementBody>,
) -> ApiResult<Json<Value>> {
    let fields = body.into_fields()?;
    match state.db()?.announcements().update(&id, &fields).await? {
        true => Ok(Json(json!({ "message": "公告更新成功" }))),
        // Updating a missing announcement has always answered 503.
        false => Err(ApiError::unavailable(WRITE_UNAVAILABLE)),
    }
}

async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    match state.db()?.announcements().delete(&id).await? {
        true => Ok(Json(json!({ "message": "公告已删除" }))),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
}

// ---- public --------------------------------------------------------------

#[derive(Serialize)]
struct AnnouncementList {
    items: Vec<Announcement>,
    total: i64,
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default = "default_limit", deserialize_with = "limit")]
    limit: i64,
    #[serde(default, deserialize_with = "offset")]
    offset: i64,
}

fn default_limit() -> i64 {
    50
}

fn limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    de::checked(
        deserializer,
        |limit| (1..=100).contains(limit),
        "limit must be between 1 and 100",
    )
}

fn offset<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    de::checked(
        deserializer,
        |offset| *offset >= 0,
        "offset must be a non-negative integer",
    )
}

async fn visible(state: &AppState, limit: i64, offset: i64) -> ApiResult<Json<AnnouncementList>> {
    let announcements = state.db()?.announcements();
    let (items, total) = announcements
        .list_visible(limit, offset)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(AnnouncementList { items, total }))
}

/// Anonymous: only announcements that are active and scheduled for now.
async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<AnnouncementList>> {
    visible(&state, query.limit, query.offset).await
}

async fn active(State(state): State<AppState>) -> ApiResult<Json<AnnouncementList>> {
    visible(&state, 10, 0).await
}

async fn find_visible(state: &AppState, id: &str) -> ApiResult<Announcement> {
    let found = state.db()?.announcements().find_visible(id).await;
    found
        .map_err(ApiError::masked(INTERNAL))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Announcement>> {
    Ok(Json(find_visible(&state, &id).await?))
}

// ---- signed-in user ------------------------------------------------------

/// `limit`/`offset`/`unread_only`, each at most once; anything else is rejected.
fn parse_user_query(raw: Option<&str>) -> ApiResult<(bool, i64, i64)> {
    let (mut unread_only, mut limit, mut offset) = (false, 20_u64, 0_i64);
    let mut seen = std::collections::BTreeSet::new();
    for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        if !seen.insert(key.clone()) {
            return Err(ApiError::bad_request(format!(
                "duplicate announcement query parameter: {key}"
            )));
        }
        let invalid = ApiError::bad_request;
        match key.as_ref() {
            "limit" => {
                limit = value
                    .parse()
                    .map_err(|_| invalid("invalid announcement limit"))?
            }
            "offset" => {
                let value: u64 = value
                    .parse()
                    .map_err(|_| invalid("invalid announcement offset"))?;
                offset = value.try_into().map_err(|_| invalid(USER_QUERY_RANGE))?
            }
            "unread_only" => {
                unread_only = value
                    .parse()
                    .map_err(|_| invalid("unread_only must be true or false"))?
            }
            _ => {
                return Err(ApiError::bad_request(format!(
                    "unsupported announcement query parameter: {key}"
                )))
            }
        }
    }
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad_request(USER_QUERY_RANGE));
    }
    Ok((unread_only, limit as i64, offset))
}

const USER_QUERY_RANGE: &str =
    "invalid input: announcement limit must be between 1 and 100 and offset must fit in i64";

#[derive(Serialize)]
struct UserList {
    #[serde(flatten)]
    page: UserAnnouncementPage,
    limit: i64,
    offset: i64,
}

async fn user_list(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
    uri: Uri,
) -> ApiResult<Json<UserList>> {
    let (unread_only, limit, offset) = parse_user_query(uri.query())?;
    let announcements = state.db()?.announcements();
    let page = announcements
        .list_for_user(&user.id, unread_only, limit, offset)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(UserList {
        page,
        limit,
        offset,
    }))
}

async fn unread_count(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<Json<Value>> {
    let announcements = state.db()?.announcements();
    let unread_count = announcements
        .count_unread(&user.id)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(json!({ "unread_count": unread_count })))
}

async fn required_unread(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<Json<AnnouncementList>> {
    let announcements = state.db()?.announcements();
    let items = announcements
        .list_required_unread(&user.id, 20)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(AnnouncementList {
        total: items.len() as i64,
        items,
    }))
}

async fn read_all(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<Json<Value>> {
    let announcements = state.db()?.announcements();
    announcements
        .mark_all_read(&user.id)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(json!({ "message": "已全部标记为已读" })))
}

/// The request body is ignored: read status can only be set, never cleared.
async fn read_status(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    find_visible(&state, &id).await?;
    let announcements = state.db()?.announcements();
    announcements
        .mark_read(&user.id, &id)
        .await
        .map_err(ApiError::masked(INTERNAL))?;
    Ok(Json(json!({ "message": "公告已标记为已读" })))
}
