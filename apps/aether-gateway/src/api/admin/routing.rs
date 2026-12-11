//! `/api/admin/routing/{groups,bindings}`: routing profile groups, their
//! published versions, dry runs and subject bindings.
//!
//! Body validation errors keep the legacy `{"error": {"message"}}` envelope;
//! missing resources and backend availability answer `{"detail"}`.

use std::collections::BTreeMap;
use std::sync::Arc;

use aether_common::routing::{
    validate_routing_group_config, MutationPlan, RoutingGroupConfig, RoutingHeaderPatch,
    RoutingPatchSummary, RoutingRulePhase,
};
use aether_db::routing_groups::{
    subject_from_str, BindingFilter, BindingPatch, GroupPatch, Lookup, RoutingGroup,
    RoutingGroupBinding, RoutingGroupVersion, RoutingGroups, Subject, VERSION_CONFLICT,
};
use aether_db::DataLayerError;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, Path, Query};
use crate::clock::current_unix_secs;
use crate::data::RoutingGroupCache;
use crate::handlers::shared::attach_admin_audit_response;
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

const UNAVAILABLE: &str = "routing profile data backend is unavailable";

fn cache(state: &AppState) -> ApiResult<&Arc<RoutingGroupCache>> {
    state
        .routing_groups()
        .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))
}

fn store(state: &AppState) -> ApiResult<RoutingGroups> {
    state
        .data
        .pg()
        .map(|pg| pg.routing_groups())
        .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))
}

fn group_not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("routing group {id} not found"))
}

fn binding_not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("routing group binding {id} not found"))
}

/// A `400 {"error": {"message"}}` validation error.
fn invalid(message: impl Into<String>) -> ApiError {
    GatewayError::Client {
        status: StatusCode::BAD_REQUEST,
        message: message.into(),
    }
    .into()
}

fn now() -> i64 {
    current_unix_secs() as i64
}

#[derive(Serialize)]
struct Items<T> {
    items: Vec<T>,
    total: usize,
}

impl<T> From<Vec<T>> for Items<T> {
    fn from(items: Vec<T>) -> Self {
        Self {
            total: items.len(),
            items,
        }
    }
}

fn audited(
    payload: impl IntoResponse,
    event: &'static str,
    action: &'static str,
    target_type: &'static str,
    target_id: &str,
) -> Response {
    attach_admin_audit_response(
        payload.into_response(),
        event,
        action,
        target_type,
        target_id,
    )
}

fn parse_body<T: DeserializeOwned>(body: &[u8]) -> ApiResult<T> {
    serde_json::from_slice(body)
        .map_err(|err| invalid(format!("request body must be valid JSON: {err}")))
}

fn validate_config(value: &Value) -> ApiResult<()> {
    if !value.is_object() {
        return Err(invalid("config_json must be a JSON object"));
    }
    serde_json::from_value::<RoutingGroupConfig>(value.clone())
        .map_err(|err| err.to_string())
        .and_then(|config| validate_routing_group_config(&config).map_err(|err| err.to_string()))
        .map_err(|err| invalid(format!("config_json is invalid: {err}")))
}

// ---- groups --------------------------------------------------------------

async fn list_groups(State(state): State<AppState>) -> ApiResult<Json<Items<RoutingGroup>>> {
    Ok(Json(cache(&state)?.list_groups().await?.into()))
}

async fn find_group(state: &AppState, id: &str) -> ApiResult<RoutingGroup> {
    cache(state)?
        .find_group(Lookup::Id(id.to_owned()))
        .await?
        .ok_or_else(|| group_not_found(id))
}

