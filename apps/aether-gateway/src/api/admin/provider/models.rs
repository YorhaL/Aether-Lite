//! `/api/admin/providers/{provider_id}/models…`: the models a provider serves,
//! each bound to a global model whose pricing and capabilities it inherits.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::{AdminProviderModelListQuery, StoredAdminProviderModel};
use axum::extract::State;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::write::{
    model_repository_error, now_unix_secs, plain_provider_model_record,
    AdminProviderModelCreateRequest, AdminProviderModelUpdatePatch,
};
use super::{find_provider, first_tier_price, rfc3339_or_now, Db, Paging};
use crate::api::admin::shared::{
    deserialize_optional_f64_from_number_or_string as num_or_str, normalize_json_object,
};
use crate::api::http::{ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::AppState;

const EMBEDDING_API_FORMATS: &[&str] = &["openai:embedding", "gemini:embedding"];

fn contains_string(value: &Value, expected: &str) -> bool {
    match value {
        Value::String(value) => value.trim().eq_ignore_ascii_case(expected),
        Value::Array(values) => values.iter().any(|value| contains_string(value, expected)),
        Value::Object(object) => object
            .values()
            .any(|value| contains_string(value, expected)),
        _ => false,
    }
}

/// Whether capability or config metadata marks a model as an embedding model.
pub(super) fn embedding_metadata(value: &Value) -> bool {
    value
        .get("embedding")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || contains_string(value, "embedding")
        || EMBEDDING_API_FORMATS
            .iter()
            .any(|format| contains_string(value, format))
}

pub(super) fn effective_input_price(model: &StoredAdminProviderModel) -> Option<f64> {
    effective_price(model, "input_price_per_1m")
}

pub(super) fn effective_output_price(model: &StoredAdminProviderModel) -> Option<f64> {
    effective_price(model, "output_price_per_1m")
}

fn effective_price(model: &StoredAdminProviderModel, field: &str) -> Option<f64> {
    first_tier_price(model.tiered_pricing.as_ref(), field)
        .or_else(|| first_tier_price(model.global_model_default_tiered_pricing.as_ref(), field))
}

/// The model's own flag, else the global model's config flag of the same name.
pub(super) fn effective_capability(model: &StoredAdminProviderModel, capability: &str) -> bool {
    let explicit = match capability {
        "vision" => model.supports_vision,
        "function_calling" => model.supports_function_calling,
        "streaming" => model.supports_streaming,
        "extended_thinking" => model.supports_extended_thinking,
        "image_generation" => model.supports_image_generation,
        "embedding" => {
            return [
                &model.config,
                &model.global_model_supported_capabilities,
                &model.global_model_config,
            ]
            .into_iter()
            .any(|value| value.as_ref().is_some_and(embedding_metadata))
        }
        _ => return false,
    };
    explicit.unwrap_or_else(|| {
        model
            .global_model_config
            .as_ref()
            .and_then(|config| config.get(capability))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    })
}

pub(super) fn effective_price_per_request(model: &StoredAdminProviderModel) -> Option<f64> {
    model
        .price_per_request
        .or(model.global_model_default_price_per_request)
}

pub(super) fn effective_tiered_pricing(model: &StoredAdminProviderModel) -> Option<Value> {
    model
        .tiered_pricing
        .clone()
        .or_else(|| model.global_model_default_tiered_pricing.clone())
}

fn merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                match base.get_mut(&key) {
                    Some(existing) => merge(existing, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, overlay) => *base = overlay,
    }
}

fn model_view(model: &StoredAdminProviderModel, now: u64) -> Value {
    let mut config = model
        .global_model_config
        .clone()
        .unwrap_or(Value::Object(Map::new()));
    if let Some(own) = model.config.clone() {
        merge(&mut config, own);
    }
    let effective_config = match config {
        Value::Null => None,
        Value::Object(map) if map.is_empty() => None,
        value => Some(value),
    };
    let capability = |name| effective_capability(model, name);
    json!({
        "id": model.id,
        "provider_id": model.provider_id,
        "global_model_id": model.global_model_id,
        "provider_model_name": model.provider_model_name,
        "provider_model_mappings": model.provider_model_mappings,
        "price_per_request": model.price_per_request,
        "tiered_pricing": model.tiered_pricing,
        "effective_tiered_pricing": effective_tiered_pricing(model),
        "effective_input_price": effective_input_price(model),
        "effective_output_price": effective_output_price(model),
        "effective_price_per_request": effective_price_per_request(model),
        "supports_vision": model.supports_vision,
        "supports_function_calling": model.supports_function_calling,
        "supports_streaming": model.supports_streaming,
        "supports_extended_thinking": model.supports_extended_thinking,
        "supports_image_generation": model.supports_image_generation,
        "supports_embedding": capability("embedding"),
        "effective_supports_vision": capability("vision"),
        "effective_supports_function_calling": capability("function_calling"),
        "effective_supports_streaming": capability("streaming"),
        "effective_supports_extended_thinking": capability("extended_thinking"),
        "effective_supports_image_generation": capability("image_generation"),
        "effective_supports_embedding": capability("embedding"),
        "is_active": model.is_active,
        "is_available": model.is_available,
        "config": model.config,
        "effective_config": effective_config,
        "global_model_name": model.global_model_name,
        "global_model_display_name": model.global_model_display_name,
        "created_at": rfc3339_or_now(model.created_at_unix_ms, now),
        "updated_at": rfc3339_or_now(model.updated_at_unix_secs, now),
    })
}

