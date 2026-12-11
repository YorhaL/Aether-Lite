//! Request bodies of the provider catalog and their validation into stored
//! records. Shared by the admin handlers and the system config import, so a
//! record is validated the same way whichever door it comes through.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_db::repository::global_models::{
    AdminProviderModelListQuery, CreateAdminGlobalModelRecord, StoredAdminGlobalModel,
    StoredAdminProviderModel, UpdateAdminGlobalModelRecord, UpsertAdminProviderModelRecord,
};
use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use super::redaction::{
    admin_restore_secret_safe_body_rules, admin_restore_secret_safe_header_rules,
    admin_restore_secret_safe_json, admin_restore_secret_safe_url,
    admin_validate_retained_body_rule_secrets, admin_validate_retained_header_rule_secrets,
};
use crate::ai_serving::normalize_api_format_alias;
use crate::api::admin::shared::{
    deserialize_optional_f64_from_number_or_string as num_or_str, normalize_json_array,
    normalize_json_object, normalize_string_list, AdminTypedObjectPatch,
};
use crate::api::ai::{admin_default_body_rules_for_signature, admin_endpoint_signature_parts};
use crate::handlers::public::normalize_admin_base_url;
use crate::handlers::shared::normalize_optional_api_key_concurrent_limit;
use crate::{AppState, GatewayError};

pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn db_error(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

// ---------------------------------------------------------------- providers

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderCreateRequest {
    pub(crate) routing_group_id: Option<String>,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) website: Option<String>,
    pub(crate) provider_priority: Option<i32>,
    pub(crate) responses_websocket_enabled: Option<bool>,
    pub(crate) is_active: Option<bool>,
    pub(crate) concurrent_limit: Option<i32>,
    pub(crate) max_retries: Option<i32>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) stream_first_byte_timeout: Option<f64>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) request_timeout: Option<f64>,
    pub(crate) failover_rules: Option<Value>,
    pub(crate) config: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderUpdateRequest {
    pub(crate) name: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) website: Option<String>,
    pub(crate) provider_priority: Option<i32>,
    pub(crate) responses_websocket_enabled: Option<bool>,
    pub(crate) is_active: Option<bool>,
    pub(crate) concurrent_limit: Option<i32>,
    pub(crate) max_retries: Option<i32>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) stream_first_byte_timeout: Option<f64>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) request_timeout: Option<f64>,
    pub(crate) failover_rules: Option<Value>,
    pub(crate) config: Option<Value>,
}

pub(crate) type AdminProviderUpdatePatch = AdminTypedObjectPatch<AdminProviderUpdateRequest>;

/// Provider `config` keeps only these keys; everything else is dropped on write.
pub(crate) fn retain_supported_provider_config(config: &mut Map<String, Value>) {
    config.retain(|key, _| {
        matches!(
            key.as_str(),
            "chat_pii_redaction" | "failover_rules" | "responses_websocket"
        )
    });
}

fn timeout_secs(value: Option<f64>, field: &str, max: u64) -> Result<Option<f64>, String> {
    match value {
        Some(value) if (1.0..=max as f64).contains(&value) => Ok(Some(value)),
        Some(_) => Err(format!("{field} 必须是 1 到 {max} 之间的数字")),
        None => Ok(None),
    }
}

fn request_timeout(value: Option<f64>) -> Result<Option<f64>, String> {
    let max = aether_common::contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS;
    timeout_secs(value, "request_timeout", max)
}

fn stream_first_byte_timeout(value: Option<f64>) -> Result<Option<f64>, String> {
    let max = aether_common::contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS;
    timeout_secs(value, "stream_first_byte_timeout", max)
}

fn provider_priority(value: i32) -> Result<i32, String> {
    if (0..=10_000).contains(&value) {
        Ok(value)
    } else {
        Err("provider_priority 必须在 0 到 10000 之间".to_string())
    }
}

fn non_negative_concurrency(value: Option<i32>) -> Result<Option<i32>, String> {
    match value {
        Some(value) if value < 0 => Err("concurrent_limit 必须是非负整数".to_string()),
        other => Ok(other),
    }
}

fn provider_max_retries(value: Option<i32>) -> Result<Option<i32>, String> {
    match value {
        Some(value) if !(0..=999).contains(&value) => {
            Err("max_retries 必须是 0 到 999 之间的整数".to_string())
        }
        other => Ok(other),
    }
}

/// Normalizes the `chat_pii_redaction` and `responses_websocket` entries in place.
fn finish_provider_config(
    config: &mut Map<String, Value>,
    responses_websocket_enabled: Option<bool>,
) -> Result<(), String> {
    match config.remove("chat_pii_redaction") {
        None | Some(Value::Null) => {}
        Some(Value::Object(mut map)) => {
            if map.len() != 1 || !map.contains_key("enabled") {
                return Err("chat_pii_redaction 仅支持 enabled 布尔配置".to_string());
            }
            let enabled = map
                .remove("enabled")
                .and_then(|value| value.as_bool())
                .ok_or_else(|| "chat_pii_redaction.enabled 必须是布尔值".to_string())?;
            config.insert(
                "chat_pii_redaction".to_string(),
                json!({ "enabled": enabled }),
            );
        }
        Some(_) => return Err("chat_pii_redaction 必须是 JSON 对象".to_string()),
    }
    if let Some(enabled) = responses_websocket_enabled {
        let mut responses = match config.remove("responses_websocket") {
            None => Map::new(),
            Some(Value::Object(responses)) => responses,
            Some(_) => return Err("config.responses_websocket 必须是 JSON 对象".to_string()),
        };
        responses.insert("enabled".to_string(), Value::Bool(enabled));
        config.insert("responses_websocket".to_string(), Value::Object(responses));
    }
    let Some(responses) = config.get("responses_websocket") else {
        return Ok(());
    };
    let enabled = responses
        .as_object()
        .ok_or_else(|| "config.responses_websocket 必须是 JSON 对象".to_string())?
        .get("enabled")
        .ok_or_else(|| "config.responses_websocket.enabled 为必填布尔值".to_string())?;
    if !enabled.is_boolean() {
        return Err("config.responses_websocket.enabled 必须是布尔值".to_string());
    }
    Ok(())
}

