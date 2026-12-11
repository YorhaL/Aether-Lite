//! `/api/admin/routing/{groups,bindings}`: routing profile groups, their
//! published versions, dry runs and subject bindings.

use std::collections::BTreeMap;

use aether_common::routing::{
    validate_routing_group_config, MutationPlan, RoutingGroupConfig, RoutingHeaderPatch,
    RoutingPatchSummary, RoutingRulePhase,
};
use aether_db::repository::routing_profiles::{
    CreateRoutingGroupBindingRecord, CreateRoutingGroupRecord, CreateRoutingGroupVersionRecord,
    RoutingGroupBindingQuery, RoutingGroupBindingSubject, RoutingGroupLookupKey,
    StoredRoutingGroup, StoredRoutingGroupBinding, StoredRoutingGroupVersion,
    UpdateRoutingGroupBindingRecord, UpdateRoutingGroupRecord,
};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{self, HeaderMap, HeaderName, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::support::{bad_request, not_found, service_unavailable, AdminPath, AdminResult};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::clock::current_unix_secs;
use crate::handlers::shared::{attach_admin_audit_response, query_param_value};
use crate::routing::{
    apply_routing_mutation_plan, build_routing_trace_seed, resolve_gateway_routing_policy,
    GatewayRoutingPolicyInput,
};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("routing_profiles_manage", kind, "admin:routing_profiles")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const GROUPS: &str = "/api/admin/routing/groups/";
    const GROUP: &str = "/api/admin/routing/groups/{group_id}/";
    const BINDINGS: &str = "/api/admin/routing/bindings/";
    const BINDING: &str = "/api/admin/routing/bindings/{binding_id}/";
    routes
        .get(GROUPS, spec("list_groups"), list_groups)
        .post(GROUPS, spec("create_group"), create_group)
        .get(GROUP, spec("get_group"), get_group)
        .patch(GROUP, spec("update_group"), update_group)
        .delete(GROUP, spec("delete_group"), delete_group)
        .get(
            "/api/admin/routing/groups/{group_id}/versions/",
            spec("list_group_versions"),
            list_group_versions,
        )
        .post(
            "/api/admin/routing/groups/{group_id}/publish/",
            spec("publish_group"),
            publish_group,
        )
        .post(
            "/api/admin/routing/groups/{group_id}/dry-run/",
            spec("dry_run_group"),
            dry_run_group,
        )
        .get(BINDINGS, spec("list_bindings"), list_bindings)
        .post(BINDINGS, spec("create_binding"), create_binding)
        .patch(BINDING, spec("update_binding"), update_binding)
        .delete(BINDING, spec("delete_binding"), delete_binding)
}

fn data_unavailable() -> Response {
    service_unavailable("routing profile data backend is unavailable")
}

fn group_not_found(group_id: &str) -> Response {
    not_found(format!("routing group {group_id} not found"))
}

fn binding_not_found(binding_id: &str) -> Response {
    not_found(format!("routing group binding {binding_id} not found"))
}

/// Every routing endpoint requires the reader; mutations also require the writer.
fn unavailable(state: &AppState, write: bool) -> Option<Response> {
    let available =
        state.has_routing_group_data_reader() && (!write || state.has_routing_group_data_writer());
    (!available).then(data_unavailable)
}

#[derive(Debug, Deserialize)]
struct CreateGroupRequest {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    is_system_default: bool,
    #[serde(default)]
    sort_order: i64,
    #[serde(default)]
    config_json: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct CreateBindingRequest {
    #[serde(default)]
    id: Option<String>,
    group_id: String,
    subject_type: RoutingGroupBindingSubject,
    subject_id: String,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    allow_explicit_select: bool,
}

#[derive(Debug, Deserialize)]
struct DryRunRequest {
    model: String,
    #[serde(default)]
    resolved_model: Option<String>,
    #[serde(default = "default_api_format")]
    api_format: String,
    #[serde(default)]
    user_id: Option<String>,
    #[serde(default)]
    api_key_id: Option<String>,
    #[serde(default)]
    headers: Option<Value>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    phase: Option<RoutingRulePhase>,
}

async fn list_groups(State(state): State<AppState>) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let groups = state.list_routing_groups().await?;
    Ok(Json(json!({
        "items": groups.iter().map(routing_group_payload).collect::<Vec<_>>(),
        "total": groups.len(),
    }))
    .into_response())
}

