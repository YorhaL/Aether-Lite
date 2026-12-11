//! `/api/admin/user-groups`: access-policy groups, their members and the
//! default group for self-registered users.

use std::collections::BTreeSet;

use aether_db::repository::admission::AdmissionPolicyDocument;
use aether_db::repository::users::{
    normalize_user_group_name, StoredUserGroupMember, UpsertUserGroupRecord,
};
use aether_db::serde_time::rfc3339_opt;
use aether_db::DataLayerError;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::users::{api_formats, list_mode, normalized_ids, rate_mode, string_list};
use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, JsonBody, Path};
use crate::constants::DEFAULT_USER_GROUP_CONFIG_KEY;
use crate::data::GatewayUserGroup;
use crate::handlers::shared::attach_admin_audit_response;
use crate::AppState;

const NOT_FOUND: &str = "用户分组不存在";

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("users_manage", kind, "admin:users")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const GROUPS: &str = "/api/admin/user-groups/";
    const GROUP: &str = "/api/admin/user-groups/{group_id}";
    const MEMBERS: &str = "/api/admin/user-groups/{group_id}/members";
    routes
        .get(GROUPS, spec("list_user_groups"), list)
        .post(GROUPS, spec("create_user_group"), create)
        .put(
            "/api/admin/user-groups/default/",
            spec("set_default_user_group"),
            set_default,
        )
        .put(GROUP, spec("update_user_group"), update)
        .delete(GROUP, spec("delete_user_group"), delete)
        .get(MEMBERS, spec("list_user_group_members"), members)
        .put(MEMBERS, spec("replace_user_group_members"), replace_members)
}

#[derive(Serialize)]
struct GroupView<'a> {
    id: &'a str,
    name: &'a str,
    normalized_name: &'a str,
    description: Option<&'a str>,
    allowed_providers: Option<&'a [String]>,
    allowed_providers_mode: &'a str,
    allowed_api_formats: Option<&'a [String]>,
    allowed_api_formats_mode: &'a str,
    allowed_models: Option<&'a [String]>,
    allowed_models_mode: &'a str,
    rate_limit: Option<i32>,
    rate_limit_mode: &'a str,
    daily_usage_limit_usd: Option<f64>,
    daily_usage_limit_mode: &'a str,
    concurrent_limit: Option<u32>,
    concurrent_limit_mode: &'a str,
    is_default: bool,
    #[serde(serialize_with = "rfc3339_opt")]
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(serialize_with = "rfc3339_opt")]
    updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn view<'a>(group: &'a GatewayUserGroup, default_id: Option<&str>) -> GroupView<'a> {
    GroupView {
        id: &group.id,
        name: &group.name,
        normalized_name: &group.normalized_name,
        description: group.description.as_deref(),
        allowed_providers: group.allowed_providers.as_deref(),
        allowed_providers_mode: &group.allowed_providers_mode,
        allowed_api_formats: group.allowed_api_formats.as_deref(),
        allowed_api_formats_mode: &group.allowed_api_formats_mode,
        allowed_models: group.allowed_models.as_deref(),
        allowed_models_mode: &group.allowed_models_mode,
        rate_limit: group.rate_limit,
        rate_limit_mode: &group.rate_limit_mode,
        daily_usage_limit_usd: group.daily_usage_limit_usd,
        daily_usage_limit_mode: &group.daily_usage_limit_mode,
        concurrent_limit: group.concurrent_limit,
        concurrent_limit_mode: &group.concurrent_limit_mode,
        is_default: default_id == Some(group.id.as_str()),
        created_at: group.created_at,
        updated_at: group.updated_at,
    }
}