impl AppState {
    /// A new provider record and, when it takes an occupied priority, the
    /// priority from which existing providers shift down.
    pub(crate) async fn build_admin_create_provider_record(
        &self,
        payload: AdminProviderCreateRequest,
    ) -> Result<(StoredProviderCatalogProvider, Option<i32>), String> {
        let name = payload.name.trim();
        if name.is_empty() {
            return Err("name 为必填字段".to_string());
        }
        let existing = self
            .list_provider_catalog_providers(false)
            .await
            .map_err(db_error)?;
        if existing.iter().any(|provider| provider.name == name) {
            return Err(format!("提供商名称 '{name}' 已存在"));
        }
        let website = trimmed(payload.website).map(|value| {
            if value.starts_with("http://") || value.starts_with("https://") {
                value
            } else {
                format!("https://{value}")
            }
        });
        let current_min = existing.iter().map(|p| p.provider_priority).min();
        let (priority, shift_from) = match payload.provider_priority {
            Some(value) => (provider_priority(value)?, Some(value)),
            None => match current_min {
                Some(value) if value <= 0 => (0, Some(0)),
                Some(value) => (value - 1, None),
                None => (100, None),
            },
        };
        let concurrent_limit = non_negative_concurrency(payload.concurrent_limit)?;
        let max_retries = provider_max_retries(payload.max_retries)?.or(Some(2));
        let stream_timeout = stream_first_byte_timeout(payload.stream_first_byte_timeout)?;
        let request_timeout = request_timeout(payload.request_timeout)?;
        let mut config = normalize_json_object(payload.config, "config")?
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        retain_supported_provider_config(&mut config);
        if let Some(rules) = normalize_json_object(payload.failover_rules, "failover_rules")? {
            config.insert("failover_rules".to_string(), rules);
        }
        finish_provider_config(&mut config, payload.responses_websocket_enabled)?;
        let now = now_unix_secs();
        let record =
            StoredProviderCatalogProvider::new(Uuid::new_v4().to_string(), name.into(), website)
                .map_err(|err| err.to_string())?
                .with_description(trimmed(payload.description))
                .with_routing_fields(priority)
                .with_transport_fields(
                    payload.is_active.unwrap_or(true),
                    concurrent_limit,
                    max_retries,
                    request_timeout,
                    stream_timeout,
                    (!config.is_empty()).then_some(Value::Object(config)),
                )
                .with_timestamps(Some(now), Some(now));
        Ok((record, shift_from))
    }

    pub(crate) async fn build_admin_update_provider_record(
        &self,
        existing: &StoredProviderCatalogProvider,
        patch: AdminProviderUpdatePatch,
    ) -> Result<StoredProviderCatalogProvider, String> {
        let mut updated = existing.clone();
        let (fields, payload) = patch.into_parts();
        if fields.contains("name") {
            let name = payload.name.as_deref().map(str::trim).unwrap_or_default();
            if name.is_empty() {
                return Err("name 不能为空".to_string());
            }
            let duplicate = self
                .list_provider_catalog_providers(false)
                .await
                .map_err(db_error)?
                .into_iter()
                .any(|provider| provider.id != existing.id && provider.name == name);
            if duplicate {
                return Err(format!("提供商名称 '{name}' 已存在"));
            }
            updated.name = name.to_string();
        }
        if fields.contains("description") {
            updated.description = trimmed(payload.description);
        }
        if fields.contains("website") {
            updated.website = match payload.website.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(website)
                    if website.starts_with("http://") || website.starts_with("https://") =>
                {
                    Some(website.to_string())
                }
                Some(_) => return Err("website 必须以 http:// 或 https:// 开头".to_string()),
            };
        }
        if fields.contains("provider_priority") {
            let priority = payload
                .provider_priority
                .ok_or_else(|| "provider_priority 不能为空".to_string())?;
            updated.provider_priority = provider_priority(priority)?;
        }
        if fields.contains("is_active") {
            updated.is_active = payload
                .is_active
                .ok_or_else(|| "is_active 必须是布尔值".to_string())?;
        }
        if fields.contains("concurrent_limit") {
            updated.concurrent_limit = non_negative_concurrency(payload.concurrent_limit)?;
        }
        if fields.contains("max_retries") {
            updated.max_retries = provider_max_retries(payload.max_retries)?;
        }
        if fields.contains("stream_first_byte_timeout") {
            updated.stream_first_byte_timeout_secs =
                stream_first_byte_timeout(payload.stream_first_byte_timeout)?;
        }
        if fields.contains("request_timeout") {
            updated.request_timeout_secs = request_timeout(payload.request_timeout)?;
        }

        let mut config = updated
            .config
            .as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        retain_supported_provider_config(&mut config);
        if fields.is_null("config") {
            config.clear();
        } else if fields.contains("config") {
            let value = normalize_json_object(payload.config, "config")?
                .ok_or_else(|| "config 必须是 JSON 对象".to_string())?;
            let Value::Object(mut patch_map) =
                admin_restore_secret_safe_json(existing.config.as_ref(), &value)
            else {
                return Err("config 必须是 JSON 对象".to_string());
            };
            retain_supported_provider_config(&mut patch_map);
            for (key, value) in patch_map {
                if value.is_null() {
                    config.remove(&key);
                } else {
                    config.insert(key, value);
                }
            }
        }
        if fields.is_null("failover_rules") {
            config.remove("failover_rules");
        } else if fields.contains("failover_rules") {
            let value = normalize_json_object(payload.failover_rules, "failover_rules")?
                .ok_or_else(|| "failover_rules 必须是 JSON 对象".to_string())?;
            let existing_rules = existing
                .config
                .as_ref()
                .and_then(|c| c.get("failover_rules"));
            config.insert(
                "failover_rules".to_string(),
                admin_restore_secret_safe_json(existing_rules, &value),
            );
        }
        let websocket = if fields.contains("responses_websocket_enabled") {
            Some(
                payload
                    .responses_websocket_enabled
                    .ok_or_else(|| "responses_websocket_enabled 必须是布尔值".to_string())?,
            )
        } else {
            None
        };
        finish_provider_config(&mut config, websocket)?;
        updated.config = (!config.is_empty()).then_some(Value::Object(config));
        updated.updated_at_unix_secs = Some(now_unix_secs());
        Ok(updated)
    }
}

// ---------------------------------------------------------------- provider keys

#[derive(Deserialize)]
pub(crate) struct AdminProviderKeyCreateRequest {
    pub(crate) api_formats: Option<Vec<String>>,
    pub(crate) api_key: Option<String>,
    pub(crate) auth_type: Option<String>,
    pub(crate) name: String,
    pub(crate) rate_multipliers: Option<Value>,
    pub(crate) internal_priority: Option<i32>,
    pub(crate) rpm_limit: Option<u32>,
    pub(crate) concurrent_limit: Option<i32>,
    pub(crate) allowed_models: Option<Vec<String>>,
    pub(crate) capabilities: Option<Value>,
    pub(crate) cache_ttl_minutes: Option<i32>,
    pub(crate) max_probe_interval_minutes: Option<i32>,
    pub(crate) note: Option<String>,
    pub(crate) auto_fetch_models: Option<bool>,
    pub(crate) locked_models: Option<Vec<String>>,
    pub(crate) model_include_patterns: Option<Vec<String>>,
    pub(crate) model_exclude_patterns: Option<Vec<String>>,
    pub(crate) fingerprint: Option<Value>,
}