async fn create_group(State(state): State<AppState>, body: Bytes) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let payload = parse_json_body::<CreateGroupRequest>(&body)?;
    let config_json = payload.config_json.unwrap_or_else(|| json!({}));
    validate_config_json(&config_json)?;
    let now = current_unix_secs() as i64;
    let record = CreateRoutingGroupRecord {
        id: payload.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: payload.name,
        description: payload.description,
        enabled: payload.enabled,
        is_system_default: payload.is_system_default,
        sort_order: payload.sort_order,
        config_json,
        version: 1,
        created_at: now,
        updated_at: now,
        published_at: None,
    };
    let Some(created) = state.create_routing_group(record).await? else {
        return Ok(data_unavailable());
    };
    Ok(attach_admin_audit_response(
        Json(routing_group_payload(&created)).into_response(),
        "admin_routing_group_created",
        "create_routing_group",
        "routing_group",
        &created.id,
    ))
}

async fn get_group(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    Ok(
        match state
            .find_routing_group(RoutingGroupLookupKey::Id(&group_id))
            .await?
        {
            Some(group) => Json(routing_group_payload(&group)).into_response(),
            None => group_not_found(&group_id),
        },
    )
}

async fn update_group(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let patch = build_routing_group_update_patch(&body)?;
    let Some(updated) = state.update_routing_group(&group_id, patch).await? else {
        return Ok(group_not_found(&group_id));
    };
    Ok(attach_admin_audit_response(
        Json(routing_group_payload(&updated)).into_response(),
        "admin_routing_group_updated",
        "update_routing_group",
        "routing_group",
        &updated.id,
    ))
}

async fn delete_group(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    if !state.delete_routing_group(&group_id).await? {
        return Ok(group_not_found(&group_id));
    }
    Ok(attach_admin_audit_response(
        http::StatusCode::NO_CONTENT.into_response(),
        "admin_routing_group_deleted",
        "delete_routing_group",
        "routing_group",
        &group_id,
    ))
}

async fn list_group_versions(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let versions = state.list_routing_group_versions(&group_id).await?;
    Ok(Json(json!({
        "items": versions.iter().map(routing_group_version_payload).collect::<Vec<_>>(),
        "total": versions.len(),
    }))
    .into_response())
}

async fn publish_group(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let Some(group) = state
        .find_routing_group(RoutingGroupLookupKey::Id(&group_id))
        .await?
    else {
        return Ok(group_not_found(&group_id));
    };
    validate_config_json(&group.config_json)?;
    let latest_version = state
        .list_routing_group_versions(&group_id)
        .await?
        .into_iter()
        .map(|version| version.version)
        .max()
        .unwrap_or(0);
    let next_version = group.version.max(latest_version.saturating_add(1));
    let now = current_unix_secs() as i64;
    let Some(updated) = state
        .update_routing_group(
            &group_id,
            UpdateRoutingGroupRecord {
                expected_version: Some(group.version),
                version: Some(next_version),
                updated_at: now,
                published_at: Some(Some(now)),
                ..UpdateRoutingGroupRecord::default()
            },
        )
        .await?
    else {
        return Ok(group_not_found(&group_id));
    };
    state
        .create_routing_group_version(CreateRoutingGroupVersionRecord {
            id: Uuid::new_v4().to_string(),
            group_id: group_id.clone(),
            version: next_version,
            config_json: updated.config_json.clone(),
            created_at: now,
            created_by: None,
        })
        .await?;
    Ok(attach_admin_audit_response(
        Json(routing_group_payload(&updated)).into_response(),
        "admin_routing_group_published",
        "publish_routing_group",
        "routing_group",
        &group_id,
    ))
}