async fn get_group(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Json<RoutingGroup>> {
    Ok(Json(find_group(&state, &group_id).await?))
}

#[derive(Deserialize)]
struct CreateGroup {
    id: Option<String>,
    name: String,
    description: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    is_system_default: bool,
    #[serde(default)]
    sort_order: i64,
    config_json: Option<Value>,
}

fn default_true() -> bool {
    true
}

async fn create_group(State(state): State<AppState>, body: Bytes) -> ApiResult<Response> {
    let store = store(&state)?;
    let request: CreateGroup = parse_body(&body)?;
    let config_json = request.config_json.unwrap_or_else(|| json!({}));
    validate_config(&config_json)?;
    let now = now();
    let group = RoutingGroup {
        id: request.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: request.name,
        description: request.description,
        enabled: request.enabled,
        is_system_default: request.is_system_default,
        sort_order: request.sort_order.max(0),
        config_json,
        version: 1,
        created_at: now,
        updated_at: now,
        published_at: None,
    };
    if group.id.trim().is_empty() || group.name.trim().is_empty() {
        return Err(invalid("id and name must not be empty"));
    }
    store.create_group(&group).await?;
    state.invalidate_provider_routing_caches();
    let id = group.id.clone();
    Ok(audited(
        Json(group),
        "admin_routing_group_created",
        "create_routing_group",
        "routing_group",
        &id,
    ))
}

async fn save_group(state: &AppState, id: &str, patch: GroupPatch) -> ApiResult<RoutingGroup> {
    let updated = store(state)?
        .update_group(id, patch)
        .await
        .map_err(|error| match error {
            DataLayerError::InvalidInput(message) if message == VERSION_CONFLICT => {
                GatewayError::Client {
                    status: StatusCode::CONFLICT,
                    message: "策略分组已被修改，请刷新后重试".into(),
                }
                .into()
            }
            other => ApiError::from(other),
        })?;
    state.invalidate_provider_routing_caches();
    updated.ok_or_else(|| group_not_found(id))
}

async fn update_group(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    store(&state)?;
    let patch = group_patch(&Fields::parse(&body)?)?;
    let updated = save_group(&state, &group_id, patch).await?;
    let id = updated.id.clone();
    Ok(audited(
        Json(updated),
        "admin_routing_group_updated",
        "update_routing_group",
        "routing_group",
        &id,
    ))
}

async fn delete_group(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Response> {
    if !store(&state)?.delete_group(&group_id).await? {
        return Err(group_not_found(&group_id));
    }
    state.invalidate_provider_routing_caches();
    Ok(audited(
        StatusCode::NO_CONTENT,
        "admin_routing_group_deleted",
        "delete_routing_group",
        "routing_group",
        &group_id,
    ))
}

async fn list_group_versions(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Json<Items<RoutingGroupVersion>>> {
    Ok(Json(cache(&state)?.list_versions(&group_id).await?.into()))
}

async fn publish_group(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult<Response> {
    let store = store(&state)?;
    let group = find_group(&state, &group_id).await?;
    validate_config(&group.config_json)?;
    let latest = cache(&state)?
        .list_versions(&group_id)
        .await?
        .iter()
        .map(|version| version.version)
        .max()
        .unwrap_or(0);
    let version = group.version.max(latest.saturating_add(1));
    let now = now();
    let updated = save_group(
        &state,
        &group_id,
        GroupPatch {
            expected_version: Some(group.version),
            version: Some(version),
            published_at: Some(Some(now)),
            updated_at: now,
            ..GroupPatch::default()
        },
    )
    .await?;
    store
        .create_version(&RoutingGroupVersion {
            id: Uuid::new_v4().to_string(),
            group_id: group_id.clone(),
            version,
            config_json: updated.config_json.clone(),
            created_at: now,
            created_by: None,
        })
        .await?;
    state.invalidate_provider_routing_caches();
    Ok(audited(
        Json(updated),
        "admin_routing_group_published",
        "publish_routing_group",
        "routing_group",
        &group_id,
    ))
}

#[derive(Deserialize)]
struct DryRun {
    model: String,
    resolved_model: Option<String>,
    #[serde(default = "default_api_format")]
    api_format: String,
    user_id: Option<String>,
    api_key_id: Option<String>,
    headers: Option<Value>,
    body: Option<Value>,
    phase: Option<RoutingRulePhase>,
}

fn default_api_format() -> String {
    "openai:chat".into()
}

async fn dry_run_group(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let group = find_group(&state, &group_id).await?;
    let request: DryRun = parse_body(&body)?;
    let model = request.model.trim();
    if model.is_empty() {
        return Err(ApiError::bad_request("model must not be empty"));
    }
    let resolved_model = request
        .resolved_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(model);
    let api_format = request.api_format.trim();
    let headers_json = request.headers.unwrap_or_else(|| json!({}));
    let mut headers = header_map(&headers_json)?;
    let mut body = request.body.unwrap_or_else(|| json!({}));
    let mut policy = resolve_gateway_routing_policy(GatewayRoutingPolicyInput {
        group_id: Some(group.id.as_str()),
        group_version: Some(group.version),
        group_config_json: &group.config_json,
        selection_source: "admin_dry_run",
        requested_model: model,
        resolved_model,
        api_format,
        user_id: request.user_id.as_deref(),
        api_key_id: request.api_key_id.as_deref(),
        headers: &headers_json,
        body: &body,
        phase: request.phase.unwrap_or(RoutingRulePhase::ClientRequest),
    })?;
    policy.group_name = Some(group.name.clone());
    let patch_summary = patch_summary(&policy.mutation_plan);
    apply_routing_mutation_plan(&mut body, &mut headers, &policy.mutation_plan)?;
    let mut trace = build_routing_trace_seed(&policy, api_format);
    trace.client_request_patch_summary = patch_summary.clone();
    let mutated_headers: BTreeMap<&str, &str> = headers
        .iter()
        .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
        .collect();
    Ok(Json(json!({
        "group": group,
        "policy": policy,
        "trace_seed": trace,
        "patch_summary": patch_summary,
        "mutated_body": body,
        "mutated_headers": mutated_headers,
        "candidate_preview": {
            "status": "policy_only",
            "ranking_overlay": policy.ranking_overlay,
            "note": "full candidate preview is produced by runtime materialization once provider/key catalogs are enumerated"
        }
    })))
}

fn header_map(value: &Value) -> ApiResult<HeaderMap> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid("headers must be a JSON object"))?;
    let mut headers = HeaderMap::new();
    for (name, value) in object {
        let value = value
            .as_str()
            .ok_or_else(|| invalid(format!("header {name} must have a string value")))?;
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| invalid(format!("header {name} has invalid name")))?;
        let value = HeaderValue::from_str(value)
            .map_err(|_| invalid(format!("header {name} has invalid value")))?;
        headers.insert(name, value);
    }
    Ok(headers)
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

// ---- bindings ------------------------------------------------------------

#[derive(Deserialize)]
struct BindingQuery {
    group_id: Option<String>,
    subject_type: Option<String>,
    subject_id: Option<String>,
}

fn subject(value: &str) -> ApiResult<Subject> {
    let value = value.trim();
    subject_from_str(value).ok_or_else(|| invalid(format!("unsupported subject_type: {value}")))
}

async fn list_bindings(
    State(state): State<AppState>,
    Query(query): Query<BindingQuery>,
) -> ApiResult<Json<Items<RoutingGroupBinding>>> {
    let cache = cache(&state)?;
    let filter = BindingFilter {
        group_id: query.group_id,
        subject_type: query.subject_type.as_deref().map(subject).transpose()?,
        subject_id: query.subject_id,
    };
    Ok(Json(cache.list_bindings(filter).await?.into()))
}

#[derive(Deserialize)]
struct CreateBinding {
    id: Option<String>,
    group_id: String,
    subject_type: Subject,
    subject_id: String,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    allow_explicit_select: bool,
}

async fn create_binding(State(state): State<AppState>, body: Bytes) -> ApiResult<Response> {
    let store = store(&state)?;
    let request: CreateBinding = parse_body(&body)?;
    let now = now();
    let binding = RoutingGroupBinding {
        id: request.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        group_id: request.group_id,
        subject_type: request.subject_type,
        subject_id: request.subject_id,
        is_default: request.is_default,
        allow_explicit_select: request.allow_explicit_select,
        created_at: now,
        updated_at: now,
    };
    if [&binding.id, &binding.group_id, &binding.subject_id]
        .iter()
        .any(|value| value.trim().is_empty())
    {
        return Err(invalid("id, group_id and subject_id must not be empty"));
    }
    store.create_binding(&binding).await?;
    state.invalidate_provider_routing_caches();
    let id = binding.id.clone();
    Ok(audited(
        Json(binding),
        "admin_routing_group_binding_created",
        "create_routing_group_binding",
        "routing_group_binding",
        &id,
    ))
}

async fn update_binding(
    State(state): State<AppState>,
    Path(binding_id): Path<String>,
    body: Bytes,
) -> ApiResult<Response> {
    let store = store(&state)?;
    let fields = Fields::parse(&body)?;
    let patch = BindingPatch {
        group_id: fields.get("group_id", Fields::string)?,
        subject_type: fields
            .get("subject_type", |value| {
                value.as_str().map(subject).ok_or("a string")
            })?
            .transpose()?,
        subject_id: fields.get("subject_id", Fields::string)?,
        is_default: fields.get("is_default", Fields::boolean)?,
        allow_explicit_select: fields.get("allow_explicit_select", Fields::boolean)?,
        updated_at: now(),
    };
    let updated = store
        .update_binding(&binding_id, patch)
        .await?
        .ok_or_else(|| binding_not_found(&binding_id))?;
    state.invalidate_provider_routing_caches();
    Ok(audited(
        Json(updated),
        "admin_routing_group_binding_updated",
        "update_routing_group_binding",
        "routing_group_binding",
        &binding_id,
    ))
}

async fn delete_binding(
    State(state): State<AppState>,
    Path(binding_id): Path<String>,
) -> ApiResult<Response> {
    if !store(&state)?.delete_binding(&binding_id).await? {
        return Err(binding_not_found(&binding_id));
    }
    state.invalidate_provider_routing_caches();
    Ok(audited(
        StatusCode::NO_CONTENT,
        "admin_routing_group_binding_deleted",
        "delete_routing_group_binding",
        "routing_group_binding",
        &binding_id,
    ))
}

// ---- PATCH bodies --------------------------------------------------------

/// A PATCH body: present fields are type-checked one by one.
struct Fields(Map<String, Value>);

impl Fields {
    fn parse(body: &[u8]) -> ApiResult<Self> {
        match parse_body(body)? {
            Value::Object(object) => Ok(Self(object)),
            _ => Err(invalid("request body must be a JSON object")),
        }
    }

    /// `parse` returns the expected kind (e.g. `"a boolean"`) on mismatch.
    fn get<T>(
        &self,
        field: &str,
        parse: impl Fn(&Value) -> Result<T, &'static str>,
    ) -> ApiResult<Option<T>> {
        self.0
            .get(field)
            .map(|value| parse(value).map_err(|kind| invalid(format!("{field} must be {kind}"))))
            .transpose()
    }

    fn string(value: &Value) -> Result<String, &'static str> {
        value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or("a non-empty string")
    }

    fn boolean(value: &Value) -> Result<bool, &'static str> {
        value.as_bool().ok_or("a boolean")
    }

    fn integer(value: &Value) -> Result<i64, &'static str> {
        value.as_i64().ok_or("an integer")
    }

    fn nullable<T>(
        parse: fn(&Value) -> Result<T, &'static str>,
    ) -> impl Fn(&Value) -> Result<Option<T>, &'static str> {
        move |value| match value {
            Value::Null => Ok(None),
            value => parse(value).map(Some),
        }
    }
}