#[derive(Deserialize)]
pub(crate) struct AdminProviderKeyUpdateRequest {
    pub(crate) api_formats: Option<Vec<String>>,
    pub(crate) api_key: Option<String>,
    pub(crate) auth_type: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) rate_multipliers: Option<Value>,
    pub(crate) internal_priority: Option<i32>,
    pub(crate) global_priority_by_format: Option<Value>,
    pub(crate) rpm_limit: Option<u32>,
    pub(crate) concurrent_limit: Option<i32>,
    pub(crate) allowed_models: Option<Vec<String>>,
    pub(crate) capabilities: Option<Value>,
    pub(crate) cache_ttl_minutes: Option<i32>,
    pub(crate) max_probe_interval_minutes: Option<i32>,
    pub(crate) is_active: Option<bool>,
    pub(crate) note: Option<String>,
    pub(crate) auto_fetch_models: Option<bool>,
    pub(crate) locked_models: Option<Vec<String>>,
    pub(crate) model_include_patterns: Option<Vec<String>>,
    pub(crate) model_exclude_patterns: Option<Vec<String>>,
    pub(crate) fingerprint: Option<Value>,
}

/// Key bodies carry secrets (`api_key`, `fingerprint`): never print them.
macro_rules! redacted_debug {
    ($($ty:ident),*) => {$(
        impl std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($ty))
                    .field("name", &self.name)
                    .field("api_formats", &self.api_formats)
                    .finish_non_exhaustive()
            }
        }
    )*};
}
redacted_debug!(AdminProviderKeyCreateRequest, AdminProviderKeyUpdateRequest);

pub(crate) type AdminProviderKeyUpdatePatch = AdminTypedObjectPatch<AdminProviderKeyUpdateRequest>;

fn api_format_list(values: Option<Vec<String>>) -> Result<Value, String> {
    let values =
        normalize_string_list(values).ok_or_else(|| "api_formats 为必填字段".to_string())?;
    let mut seen = BTreeSet::new();
    let formats = values
        .iter()
        .map(|value| normalize_api_format_alias(value))
        .filter(|value| seen.insert(value.clone()))
        .collect::<Vec<_>>();
    Ok(json!(formats))
}

fn json_object_map(
    value: Option<Value>,
    field: &str,
) -> Result<Option<Map<String, Value>>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(format!("{field} 必须是 JSON 对象")),
    }
}

fn rate_multipliers(value: Option<Value>) -> Result<Option<Value>, String> {
    let Some(map) = json_object_map(value, "rate_multipliers")? else {
        return Ok(None);
    };
    let mut normalized = Map::new();
    for (key, value) in map {
        let format = normalize_api_format_alias(&key);
        let multiplier = value
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(|| format!("rate_multipliers.{format} 必须是大于或等于 0 的有限数值"))?;
        normalized.insert(format, Value::from(multiplier));
    }
    Ok((!normalized.is_empty()).then_some(Value::Object(normalized)))
}

fn priority_by_format(value: Option<Value>) -> Result<Option<Value>, String> {
    Ok(
        json_object_map(value, "global_priority_by_format")?.map(|map| {
            Value::Object(
                map.into_iter()
                    .map(|(key, value)| (normalize_api_format_alias(&key), value))
                    .collect(),
            )
        }),
    )
}

fn auth_type(value: Option<&str>) -> Result<String, String> {
    let auth_type = value.unwrap_or("api_key").trim().to_ascii_lowercase();
    match auth_type.as_str() {
        "api_key" | "bearer" => Ok(auth_type),
        _ => Err("auth_type 必须是 api_key 或 bearer".to_string()),
    }
}

fn probe_interval(value: i32) -> Result<i32, String> {
    if (0..=32).contains(&value) {
        Ok(value)
    } else {
        Err("max_probe_interval_minutes 必须在 0 到 32 之间".to_string())
    }
}

fn string_list(values: Option<Vec<String>>) -> Option<Value> {
    normalize_string_list(values).map(|values| json!(values))
}

/// Rejects a raw secret that another raw-secret key of the provider already holds.
fn ensure_unique_secret(
    state: &AppState,
    keys: &[StoredProviderCatalogKey],
    except_key_id: Option<&str>,
    secret: &str,
) -> Result<(), String> {
    for key in keys.iter().filter(|key| {
        Some(key.id.as_str()) != except_key_id
            && matches!(
                key.auth_type.trim().to_ascii_lowercase().as_str(),
                "api_key" | "bearer"
            )
    }) {
        let decrypted = state
            .decrypt_provider_catalog_key_api_key(key)
            .ok()
            .flatten();
        if decrypted.is_some_and(|value| value != "__placeholder__" && value == secret) {
            return Err(format!(
                "该 API Key 已存在于当前 Provider 中（名称: {}）",
                key.name
            ));
        }
    }
    Ok(())
}

fn seal_secret(
    state: &AppState,
    provider_id: &str,
    key_id: &str,
    secret: &str,
) -> Result<String, String> {
    state
        .seal_provider_catalog_key_api_key(provider_id, key_id, secret)
        .map_err(|_| "gateway 未配置 provider key 加密密钥".to_string())
}

