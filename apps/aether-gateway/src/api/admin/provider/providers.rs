//! `/api/admin/providers`: provider CRUD, summaries, mapping preview and the
//! background delete task.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::{AdminGlobalModelListQuery, StoredProviderModelStats};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_scheduler_core::provider_key_health_score;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};

use super::redaction::{admin_secret_safe_json, admin_secret_safe_url};
use super::write::{now_unix_secs, AdminProviderCreateRequest, AdminProviderUpdatePatch};
use super::{find_provider, rfc3339_or_now, Db, Paging};
use crate::api::http::{de, ApiError, ApiResult, Json, Path, Query};
use crate::handlers::public::matches_model_mapping_for_models;
use crate::handlers::shared::{
    attach_admin_audit_response, json_string_list, masked_secret_display, unix_secs_to_rfc3339,
};
use crate::provider_key_auth::provider_key_effective_api_formats;
use crate::{AppState, GatewayError, LocalProviderDeleteTaskState};

pub(super) async fn list(
    State(state): State<AppState>,
    _: Db,
    Query(query): Query<Paging>,
) -> ApiResult<Json<Value>> {
    let mut providers = state
        .list_provider_catalog_providers(query.is_active.unwrap_or(false))
        .await
        .unwrap_or_default();
    if query.is_active == Some(false) {
        providers.retain(|provider| !provider.is_active);
    }
    providers.sort_by(|a, b| (a.provider_priority, &a.name).cmp(&(b.provider_priority, &b.name)));
    let providers = providers
        .into_iter()
        .skip(query.skip())
        .take(query.limit(500))
        .collect::<Vec<_>>();
    let ids = providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    let (endpoints, key_stats) = if ids.is_empty() {
        Default::default()
    } else {
        let (endpoints, stats) = tokio::join!(
            state.list_provider_catalog_endpoints_by_provider_ids(&ids),
            state.list_provider_catalog_key_stats_by_provider_ids(&ids),
        );
        (endpoints.unwrap_or_default(), stats.unwrap_or_default())
    };
    let mut first_endpoint = BTreeMap::new();
    for endpoint in endpoints.iter().filter(|endpoint| endpoint.is_active) {
        first_endpoint
            .entry(endpoint.provider_id.as_str())
            .or_insert(endpoint);
    }
    let with_keys = key_stats
        .iter()
        .filter(|stats| stats.total_keys > 0)
        .map(|stats| stats.provider_id.as_str())
        .collect::<BTreeSet<_>>();
    let items = providers
        .iter()
        .map(|provider| {
            let endpoint = first_endpoint.get(provider.id.as_str());
            json!({
                "id": provider.id,
                "name": provider.name,
                "api_format": endpoint.map(|endpoint| &endpoint.api_format),
                "base_url": endpoint
                    .map(|endpoint| admin_secret_safe_url(Some(&endpoint.base_url)))
                    .unwrap_or(Value::Null),
                "api_key": with_keys.contains(provider.id.as_str()).then_some("***"),
                "priority": provider.provider_priority,
                "is_active": provider.is_active,
                "created_at": provider.created_at_unix_ms.and_then(unix_secs_to_rfc3339),
                "updated_at": provider.updated_at_unix_secs.and_then(unix_secs_to_rfc3339),
            })
        })
        .collect();
    Ok(Json(Value::Array(items)))
}

pub(super) async fn create(
    State(state): State<AppState>,
    _: Db,
    Json(payload): Json<AdminProviderCreateRequest>,
) -> ApiResult<Response> {
    let routing_group_id = payload
        .routing_group_id
        .as_deref()
        .map(|id| id.trim().to_string());
    if routing_group_id.as_deref() == Some("") {
        return Err(ApiError::bad_request("routing_group_id 不能为空"));
    }
    let (record, shift_from) = state
        .build_admin_create_provider_record(payload)
        .await
        .map_err(ApiError::bad_request)?;
    let created = match routing_group_id {
        Some(group_id) => {
            state
                .create_provider_catalog_provider_in_routing_group(&record, shift_from, &group_id)
                .await?
        }
        None => {
            state
                .create_provider_catalog_provider(&record, shift_from)
                .await?
        }
    }
    .ok_or_else(|| ApiError::unavailable("Admin provider catalog data unavailable"))?;
    Ok(attach_admin_audit_response(
        Json(json!({ "id": created.id, "name": created.name, "message": "提供商创建成功" }))
            .into_response(),
        "admin_provider_created",
        "create_provider",
        "provider",
        &created.id,
    ))
}

