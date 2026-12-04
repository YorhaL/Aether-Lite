use crate::handlers::admin::request::AdminAppState;
use aether_scheduler_core::any_provider_key_circuit_open_at;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) async fn build_admin_health_summary_payload(
    state: &AdminAppState<'_>,
) -> Option<serde_json::Value> {
    if !state.has_provider_catalog_data_reader() {
        return None;
    }

    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let providers = state
        .list_provider_catalog_providers(false)
        .await
        .ok()
        .unwrap_or_default();
    let provider_ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let endpoints = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };
    let keys = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };

    let active_endpoints = endpoints
        .iter()
        .filter(|endpoint| endpoint.is_active)
        .count();
    let unhealthy_endpoints = endpoints
        .iter()
        .filter(|endpoint| endpoint.health_score < 0.5)
        .count();
    let active_keys = keys.iter().filter(|key| key.is_active).count();
    let unhealthy_keys = keys
        .iter()
        .filter(|key| {
            key.health_by_format
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .map(|formats| {
                    formats.values().any(|health| {
                        health
                            .get("health_score")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(1.0)
                            < 0.5
                    })
                })
                .unwrap_or(false)
        })
        .count();
    let circuit_open_keys = keys
        .iter()
        .filter(|key| any_provider_key_circuit_open_at(key, now_unix_secs))
        .count();

    Some(json!({
        "endpoints": {
            "total": endpoints.len(),
            "active": active_endpoints,
            "unhealthy": unhealthy_endpoints,
        },
        "keys": {
            "total": keys.len(),
            "active": active_keys,
            "unhealthy": unhealthy_keys,
            "circuit_open": circuit_open_keys,
        },
    }))
}
