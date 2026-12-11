//! Announcements: management under `/api/admin/announcements`, and each
//! signed-in user's feed and read state under `/api/me/announcements`.

use aether_db::announcements::{Announcement, AnnouncementFields, UserAnnouncementPage};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::MethodFilter;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::admin::{AdminContext, AdminRouteSpec, AdminRoutes};
use super::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use super::public::{LocalUser, PublicRouteSpec, PublicRoutes};
use crate::{AppState, GatewayError};

const NOT_FOUND: &str = "Announcement not found";

const fn admin(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("announcements_manage", kind, "admin:announcements")
}
const fn user(kind: &'static str) -> PublicRouteSpec {
    PublicRouteSpec::new("announcement_user", kind, "user:announcements")
}

pub(crate) fn admin_routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get(
            "/api/admin/announcements",
            admin("list_announcements"),
            list,
        )
        .post(
            "/api/admin/announcements",
            admin("create_announcement"),
            create,
        )
        .patch(
            "/api/admin/announcements/{announcement_id}",
            admin("update_announcement"),
            update,
        )
        .delete(
            "/api/admin/announcements/{announcement_id}",
            admin("delete_announcement"),
            delete,
        )
}

pub(crate) fn user_routes(routes: PublicRoutes) -> PublicRoutes {
    use MethodFilter as M;
    routes
        .handle(M::GET, "/api/me/announcements", user("list"), feed)
        .handle(
            M::GET,
            "/api/me/announcements/unread",
            user("unread"),
            unread,
        )
        .handle(
            M::POST,
            "/api/me/announcements/read-all",
            user("read_all"),
            read_all,
        )
        .handle(
            M::POST,
            "/api/me/announcements/{announcement_id}/read",
            user("read"),
            read,
        )
}

#[derive(Deserialize)]
struct Paging {
    #[serde(default = "default_limit", deserialize_with = "limit")]
    limit: i64,
    #[serde(default, deserialize_with = "offset")]
    offset: i64,
    #[serde(default)]
    unread_only: bool,
}

fn default_limit() -> i64 {
    20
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

// ---- admin ---------------------------------------------------------------

/// Create (`title`, `content` and `type` required) or partial update; on
/// update a field that is absent stays unchanged and `null` clears the
/// schedule bounds.
#[derive(Deserialize, TS)]
struct AnnouncementInput {
    #[ts(optional)]
    title: Option<String>,
    #[ts(optional)]
    content: Option<String>,
    #[serde(rename = "type")]
    #[ts(optional, as = "Option<aether_db::announcements::AnnouncementKind>")]
    kind: Option<String>,
    #[ts(optional)]
    priority: Option<i32>,
    #[ts(optional)]
    is_active: Option<bool>,
    #[ts(optional)]
    is_pinned: Option<bool>,
    #[ts(optional)]
    requires_ack: Option<bool>,
    #[serde(default, deserialize_with = "de::present")]
    #[ts(optional, type = "string | null")]
    start_time: Option<Option<DateTime<Utc>>>,
    #[serde(default, deserialize_with = "de::present")]
    #[ts(optional, type = "string | null")]
    end_time: Option<Option<DateTime<Utc>>>,
}

impl JsonBody for AnnouncementInput {
    const INVALID: &'static str = "request body must be an announcement object";
}

impl AnnouncementInput {
    fn into_fields(self) -> AnnouncementFields {
        AnnouncementFields {
            title: self.title,
            content: self.content,
            kind: self.kind,
            priority: self.priority,
            is_active: self.is_active,
            is_pinned: self.is_pinned,
            requires_ack: self.requires_ack,
            start_time: self.start_time,
            end_time: self.end_time,
        }
    }
}

fn admin_user_id(admin: &AdminContext) -> ApiResult<String> {
    admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| GatewayError::Internal("admin principal missing".into()).into())
}

/// Every announcement, with the administrator's own read state.
async fn list(
    State(state): State<AppState>,
    admin: AdminContext,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<UserAnnouncementPage>> {
    let user_id = admin_user_id(&admin)?;
    let page = state
        .db()?
        .announcements()
        .list_all(&user_id, paging.limit, paging.offset)
        .await?;
    Ok(Json(page))
}

async fn create(
    State(state): State<AppState>,
    admin: AdminContext,
    Json(input): Json<AnnouncementInput>,
) -> ApiResult<(StatusCode, Json<Announcement>)> {
    if input.title.is_none() || input.content.is_none() || input.kind.is_none() {
        return Err(ApiError::bad_request(
            "title, content and type are required",
        ));
    }
    let author_id = admin_user_id(&admin)?;
    let created = state
        .db()?
        .announcements()
        .create(&author_id, &input.into_fields())
        .await
        .map_err(ApiError::from_write)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<AnnouncementInput>,
) -> ApiResult<Json<Announcement>> {
    state
        .db()?
        .announcements()
        .update(&id, &input.into_fields())
        .await
        .map_err(ApiError::from_write)?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    match state.db()?.announcements().delete(&id).await? {
        true => Ok(StatusCode::NO_CONTENT),
        false => Err(ApiError::not_found(NOT_FOUND)),
    }
}

// ---- signed-in user ------------------------------------------------------

/// What a user still has to see: the unread count, and the unread
/// announcements that require acknowledgement (shown as a blocking dialog).
#[derive(Serialize, TS)]
struct UnreadAnnouncements {
    count: i64,
    required: Vec<Announcement>,
}

async fn feed(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<UserAnnouncementPage>> {
    let page = state
        .db()?
        .announcements()
        .list_for_user(&user.id, paging.unread_only, paging.limit, paging.offset)
        .await?;
    Ok(Json(page))
}

async fn unread(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<Json<UnreadAnnouncements>> {
    let announcements = state.db()?.announcements();
    Ok(Json(UnreadAnnouncements {
        count: announcements.count_unread(&user.id).await?,
        required: announcements.list_required_unread(&user.id, 20).await?,
    }))
}

async fn read_all(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<StatusCode> {
    state.db()?.announcements().mark_all_read(&user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn read(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let announcements = state.db()?.announcements();
    if announcements.find_visible(&id).await?.is_none() {
        return Err(ApiError::not_found(NOT_FOUND));
    }
    announcements.mark_read(&user.id, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Contract types exported to `frontend/src/api/types` (see `super::types`).
pub(crate) const API_TYPES: &[super::types::Export] = &[
    UserAnnouncementPage::export_all,
    UnreadAnnouncements::export_all,
    AnnouncementInput::export_all,
    aether_db::announcements::AnnouncementKind::export_all,
];
