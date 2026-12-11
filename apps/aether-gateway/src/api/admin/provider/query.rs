//! `POST /api/admin/provider-query/models`: lists a provider's upstream models
//! through its keys, from the per-key cache unless `force_refresh` is set.

use std::collections::BTreeSet;

use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use axum::body::Bytes;
use axum::extract::State;
use serde_json::{json, Value};

use crate::api::http::{ApiError, ApiResult, Json};
use crate::model_fetch::{safe_model_fetch_error, ModelFetchRuntimeState};
use crate::model_fetch_core::{
    aggregate_models_for_cache, fetch_models_from_transports, selected_models_fetch_endpoints,
};
use crate::{AppState, GatewayError};

#[derive(Debug, Default)]
struct KeyModels {
    models: Vec<Value>,
    error: Option<String>,
    warning: Option<String>,
    from_cache: bool,
}

fn failed(error: String) -> KeyModels {
    KeyModels {
        error: Some(error),
        ..KeyModels::default()
    }
}

fn text(payload: &Value, field: &str) -> Option<String> {
    let value = payload.get(field)?.as_str()?.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// `api_key_ids` (or `provider_key_ids`/`key_ids`) as an array or comma list, plus `api_key_id`.
fn selected_key_ids(payload: &Value) -> Option<BTreeSet<String>> {
    let list = ["api_key_ids", "provider_key_ids", "key_ids"]
        .iter()
        .find_map(|field| payload.get(*field));
    let mut ids = match list {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Some(Value::String(items)) => items.split(',').map(str::to_string).collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .map(|id| id.trim().to_string())
    .filter(|id| !id.is_empty())
    .collect::<BTreeSet<_>>();
    ids.extend(text(payload, "api_key_id"));
    (!ids.is_empty()).then_some(ids)
}

fn select_keys(
    keys: Vec<StoredProviderCatalogKey>,
    selected: Option<&BTreeSet<String>>,
) -> Option<Vec<StoredProviderCatalogKey>> {
    match selected {
        Some(selected)
            if selected
                .iter()
                .any(|id| !keys.iter().any(|key| key.id == *id)) =>
        {
            None
        }
        Some(selected) => Some(
            keys.into_iter()
                .filter(|key| selected.contains(&key.id))
                .collect(),
        ),
        None => Some(keys.into_iter().filter(|key| key.is_active).collect()),
    }
}

/// Upstream errors are projected to safe summaries before they reach the client.
fn safe_errors(errors: impl IntoIterator<Item = String>) -> Vec<String> {
    errors
        .into_iter()
        .map(|error| safe_model_fetch_error(&error))
        .collect()
}

async fn fetch_key_models(
    state: &AppState,
    provider: &StoredProviderCatalogProvider,
    endpoints: &[StoredProviderCatalogEndpoint],
    key: &StoredProviderCatalogKey,
    force_refresh: bool,
) -> Result<KeyModels, GatewayError> {
    if !force_refresh {
        let cache_key = format!("upstream_models:{}:{}", provider.id, key.id);
        let cached = state
            .runtime_state()
            .kv_get(&cache_key)
            .await
            .ok()
            .flatten();
        if let Some(models) = cached.and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok()) {
            return Ok(KeyModels {
                models: aggregate_models_for_cache(&models),
                from_cache: true,
                ..KeyModels::default()
            });
        }
    }
    let selected = selected_models_fetch_endpoints(endpoints, key);
    if selected.is_empty() {
        return Ok(failed(
            "No active endpoints found for this provider".to_string(),
        ));
    }
    let (mut transports, mut errors) = (Vec::new(), Vec::new());
    for endpoint in selected {
        match state
            .read_provider_transport_snapshot(&provider.id, &endpoint.id, &key.id)
            .await?
        {
            Some(transport) => transports.push(transport),
            None => errors.push(format!(
                "{} transport snapshot unavailable",
                endpoint.api_format.trim()
            )),
        }
    }
    if transports.is_empty() {
        return Ok(failed(errors.join("; ")));
    }
    let outcome = match fetch_models_from_transports(state, &transports).await {
        Ok(outcome) => outcome,
        Err(error) => {
            errors.push(safe_model_fetch_error(&error));
            return Ok(failed(errors.join("; ")));
        }
    };
    errors.extend(safe_errors(outcome.errors));
    let models = aggregate_models_for_cache(&outcome.cached_models);
    if outcome.has_success && !models.is_empty() {
        <AppState as ModelFetchRuntimeState>::write_upstream_models_cache(
            state,
            &provider.id,
            &key.id,
            &models,
        )
        .await;
    }
    let issues = (!errors.is_empty()).then(|| errors.join("; "));
    Ok(if models.is_empty() {
        let error = issues.unwrap_or_else(|| "No models returned from any endpoint".to_string());
        failed(error)
    } else {
        KeyModels {
            models,
            warning: issues,
            ..KeyModels::default()
        }
    })
}

pub(super) async fn query_models(
    State(state): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let payload = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(&body)
            .map_err(|_| ApiError::bad_request("Invalid JSON request body"))?
    };
    let provider_id = text(&payload, "provider_id")
        .ok_or_else(|| ApiError::bad_request("provider_id is required"))?;
    let provider = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .find(|provider| provider.id == provider_id)
        .ok_or_else(|| ApiError::not_found("Provider not found"))?;
    let ids = [provider.id.clone()];
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(&ids)
        .await?;
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(&ids)
        .await?;
    let force_refresh = payload
        .get("force_refresh")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let provider_view =
        json!({ "id": provider.id, "name": provider.name, "display_name": provider.name });
    let key_missing = || ApiError::not_found("API Key not found");

    if let Some(key_id) = text(&payload, "api_key_id") {
        let key = keys
            .iter()
            .find(|key| key.id == key_id)
            .ok_or_else(key_missing)?;
        let result = fetch_key_models(&state, &provider, &endpoints, key, force_refresh).await?;
        return Ok(Json(json!({
            "success": !result.models.is_empty(),
            "data": {
                "models": result.models,
                "error": result.error,
                "warning": result.warning,
                "from_cache": result.from_cache,
            },
            "provider": provider_view,
        })));
    }

    let keys = select_keys(keys, selected_key_ids(&payload).as_ref()).ok_or_else(key_missing)?;
    if keys.is_empty() {
        return Err(ApiError::bad_request(
            "No active API Key found for this provider",
        ));
    }
    let (mut models, mut issues, mut cached) = (Vec::new(), Vec::new(), 0usize);
    for key in &keys {
        let result = fetch_key_models(&state, &provider, &endpoints, key, force_refresh).await?;
        models.extend(result.models);
        let name = Some(key.name.trim())
            .filter(|name| !name.is_empty())
            .unwrap_or(&key.id);
        for issue in [result.error, result.warning].into_iter().flatten() {
            issues.push(format!("Key {name}: {issue}"));
        }
        cached += usize::from(result.from_cache);
    }
    let models = aggregate_models_for_cache(&models);
    let success = !models.is_empty();
    let joined = (!issues.is_empty()).then(|| issues.join("; "));
    let (error, warning) = if success {
        (None, joined)
    } else {
        (
            Some(joined.unwrap_or_else(|| "No models returned from any key".to_string())),
            None,
        )
    };
    Ok(Json(json!({
        "success": success,
        "data": {
            "models": models,
            "error": error,
            "warning": warning,
            "from_cache": cached == keys.len(),
            "keys_total": keys.len(),
            "keys_cached": cached,
            "keys_fetched": keys.len() - cached,
        },
        "provider": provider_view,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, active: bool) -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            id.into(),
            "p".into(),
            id.into(),
            "api_key".into(),
            None,
            active,
        )
        .expect("key")
    }

    #[test]
    fn key_selection_respects_explicit_ids_and_rejects_unknown_ones() {
        let selected = selected_key_ids(&json!({"key_ids": "key-a, ", "api_key_id": " "}));
        let keys = select_keys(
            vec![key("key-a", false), key("key-b", true)],
            selected.as_ref(),
        );
        assert_eq!(keys.map(|keys| keys.len()), Some(1));
        let unknown = BTreeSet::from(["key-x".to_string()]);
        assert!(select_keys(vec![key("key-a", true)], Some(&unknown)).is_none());
    }

    #[test]
    fn upstream_errors_are_projected_before_exposure() {
        let projected = safe_errors([
            "HTTP 401 response body: Authorization: Bearer upstream-secret".to_string(),
            "connection failed for https://user:password@example.test/v1/models?key=secret"
                .to_string(),
        ]);
        assert_eq!(
            projected,
            [
                "Upstream models fetch authentication failed (status 401)",
                "Upstream models fetch connection failed",
            ]
        );
        let exposed = projected.join("; ");
        for secret in [
            "upstream-secret",
            "Bearer",
            "user",
            "password",
            "example.test",
            "?key=secret",
        ] {
            assert!(!exposed.contains(secret));
        }
    }
}