fn group_patch(fields: &Fields) -> ApiResult<GroupPatch> {
    let config_json = fields.get("config_json", |value| Ok(value.clone()))?;
    let version = match &config_json {
        Some(config) => {
            validate_config(config)?;
            // A config change takes the requested version, else a fresh one.
            Some(
                fields
                    .0
                    .get("version")
                    .and_then(Value::as_i64)
                    .unwrap_or_else(now),
            )
        }
        None => fields.get("version", Fields::integer)?.map(|v| v.max(1)),
    };
    Ok(GroupPatch {
        expected_version: fields.get("expected_version", Fields::integer)?,
        name: fields.get("name", Fields::string)?,
        description: fields.get("description", Fields::nullable(Fields::string))?,
        enabled: fields.get("enabled", Fields::boolean)?,
        is_system_default: fields.get("is_system_default", Fields::boolean)?,
        sort_order: fields.get("sort_order", Fields::integer)?,
        config_json,
        version,
        published_at: fields.get("published_at", Fields::nullable(Fields::integer))?,
        updated_at: now(),
    })
}

// ---- bootstrap -----------------------------------------------------------

impl AppState {
    /// Creates an enabled system-default routing group from the routing
    /// defaults when none exists. Returns the created group, if any.
    pub async fn ensure_system_default_routing_group(
        &self,
    ) -> Result<Option<RoutingGroup>, std::io::Error> {
        self.create_default_routing_group()
            .await
            .map_err(|err| std::io::Error::other(format!("{err:?}")))
    }

    async fn create_default_routing_group(&self) -> Result<Option<RoutingGroup>, DataLayerError> {
        const NAME: &str = "system-default";
        let (Some(cache), Some(pg)) = (self.routing_groups(), self.data.pg()) else {
            return Ok(None);
        };
        if cache.find_group(Lookup::SystemDefault).await?.is_some() {
            return Ok(None);
        }
        let config_json = serde_json::to_value(RoutingGroupConfig::default())
            .map_err(|err| DataLayerError::UnexpectedValue(err.to_string()))?;
        let name = match cache.find_group(Lookup::Name(NAME.into())).await? {
            Some(_) => format!("{NAME}-{}", &Uuid::new_v4().simple().to_string()[..8]),
            None => NAME.into(),
        };
        let now = now();
        let group = RoutingGroup {
            id: Uuid::new_v4().to_string(),
            name,
            description: Some("系统默认调度策略".into()),
            enabled: true,
            is_system_default: true,
            sort_order: 0,
            config_json,
            version: 1,
            created_at: now,
            updated_at: now,
            published_at: Some(now),
        };
        pg.routing_groups().create_group(&group).await?;
        self.invalidate_provider_routing_caches();
        Ok(Some(group))
    }
}