pub(super) async fn update(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(patch): Json<AdminProviderUpdatePatch>,
) -> ApiResult<Response> {
    let existing = find_provider(&state, &provider_id).await?;
    let record = state
        .build_admin_update_provider_record(&existing, patch)
        .await
        .map_err(ApiError::bad_request)?;
    state
        .update_provider_catalog_provider(&record)
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin provider catalog data unavailable"))?;
    let provider = find_provider(&state, &provider_id).await?;
    let summary = summaries_of(&state, vec![provider]).await?.pop();
    Ok(attach_admin_audit_response(
        Json(summary).into_response(),
        "admin_provider_updated",
        "update_provider",
        "provider",
        &provider_id,
    ))
}

pub(super) async fn delete(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
) -> ApiResult<Response> {
    let task_id =
        crate::task_runtime::submit_provider_delete_task(&state, &provider_id, Some("admin"))
            .await?
            .ok_or_else(|| ApiError::not_found("提供商不存在"))?;
    Ok(attach_admin_audit_response(
        Json(json!({
            "task_id": task_id,
            "run_id": task_id,
            "status": "pending",
            "message": "删除任务已提交，提供商已进入后台删除队列",
        }))
        .into_response(),
        "admin_provider_delete_queued",
        "delete_provider",
        "provider",
        &provider_id,
    ))
}

pub(super) async fn delete_task(
    State(state): State<AppState>,
    Path((provider_id, task_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let task = state
        .get_provider_delete_task(&task_id)
        .filter(|task| task.provider_id == provider_id)
        .ok_or_else(|| ApiError::not_found("Task not found"))?;
    let response = Json(&task).into_response();
    let event = match task.status.as_str() {
        "completed" => "admin_provider_delete_task_completed_viewed",
        "failed" => "admin_provider_delete_task_failed_viewed",
        _ => return Ok(response),
    };
    Ok(attach_admin_audit_response(
        response,
        event,
        "view_provider_delete_task_terminal_state",
        "provider_delete_task",
        &format!("{provider_id}:{task_id}"),
    ))
}

pub(super) async fn summary(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let mut summaries = summaries_of(&state, vec![provider]).await?;
    Ok(Json(summaries.pop().unwrap_or_default()))
}

#[derive(Deserialize)]
pub(super) struct SummaryQuery {
    #[serde(default, deserialize_with = "de::lenient")]
    page: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    page_size: Option<usize>,
    #[serde(default)]
    search: String,
    status: Option<String>,
    api_format: Option<String>,
    model_id: Option<String>,
}

/// A filter value; `all` (the default) does not filter.
fn filter_value(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
}

pub(super) async fn summaries(
    State(state): State<AppState>,
    _: Db,
    Query(query): Query<SummaryQuery>,
) -> ApiResult<Json<Value>> {
    let page = query.page.filter(|page| *page > 0).unwrap_or(1);
    let page_size = query
        .page_size
        .filter(|size| (1..=10_000).contains(size))
        .unwrap_or(20);
    let keywords = query.search.trim().to_ascii_lowercase();
    let keywords = keywords.split_whitespace().collect::<Vec<_>>();
    let status = query
        .status
        .as_deref()
        .unwrap_or("all")
        .trim()
        .to_ascii_lowercase();
    let api_format = filter_value(&query.api_format);
    let model_id = filter_value(&query.model_id);

    let mut providers = state.list_provider_catalog_providers(false).await?;
    let ids = providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    let mut formats = BTreeMap::<String, BTreeSet<String>>::new();
    if api_format.is_some() && !ids.is_empty() {
        for endpoint in state
            .list_provider_catalog_endpoints_by_provider_ids(&ids)
            .await?
        {
            formats
                .entry(endpoint.provider_id)
                .or_default()
                .insert(endpoint.api_format);
        }
    }
    let mut global_models = BTreeMap::<String, BTreeSet<String>>::new();
    if model_id.is_some() && !ids.is_empty() {
        let refs = state
            .list_active_global_model_ids_by_provider_ids(&ids)
            .await
            .unwrap_or_default();
        for row in refs {
            global_models
                .entry(row.provider_id)
                .or_default()
                .insert(row.global_model_id);
        }
    }
    let has = |index: &BTreeMap<String, BTreeSet<String>>, id: &str, value: &str| {
        index.get(id).is_some_and(|values| values.contains(value))
    };
    providers.retain(|provider| {
        let name = provider.name.to_ascii_lowercase();
        keywords.iter().all(|keyword| name.contains(keyword))
            && match status.as_str() {
                "active" => provider.is_active,
                "inactive" => !provider.is_active,
                _ => true,
            }
            && api_format.is_none_or(|format| has(&formats, &provider.id, format))
            && model_id.is_none_or(|model| has(&global_models, &provider.id, model))
    });
    providers.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| a.provider_priority.cmp(&b.provider_priority))
            .then_with(|| a.created_at_unix_ms.cmp(&b.created_at_unix_ms))
    });
    let total = providers.len();
    let offset = page.saturating_sub(1).saturating_mul(page_size);
    let page_providers = providers.into_iter().skip(offset).take(page_size).collect();
    let items = summaries_of(&state, page_providers).await?;
    Ok(Json(json!({
        "total": total,
        "page": page,
        "page_size": page_size,
        "items": items,
    })))
}