fn views(models: &[StoredAdminProviderModel]) -> Value {
    let now = now_unix_secs();
    Value::Array(models.iter().map(|model| model_view(model, now)).collect())
}

pub(super) async fn list(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<Value>> {
    find_provider(&state, &provider_id).await?;
    let mut models = state
        .list_admin_provider_models(&AdminProviderModelListQuery {
            provider_id,
            is_active: paging.is_active,
            offset: paging.skip(),
            limit: paging.limit(500),
        })
        .await?;
    models.sort_by(|a, b| (&a.provider_model_name, &a.id).cmp(&(&b.provider_model_name, &b.id)));
    Ok(Json(views(&models)))
}

pub(super) async fn detail(
    State(state): State<AppState>,
    _: Db,
    Path((provider_id, model_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let not_found = || ApiError::not_found(format!("Model {model_id} 不存在"));
    find_provider(&state, &provider_id)
        .await
        .map_err(|_| not_found())?;
    let model = state
        .get_admin_provider_model(&provider_id, &model_id)
        .await?
        .ok_or_else(not_found)?;
    Ok(Json(model_view(&model, now_unix_secs())))
}

pub(super) async fn create(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(payload): Json<AdminProviderModelCreateRequest>,
) -> ApiResult<Json<Value>> {
    find_provider(&state, &provider_id).await?;
    let record = state
        .build_admin_provider_model_create_record(&provider_id, payload)
        .await
        .map_err(ApiError::bad_request)?;
    let created = state
        .create_admin_provider_model(&record)
        .await?
        .ok_or_else(|| super::write_failed("创建模型失败"))?;
    Ok(Json(model_view(&created, now_unix_secs())))
}

pub(super) async fn update(
    State(state): State<AppState>,
    _: Db,
    Path((provider_id, model_id)): Path<(String, String)>,
    Json(patch): Json<AdminProviderModelUpdatePatch>,
) -> ApiResult<Json<Value>> {
    let not_found = || ApiError::not_found(format!("Model {model_id} 不存在"));
    find_provider(&state, &provider_id).await?;
    let existing = state
        .get_admin_provider_model(&provider_id, &model_id)
        .await?
        .ok_or_else(not_found)?;
    let record = state
        .build_admin_provider_model_update_record(&existing, patch)
        .await
        .map_err(ApiError::bad_request)?;
    let updated = state
        .update_admin_provider_model(&record)
        .await?
        .ok_or_else(not_found)?;
    Ok(Json(model_view(&updated, now_unix_secs())))
}

pub(super) async fn delete(
    State(state): State<AppState>,
    _: Db,
    Path((provider_id, model_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let not_found = || ApiError::not_found(format!("Model {model_id} 不存在"));
    let existing = state
        .get_admin_provider_model(&provider_id, &model_id)
        .await?
        .ok_or_else(not_found)?;
    if !state
        .delete_admin_provider_model(&provider_id, &model_id)
        .await?
    {
        return Err(not_found());
    }
    let message = format!(
        "Model '{}' deleted successfully",
        existing.provider_model_name
    );
    Ok(Json(json!({ "message": message })))
}

/// A batch of models to create; at most 100, with unique non-empty names.
pub(super) struct ModelBatch(Vec<AdminProviderModelCreateRequest>);

impl<'de> Deserialize<'de> for ModelBatch {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self)
    }
}

impl JsonBody for ModelBatch {
    const INVALID: &'static str = "请求体必须是合法的 JSON 数组";
}

const MAX_BATCH: usize = 100;

fn validate_batch(
    mut payloads: Vec<AdminProviderModelCreateRequest>,
) -> Result<Vec<AdminProviderModelCreateRequest>, String> {
    if payloads.len() > MAX_BATCH {
        return Err(format!("批量创建模型最多支持 {MAX_BATCH} 条"));
    }
    let mut seen = BTreeSet::new();
    for payload in &mut payloads {
        let name = payload.provider_model_name.trim().to_string();
        if name.is_empty() {
            return Err("provider_model_name 不能为空".to_string());
        }
        if !seen.insert(name.clone()) {
            return Err(format!("批量请求中包含重复模型 {name}"));
        }
        payload.provider_model_name = name;
    }
    Ok(payloads)
}

/// Creates the models the provider does not have yet. Every item is validated
/// before the first write, so a bad item never leaves a partial batch behind.
pub(super) async fn batch_create(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(ModelBatch(payloads)): Json<ModelBatch>,
) -> ApiResult<Json<Value>> {
    find_provider(&state, &provider_id).await?;
    let payloads = validate_batch(payloads).map_err(ApiError::bad_request)?;
    let existing = state
        .list_all_admin_provider_models(&provider_id)
        .await?
        .into_iter()
        .map(|model| model.provider_model_name)
        .collect::<BTreeSet<_>>();
    let mut staged = Vec::new();
    for payload in payloads {
        if existing.contains(&payload.provider_model_name) {
            continue;
        }
        let record = state
            .build_admin_provider_model_create_record(&provider_id, payload)
            .await
            .map_err(ApiError::bad_request)?;
        staged.push(record);
    }
    let mut created = Vec::with_capacity(staged.len());
    for record in staged {
        let model = state
            .create_admin_provider_model(&record)
            .await?
            .ok_or_else(|| super::write_failed("批量创建模型失败"))?;
        created.push(model);
    }
    Ok(Json(views(&created)))
}

/// One provider model per global model, as candidates to copy from.
pub(super) async fn available_source(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let mut by_global_model = BTreeMap::new();
    for model in state
        .list_admin_provider_available_source_models(&provider.id)
        .await?
    {
        by_global_model
            .entry(model.global_model_id.clone())
            .or_insert(model);
    }
    let mut models = by_global_model.into_values().collect::<Vec<_>>();
    models.sort_by(|a, b| a.global_model_name.cmp(&b.global_model_name));
    let models = models
        .iter()
        .map(|model| {
            json!({
                "global_model_name": model.global_model_name,
                "display_name": model.global_model_display_name,
                "provider_model_name": model.provider_model_name,
                "model_id": model.id,
                "price": {
                    "input_price_per_1m": effective_input_price(model),
                    "output_price_per_1m": effective_output_price(model),
                    "cache_creation_price_per_1m": null,
                    "cache_read_price_per_1m": null,
                    "price_per_request": effective_price_per_request(model),
                },
                "capabilities": {
                    "supports_vision": effective_capability(model, "vision"),
                    "supports_function_calling": effective_capability(model, "function_calling"),
                    "supports_streaming": effective_capability(model, "streaming"),
                    "supports_embedding": effective_capability(model, "embedding"),
                },
                "is_active": model.is_active,
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "total": models.len(), "models": models })))
}

#[derive(Deserialize)]
pub(super) struct AssignGlobalModels {
    global_model_ids: Vec<String>,
}

impl JsonBody for AssignGlobalModels {
    const INVALID: &'static str = super::INVALID_OBJECT;
}

/// Binds global models to the provider under their own names.
pub(super) async fn assign_global(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(body): Json<AssignGlobalModels>,
) -> ApiResult<Json<Value>> {
    find_provider(&state, &provider_id).await?;
    let assigned = state
        .list_all_admin_provider_models(&provider_id)
        .await
        .map_err(|_| {
            ApiError::bad_request(model_repository_error(
                "list_provider_models_for_assignment",
            ))
        })?
        .into_iter()
        .map(|model| model.global_model_id)
        .collect::<BTreeSet<_>>();
    let (mut success, mut errors) = (Vec::new(), Vec::new());
    for id in body
        .global_model_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
    {
        let model = match state.resolve_admin_global_model_by_id_or_err(id).await {
            Ok(model) => model,
            Err(error) => {
                errors.push(json!({ "global_model_id": id, "error": error }));
                continue;
            }
        };
        if assigned.contains(&model.id) {
            errors.push(json!({ "global_model_id": model.id, "error": "Model already exists" }));
            continue;
        }
        let record = plain_provider_model_record(&provider_id, &model.id, &model.name, None, None)
            .map_err(ApiError::bad_request)?;
        match state.create_admin_provider_model(&record).await {
            Ok(Some(created)) => success.push(json!({
                "global_model_id": model.id,
                "global_model_name": model.name,
                "provider_model_id": created.id,
            })),
            Ok(None) => errors.push(json!({
                "global_model_id": model.id,
                "error": "Create provider model failed",
            })),
            Err(_) => errors.push(json!({
                "global_model_id": model.id,
                "error": model_repository_error("create_provider_model_for_assignment"),
            })),
        }
    }
    Ok(Json(json!({ "success": success, "errors": errors })))
}

#[derive(Deserialize)]
pub(super) struct ImportModels {
    model_ids: Vec<String>,
    tiered_pricing: Option<Value>,
    #[serde(default, deserialize_with = "num_or_str")]
    price_per_request: Option<f64>,
}

impl JsonBody for ImportModels {
    const INVALID: &'static str = super::INVALID_OBJECT;
}

/// Creates provider models for upstream model ids, creating missing global
/// models (free by default) along the way.
pub(super) async fn import_from_upstream(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(body): Json<ImportModels>,
) -> ApiResult<Json<Value>> {
    use aether_db::repository::global_models::CreateAdminGlobalModelRecord;

    find_provider(&state, &provider_id).await?;
    let tiered_pricing = normalize_json_object(body.tiered_pricing, "tiered_pricing")
        .map_err(ApiError::bad_request)?;
    let repository_error = |operation| ApiError::bad_request(model_repository_error(operation));
    let mut existing = state
        .list_all_admin_provider_models(&provider_id)
        .await
        .map_err(|_| repository_error("list_provider_models_for_import"))?
        .into_iter()
        .map(|model| (model.provider_model_name.clone(), model))
        .collect::<BTreeMap<_, _>>();
    let (mut success, mut errors) = (Vec::new(), Vec::new());
    for raw in &body.model_ids {
        let name = raw.trim();
        if name.is_empty() || name.len() > 100 {
            errors.push(json!({
                "model_id": if name.is_empty() { "<empty>" } else { name },
                "error": "Invalid model_id: must be 1-100 characters",
            }));
            continue;
        }
        if let Some(model) = existing.get(name) {
            success.push(json!({
                "model_id": name,
                "global_model_id": model.global_model_id,
                "global_model_name": model.global_model_name,
                "provider_model_id": model.id,
                "created_global_model": false,
            }));
            continue;
        }
        let found = state
            .get_admin_global_model_by_name(name)
            .await
            .map_err(|_| repository_error("lookup_global_model_for_import"))?;
        let (global_model, created_global_model) = match found {
            Some(model) => (model, false),
            None => {
                let pricing = tiered_pricing.clone().unwrap_or_else(|| {
                    json!({"tiers": [{"up_to": null, "input_price_per_1m": 0.0, "output_price_per_1m": 0.0}]})
                });
                let record = CreateAdminGlobalModelRecord::new(
                    Uuid::new_v4().to_string(),
                    name.to_string(),
                    name.to_string(),
                    true,
                    body.price_per_request,
                    Some(pricing),
                    None,
                    None,
                )
                .map_err(|err| ApiError::bad_request(err.to_string()))?;
                let created = state
                    .create_admin_global_model(&record)
                    .await
                    .map_err(|_| repository_error("create_global_model_for_import"))?;
                let Some(created) = created else {
                    errors.push(json!({ "model_id": name, "error": "Create GlobalModel failed" }));
                    continue;
                };
                (created, true)
            }
        };
        let record = plain_provider_model_record(
            &provider_id,
            &global_model.id,
            name,
            body.price_per_request,
            tiered_pricing.clone(),
        )
        .map_err(ApiError::bad_request)?;
        match state.create_admin_provider_model(&record).await {
            Ok(Some(created)) => {
                success.push(json!({
                    "model_id": name,
                    "global_model_id": global_model.id,
                    "global_model_name": global_model.name,
                    "provider_model_id": created.id,
                    "created_global_model": created_global_model,
                }));
                existing.insert(name.to_string(), created);
            }
            Ok(None) => {
                errors.push(json!({ "model_id": name, "error": "Create provider model failed" }))
            }
            Err(_) => errors.push(json!({
                "model_id": name,
                "error": model_repository_error("create_provider_model_for_import"),
            })),
        }
    }
    Ok(Json(json!({ "success": success, "errors": errors })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(name: &str) -> AdminProviderModelCreateRequest {
        serde_json::from_value(json!({ "provider_model_name": name, "global_model_id": "g" }))
            .expect("payload should deserialize")
    }

    #[test]
    fn model_batches_are_bounded_and_prevalidated() {
        let names = |n: usize| (0..n).map(|i| payload(&format!("m-{i}"))).collect();
        assert!(validate_batch(names(MAX_BATCH)).is_ok());
        assert!(validate_batch(names(MAX_BATCH + 1)).is_err());
        assert!(validate_batch(vec![payload("m"), payload(" m ")]).is_err());
        assert!(validate_batch(vec![payload("   ")]).is_err());
    }
}