impl AppState {
    pub(crate) async fn build_admin_create_provider_key_record(
        &self,
        provider: &StoredProviderCatalogProvider,
        payload: AdminProviderKeyCreateRequest,
    ) -> Result<StoredProviderCatalogKey, String> {
        let name = payload.name.trim();
        if name.is_empty() {
            return Err("name 为必填字段".to_string());
        }
        let api_formats = api_format_list(payload.api_formats)?;
        let auth_type = auth_type(payload.auth_type.as_deref())?;
        let api_key = payload.api_key.unwrap_or_default().trim().to_string();
        let key_id = Uuid::new_v4().to_string();
        let existing_keys = self
            .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
            .await
            .map_err(db_error)?;
        let encrypted_api_key = if api_key.is_empty() {
            None
        } else {
            ensure_unique_secret(self, &existing_keys, None, &api_key)?;
            Some(seal_secret(self, &provider.id, &key_id, &api_key)?)
        };
        let now = now_unix_secs();
        let mut key = StoredProviderCatalogKey::new(
            key_id,
            provider.id.clone(),
            name.to_string(),
            auth_type,
            normalize_json_object(payload.capabilities, "capabilities")?,
            true,
        )
        .map_err(|err| err.to_string())?
        .with_transport_fields(
            Some(api_formats),
            encrypted_api_key,
            rate_multipliers(payload.rate_multipliers)?,
            None,
            string_list(payload.allowed_models),
            None,
            normalize_json_object(payload.fingerprint, "fingerprint")?,
        )
        .map_err(|err| err.to_string())?;
        key.note = trimmed(payload.note);
        key.internal_priority = payload.internal_priority.unwrap_or(50);
        key.rpm_limit = payload.rpm_limit;
        key.concurrent_limit =
            normalize_optional_api_key_concurrent_limit(payload.concurrent_limit)?;
        key.cache_ttl_minutes = payload.cache_ttl_minutes.unwrap_or(5);
        key.max_probe_interval_minutes =
            probe_interval(payload.max_probe_interval_minutes.unwrap_or(32))?;
        key.request_count = Some(0);
        key.success_count = Some(0);
        key.error_count = Some(0);
        key.total_response_time_ms = Some(0);
        key.auto_fetch_models = payload.auto_fetch_models.unwrap_or(false);
        key.locked_models = string_list(payload.locked_models);
        key.model_include_patterns = string_list(payload.model_include_patterns);
        key.model_exclude_patterns = string_list(payload.model_exclude_patterns);
        key.health_by_format = Some(json!({}));
        key.circuit_breaker_by_format = Some(json!({}));
        key.created_at_unix_ms = Some(now);
        key.updated_at_unix_secs = Some(now);
        Ok(key)
    }

    pub(crate) async fn build_admin_update_provider_key_record(
        &self,
        provider: &StoredProviderCatalogProvider,
        existing: &StoredProviderCatalogKey,
        patch: AdminProviderKeyUpdatePatch,
    ) -> Result<StoredProviderCatalogKey, String> {
        let existing_keys = self
            .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
            .await
            .map_err(db_error)?;
        build_admin_update_provider_key_record_with_existing_keys(
            self,
            provider,
            existing,
            &existing_keys,
            patch,
        )
    }