async fn dry_run_group(
    State(state): State<AppState>,
    AdminPath(group_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let Some(group) = state
        .find_routing_group(RoutingGroupLookupKey::Id(&group_id))
        .await?
    else {
        return Ok(group_not_found(&group_id));
    };
    let payload = parse_json_body::<DryRunRequest>(&body)?;
    let requested_model = payload.model.trim();
    if requested_model.is_empty() {
        return Ok(bad_request("model must not be empty"));
    }
    let resolved_model = payload
        .resolved_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(requested_model);
    let api_format = payload.api_format.trim();
    let headers_json = payload.headers.unwrap_or_else(|| json!({}));
    let mut header_map = header_map_from_value(&headers_json)?;
    let mut body = payload.body.unwrap_or_else(|| json!({}));
    let mut policy = resolve_gateway_routing_policy(GatewayRoutingPolicyInput {
        group_id: Some(group.id.as_str()),
        group_version: Some(group.version),
        group_config_json: &group.config_json,
        selection_source: "admin_dry_run",
        requested_model,
        resolved_model,
        api_format,
        user_id: payload.user_id.as_deref(),
        api_key_id: payload.api_key_id.as_deref(),
        headers: &headers_json,
        body: &body,
        phase: payload.phase.unwrap_or(RoutingRulePhase::ClientRequest),
    })?;
    policy.group_name = Some(group.name.clone());
    let patch_summary = patch_summary(&policy.mutation_plan);
    apply_routing_mutation_plan(&mut body, &mut header_map, &policy.mutation_plan)?;
    let mut trace = build_routing_trace_seed(&policy, api_format);
    trace.client_request_patch_summary = patch_summary.clone();

    Ok(Json(json!({
        "group": routing_group_payload(&group),
        "policy": policy,
        "trace_seed": trace,
        "patch_summary": patch_summary,
        "mutated_body": body,
        "mutated_headers": header_map_payload(&header_map),
        "candidate_preview": {
            "status": "policy_only",
            "ranking_overlay": policy.ranking_overlay,
            "note": "full candidate preview is produced by runtime materialization once provider/key catalogs are enumerated"
        }
    }))
    .into_response())
}

async fn list_bindings(State(state): State<AppState>, admin: AdminContext) -> AdminResult {
    if let Some(response) = unavailable(&state, false) {
        return Ok(response);
    }
    let query = routing_binding_query(admin.query_string())?;
    let bindings = state.list_routing_group_bindings(&query).await?;
    Ok(Json(json!({
        "items": bindings.iter().map(routing_group_binding_payload).collect::<Vec<_>>(),
        "total": bindings.len(),
    }))
    .into_response())
}

async fn create_binding(State(state): State<AppState>, body: Bytes) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let payload = parse_json_body::<CreateBindingRequest>(&body)?;
    let now = current_unix_secs() as i64;
    let record = CreateRoutingGroupBindingRecord {
        id: payload.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        group_id: payload.group_id,
        subject_type: payload.subject_type,
        subject_id: payload.subject_id,
        is_default: payload.is_default,
        allow_explicit_select: payload.allow_explicit_select,
        created_at: now,
        updated_at: now,
    };
    let Some(created) = state.create_routing_group_binding(record).await? else {
        return Ok(data_unavailable());
    };
    Ok(attach_admin_audit_response(
        Json(routing_group_binding_payload(&created)).into_response(),
        "admin_routing_group_binding_created",
        "create_routing_group_binding",
        "routing_group_binding",
        &created.id,
    ))
}