/// Builds the summary of each provider from its endpoints, keys and models.
async fn summaries_of(
    state: &AppState,
    providers: Vec<StoredProviderCatalogProvider>,
) -> Result<Vec<Value>, GatewayError> {
    if providers.is_empty() {
        return Ok(Vec::new());
    }
    let ids = providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    let (endpoints, keys, stats, refs) = tokio::join!(
        state.list_provider_catalog_endpoints_by_provider_ids(&ids),
        state.list_provider_catalog_key_summaries_by_provider_ids(&ids),
        state.list_provider_model_stats(&ids),
        state.list_active_global_model_ids_by_provider_ids(&ids),
    );
    let (endpoints, keys) = (endpoints?, keys?);
    let stats = stats.unwrap_or_default();
    let mut global_models = BTreeMap::<&str, BTreeSet<String>>::new();
    let refs = refs.unwrap_or_default();
    for row in &refs {
        global_models
            .entry(row.provider_id.as_str())
            .or_default()
            .insert(row.global_model_id.clone());
    }
    let now = now_unix_secs();
    Ok(providers
        .iter()
        .map(|provider| {
            let id = provider.id.as_str();
            let endpoints = endpoints
                .iter()
                .filter(|e| e.provider_id == id)
                .collect::<Vec<_>>();
            let keys = keys
                .iter()
                .filter(|k| k.provider_id == id)
                .collect::<Vec<_>>();
            let stats = stats.iter().find(|stats| stats.provider_id == id);
            let global_model_ids = global_models.get(id).cloned().unwrap_or_default();
            summary_value(provider, &endpoints, &keys, stats, global_model_ids, now)
        })
        .collect())
}

