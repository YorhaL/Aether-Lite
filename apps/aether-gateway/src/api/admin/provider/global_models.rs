//! `/api/admin/models/global` and `/api/admin/models/catalog`: global models,
//! the providers serving them and their routing preview.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::{
    AdminGlobalModelListQuery, StoredAdminGlobalModel, StoredAdminProviderModel,
};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_scheduler_core::{
    is_provider_key_circuit_open_at, matches_model_mapping,
    provider_key_circuit_payload_is_active_open_at, provider_key_health_score,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use super::models::{
    effective_capability, effective_input_price, effective_output_price,
    effective_price_per_request, effective_tiered_pricing, embedding_metadata,
};
use super::write::{
    build_admin_global_model_update_record, now_unix_secs, plain_provider_model_record,
    AdminGlobalModelCreateRequest, AdminGlobalModelUpdatePatch,
};
use super::{first_tier_price, rfc3339_or_now, Db, Paging};
use crate::api::http::{ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::handlers::shared::{
    attach_admin_audit_response, json_string_list, masked_catalog_api_key_for_provider,
    provider_catalog_key_supports_format,
};
use crate::{AppState, GatewayError};

fn not_found(id: &str) -> ApiError {
    ApiError::not_found(format!("GlobalModel {id} 不存在"))
}

async fn find_global_model(state: &AppState, id: &str) -> ApiResult<StoredAdminGlobalModel> {
    state
        .resolve_admin_global_model_by_id_or_err(id)
        .await
        .map_err(ApiError::not_found)
}

fn model_view(model: &StoredAdminGlobalModel, now: u64) -> Value {
    json!({
        "id": model.id,
        "name": model.name,
        "display_name": model.display_name,
        "is_active": model.is_active,
        "default_price_per_request": model.default_price_per_request,
        "default_tiered_pricing": model.default_tiered_pricing,
        "supported_capabilities": json_string_list(model.supported_capabilities.as_ref()),
        "config": model.config,
        "provider_count": model.provider_count,
        "active_provider_count": model.active_provider_count,
        "usage_count": model.usage_count,
        "created_at": rfc3339_or_now(model.created_at_unix_ms, now),
        "updated_at": rfc3339_or_now(model.updated_at_unix_secs, now),
    })
}

/// Min/max effective token prices across providers, else the model defaults.
fn price_range(
    model: &StoredAdminGlobalModel,
    provider_models: &[StoredAdminProviderModel],
) -> Value {
    let range = |price: fn(&StoredAdminProviderModel) -> Option<f64>, field: &str| {
        let mut values = provider_models.iter().filter_map(price).collect::<Vec<_>>();
        if values.is_empty() {
            values.extend(first_tier_price(
                model.default_tiered_pricing.as_ref(),
                field,
            ));
        }
        let min = values.iter().copied().reduce(f64::min);
        (min, values.into_iter().reduce(f64::max))
    };
    let (min_input, max_input) = range(effective_input_price, "input_price_per_1m");
    let (min_output, max_output) = range(effective_output_price, "output_price_per_1m");
    json!({
        "min_input": min_input,
        "max_input": max_input,
        "min_output": min_output,
        "max_output": max_output,
    })
}

pub(super) async fn list(
    State(state): State<AppState>,
    _: Db,
    Query(paging): Query<Paging>,
) -> ApiResult<Json<Value>> {
    let page = state
        .list_admin_global_models(&AdminGlobalModelListQuery {
            offset: paging.skip(),
            limit: paging.limit(1000),
            is_active: paging.is_active,
            search: paging.search,
        })
        .await?;
    let mut models = page.items;
    models.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    let now = now_unix_secs();
    let models = models
        .iter()
        .map(|model| model_view(model, now))
        .collect::<Vec<_>>();
    Ok(Json(json!({ "models": models, "total": page.total })))
}

pub(super) async fn detail(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let model = state
        .get_admin_global_model_by_id(&id)
        .await?
        .ok_or_else(|| not_found(&id))?;
    let provider_models = state
        .list_admin_provider_models_by_global_model_id(&model.id)
        .await
        .unwrap_or_default();
    let mut view = model_view(&model, now_unix_secs());
    view["total_models"] = json!(provider_models.len());
    view["total_providers"] = json!(model.provider_count);
    view["price_range"] = price_range(&model, &provider_models);
    Ok(Json(view))
}

pub(super) async fn create(
    State(state): State<AppState>,
    _: Db,
    Json(payload): Json<AdminGlobalModelCreateRequest>,
) -> ApiResult<Response> {
    let record = state
        .build_admin_global_model_create_record(payload)
        .await
        .map_err(ApiError::bad_request)?;
    let created = state
        .create_admin_global_model(&record)
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin global model data unavailable"))?;
    Ok(attach_admin_audit_response(
        (
            StatusCode::CREATED,
            Json(model_view(&created, now_unix_secs())),
        )
            .into_response(),
        "admin_global_model_created",
        "create_global_model",
        "global_model",
        &created.id,
    ))
}

pub(super) async fn update(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
    Json(patch): Json<AdminGlobalModelUpdatePatch>,
) -> ApiResult<Response> {
    let existing = find_global_model(&state, &id).await?;
    let record =
        build_admin_global_model_update_record(&existing, patch).map_err(ApiError::bad_request)?;
    let updated = state
        .update_admin_global_model(&record)
        .await?
        .ok_or_else(|| not_found(&existing.id))?;
    Ok(attach_admin_audit_response(
        Json(model_view(&updated, now_unix_secs())).into_response(),
        "admin_global_model_updated",
        "update_global_model",
        "global_model",
        &updated.id,
    ))
}

pub(super) async fn delete(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let existing = find_global_model(&state, &id).await?;
    if !state.delete_admin_global_model(&existing.id).await? {
        return Err(not_found(&existing.id));
    }
    Ok(attach_admin_audit_response(
        StatusCode::NO_CONTENT.into_response(),
        "admin_global_model_deleted",
        "delete_global_model",
        "global_model",
        &existing.id,
    ))
}

/// At most 100 ids, trimmed and deduplicated; blank ids are kept so they fail per item.
fn batch_ids(ids: Vec<String>, field: &str) -> ApiResult<Vec<String>> {
    if ids.len() > 100 {
        return Err(ApiError::bad_request(format!("{field} 最多 100 个")));
    }
    let mut seen = BTreeSet::new();
    Ok(ids
        .into_iter()
        .filter_map(|id| match id.trim() {
            "" => Some(id),
            trimmed => seen
                .insert(trimmed.to_string())
                .then(|| trimmed.to_string()),
        })
        .collect())
}

#[derive(Deserialize)]
pub(super) struct BatchDelete {
    ids: Vec<String>,
}

impl JsonBody for BatchDelete {
    const INVALID: &'static str = super::INVALID_OBJECT;
}

pub(super) async fn batch_delete(
    State(state): State<AppState>,
    _: Db,
    Json(body): Json<BatchDelete>,
) -> ApiResult<Response> {
    let (mut success_count, mut failed) = (0usize, Vec::new());
    for id in batch_ids(body.ids, "ids")? {
        let existing = match id.trim() {
            "" => None,
            _ => state.get_admin_global_model_by_id(&id).await?,
        };
        match existing {
            None => failed.push(json!({ "id": id, "error": "not found" })),
            Some(model) if state.delete_admin_global_model(&model.id).await? => success_count += 1,
            Some(model) => failed.push(json!({ "id": model.id, "error": "delete failed" })),
        }
    }
    Ok(attach_admin_audit_response(
        Json(json!({ "success_count": success_count, "failed": failed })).into_response(),
        "admin_global_models_batch_deleted",
        "batch_delete_global_models",
        "global_models_batch",
        "batch",
    ))
}

#[derive(Deserialize)]
pub(super) struct AssignToProviders {
    provider_ids: Vec<String>,
    create_models: Option<bool>,
}

impl JsonBody for AssignToProviders {
    const INVALID: &'static str = super::INVALID_OBJECT;
}

fn debug_error(error: impl std::fmt::Debug) -> ApiError {
    ApiError::bad_request(format!("{error:?}"))
}

/// Binds the global model to each provider under its own name.
pub(super) async fn assign_to_providers(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
    Json(body): Json<AssignToProviders>,
) -> ApiResult<Response> {
    let provider_ids = batch_ids(body.provider_ids, "provider_ids")?;
    let model = state
        .resolve_admin_global_model_by_id_or_err(&id)
        .await
        .map_err(ApiError::bad_request)?;
    let known = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await
        .map_err(debug_error)?
        .into_iter()
        .map(|provider| provider.id)
        .collect::<BTreeSet<_>>();
    let (mut success, mut errors) = (Vec::new(), Vec::new());
    for provider_id in provider_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
    {
        let error = if !known.contains(provider_id) {
            Some("Provider not found")
        } else if state
            .list_all_admin_provider_models(provider_id)
            .await
            .map_err(debug_error)?
            .iter()
            .any(|existing| existing.global_model_id == model.id)
        {
            Some("Model already exists")
        } else if !body.create_models.unwrap_or(false) {
            Some("create_models disabled")
        } else {
            let record =
                plain_provider_model_record(provider_id, &model.id, &model.name, None, None)
                    .map_err(ApiError::bad_request)?;
            match state
                .create_admin_provider_model(&record)
                .await
                .map_err(debug_error)?
            {
                Some(created) => {
                    success.push(json!({
                        "provider_id": provider_id,
                        "provider_model_id": created.id,
                        "global_model_id": model.id,
                    }));
                    None
                }
                None => Some("Create provider model failed"),
            }
        };
        if let Some(error) = error {
            errors.push(json!({ "provider_id": provider_id, "error": error }));
        }
    }
    let payload = json!({
        "total_success": success.len(),
        "total_errors": errors.len(),
        "success": success,
        "errors": errors,
    });
    Ok(attach_admin_audit_response(
        Json(payload).into_response(),
        "admin_global_model_assigned_to_providers",
        "assign_global_model_to_providers",
        "global_model",
        &id,
    ))
}

/// The provider models of a global model, joined with their providers.
async fn provider_models_of(
    state: &AppState,
    model: &StoredAdminGlobalModel,
) -> Result<Vec<(StoredProviderCatalogProvider, StoredAdminProviderModel)>, GatewayError> {
    let models = state
        .list_admin_provider_models_by_global_model_id(&model.id)
        .await?;
    let ids = models
        .iter()
        .map(|m| m.provider_id.clone())
        .collect::<Vec<_>>();
    let providers = state
        .read_provider_catalog_providers_by_ids(&ids)
        .await?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    Ok(models
        .into_iter()
        .filter_map(|m| Some((providers.get(&m.provider_id)?.clone(), m)))
        .collect())
}

fn provider_entry(
    provider: &StoredProviderCatalogProvider,
    model: &StoredAdminProviderModel,
) -> Value {
    json!({
        "provider_id": provider.id,
        "provider_name": provider.name,
        "model_id": model.id,
        "target_model": model.provider_model_name,
        "input_price_per_1m": effective_input_price(model),
        "output_price_per_1m": effective_output_price(model),
        "price_per_request": effective_price_per_request(model),
        "effective_tiered_pricing": effective_tiered_pricing(model),
        "supports_vision": effective_capability(model, "vision"),
        "supports_function_calling": effective_capability(model, "function_calling"),
        "supports_streaming": effective_capability(model, "streaming"),
        "supports_embedding": effective_capability(model, "embedding"),
        "is_active": model.is_active,
    })
}

fn sort_by_provider_name(entries: &mut [Value]) {
    entries.sort_by(|a, b| {
        a["provider_name"]
            .as_str()
            .cmp(&b["provider_name"].as_str())
    });
}

pub(super) async fn providers(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let model = state
        .get_admin_global_model_by_id(&id)
        .await?
        .ok_or_else(|| not_found(&id))?;
    let mut providers = provider_models_of(&state, &model)
        .await
        .map_err(|_| not_found(&id))?
        .iter()
        .map(|(provider, model)| provider_entry(provider, model))
        .collect::<Vec<_>>();
    sort_by_provider_name(&mut providers);
    Ok(Json(
        json!({ "total": providers.len(), "providers": providers }),
    ))
}

/// Every active global model with its providers, price range and merged capabilities.
pub(super) async fn catalog(State(state): State<AppState>, _: Db) -> ApiResult<Json<Value>> {
    let unavailable = |_| ApiError::unavailable("Admin model catalog data unavailable");
    let query = AdminGlobalModelListQuery {
        offset: 0,
        limit: 10_000,
        is_active: Some(true),
        search: None,
    };
    let global_models = state
        .list_admin_global_models(&query)
        .await
        .map_err(unavailable)?;
    let providers = state
        .list_provider_catalog_providers(false)
        .await
        .map_err(|_| ApiError::unavailable("Admin model catalog data unavailable"))?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let mut models = Vec::new();
    for global in &global_models.items {
        let provider_models = state
            .list_admin_provider_models_by_global_model_id(&global.id)
            .await
            .unwrap_or_default();
        let flag = |name: &str| {
            global
                .config
                .as_ref()
                .and_then(|c| c.get(name))
                .and_then(Value::as_bool)
                == Some(true)
        };
        let mut capabilities = [
            ("supports_vision", flag("vision")),
            ("supports_function_calling", flag("function_calling")),
            ("supports_streaming", flag("streaming")),
            (
                "supports_embedding",
                [&global.supported_capabilities, &global.config]
                    .into_iter()
                    .any(|value| value.as_ref().is_some_and(embedding_metadata)),
            ),
        ];
        let mut entries = Vec::new();
        for model in &provider_models {
            let Some(provider) = providers.get(&model.provider_id) else {
                continue;
            };
            let mut entry = provider_entry(provider, model);
            for (name, supported) in &mut capabilities {
                *supported |= entry[*name] == true;
            }
            let tier_count = effective_tiered_pricing(model)
                .as_ref()
                .and_then(|pricing| pricing.get("tiers"))
                .and_then(Value::as_array)
                .map_or(1, Vec::len);
            entry["cache_creation_price_per_1m"] = Value::Null;
            entry["cache_read_price_per_1m"] = Value::Null;
            entry["cache_1h_creation_price_per_1m"] = Value::Null;
            entry["tier_count"] = json!(tier_count);
            entries.push(entry);
        }
        sort_by_provider_name(&mut entries);
        models.push(json!({
            "global_model_name": global.name,
            "display_name": global.display_name,
            "description": global.config.as_ref().and_then(|c| c.get("description")).and_then(Value::as_str),
            "total_providers": entries.len(),
            "providers": entries,
            "price_range": price_range(global, &provider_models),
            "capabilities": capabilities
                .into_iter()
                .map(|(name, supported)| (name.to_string(), Value::Bool(supported)))
                .collect::<serde_json::Map<_, _>>(),
        }));
    }
    models.sort_by(|a, b| {
        a["global_model_name"]
            .as_str()
            .cmp(&b["global_model_name"].as_str())
    });
    Ok(Json(json!({ "total": models.len(), "models": models })))
}

/// Names a key's `allowed_models` may use for this provider model.
fn routing_model_names(global_name: &str, model: &StoredAdminProviderModel) -> Vec<String> {
    let mappings = model
        .provider_model_mappings
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().or_else(|| item.get("name")?.as_str()));
    let mut names: Vec<String> = Vec::new();
    for name in [global_name, model.provider_model_name.as_str()]
        .into_iter()
        .chain(mappings)
        .map(str::trim)
    {
        if !name.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    }
    names
}

/// Keys without an allow-list serve every model.
fn key_allows(key: &StoredProviderCatalogKey, names: &[String], mappings: &[String]) -> bool {
    let allowed = json_string_list(key.allowed_models.as_ref());
    allowed.is_empty()
        || allowed
            .iter()
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
            .any(|allowed| {
                names.iter().any(|name| name.eq_ignore_ascii_case(allowed))
                    || mappings
                        .iter()
                        .any(|pattern| matches_model_mapping(pattern, allowed))
            })
}

fn routing_key(
    state: &AppState,
    key: &StoredProviderCatalogKey,
    endpoint: &StoredProviderCatalogEndpoint,
    now: u64,
) -> Value {
    let breakers = key
        .circuit_breaker_by_format
        .as_ref()
        .and_then(Value::as_object);
    let open_formats = breakers
        .into_iter()
        .flatten()
        .filter(|(_, value)| provider_key_circuit_payload_is_active_open_at(value, now))
        .map(|(format, _)| format.clone())
        .collect::<Vec<_>>();
    let next_probe_at = breakers
        .and_then(|entries| entries.get(&endpoint.api_format))
        .and_then(|value| value.get("next_probe_at"))
        .and_then(Value::as_str);
    json!({
        "id": key.id,
        "name": key.name,
        "masked_key": masked_catalog_api_key_for_provider(state, key),
        "is_active": key.is_active,
        "is_adaptive": key.rpm_limit.is_none(),
        "effective_rpm": key.learned_rpm_limit.or(key.rpm_limit),
        "allowed_models": json_string_list(key.allowed_models.as_ref()),
        "health_score": provider_key_health_score(key, &endpoint.api_format),
        "circuit_breaker_open": is_provider_key_circuit_open_at(key, &endpoint.api_format, now),
        "circuit_breaker_formats": open_formats,
        "next_probe_at": next_probe_at,
    })
}

async fn config_string(state: &AppState, key: &str, default: &str) -> String {
    state
        .read_system_config_json_value(key)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| default.to_string())
}