#[derive(Serialize)]
pub(super) struct MemberView<'a> {
    group_id: &'a str,
    user_id: &'a str,
    username: &'a str,
    email: Option<&'a str>,
    role: &'a str,
    is_active: bool,
    is_deleted: bool,
    #[serde(serialize_with = "rfc3339_opt")]
    created_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn members_json(members: &[StoredUserGroupMember]) -> Json<serde_json::Value> {
    let items: Vec<_> = members
        .iter()
        .map(|member| MemberView {
            group_id: &member.group_id,
            user_id: &member.user_id,
            username: &member.username,
            email: member.email.as_deref(),
            role: &member.role,
            is_active: member.is_active,
            is_deleted: member.is_deleted,
            created_at: member.created_at,
        })
        .collect();
    Json(json!({ "items": items }))
}

fn invalid_mode<T>(_: T) -> ApiError {
    ApiError::bad_request("请求数据验证失败")
}

#[derive(Deserialize)]
struct GroupBody {
    name: String,
    description: Option<String>,
    allowed_providers: Option<Vec<String>>,
    #[serde(default = "inherit")]
    allowed_providers_mode: String,
    allowed_api_formats: Option<Vec<String>>,
    #[serde(default = "inherit")]
    allowed_api_formats_mode: String,
    allowed_models: Option<Vec<String>>,
    #[serde(default = "inherit")]
    allowed_models_mode: String,
    rate_limit: Option<i32>,
    #[serde(default = "inherit")]
    rate_limit_mode: String,
    daily_usage_limit_usd: Option<f64>,
    #[serde(default = "inherit")]
    daily_usage_limit_mode: String,
    concurrent_limit: Option<u32>,
    #[serde(default = "inherit")]
    concurrent_limit_mode: String,
}

impl JsonBody for GroupBody {
    const INVALID: &'static str = "请求数据验证失败";
}

fn inherit() -> String {
    "inherit".to_string()
}

impl GroupBody {
    /// The stored group and its admission policy (only `custom` limits survive).
    fn parse(self) -> ApiResult<(UpsertUserGroupRecord, AdmissionPolicyDocument)> {
        let name = normalize_user_group_name(&self.name);
        if name.is_empty() {
            return Err(ApiError::bad_request("分组名称不能为空"));
        }
        if self.rate_limit.is_some_and(|value| value < 0) {
            return Err(ApiError::bad_request("rate_limit 必须大于等于 0"));
        }
        if self
            .daily_usage_limit_usd
            .is_some_and(|value| !value.is_finite() || value < 0.0)
        {
            return Err(ApiError::bad_request(
                "daily_usage_limit_usd 必须是大于等于 0 的有限数值",
            ));
        }
        let allowed_providers = string_list(self.allowed_providers, "allowed_providers")?;
        let allowed_api_formats = api_formats(self.allowed_api_formats)?;
        let allowed_models = string_list(self.allowed_models, "allowed_models")?;
        let custom = |mode: &str| rate_mode(mode).map(|mode| mode == "custom");
        let daily = custom(&self.daily_usage_limit_mode)?
            .then_some(self.daily_usage_limit_usd.unwrap_or(0.0).max(0.0));
        let concurrent =
            custom(&self.concurrent_limit_mode)?.then_some(self.concurrent_limit.unwrap_or(0));
        let rate_limit_mode = rate_mode(&self.rate_limit_mode)?;
        let requests = (rate_limit_mode == "custom")
            .then_some(self.rate_limit.unwrap_or(0).max(0).unsigned_abs());
        let policy = AdmissionPolicyDocument::default()
            .with_requests_per_minute(requests)
            .with_daily_usage_limit_usd(daily)
            .with_concurrent_requests(concurrent);
        let record = UpsertUserGroupRecord {
            name,
            description: self
                .description
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            priority: 0,
            allowed_providers,
            allowed_providers_mode: list_mode(&self.allowed_providers_mode)?,
            allowed_api_formats,
            allowed_api_formats_mode: list_mode(&self.allowed_api_formats_mode)?,
            allowed_models,
            allowed_models_mode: list_mode(&self.allowed_models_mode)?,
            rate_limit: self.rate_limit,
            rate_limit_mode,
        };
        Ok((record, policy))
    }
}