async fn update_binding(
    State(state): State<AppState>,
    AdminPath(binding_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    let patch = build_routing_binding_update_patch(&body)?;
    let Some(updated) = state
        .update_routing_group_binding(&binding_id, patch)
        .await?
    else {
        return Ok(binding_not_found(&binding_id));
    };
    Ok(attach_admin_audit_response(
        Json(routing_group_binding_payload(&updated)).into_response(),
        "admin_routing_group_binding_updated",
        "update_routing_group_binding",
        "routing_group_binding",
        &updated.id,
    ))
}

async fn delete_binding(
    State(state): State<AppState>,
    AdminPath(binding_id): AdminPath<String>,
) -> AdminResult {
    if let Some(response) = unavailable(&state, true) {
        return Ok(response);
    }
    if !state.delete_routing_group_binding(&binding_id).await? {
        return Ok(binding_not_found(&binding_id));
    }
    Ok(attach_admin_audit_response(
        http::StatusCode::NO_CONTENT.into_response(),
        "admin_routing_group_binding_deleted",
        "delete_routing_group_binding",
        "routing_group_binding",
        &binding_id,
    ))
}

fn build_routing_group_update_patch(
    request_body: &[u8],
) -> Result<UpdateRoutingGroupRecord, GatewayError> {
    let raw = parse_json_value_body(request_body)?;
    let Some(object) = raw.as_object() else {
        return Err(bad_request_error("request body must be a JSON object"));
    };
    let mut patch = UpdateRoutingGroupRecord {
        updated_at: current_unix_secs() as i64,
        ..UpdateRoutingGroupRecord::default()
    };
    if let Some(value) = object.get("expected_version") {
        patch.expected_version = Some(required_i64(value, "expected_version")?);
    }
    if let Some(value) = object.get("name") {
        patch.name = Some(required_string(value, "name")?);
    }
    if let Some(value) = object.get("description") {
        patch.description = Some(optional_string(value, "description")?);
    }
    if let Some(value) = object.get("enabled") {
        patch.enabled = Some(required_bool(value, "enabled")?);
    }
    if let Some(value) = object.get("is_system_default") {
        patch.is_system_default = Some(required_bool(value, "is_system_default")?);
    }
    if let Some(value) = object.get("sort_order") {
        patch.sort_order = Some(required_i64(value, "sort_order")?.max(0));
    }
    if let Some(value) = object.get("config_json") {
        validate_config_json(value)?;
        patch.config_json = Some(value.clone());
        patch.version = object
            .get("version")
            .and_then(Value::as_i64)
            .or(Some(current_unix_secs() as i64));
    } else if let Some(value) = object.get("version") {
        patch.version = Some(required_i64(value, "version")?.max(1));
    }
    if let Some(value) = object.get("published_at") {
        patch.published_at = Some(optional_i64(value, "published_at")?);
    }
    Ok(patch)
}

fn build_routing_binding_update_patch(
    request_body: &[u8],
) -> Result<UpdateRoutingGroupBindingRecord, GatewayError> {
    let raw = parse_json_value_body(request_body)?;
    let Some(object) = raw.as_object() else {
        return Err(bad_request_error("request body must be a JSON object"));
    };
    let mut patch = UpdateRoutingGroupBindingRecord {
        updated_at: current_unix_secs() as i64,
        ..UpdateRoutingGroupBindingRecord::default()
    };
    if let Some(value) = object.get("group_id") {
        patch.group_id = Some(required_string(value, "group_id")?);
    }
    if let Some(value) = object.get("subject_type") {
        patch.subject_type = Some(routing_subject_from_value(value)?);
    }
    if let Some(value) = object.get("subject_id") {
        patch.subject_id = Some(required_string(value, "subject_id")?);
    }
    if let Some(value) = object.get("is_default") {
        patch.is_default = Some(required_bool(value, "is_default")?);
    }
    if let Some(value) = object.get("allow_explicit_select") {
        patch.allow_explicit_select = Some(required_bool(value, "allow_explicit_select")?);
    }
    Ok(patch)
}

fn routing_binding_query(query: Option<&str>) -> Result<RoutingGroupBindingQuery, GatewayError> {
    let subject_type = query_param_value(query, "subject_type")
        .map(|value| routing_subject_from_str(&value))
        .transpose()?;
    Ok(RoutingGroupBindingQuery {
        group_id: query_param_value(query, "group_id"),
        subject_type,
        subject_id: query_param_value(query, "subject_id"),
    })
}

fn validate_config_json(value: &Value) -> Result<(), GatewayError> {
    if !value.is_object() {
        return Err(bad_request_error("config_json must be a JSON object"));
    }
    let config = serde_json::from_value::<RoutingGroupConfig>(value.clone())
        .map_err(|err| bad_request_error(format!("config_json is invalid: {err}")))?;
    validate_routing_group_config(&config)
        .map_err(|err| bad_request_error(format!("config_json is invalid: {err}")))
}

/// Routing validation errors use the legacy `{"error": {"message"}}` envelope.
fn parse_json_body<T>(request_body: &[u8]) -> Result<T, GatewayError>
where
    T: for<'de> Deserialize<'de>,
{
    serde_json::from_slice(request_body)
        .map_err(|err| bad_request_error(format!("request body must be valid JSON: {err}")))
}

fn parse_json_value_body(request_body: &[u8]) -> Result<Value, GatewayError> {
    parse_json_body::<Value>(request_body)
}

fn header_map_from_value(value: &Value) -> Result<HeaderMap, GatewayError> {
    let Some(object) = value.as_object() else {
        return Err(bad_request_error("headers must be a JSON object"));
    };
    let mut headers = HeaderMap::new();
    for (name, value) in object {
        let Some(value) = value.as_str() else {
            return Err(bad_request_error(format!(
                "header {name} must have a string value"
            )));
        };
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| bad_request_error(format!("header {name} has invalid name")))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|_| bad_request_error(format!("header {name} has invalid value")))?;
        headers.insert(header_name, header_value);
    }
    Ok(headers)
}