    /// Sets the learned RPM limit through the adaptive-state CAS, retrying on races.
    pub(crate) async fn set_provider_catalog_key_learned_rpm_limit(
        &self,
        key_id: &str,
        learned_rpm_limit: Option<u32>,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredProviderCatalogKey>, GatewayError> {
        let ids = [key_id.to_string()];
        for _ in 0..4 {
            let Some(current) = self.read_provider_catalog_keys_by_ids(&ids).await?.pop() else {
                return Ok(None);
            };
            let expected = ProviderCatalogKeyAdaptiveState::from(&current);
            if expected.learned_rpm_limit == learned_rpm_limit {
                return Ok(Some(current));
            }
            let next = ProviderCatalogKeyAdaptiveState {
                learned_rpm_limit,
                ..expected.clone()
            };
            let update = ProviderCatalogKeyAdaptiveStateUpdate {
                key_id: key_id.to_string(),
                expected,
                next,
                status_snapshot_patch: json!({
                    "learning_confidence": 0.0,
                    "enforcement_active": false
                }),
                updated_at_unix_secs,
            };
            if self
                .compare_and_update_provider_catalog_key_adaptive_state(&update)
                .await?
            {
                return Ok(self.read_provider_catalog_keys_by_ids(&ids).await?.pop());
            }
        }
        Err(GatewayError::Internal(format!(
            "provider key {key_id} adaptive state changed repeatedly while updating"
        )))
    }
}

pub(crate) fn build_admin_update_provider_key_record_with_existing_keys(
    state: &AppState,
    provider: &StoredProviderCatalogProvider,
    existing: &StoredProviderCatalogKey,
    existing_keys: &[StoredProviderCatalogKey],
    patch: AdminProviderKeyUpdatePatch,
) -> Result<StoredProviderCatalogKey, String> {
    let mut updated = existing.clone();
    if provider.id != existing.provider_id {
        // Moving a key re-binds its sealed secret to the new provider.
        updated.encrypted_api_key = state
            .decrypt_provider_catalog_key_api_key(existing)
            .map_err(|_| "无法验证现有 provider API Key".to_string())?
            .map(|plaintext| seal_secret(state, &provider.id, &existing.id, &plaintext))
            .transpose()?;
        updated.provider_id = provider.id.clone();
    }
    let (fields, payload) = patch.into_parts();
    let auto_fetch_disabled =
        existing.auto_fetch_models && matches!(payload.auto_fetch_models, Some(false));
    let current_auth_type = auth_type(Some(&existing.auth_type))?;
    updated.auth_type = match payload.auth_type.as_deref() {
        Some(value) => auth_type(Some(value))?,
        None => current_auth_type,
    };
    match payload.api_key.as_deref().map(str::trim) {
        Some(secret) if !secret.is_empty() && secret != "__placeholder__" => {
            ensure_unique_secret(state, existing_keys, Some(&existing.id), secret)?;
            updated.encrypted_api_key =
                Some(seal_secret(state, &provider.id, &existing.id, secret)?);
        }
        _ if fields.contains("api_key") => updated.encrypted_api_key = None,
        _ => {}
    }
    if fields.contains("api_formats") {
        updated.api_formats = Some(api_format_list(payload.api_formats)?);
    }
    if let Some(name) = payload.name {
        let name = name.trim();
        if name.is_empty() {
            return Err("name 为必填字段".to_string());
        }
        updated.name = name.to_string();
    }
    if fields.contains("rate_multipliers") {
        updated.rate_multipliers = rate_multipliers(payload.rate_multipliers)?;
    }
    if let Some(internal_priority) = payload.internal_priority {
        updated.internal_priority = internal_priority;
    }
    if fields.contains("global_priority_by_format") {
        updated.global_priority_by_format = priority_by_format(payload.global_priority_by_format)?;
    }
    if fields.contains("rpm_limit") {
        updated.rpm_limit = payload.rpm_limit;
        if payload.rpm_limit.is_none() {
            updated.learned_rpm_limit = None;
        }
    }
    if fields.contains("concurrent_limit") {
        updated.concurrent_limit =
            normalize_optional_api_key_concurrent_limit(payload.concurrent_limit)?;
    }
    if fields.contains("allowed_models") {
        updated.allowed_models = string_list(payload.allowed_models);
    } else if auto_fetch_disabled {
        updated.allowed_models = None;
    }
    if fields.contains("capabilities") {
        updated.capabilities = normalize_json_object(payload.capabilities, "capabilities")?;
    }
    if let Some(minutes) = payload.cache_ttl_minutes {
        updated.cache_ttl_minutes = minutes;
    }
    if let Some(minutes) = payload.max_probe_interval_minutes {
        updated.max_probe_interval_minutes = probe_interval(minutes)?;
    }
    if let Some(is_active) = payload.is_active {
        updated.is_active = is_active;
    }
    if fields.contains("note") {
        updated.note = trimmed(payload.note);
    }
    if let Some(auto_fetch_models) = payload.auto_fetch_models {
        updated.auto_fetch_models = auto_fetch_models;
    }
    if fields.contains("locked_models") {
        updated.locked_models = string_list(payload.locked_models);
    }
    if fields.contains("model_include_patterns") {
        updated.model_include_patterns = string_list(payload.model_include_patterns);
    }
    if fields.contains("model_exclude_patterns") {
        updated.model_exclude_patterns = string_list(payload.model_exclude_patterns);
    }
    if fields.contains("fingerprint") {
        updated.fingerprint = normalize_json_object(payload.fingerprint, "fingerprint")?
            .map(|value| admin_restore_secret_safe_json(existing.fingerprint.as_ref(), &value));
    }
    updated.updated_at_unix_secs = Some(now_unix_secs());
    Ok(updated)
}

/// Turning on auto-fetch, or changing what it may keep, refreshes `allowed_models` at once.
pub(crate) fn key_update_requires_model_fetch(
    existing: &StoredProviderCatalogKey,
    updated: &StoredProviderCatalogKey,
) -> bool {
    updated.auto_fetch_models
        && (!existing.auto_fetch_models
            || existing.model_include_patterns != updated.model_include_patterns
            || existing.model_exclude_patterns != updated.model_exclude_patterns
            || existing.locked_models != updated.locked_models)
}

// ---------------------------------------------------------------- endpoints

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderEndpointCreateRequest {
    pub(crate) provider_id: String,
    pub(crate) api_format: String,
    pub(crate) base_url: String,
    pub(crate) custom_path: Option<String>,
    pub(crate) header_rules: Option<Value>,
    pub(crate) body_rules: Option<Value>,
    #[serde(default = "default_endpoint_max_retries")]
    pub(crate) max_retries: i32,
    pub(crate) config: Option<Value>,
}

fn default_endpoint_max_retries() -> i32 {
    2
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderEndpointUpdateRequest {
    pub(crate) base_url: Option<String>,
    pub(crate) custom_path: Option<String>,
    pub(crate) header_rules: Option<Value>,
    pub(crate) body_rules: Option<Value>,
    pub(crate) max_retries: Option<i32>,
    pub(crate) is_active: Option<bool>,
    pub(crate) config: Option<Value>,
}

pub(crate) type AdminProviderEndpointUpdatePatch =
    AdminTypedObjectPatch<AdminProviderEndpointUpdateRequest>;

/// The update fields of an endpoint after base-URL normalization.
#[derive(Debug, Clone, Default)]
pub(crate) struct AdminProviderEndpointUpdateFields {
    pub(crate) base_url: Option<String>,
    pub(crate) custom_path: Option<String>,
    pub(crate) header_rules: Option<Value>,
    pub(crate) body_rules: Option<Value>,
    pub(crate) max_retries: Option<i32>,
    pub(crate) is_active: Option<bool>,
    pub(crate) config: Option<Value>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_admin_provider_endpoint_record(
    id: String,
    provider_id: String,
    normalized_api_format: String,
    api_family: String,
    endpoint_kind: String,
    base_url: String,
    custom_path: Option<String>,
    header_rules: Option<Value>,
    body_rules: Option<Value>,
    max_retries: i32,
    config: Option<Value>,
    now_unix_secs: u64,
) -> Result<StoredProviderCatalogEndpoint, String> {
    StoredProviderCatalogEndpoint::new(
        id,
        provider_id,
        normalized_api_format,
        Some(api_family),
        Some(endpoint_kind),
        true,
    )
    .map_err(|err| err.to_string())?
    .with_timestamps(Some(now_unix_secs), Some(now_unix_secs))
    .with_transport_fields(
        base_url,
        header_rules,
        body_rules,
        Some(max_retries),
        trimmed(custom_path),
        config,
    )
    .map_err(|err| err.to_string())
}

/// Validates rule arrays that may retain masked secrets and restores those secrets.
fn restored_rules(
    existing: Option<&Value>,
    incoming: Option<&Value>,
    field: &str,
    validate: fn(Option<&Value>, &Value) -> Result<(), String>,
    restore: fn(Option<&Value>, &Value) -> Value,
) -> Result<Value, String> {
    let rules = incoming
        .filter(|rules| rules.is_array())
        .ok_or_else(|| format!("{field} 必须是数组或 null"))?;
    validate(existing, rules)?;
    Ok(restore(existing, rules))
}

pub(crate) fn apply_admin_provider_endpoint_update_fields<FC, FN>(
    existing: &StoredProviderCatalogEndpoint,
    contains_field: FC,
    is_null_field: FN,
    payload: &AdminProviderEndpointUpdateFields,
) -> Result<StoredProviderCatalogEndpoint, String>
where
    FC: Fn(&str) -> bool,
    FN: Fn(&str) -> bool,
{
    let mut updated = existing.clone();
    if contains_field("base_url") {
        let base_url = payload
            .base_url
            .as_deref()
            .ok_or_else(|| "base_url 不能为空".to_string())?;
        updated.base_url = admin_restore_secret_safe_url(Some(&existing.base_url), base_url);
    }
    if contains_field("custom_path") {
        updated.custom_path = payload.custom_path.clone();
    }
    if contains_field("header_rules") {
        updated.header_rules = if is_null_field("header_rules") {
            None
        } else {
            Some(restored_rules(
                existing.header_rules.as_ref(),
                payload.header_rules.as_ref(),
                "header_rules",
                admin_validate_retained_header_rule_secrets,
                admin_restore_secret_safe_header_rules,
            )?)
        };
    }
    if contains_field("body_rules") {
        updated.body_rules = if is_null_field("body_rules") {
            None
        } else {
            Some(restored_rules(
                existing.body_rules.as_ref(),
                payload.body_rules.as_ref(),
                "body_rules",
                admin_validate_retained_body_rule_secrets,
                admin_restore_secret_safe_body_rules,
            )?)
        };
    }
    if contains_field("max_retries") {
        let max_retries = payload
            .max_retries
            .ok_or_else(|| "max_retries 必须是 0 到 999 之间的整数".to_string())?;
        if !(0..=999).contains(&max_retries) {
            return Err("max_retries 必须在 0 到 999 之间".to_string());
        }
        updated.max_retries = Some(max_retries);
    }
    if contains_field("is_active") {
        updated.is_active = payload
            .is_active
            .ok_or_else(|| "is_active 必须是布尔值".to_string())?;
    }
    if contains_field("config") {
        updated.config = if is_null_field("config") {
            None
        } else {
            let config = payload
                .config
                .as_ref()
                .filter(|config| config.is_object())
                .ok_or_else(|| "config 必须是对象或 null".to_string())?;
            if let Some(rules) = config.get("response_header_rules") {
                let existing_rules = existing
                    .config
                    .as_ref()
                    .and_then(|config| config.get("response_header_rules"));
                admin_validate_retained_header_rule_secrets(existing_rules, rules)?;
            }
            Some(admin_restore_secret_safe_json(
                existing.config.as_ref(),
                config,
            ))
        };
    }
    Ok(updated)
}

impl AppState {
    pub(crate) async fn build_admin_create_provider_endpoint_record(
        &self,
        provider: &StoredProviderCatalogProvider,
        payload: AdminProviderEndpointCreateRequest,
    ) -> Result<StoredProviderCatalogEndpoint, String> {
        if payload.provider_id.trim() != provider.id {
            return Err("provider_id 不匹配".to_string());
        }
        if !(0..=999).contains(&payload.max_retries) {
            return Err("max_retries 必须在 0 到 999 之间".to_string());
        }
        let (api_format, api_family, endpoint_kind) =
            admin_endpoint_signature_parts(&payload.api_format)
                .ok_or_else(|| format!("无效的 api_format: {}", payload.api_format))?;
        let base_url = normalize_admin_base_url(&payload.base_url)?;
        let existing = self
            .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
            .await
            .map_err(db_error)?;
        if existing
            .iter()
            .any(|endpoint| endpoint.api_format == api_format)
        {
            return Err(format!(
                "Provider {} 已存在 {} 格式的 Endpoint",
                provider.name, api_format
            ));
        }
        let body_rules = payload.body_rules.or_else(|| {
            admin_default_body_rules_for_signature(api_format)
                .and_then(|(_, rules)| (!rules.is_empty()).then_some(Value::Array(rules)))
        });
        build_admin_provider_endpoint_record(
            Uuid::new_v4().to_string(),
            provider.id.clone(),
            api_format.to_string(),
            api_family.to_string(),
            endpoint_kind.to_string(),
            base_url,
            payload.custom_path,
            payload.header_rules,
            body_rules,
            payload.max_retries,
            payload.config,
            now_unix_secs(),
        )
    }
}

pub(crate) fn build_admin_update_provider_endpoint_record(
    existing: &StoredProviderCatalogEndpoint,
    patch: AdminProviderEndpointUpdatePatch,
) -> Result<StoredProviderCatalogEndpoint, String> {
    let (fields, payload) = patch.into_parts();
    let base_url = payload
        .base_url
        .as_deref()
        .map(normalize_admin_base_url)
        .transpose()?;
    let update = AdminProviderEndpointUpdateFields {
        base_url,
        custom_path: payload.custom_path,
        header_rules: payload.header_rules,
        body_rules: payload.body_rules,
        max_retries: payload.max_retries,
        is_active: payload.is_active,
        config: payload.config,
    };
    let mut updated = apply_admin_provider_endpoint_update_fields(
        existing,
        |field| fields.contains(field),
        |field| fields.is_null(field),
        &update,
    )?;
    let (_, api_family, endpoint_kind) = admin_endpoint_signature_parts(&updated.api_format)
        .ok_or_else(|| format!("无效的 api_format: {}", updated.api_format))?;
    updated.api_family = Some(api_family.to_string());
    updated.endpoint_kind = Some(endpoint_kind.to_string());
    updated.updated_at_unix_secs = Some(now_unix_secs());
    Ok(updated)
}

// ---------------------------------------------------------------- provider models

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderModelCreateRequest {
    pub(crate) provider_model_name: String,
    pub(crate) provider_model_mappings: Option<Value>,
    pub(crate) global_model_id: String,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) price_per_request: Option<f64>,
    pub(crate) tiered_pricing: Option<Value>,
    pub(crate) supports_vision: Option<bool>,
    pub(crate) supports_function_calling: Option<bool>,
    pub(crate) supports_streaming: Option<bool>,
    pub(crate) supports_extended_thinking: Option<bool>,
    pub(crate) supports_image_generation: Option<bool>,
    pub(crate) is_active: Option<bool>,
    pub(crate) config: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminProviderModelUpdateRequest {
    pub(crate) provider_model_name: Option<String>,
    pub(crate) provider_model_mappings: Option<Value>,
    pub(crate) global_model_id: Option<String>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) price_per_request: Option<f64>,
    pub(crate) tiered_pricing: Option<Value>,
    pub(crate) supports_vision: Option<bool>,
    pub(crate) supports_function_calling: Option<bool>,
    pub(crate) supports_streaming: Option<bool>,
    pub(crate) supports_extended_thinking: Option<bool>,
    pub(crate) supports_image_generation: Option<bool>,
    pub(crate) is_active: Option<bool>,
    pub(crate) is_available: Option<bool>,
    pub(crate) config: Option<Value>,
}

pub(crate) type AdminProviderModelUpdatePatch =
    AdminTypedObjectPatch<AdminProviderModelUpdateRequest>;

pub(crate) fn normalize_required_trimmed_string(
    value: &str,
    field: &str,
) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{field} 不能为空"));
    }
    Ok(value.to_string())
}