/// A duplicate (normalized) name is a client error.
fn group_write_error(error: DataLayerError) -> ApiError {
    match error {
        DataLayerError::InvalidInput(message) if message.contains("duplicate user group name") => {
            ApiError::bad_request("用户分组名称已存在")
        }
        other => other.into(),
    }
}

async fn list(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let default_id = state.effective_default_user_group_id().await?;
    let groups = state.data.list_user_groups().await?;
    let items: Vec<_> = groups
        .iter()
        .map(|group| view(group, default_id.as_deref()))
        .collect();
    Ok(Json(
        json!({ "items": items, "default_group_id": default_id }),
    ))
}

async fn group_response(
    state: &AppState,
    group: &GatewayUserGroup,
    event: &'static str,
    action: &'static str,
    target: &str,
) -> ApiResult<Response> {
    let default_id = state.effective_default_user_group_id().await?;
    Ok(attach_admin_audit_response(
        Json(view(group, default_id.as_deref())).into_response(),
        event,
        action,
        "user_group",
        target,
    ))
}

async fn create(State(state): State<AppState>, Json(body): Json<GroupBody>) -> ApiResult<Response> {
    let (record, policy) = body.parse()?;
    state.db()?;
    let group = state
        .data
        .create_user_group(record, policy)
        .await
        .map_err(group_write_error)?
        .ok_or_else(|| ApiError::unavailable("Database unavailable"))?;
    state.invalidate_auth_context_cache();
    group_response(
        &state,
        &group,
        "admin_user_group_created",
        "create_user_group",
        "user_groups",
    )
    .await
}

async fn update(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<GroupBody>,
) -> ApiResult<Response> {
    let (record, policy) = body.parse()?;
    state.db()?;
    let group = state
        .data
        .update_user_group(&group_id, record, policy)
        .await
        .map_err(group_write_error)?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    state.invalidate_auth_context_cache();
    group_response(
        &state,
        &group,
        "admin_user_group_updated",
        "update_user_group",
        &group_id,
    )
    .await
}

async fn delete(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Response> {
    state.db()?;
    if state.effective_default_user_group_id().await?.as_deref() == Some(group_id.as_str()) {
        return Err(ApiError::bad_request("默认用户组不能删除"));
    }
    if !state.data.delete_user_group(&group_id).await? {
        return Err(ApiError::not_found(NOT_FOUND));
    }
    state.invalidate_auth_context_cache();
    Ok(attach_admin_audit_response(
        Json(json!({ "deleted": true })).into_response(),
        "admin_user_group_deleted",
        "delete_user_group",
        "user_group",
        &group_id,
    ))
}

async fn require_group(state: &AppState, group_id: &str) -> ApiResult<()> {
    match state.db()?.users().find_user_group_by_id(group_id).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found(NOT_FOUND)),
    }
}

async fn members(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    require_group(&state, &group_id).await?;
    let members = state
        .db()?
        .users()
        .list_user_group_members(&group_id)
        .await?;
    Ok(members_json(&members))
}

#[derive(Deserialize)]
struct MembersBody {
    user_ids: Vec<String>,
}

impl JsonBody for MembersBody {
    const INVALID: &'static str = "请求数据验证失败";
}

async fn replace_members(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<MembersBody>,
) -> ApiResult<Response> {
    require_group(&state, &group_id).await?;
    let users = state.db()?.users();
    let user_ids = normalized_ids(body.user_ids);
    if state.effective_default_user_group_id().await?.as_deref() == Some(group_id.as_str()) {
        check_default_group_removals(&state, &group_id, &user_ids).await?;
    }
    if users.list_users_by_ids(&user_ids).await?.len() != user_ids.len() {
        return Err(ApiError::bad_request("成员包含不存在的用户"));
    }
    let members = users
        .replace_user_group_members(&group_id, &user_ids)
        .await?;
    state.invalidate_auth_context_cache();
    Ok(attach_admin_audit_response(
        members_json(&members).into_response(),
        "admin_user_group_members_updated",
        "update_user_group_members",
        "user_group",
        &group_id,
    ))
}