fn summary_value(
    provider: &StoredProviderCatalogProvider,
    endpoints: &[&StoredProviderCatalogEndpoint],
    keys: &[&StoredProviderCatalogKey],
    stats: Option<&StoredProviderModelStats>,
    global_model_ids: BTreeSet<String>,
    now: u64,
) -> Value {
    let endpoint_by_format = endpoints
        .iter()
        .map(|endpoint| (endpoint.api_format.as_str(), endpoint.id.as_str()))
        .collect::<BTreeMap<_, _>>();
    let mut keys_by_endpoint = BTreeMap::<&str, Vec<&StoredProviderCatalogKey>>::new();
    for key in keys {
        for format in provider_key_effective_api_formats(key) {
            if let Some(endpoint_id) = endpoint_by_format.get(format.as_str()) {
                keys_by_endpoint.entry(endpoint_id).or_default().push(key);
            }
        }
    }
    let mut scores = Vec::new();
    let details = endpoints
        .iter()
        .map(|endpoint| {
            let endpoint_keys = keys_by_endpoint
                .get(endpoint.id.as_str())
                .cloned()
                .unwrap_or_default();
            let key_scores = endpoint_keys
                .iter()
                .filter(|key| endpoint.is_active && key.is_active)
                .map(|key| {
                    provider_key_health_score(key, &endpoint.api_format)
                        .filter(|score| score.is_finite())
                        .unwrap_or(1.0)
                })
                .collect::<Vec<_>>();
            let health_score = (!key_scores.is_empty())
                .then(|| key_scores.iter().sum::<f64>() / key_scores.len() as f64);
            scores.extend(health_score);
            json!({
                "api_format": endpoint.api_format,
                "health_score": health_score,
                "is_active": endpoint.is_active,
                "total_keys": endpoint_keys.len(),
                "active_keys": endpoint_keys.iter().filter(|key| key.is_active).count(),
            })
        })
        .collect::<Vec<_>>();
    let avg_health_score =
        (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64);
    let config_entry = |name: &str| {
        provider
            .config
            .as_ref()
            .and_then(|config| config.get(name))
            .map(|value| admin_secret_safe_json(Some(value)))
    };
    json!({
        "id": provider.id,
        "name": provider.name,
        "description": provider.description,
        "website": provider.website,
        "provider_priority": provider.provider_priority,
        "is_active": provider.is_active,
        "max_retries": provider.max_retries,
        "stream_first_byte_timeout": provider.stream_first_byte_timeout_secs,
        "request_timeout": provider.request_timeout_secs,
        "failover_rules": config_entry("failover_rules"),
        "chat_pii_redaction": config_entry("chat_pii_redaction"),
        "responses_websocket_enabled":
            crate::orchestration::responses_websocket_enabled(provider.config.as_ref()),
        "total_endpoints": endpoints.len(),
        "active_endpoints": endpoints.iter().filter(|endpoint| endpoint.is_active).count(),
        "total_keys": keys.len(),
        "active_keys": keys.iter().filter(|key| key.is_active).count(),
        "total_models": stats.map_or(0, |stats| stats.total_models),
        "active_models": stats.map_or(0, |stats| stats.active_models),
        "global_model_ids": global_model_ids,
        "avg_health_score": avg_health_score,
        "unhealthy_endpoints": scores.iter().filter(|score| **score < 0.5).count(),
        "api_formats": endpoints.iter().map(|endpoint| &endpoint.api_format).collect::<Vec<_>>(),
        "endpoint_health_details": details,
        "created_at": rfc3339_or_now(provider.created_at_unix_ms, now),
        "updated_at": rfc3339_or_now(provider.updated_at_unix_secs, now),
    })
}

const MAPPING_PREVIEW_MAX_KEYS: usize = 200;
const MAPPING_PREVIEW_MAX_MODELS: usize = 500;

/// Which global model mappings (`config.model_mappings`) match each key's allowed models.
pub(super) async fn mapping_preview(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let mut keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .unwrap_or_default();
    keys.retain(|key| key.allowed_models.is_some());
    let truncated_keys = keys.len().saturating_sub(MAPPING_PREVIEW_MAX_KEYS);
    keys.truncate(MAPPING_PREVIEW_MAX_KEYS);
    let query = AdminGlobalModelListQuery {
        offset: 0,
        limit: 10_000,
        is_active: None,
        search: None,
    };
    let mut models = state
        .list_admin_global_models(&query)
        .await
        .map(|page| page.items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|model| {
            let mappings =
                json_string_list(model.config.as_ref().and_then(|c| c.get("model_mappings")));
            (!mappings.is_empty()).then_some((model, mappings))
        })
        .collect::<Vec<_>>();
    let truncated_models = models.len().saturating_sub(MAPPING_PREVIEW_MAX_MODELS);
    models.truncate(MAPPING_PREVIEW_MAX_MODELS);

    let mut total_matches = 0_u64;
    let mut key_payloads = Vec::new();
    for key in keys.iter().filter(|_| !models.is_empty()) {
        let allowed_models = json_string_list(key.allowed_models.as_ref());
        let matching = models
            .iter()
            .filter_map(|(model, mappings)| {
                let matched = allowed_models
                    .iter()
                    .filter_map(|allowed| {
                        mappings
                            .iter()
                            .find(|pattern| matches_model_mapping_for_models(pattern, allowed))
                            .map(|pattern| json!({ "allowed_model": allowed, "mapping_pattern": pattern }))
                    })
                    .collect::<Vec<_>>();
                (!matched.is_empty()).then(|| {
                    json!({
                        "global_model_id": model.id,
                        "global_model_name": model.name,
                        "display_name": model.display_name,
                        "is_active": model.is_active,
                        "matched_models": matched,
                    })
                })
            })
            .collect::<Vec<_>>();
        if matching.is_empty() {
            continue;
        }
        total_matches += matching.len() as u64;
        key_payloads.push(json!({
            "key_id": key.id,
            "key_name": key.name,
            "masked_key": masked_key(&state, key),
            "is_active": key.is_active,
            "allowed_models": allowed_models,
            "matching_global_models": matching,
        }));
    }
    Ok(Json(json!({
        "provider_id": provider.id,
        "provider_name": provider.name,
        "total_keys": key_payloads.len(),
        "keys": key_payloads,
        "total_matches": total_matches,
        "truncated": truncated_keys > 0 || truncated_models > 0,
        "truncated_keys": truncated_keys,
        "truncated_models": truncated_models,
    })))
}