pub(crate) fn normalize_optional_price(
    value: Option<f64>,
    field: &str,
) -> Result<Option<f64>, String> {
    match value {
        Some(value) if !value.is_finite() || value < 0.0 => Err(format!("{field} 必须是非负数")),
        other => Ok(other),
    }
}

/// Normalizes the scope arrays inside each provider model mapping.
fn mapping_scopes(value: Option<Value>) -> Option<Value> {
    let mut value = value?;
    for object in value
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let fields: [(&str, fn(&str) -> String); 3] = [
            ("api_formats", normalize_api_format_alias),
            ("endpoint_ids", |value| value.trim().to_string()),
            ("operations", |value| value.trim().to_ascii_lowercase()),
        ];
        for (field, normalize) in fields {
            let Some(array) = object.get(field).and_then(Value::as_array) else {
                continue;
            };
            let mut seen = BTreeSet::new();
            let values = array
                .iter()
                .filter_map(Value::as_str)
                .map(|value| normalize(value).trim().to_string())
                .filter(|value| !value.is_empty() && seen.insert(value.clone()))
                .map(Value::String)
                .collect::<Vec<_>>();
            if values.is_empty() {
                object.remove(field);
            } else {
                object.insert(field.to_string(), Value::Array(values));
            }
        }
    }
    Some(value)
}

