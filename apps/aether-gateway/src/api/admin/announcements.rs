//! Announcement management: `POST /api/announcements`,
//! `PUT|DELETE /api/announcements/{id}`. Public/user reads on the same paths
//! stay on the public pipeline via the per-path method fallback.

use aether_db::repository::announcements::{CreateAnnouncementRecord, UpdateAnnouncementRecord};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::support::{not_found, parse_json, service_unavailable, AdminPath, AdminResult};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::public::{
    build_public_announcement_payload, parse_optional_rfc3339_unix_secs,
};
use crate::{AppState, GatewayError};

const CREATE: AdminRouteSpec = AdminRouteSpec::new(
    "announcements_manage",
    "create_announcement",
    "admin:announcements",
);
const UPDATE: AdminRouteSpec = AdminRouteSpec::new(
    "announcements_manage",
    "update_announcement",
    "admin:announcements",
);
const DELETE: AdminRouteSpec = AdminRouteSpec::new(
    "announcements_manage",
    "delete_announcement",
    "admin:announcements",
);

const INVALID_BODY_DETAIL: &str = "请求体必须是合法的 JSON 对象";

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .passthrough("/api/announcements/active")
        .post("/api/announcements/", CREATE, create_announcement)
        .put(
            "/api/announcements/{announcement_id}",
            UPDATE,
            update_announcement,
        )
        .delete(
            "/api/announcements/{announcement_id}",
            DELETE,
            delete_announcement,
        )
}

fn writer_unavailable() -> Response {
    service_unavailable("公告写入暂不可用")
}

fn announcement_not_found() -> Response {
    not_found("Announcement not found")
}

/// Mirrors the legacy behavior: an unparsable datetime is an internal error.
fn parse_time(value: Option<&str>, field: &str) -> Result<Option<u64>, GatewayError> {
    parse_optional_rfc3339_unix_secs(value, field).map_err(GatewayError::Internal)
}

#[derive(Debug, serde::Deserialize)]
struct CreateAnnouncementRequest {
    title: String,
    content: String,
    #[serde(rename = "type")]
    kind: String,
    priority: Option<i32>,
    is_pinned: Option<bool>,
    requires_ack: Option<bool>,
    start_time: Option<String>,
    end_time: Option<String>,
}

async fn create_announcement(
    State(state): State<AppState>,
    admin: AdminContext,
    body: Bytes,
) -> AdminResult {
    if !state.has_announcement_data_writer() {
        return Ok(writer_unavailable());
    }
    let payload = match parse_json::<CreateAnnouncementRequest>(&body, INVALID_BODY_DETAIL) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let author_id = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| GatewayError::Internal("admin principal missing".to_string()))?;
    let record = CreateAnnouncementRecord {
        title: payload.title,
        content: payload.content,
        kind: payload.kind,
        priority: payload.priority.unwrap_or(0),
        is_pinned: payload.is_pinned.unwrap_or(false),
        requires_ack: payload.requires_ack.unwrap_or(false),
        author_id,
        start_time_unix_secs: parse_time(payload.start_time.as_deref(), "start_time")?,
        end_time_unix_secs: parse_time(payload.end_time.as_deref(), "end_time")?,
    };
    let Some(created) = state.create_announcement(record).await? else {
        return Ok(writer_unavailable());
    };
    let mut response = build_public_announcement_payload(&created);
    response["message"] = json!("公告创建成功");
    Ok(Json(response).into_response())
}

#[derive(Debug, serde::Deserialize)]
struct UpdateAnnouncementRequest {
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

async fn update_announcement(
    State(state): State<AppState>,
    AdminPath(announcement_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if !state.has_announcement_data_writer() {
        return Ok(writer_unavailable());
    }
    let payload = match parse_json::<UpdateAnnouncementRequest>(&body, INVALID_BODY_DETAIL) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let record = UpdateAnnouncementRecord {
        announcement_id,
        title: payload.title,
        content: payload.content,
        kind: payload.kind,
        priority: payload.priority,
        is_active: payload.is_active,
        is_pinned: payload.is_pinned,
        requires_ack: payload.requires_ack,
        start_time_unix_secs: parse_time(payload.start_time.as_deref(), "start_time")?,
        end_time_unix_secs: parse_time(payload.end_time.as_deref(), "end_time")?,
    };
    Ok(match state.update_announcement(record).await? {
        Some(_) => Json(json!({ "message": "公告更新成功" })).into_response(),
        None => writer_unavailable(),
    })
}

async fn delete_announcement(
    State(state): State<AppState>,
    AdminPath(announcement_id): AdminPath<String>,
) -> AdminResult {
    if !state.has_announcement_data_writer() {
        return Ok(writer_unavailable());
    }
    if state
        .find_announcement_by_id(&announcement_id)
        .await?
        .is_none()
    {
        return Ok(announcement_not_found());
    }
    Ok(if state.delete_announcement(&announcement_id).await? {
        Json(json!({ "message": "公告已删除" })).into_response()
    } else {
        writer_unavailable()
    })
}