fn header_map_payload(headers: &HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_string(), value.to_string()))
        })
        .collect()
}

fn patch_summary(plan: &MutationPlan) -> RoutingPatchSummary {
    RoutingPatchSummary {
        body_paths: plan
            .body_patch
            .iter()
            .map(|operation| operation.path().to_string())
            .collect(),
        header_names: plan
            .header_patch
            .iter()
            .map(|operation| match operation {
                RoutingHeaderPatch::Set { name, .. } | RoutingHeaderPatch::Remove { name } => {
                    name.clone()
                }
            })
            .collect(),
        failed_action: None,
    }
}

fn routing_group_payload(group: &StoredRoutingGroup) -> Value {
    json!({
        "id": group.id,
        "name": group.name,
        "description": group.description,
        "enabled": group.enabled,
        "is_system_default": group.is_system_default,
        "sort_order": group.sort_order,
        "config_json": group.config_json,
        "version": group.version,
        "created_at": group.created_at,
        "updated_at": group.updated_at,
        "published_at": group.published_at,
    })
}

fn routing_group_binding_payload(binding: &StoredRoutingGroupBinding) -> Value {
    json!({
        "id": binding.id,
        "group_id": binding.group_id,
        "subject_type": binding.subject_type,
        "subject_id": binding.subject_id,
        "is_default": binding.is_default,
        "allow_explicit_select": binding.allow_explicit_select,
        "created_at": binding.created_at,
        "updated_at": binding.updated_at,
    })
}

fn routing_group_version_payload(version: &StoredRoutingGroupVersion) -> Value {
    json!({
        "id": version.id,
        "group_id": version.group_id,
        "version": version.version,
        "config_json": version.config_json,
        "created_at": version.created_at,
        "created_by": version.created_by,
    })
}

fn routing_subject_from_value(value: &Value) -> Result<RoutingGroupBindingSubject, GatewayError> {
    let Some(value) = value.as_str() else {
        return Err(bad_request_error("subject_type must be a string"));
    };
    routing_subject_from_str(value)
}

fn routing_subject_from_str(value: &str) -> Result<RoutingGroupBindingSubject, GatewayError> {
    match value.trim() {
        "user" => Ok(RoutingGroupBindingSubject::User),
        "api_key" => Ok(RoutingGroupBindingSubject::ApiKey),
        "user_group" => Ok(RoutingGroupBindingSubject::UserGroup),
        other => Err(bad_request_error(format!(
            "unsupported subject_type: {other}"
        ))),
    }
}

fn required_string(value: &Value, field: &str) -> Result<String, GatewayError> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| bad_request_error(format!("{field} must be a non-empty string")))
}

fn optional_string(value: &Value, field: &str) -> Result<Option<String>, GatewayError> {
    if value.is_null() {
        return Ok(None);
    }
    required_string(value, field).map(Some)
}

fn required_bool(value: &Value, field: &str) -> Result<bool, GatewayError> {
    value
        .as_bool()
        .ok_or_else(|| bad_request_error(format!("{field} must be a boolean")))
}

fn required_i64(value: &Value, field: &str) -> Result<i64, GatewayError> {
    value
        .as_i64()
        .ok_or_else(|| bad_request_error(format!("{field} must be an integer")))
}

fn optional_i64(value: &Value, field: &str) -> Result<Option<i64>, GatewayError> {
    if value.is_null() {
        return Ok(None);
    }
    required_i64(value, field).map(Some)
}

fn default_true() -> bool {
    true
}

fn default_api_format() -> String {
    "openai:chat".to_string()
}

fn bad_request_error(detail: impl Into<String>) -> GatewayError {
    GatewayError::Client {
        status: http::StatusCode::BAD_REQUEST,
        message: detail.into(),
    }
}