/// A plain provider model of `global_model_id` named `provider_model_name`.
pub(crate) fn plain_provider_model_record(
    provider_id: &str,
    global_model_id: &str,
    provider_model_name: &str,
    price_per_request: Option<f64>,
    tiered_pricing: Option<Value>,
) -> Result<UpsertAdminProviderModelRecord, String> {
    UpsertAdminProviderModelRecord::new(
        Uuid::new_v4().to_string(),
        provider_id.to_string(),
        global_model_id.to_string(),
        provider_model_name.to_string(),
        None,
        price_per_request,
        tiered_pricing,
        None,
        None,
        None,
        None,
        None,
        true,
        true,
        None,
    )
    .map_err(|err| err.to_string())
}

/// Logs a repository failure and answers the generic detail the model endpoints show.
pub(crate) fn model_repository_error(operation: &'static str) -> String {
    tracing::error!(
        event_name = "admin_model_repository_error",
        operation,
        error_category = "repository_unavailable",
        "admin model repository operation failed"
    );
    "Model data temporarily unavailable".to_string()
}

impl AppState {
    /// Every model of a provider (the admin views cap a provider at 10 000 models).
    pub(crate) async fn list_all_admin_provider_models(
        &self,
        provider_id: &str,
    ) -> Result<Vec<StoredAdminProviderModel>, aether_db::DataLayerError> {
        self.data
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: provider_id.to_string(),
                is_active: None,
                offset: 0,
                limit: 10_000,
            })
            .await
    }

    pub(crate) async fn admin_provider_model_name_exists(
        &self,
        provider_id: &str,
        name: &str,
        exclude_model_id: Option<&str>,
    ) -> Result<bool, String> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(false);
        }
        let models = self
            .list_all_admin_provider_models(provider_id)
            .await
            .map_err(|_| model_repository_error("check_provider_model_name"))?;
        Ok(models.into_iter().any(|model| {
            model.provider_model_name == name && exclude_model_id.is_none_or(|id| model.id != id)
        }))
    }

    pub(crate) async fn resolve_admin_global_model_by_id_or_err(
        &self,
        global_model_id: &str,
    ) -> Result<StoredAdminGlobalModel, String> {
        self.get_admin_global_model_by_id(global_model_id)
            .await
            .map_err(|_| model_repository_error("resolve_global_model_by_id"))?
            .ok_or_else(|| format!("GlobalModel {global_model_id} 不存在"))
    }

    pub(crate) async fn build_admin_provider_model_create_record(
        &self,
        provider_id: &str,
        payload: AdminProviderModelCreateRequest,
    ) -> Result<UpsertAdminProviderModelRecord, String> {
        let name =
            normalize_required_trimmed_string(&payload.provider_model_name, "provider_model_name")?;
        if self
            .admin_provider_model_name_exists(provider_id, &name, None)
            .await?
        {
            return Err(format!("模型 '{name}' 已存在"));
        }
        let global_model_id =
            normalize_required_trimmed_string(&payload.global_model_id, "global_model_id")?;
        self.resolve_admin_global_model_by_id_or_err(&global_model_id)
            .await?;
        UpsertAdminProviderModelRecord::new(
            Uuid::new_v4().to_string(),
            provider_id.to_string(),
            global_model_id,
            name,
            mapping_scopes(normalize_json_array(
                payload.provider_model_mappings,
                "provider_model_mappings",
            )?),
            normalize_optional_price(payload.price_per_request, "price_per_request")?,
            normalize_json_object(payload.tiered_pricing, "tiered_pricing")?,
            payload.supports_vision,
            payload.supports_function_calling,
            payload.supports_streaming,
            payload.supports_extended_thinking,
            payload.supports_image_generation,
            payload.is_active.unwrap_or(true),
            true,
            normalize_json_object(payload.config, "config")?,
        )
        .map_err(|err| err.to_string())
    }

    pub(crate) async fn build_admin_provider_model_update_record(
        &self,
        existing: &StoredAdminProviderModel,
        patch: AdminProviderModelUpdatePatch,
    ) -> Result<UpsertAdminProviderModelRecord, String> {
        let (fields, payload) = patch.into_parts();
        let has = |field: &str| fields.contains(field);
        let name = if has("provider_model_name") {
            let name = payload
                .provider_model_name
                .as_deref()
                .ok_or_else(|| "provider_model_name 不能为空".to_string())?;
            let name = normalize_required_trimmed_string(name, "provider_model_name")?;
            if self
                .admin_provider_model_name_exists(&existing.provider_id, &name, Some(&existing.id))
                .await?
            {
                return Err(format!("模型 '{name}' 已存在"));
            }
            name
        } else {
            existing.provider_model_name.clone()
        };
        let global_model_id = if has("global_model_id") {
            let id = payload
                .global_model_id
                .as_deref()
                .ok_or_else(|| "global_model_id 不能为空".to_string())?;
            let id = normalize_required_trimmed_string(id, "global_model_id")?;
            self.resolve_admin_global_model_by_id_or_err(&id).await?;
            id
        } else {
            existing.global_model_id.clone()
        };
        let price_per_request = if has("price_per_request") {
            normalize_optional_price(payload.price_per_request, "price_per_request")?
        } else {
            existing.price_per_request
        };
        let tiered_pricing = if has("tiered_pricing") {
            normalize_json_object(payload.tiered_pricing, "tiered_pricing")?
        } else {
            existing.tiered_pricing.clone()
        };
        let mappings = if has("provider_model_mappings") {
            mapping_scopes(normalize_json_array(
                payload.provider_model_mappings,
                "provider_model_mappings",
            )?)
        } else {
            existing.provider_model_mappings.clone()
        };
        let config = if has("config") {
            normalize_json_object(payload.config, "config")?
        } else {
            existing.config.clone()
        };
        let pick =
            |field: &str, new: Option<bool>, old: Option<bool>| if has(field) { new } else { old };
        UpsertAdminProviderModelRecord::new(
            existing.id.clone(),
            existing.provider_id.clone(),
            global_model_id,
            name,
            mappings,
            price_per_request,
            tiered_pricing,
            pick(
                "supports_vision",
                payload.supports_vision,
                existing.supports_vision,
            ),
            pick(
                "supports_function_calling",
                payload.supports_function_calling,
                existing.supports_function_calling,
            ),
            pick(
                "supports_streaming",
                payload.supports_streaming,
                existing.supports_streaming,
            ),
            pick(
                "supports_extended_thinking",
                payload.supports_extended_thinking,
                existing.supports_extended_thinking,
            ),
            pick(
                "supports_image_generation",
                payload.supports_image_generation,
                existing.supports_image_generation,
            ),
            payload.is_active.unwrap_or(existing.is_active),
            payload.is_available.unwrap_or(existing.is_available),
            config,
        )
        .map_err(|err| err.to_string())
    }
}