fn masked_key(state: &AppState, key: &StoredProviderCatalogKey) -> String {
    if key
        .encrypted_api_key
        .as_deref()
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        return "***".to_string();
    }
    state
        .decrypt_provider_catalog_key_api_key(key)
        .ok()
        .flatten()
        .map(|value| masked_secret_display(&value, 4, 4, "***"))
        .unwrap_or_else(|| "***".to_string())
}

impl AppState {
    /// Disables the provider, then deletes its models, keys, endpoints and the
    /// provider itself, publishing progress through the delete task.
    pub(crate) async fn run_admin_provider_delete_task(
        &self,
        provider_id: &str,
        task_id: &str,
    ) -> Result<LocalProviderDeleteTaskState, GatewayError> {
        let ids = [provider_id.to_string()];
        let mut provider = self
            .read_provider_catalog_providers_by_ids(&ids)
            .await?
            .pop()
            .ok_or_else(|| {
                GatewayError::Internal(format!("provider {provider_id} not found for delete task"))
            })?;
        let keys = self
            .list_provider_catalog_keys_by_provider_ids(&ids)
            .await?;
        let endpoints = self
            .list_provider_catalog_endpoints_by_provider_ids(&ids)
            .await?;
        let models = self
            .list_all_admin_provider_models(provider_id)
            .await
            .unwrap_or_default();
        let mut task = LocalProviderDeleteTaskState {
            task_id: task_id.to_string(),
            provider_id: provider.id.clone(),
            status: "running".to_string(),
            total_keys: keys.len(),
            total_endpoints: endpoints.len(),
            ..Default::default()
        };
        let progress = |task: &mut LocalProviderDeleteTaskState, stage: &str, message: String| {
            task.stage = stage.to_string();
            task.message = message;
            self.put_provider_delete_task(task.clone());
        };
        progress(
            &mut task,
            "preparing",
            format!(
                "preparing delete for {} keys and {} endpoints",
                keys.len(),
                endpoints.len()
            ),
        );
        if provider.is_active {
            provider.is_active = false;
            provider.updated_at_unix_secs = Some(now_unix_secs());
            self.update_provider_catalog_provider(&provider).await?;
        }
        progress(
            &mut task,
            "disabling",
            "provider disabled; starting cleanup".to_string(),
        );
        let endpoint_ids = endpoints.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        let key_ids = keys.iter().map(|k| k.id.clone()).collect::<Vec<_>>();
        self.cleanup_deleted_provider_catalog_refs(&provider.id, true, &endpoint_ids, &key_ids)
            .await?;
        progress(
            &mut task,
            "deleting_models",
            format!("deleting {} provider models", models.len()),
        );
        for model in &models {
            self.delete_admin_provider_model(&provider.id, &model.id)
                .await?;
        }
        progress(
            &mut task,
            "deleting_keys",
            "deleting provider keys".to_string(),
        );
        for key in &keys {
            if self.delete_provider_catalog_key(&key.id).await? {
                task.deleted_keys += 1;
                let message = format!("deleted {} / {} keys", task.deleted_keys, task.total_keys);
                progress(&mut task, "deleting_keys", message);
            }
        }
        progress(
            &mut task,
            "deleting_endpoints",
            "deleting provider endpoints".to_string(),
        );
        for endpoint in &endpoints {
            if self.delete_provider_catalog_endpoint(&endpoint.id).await? {
                task.deleted_endpoints += 1;
                let message = format!(
                    "deleted {} / {} endpoints",
                    task.deleted_endpoints, task.total_endpoints
                );
                progress(&mut task, "deleting_endpoints", message);
            }
        }
        progress(
            &mut task,
            "deleting_provider",
            "deleting provider record".to_string(),
        );
        if self.delete_provider_catalog_provider(&provider.id).await? {
            task.status = "completed".to_string();
            let message = format!(
                "provider deleted: keys={}, endpoints={}",
                task.deleted_keys, task.deleted_endpoints
            );
            progress(&mut task, "completed", message);
        } else {
            task.status = "failed".to_string();
            progress(&mut task, "failed", "provider delete failed".to_string());
        }
        Ok(task)
    }
}