/// How requests for the global model would be routed: providers, endpoints and keys.
pub(super) async fn routing(
    State(state): State<AppState>,
    _: Db,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let global = state
        .get_admin_global_model_by_id(&id)
        .await?
        .ok_or_else(|| not_found(&id))?;
    let pairs = provider_models_of(&state, &global)
        .await
        .map_err(|_| not_found(&id))?;
    let ids = pairs.iter().map(|(p, _)| p.id.clone()).collect::<Vec<_>>();
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(&ids)
        .await
        .unwrap_or_default();
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(&ids)
        .await
        .unwrap_or_default();
    let mappings = json_string_list(global.config.as_ref().and_then(|c| c.get("model_mappings")));
    let now = now_unix_secs();

    let mut providers = Vec::new();
    for (provider, model) in &pairs {
        let names = routing_model_names(&global.name, model);
        let provider_endpoints = endpoints.iter().filter(|e| e.provider_id == provider.id);
        let mut endpoint_views = Vec::new();
        for endpoint in provider_endpoints.clone() {
            let mut endpoint_keys = keys
                .iter()
                .filter(|key| key.provider_id == provider.id)
                .filter(|key| provider_catalog_key_supports_format(key, &endpoint.api_format))
                .filter(|key| key_allows(key, &names, &mappings))
                .collect::<Vec<_>>();
            endpoint_keys
                .sort_by(|a, b| (a.internal_priority, &a.id).cmp(&(b.internal_priority, &b.id)));
            endpoint_views.push(json!({
                "id": endpoint.id,
                "api_format": endpoint.api_format,
                "base_url": endpoint.base_url,
                "custom_path": endpoint.custom_path,
                "is_active": endpoint.is_active,
                "total_keys": endpoint_keys.len(),
                "active_keys": endpoint_keys.iter().filter(|key| key.is_active).count(),
                "keys": endpoint_keys.iter().map(|key| routing_key(&state, key, endpoint, now)).collect::<Vec<_>>(),
            }));
        }
        providers.push(json!({
            "id": provider.id,
            "name": provider.name,
            "model_id": model.id,
            "provider_priority": provider.provider_priority,
            "is_active": provider.is_active,
            "provider_model_name": model.provider_model_name,
            "model_mappings": model.provider_model_mappings.as_ref().and_then(Value::as_array).cloned().unwrap_or_default(),
            "model_is_active": model.is_active,
            "total_endpoints": endpoint_views.len(),
            "active_endpoints": provider_endpoints.filter(|e| e.is_active).count(),
            "endpoints": endpoint_views,
        }));
    }
    providers.sort_by(|a, b| {
        a["provider_priority"]
            .as_i64()
            .cmp(&b["provider_priority"].as_i64())
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });

    // The whitelist the UI matches against comes from every active key with an
    // allow-list across all active providers, not only this model's providers.
    let active_providers = state
        .list_provider_catalog_providers(true)
        .await
        .unwrap_or_default();
    let active_ids = active_providers
        .iter()
        .map(|p| p.id.clone())
        .collect::<Vec<_>>();
    let active_keys = if active_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_keys_by_provider_ids(&active_ids)
            .await
            .unwrap_or_default()
    };
    let whitelist = active_keys
        .iter()
        .filter(|key| key.is_active)
        .filter_map(|key| {
            let allowed = json_string_list(key.allowed_models.as_ref());
            let provider = active_providers.iter().find(|p| p.id == key.provider_id);
            (!allowed.is_empty()).then(|| {
                json!({
                    "key_id": key.id,
                    "key_name": key.name,
                    "masked_key": masked_catalog_api_key_for_provider(&state, key),
                    "provider_id": key.provider_id,
                    "provider_name": provider.map(|p| p.name.as_str()).unwrap_or_default(),
                    "allowed_models": allowed,
                })
            })
        })
        .collect::<Vec<_>>();
    let active_count = providers
        .iter()
        .filter(|p| p["is_active"] == true && p["model_is_active"] == true)
        .count();
    Ok(Json(json!({
        "global_model_id": global.id,
        "global_model_name": global.name,
        "display_name": global.display_name,
        "is_active": global.is_active,
        "global_model_mappings": mappings,
        "total_providers": providers.len(),
        "active_providers": active_count,
        "providers": providers,
        "scheduling_mode": config_string(&state, "scheduling_mode", "cache_affinity").await,
        "priority_mode": config_string(&state, "provider_priority_mode", "provider").await,
        "all_keys_whitelist": whitelist,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_ids_are_bounded_and_deduplicated() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            batch_ids(ids(&["m2", "m1", " m2 ", "   "]), "ids").ok(),
            Some(ids(&["m2", "m1", "   "]))
        );
        let many = (0..=100).map(|i| format!("m{i}")).collect();
        assert!(batch_ids(many, "ids").is_err());
    }
}