/// Non-admin users removed from the default group must still belong to some group.
async fn check_default_group_removals(
    state: &AppState,
    group_id: &str,
    next: &[String],
) -> ApiResult<()> {
    let users = state.db()?.users();
    let removed: Vec<String> = users
        .list_user_group_members(group_id)
        .await?
        .into_iter()
        .map(|member| member.user_id)
        .filter(|user_id| !next.contains(user_id))
        .collect();
    if removed.is_empty() {
        return Ok(());
    }
    let elsewhere: BTreeSet<String> = users
        .list_user_group_memberships_by_user_ids(&removed)
        .await?
        .into_iter()
        .filter(|membership| membership.group_id != group_id)
        .map(|membership| membership.user_id)
        .collect();
    for user in users.list_users_by_ids(&removed).await? {
        if !crate::roles::can_access_admin_console(&user.role) && !elsewhere.contains(&user.id) {
            return Err(ApiError::bad_request(format!(
                "用户 {} 移出默认组后将不属于任何用户组",
                user.username
            )));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct DefaultBody {
    group_id: Option<String>,
}

impl JsonBody for DefaultBody {
    const INVALID: &'static str = "请求数据验证失败";
}

async fn set_default(
    State(state): State<AppState>,
    Json(body): Json<DefaultBody>,
) -> ApiResult<Response> {
    let users = state.db()?.users();
    let group_id = body
        .group_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    match group_id.as_deref() {
        Some(id) => {
            if users.find_user_group_by_id(id).await?.is_none() {
                return Err(ApiError::bad_request("默认用户组不存在"));
            }
            state
                .upsert_system_config_json_value(
                    DEFAULT_USER_GROUP_CONFIG_KEY,
                    &json!(id),
                    Some("Default group for self-registered users"),
                )
                .await?;
        }
        None => {
            state
                .delete_system_config_value(DEFAULT_USER_GROUP_CONFIG_KEY)
                .await?;
        }
    }
    let effective = state.effective_default_user_group_id().await?;
    if let Some(id) = effective.as_deref() {
        // Users without any group join the new default.
        for user in state.data.list_non_admin_export_users().await? {
            let groups = users.list_user_groups_for_user(&user.id).await?;
            if groups.iter().all(|group| group.id == id) {
                users.add_user_to_group(id, &user.id).await?;
            }
        }
        state.invalidate_auth_context_cache();
    }
    Ok(attach_admin_audit_response(
        Json(json!({ "default_group_id": effective })).into_response(),
        "admin_default_user_group_set",
        "set_default_user_group",
        "user_group",
        group_id.as_deref().unwrap_or("default_user_group"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(body: serde_json::Value) -> AdmissionPolicyDocument {
        let body: GroupBody = serde_json::from_value(body).expect("body");
        body.parse().expect("valid group").1
    }

    #[test]
    fn only_custom_modes_keep_group_admission_rules() {
        let custom = parse(json!({
            "name": "Internal",
            "rate_limit_mode": "custom", "rate_limit": 120,
            "daily_usage_limit_mode": "custom", "daily_usage_limit_usd": 25.5,
            "concurrent_limit_mode": "custom", "concurrent_limit": 8
        }));
        assert_eq!(custom.requests_per_minute(), Some(120));
        assert_eq!(custom.daily_usage_limit_usd(), Some(25.5));
        assert_eq!(custom.concurrent_requests(), Some(8));
        let system = parse(json!({
            "name": "Inherited",
            "rate_limit_mode": "system", "rate_limit": 120,
            "daily_usage_limit_mode": "system", "daily_usage_limit_usd": 25.5,
            "concurrent_limit_mode": "system", "concurrent_limit": 8
        }));
        assert!(system.is_empty());
    }
}
