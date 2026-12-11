//! `/api/admin/endpoints/keys` and `/api/admin/endpoints/providers/{id}/keys`:
//! provider API keys. Secrets are sealed on write and only `reveal` returns them.

use std::collections::BTreeSet;

use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyListOrder, ProviderCatalogKeyListQuery, StoredProviderCatalogKey,
};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use super::write::{
    key_update_requires_model_fetch, now_unix_secs, AdminProviderKeyCreateRequest,
    AdminProviderKeyUpdatePatch,
};
use super::{find_key, find_provider, Db};
use crate::api::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::handlers::shared::{
    attach_admin_audit_response, build_admin_provider_key_response,
    mark_sensitive_admin_response_no_store,
};
use crate::model_fetch::perform_model_fetch_for_key;
use crate::provider_key_auth::provider_key_effective_api_formats;
use crate::{AppState, GatewayError};

fn key_view(state: &AppState, key: &StoredProviderCatalogKey, now: u64) -> Value {
    build_admin_provider_key_response(state, key, &provider_key_effective_api_formats(key), now)
}

pub(super) async fn grouped_by_format(
    State(state): State<AppState>,
    _: Db,
) -> ApiResult<Json<Value>> {
    crate::handlers::public::build_admin_keys_grouped_by_format_payload(&state)
        .await
        .map(Json)
        .ok_or_else(|| ApiError::unavailable("Admin endpoint data unavailable"))
}

pub(super) async fn reveal(
    State(state): State<AppState>,
    _: Db,
    Path(key_id): Path<String>,
) -> ApiResult<Response> {
    let key = find_key(&state, &key_id).await?;
    let api_key = match key.encrypted_api_key.as_deref().map(str::trim) {
        Some(ciphertext) if !ciphertext.is_empty() => state
            .decrypt_provider_catalog_key_api_key(&key)
            .ok()
            .flatten()
            .ok_or_else(|| {
                ApiError::bad_request("无法解密 API Key，可能是加密密钥已更改。请重新添加该密钥。")
            })?,
        _ => String::new(),
    };
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(json!({ "auth_type": key.auth_type, "api_key": api_key })).into_response(),
            "admin_provider_key_revealed",
            "reveal_provider_key",
            "provider_key",
            &key_id,
        ),
    ))
}

#[derive(Deserialize)]
pub(super) struct KeyListQuery {
    #[serde(default, deserialize_with = "page")]
    page: Option<usize>,
    #[serde(default, deserialize_with = "page_size")]
    page_size: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    skip: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    limit: Option<usize>,
}

fn page<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    let valid = |page: &usize| (1..=10_000).contains(page);
    de::checked(
        deserializer,
        valid,
        "page must be an integer between 1 and 10000",
    )
    .map(Some)
}

fn page_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    let valid = |size: &usize| (1..=1000).contains(size);
    de::checked(
        deserializer,
        valid,
        "page_size must be an integer between 1 and 1000",
    )
    .map(Some)
}

/// `page`/`page_size` answers a page object; the legacy `skip`/`limit` a bare array.
pub(super) async fn list(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Query(query): Query<KeyListQuery>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let paged = query.page.is_some() || query.page_size.is_some();
    let (page, page_size) = (query.page.unwrap_or(1), query.page_size.unwrap_or(20));
    let (offset, limit) = if paged {
        (page.saturating_sub(1).saturating_mul(page_size), page_size)
    } else {
        let limit = query.limit.filter(|limit| *limit > 0).unwrap_or(100);
        (query.skip.unwrap_or(0), limit)
    };
    let keys = state
        .list_provider_catalog_key_page(&ProviderCatalogKeyListQuery {
            provider_id: provider.id,
            search: None,
            is_active: None,
            offset,
            limit,
            order: ProviderCatalogKeyListOrder::CreatedAt,
        })
        .await?;
    let now = now_unix_secs();
    let items = keys
        .items
        .iter()
        .map(|key| key_view(&state, key, now))
        .collect::<Vec<_>>();
    Ok(Json(if paged {
        json!({ "total": keys.total, "page": page, "page_size": page_size, "keys": items })
    } else {
        Value::Array(items)
    }))
}