// ---------------------------------------------------------------- global models

#[derive(Debug, Deserialize)]
pub(crate) struct AdminGlobalModelCreateRequest {
    pub(crate) name: String,
    pub(crate) display_name: String,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) default_price_per_request: Option<f64>,
    pub(crate) default_tiered_pricing: Option<Value>,
    pub(crate) supported_capabilities: Option<Vec<String>>,
    pub(crate) config: Option<Value>,
    pub(crate) is_active: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminGlobalModelUpdateRequest {
    pub(crate) display_name: Option<String>,
    pub(crate) is_active: Option<bool>,
    #[serde(default, deserialize_with = "num_or_str")]
    pub(crate) default_price_per_request: Option<f64>,
    pub(crate) default_tiered_pricing: Option<Value>,
    pub(crate) supported_capabilities: Option<Vec<String>>,
    pub(crate) config: Option<Value>,
}

pub(crate) type AdminGlobalModelUpdatePatch = AdminTypedObjectPatch<AdminGlobalModelUpdateRequest>;

impl AppState {
    pub(crate) async fn build_admin_global_model_create_record(
        &self,
        payload: AdminGlobalModelCreateRequest,
    ) -> Result<CreateAdminGlobalModelRecord, String> {
        let name = normalize_required_trimmed_string(&payload.name, "name")?;
        let display_name =
            normalize_required_trimmed_string(&payload.display_name, "display_name")?;
        if self
            .get_admin_global_model_by_name(&name)
            .await
            .map_err(db_error)?
            .is_some()
        {
            return Err(format!("GlobalModel '{name}' 已存在"));
        }
        CreateAdminGlobalModelRecord::new(
            Uuid::new_v4().to_string(),
            name,
            display_name,
            payload.is_active.unwrap_or(true),
            normalize_optional_price(
                payload.default_price_per_request,
                "default_price_per_request",
            )?,
            normalize_json_object(payload.default_tiered_pricing, "default_tiered_pricing")?,
            string_list(payload.supported_capabilities),
            normalize_json_object(payload.config, "config")?,
        )
        .map_err(|err| err.to_string())
    }
}

pub(crate) fn build_admin_global_model_update_record(
    existing: &StoredAdminGlobalModel,
    patch: AdminGlobalModelUpdatePatch,
) -> Result<UpdateAdminGlobalModelRecord, String> {
    let (fields, payload) = patch.into_parts();
    let display_name = if fields.contains("display_name") {
        let name = payload
            .display_name
            .as_deref()
            .ok_or_else(|| "display_name 不能为空".to_string())?;
        normalize_required_trimmed_string(name, "display_name")?
    } else {
        existing.display_name.clone()
    };
    let price = if fields.contains("default_price_per_request") {
        normalize_optional_price(
            payload.default_price_per_request,
            "default_price_per_request",
        )?
    } else {
        existing.default_price_per_request
    };
    let tiered_pricing = if fields.contains("default_tiered_pricing") {
        normalize_json_object(payload.default_tiered_pricing, "default_tiered_pricing")?
    } else {
        existing.default_tiered_pricing.clone()
    };
    let capabilities = if fields.contains("supported_capabilities") {
        string_list(payload.supported_capabilities)
    } else {
        existing.supported_capabilities.clone()
    };
    let config = if fields.contains("config") {
        normalize_json_object(payload.config, "config")?
    } else {
        existing.config.clone()
    };
    UpdateAdminGlobalModelRecord::new(
        existing.id.clone(),
        display_name,
        payload.is_active.unwrap_or(existing.is_active),
        price,
        tiered_pricing,
        capabilities,
        config,
    )
    .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_timeouts_follow_the_execution_protocol_ranges() {
        let max_request = aether_common::contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS as f64;
        let max_stream =
            aether_common::contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS as f64;
        for (value, ok) in [
            (1.0, true),
            (max_request, true),
            (0.0, false),
            (f64::NAN, false),
        ] {
            assert_eq!(request_timeout(Some(value)).is_ok(), ok, "{value}");
        }
        assert!(request_timeout(Some(max_request + 1.0)).is_err());
        assert_eq!(
            stream_first_byte_timeout(Some(max_stream)),
            Ok(Some(max_stream))
        );
        assert!(stream_first_byte_timeout(Some(max_stream + 1.0)).is_err());
    }

    #[test]
    fn provider_config_normalization_rules() {
        let mut config = Map::new();
        finish_provider_config(&mut config, Some(true)).expect("websocket flag");
        assert_eq!(config["responses_websocket"], json!({"enabled": true}));
        for (bad, field) in [
            (
                json!({"responses_websocket": {"enabled": "yes"}}),
                "enabled",
            ),
            (json!({"responses_websocket": {}}), "必填"),
            (
                json!({"chat_pii_redaction": {"enabled": true, "x": 1}}),
                "仅支持",
            ),
            (json!({"chat_pii_redaction": true}), "JSON 对象"),
        ] {
            let mut config = bad.as_object().cloned().unwrap_or_default();
            let error = finish_provider_config(&mut config, None).expect_err("invalid config");
            assert!(error.contains(field), "{error}");
        }
    }

    #[test]
    fn key_field_normalizers() {
        assert_eq!(auth_type(Some(" Bearer ")), Ok("bearer".to_string()));
        assert!(auth_type(Some("oauth")).is_err());
        assert!(probe_interval(33).is_err());
        assert_eq!(
            rate_multipliers(Some(json!({"openai:chat": 1.5}))),
            Ok(Some(json!({"openai:chat": 1.5})))
        );
        assert!(rate_multipliers(Some(json!({"openai:chat": -1}))).is_err());
        assert_eq!(rate_multipliers(Some(json!({}))), Ok(None));
    }

    #[test]
    fn mapping_scopes_are_trimmed_and_deduplicated() {
        let mapped = mapping_scopes(Some(json!([{
            "name": "alias",
            "endpoint_ids": [" e1 ", "e1", ""],
            "operations": [" Chat ", "chat"],
            "api_formats": []
        }])));
        assert_eq!(
            mapped,
            Some(json!([{"name": "alias", "endpoint_ids": ["e1"], "operations": ["chat"]}]))
        );
    }
}