/// Refreshes `allowed_models` from upstream; failing to find any model fails the write.
async fn fetch_models(
    state: &AppState,
    key: StoredProviderCatalogKey,
) -> Result<StoredProviderCatalogKey, GatewayError> {
    let summary = perform_model_fetch_for_key(state, &key.provider_id, &key.id).await?;
    let reloaded = state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key.id))
        .await?
        .pop();
    if summary.succeeded == 0 {
        let detail = reloaded
            .and_then(|key| key.last_models_fetch_error)
            .unwrap_or_else(|| "未获取到可用上游模型".to_string());
        return Err(GatewayError::Internal(format!(
            "开启自动获取模型后同步上游模型失败: {detail}"
        )));
    }
    Ok(reloaded.unwrap_or(key))
}

pub(super) async fn create(
    State(state): State<AppState>,
    _: Db,
    Path(provider_id): Path<String>,
    Json(payload): Json<AdminProviderKeyCreateRequest>,
) -> ApiResult<Json<Value>> {
    let provider = find_provider(&state, &provider_id).await?;
    let record = state
        .build_admin_create_provider_key_record(&provider, payload)
        .await
        .map_err(ApiError::bad_request)?;
    let mut key = state
        .create_provider_catalog_key(&record)
        .await?
        .ok_or_else(|| ApiError::unavailable("Admin endpoint data unavailable"))?;
    if key.auto_fetch_models {
        key = fetch_models(&state, key).await?;
    }
    Ok(Json(key_view(&state, &key, now_unix_secs())))
}

pub(super) async fn update(
    State(state): State<AppState>,
    _: Db,
    Path(key_id): Path<String>,
    Json(patch): Json<AdminProviderKeyUpdatePatch>,
) -> ApiResult<Json<Value>> {
    let existing = find_key(&state, &key_id).await?;
    let provider = find_provider(&state, &existing.provider_id).await?;
    let record = state
        .build_admin_update_provider_key_record(&provider, &existing, patch)
        .await
        .map_err(ApiError::bad_request)?;
    state.update_provider_catalog_key(&record).await?;
    let mut key = find_key(&state, &key_id).await?;
    if record.learned_rpm_limit != existing.learned_rpm_limit {
        key = state
            .set_provider_catalog_key_learned_rpm_limit(
                &key_id,
                record.learned_rpm_limit,
                record.updated_at_unix_secs,
            )
            .await?
            .ok_or_else(|| ApiError::not_found(format!("Key {key_id} 不存在")))?;
    }
    if key_update_requires_model_fetch(&existing, &key) {
        key = fetch_models(&state, key).await?;
    }
    Ok(Json(key_view(&state, &key, now_unix_secs())))
}

pub(super) async fn delete(
    State(state): State<AppState>,
    _: Db,
    Path(key_id): Path<String>,
) -> ApiResult<Json<Value>> {
    find_key(&state, &key_id).await?;
    if !state.delete_provider_catalog_key(&key_id).await? {
        return Err(ApiError::not_found(format!("Key {key_id} 不存在")));
    }
    Ok(Json(json!({ "message": format!("Key {key_id} 已删除") })))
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
    Json(BatchDelete { ids }): Json<BatchDelete>,
) -> ApiResult<Json<Value>> {
    if ids.len() > 100 {
        return Err(ApiError::bad_request("ids 最多 100 个"));
    }
    let found = if ids.is_empty() {
        BTreeSet::new()
    } else {
        state
            .read_provider_catalog_keys_by_ids(&ids)
            .await?
            .into_iter()
            .map(|key| key.id)
            .collect()
    };
    let mut failed = ids
        .iter()
        .filter(|id| !found.contains(*id))
        .map(|id| json!({ "id": id, "error": "not found" }))
        .collect::<Vec<_>>();
    let mut success_count = 0usize;
    for id in found {
        if state.delete_provider_catalog_key(&id).await? {
            success_count += 1;
        } else {
            failed.push(json!({ "id": id, "error": "not found" }));
        }
    }
    Ok(Json(json!({
        "success_count": success_count,
        "failed_count": failed.len(),
        "failed": failed,
    })))
}
