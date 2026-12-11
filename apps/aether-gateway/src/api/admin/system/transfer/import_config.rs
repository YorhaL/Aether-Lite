//! Configuration import: global models, providers with their endpoints, keys and models,
//! OAuth providers and system configs.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::{
    CreateAdminGlobalModelRecord, StoredAdminProviderModel, UpdateAdminGlobalModelRecord,
    UpsertAdminProviderModelRecord,
};
use aether_db::repository::oauth_providers::{
    EncryptedSecretUpdate, UpsertOAuthProviderConfigRecord,
};
use aether_db::repository::provider_catalog::StoredProviderCatalogProvider;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::document::*;
use super::export::{all_global_models, all_provider_models, is_private_config_key};
use super::restore::Before;
use super::{Run, Undo, UNAVAILABLE};
use crate::api::admin::provider::redaction::{
    admin_restore_secret_safe_body_rules, admin_restore_secret_safe_header_rules,
    admin_restore_secret_safe_json,
};
use crate::api::admin::provider::write::{
    apply_admin_provider_endpoint_update_fields, build_admin_provider_endpoint_record,
    normalize_optional_price, retain_supported_provider_config, AdminProviderCreateRequest,
    AdminProviderEndpointUpdateFields, AdminProviderEndpointUpdatePatch,
    AdminProviderKeyCreateRequest, AdminProviderKeyUpdatePatch, AdminProviderUpdatePatch,
};
use crate::api::admin::shared::{
    normalize_json_array, normalize_json_object, normalize_string_list,
};
use crate::api::admin::system::settings::{self, ConfigUpdate};
use crate::api::ai::admin_endpoint_signature_parts;
use crate::api::http::{ApiError, ApiResult};
use crate::handlers::public::normalize_admin_base_url;
use crate::handlers::shared::{
    identity_oauth_provider_secret_binding_matches, seal_identity_oauth_provider_client_secret,
};

#[derive(Default, Serialize)]
struct Stats {
    global_models: Counter,
    providers: Counter,
    endpoints: Counter,
    keys: Counter,
    models: Counter,
    oauth: Counter,
    system_configs: Counter,
    errors: Vec<String>,
}

/// How an incoming record meets the existing one with the same identity.
pub(super) enum Merge<T> {
    Create,
    Skip(T),
    Overwrite(T),
}

/// The skip / error / overwrite decision shared by every record kind; skips are counted.
pub(super) fn merge<T>(
    mode: MergeMode,
    existing: Option<T>,
    counter: &mut Counter,
    conflict: impl FnOnce() -> String,
) -> ApiResult<Merge<T>> {
    let Some(existing) = existing else {
        return Ok(Merge::Create);
    };
    match mode {
        MergeMode::Skip => {
            counter.skipped += 1;
            Ok(Merge::Skip(existing))
        }
        MergeMode::Error => Err(ApiError::bad_request(conflict())),
        MergeMode::Overwrite => Ok(Merge::Overwrite(existing)),
    }
}

pub(super) fn invalid(detail: impl Into<String>) -> ApiError {
    ApiError::bad_request(detail.into())
}

fn required(value: &str, field: &str) -> ApiResult<String> {
    let value = value.trim();
    match value.is_empty() {
        true => Err(invalid(format!("{field} 不能为空"))),
        false => Ok(value.to_string()),
    }
}

fn price(value: Option<f64>, field: &str) -> ApiResult<Option<f64>> {
    let value = normalize_optional_price(value, field).map_err(invalid)?;
    if let Some(value) = value {
        check_money(value, field).map_err(invalid)?;
    }
    Ok(value)
}

fn object(value: Option<Value>, field: &str) -> ApiResult<Option<Value>> {
    normalize_json_object(value, field).map_err(invalid)
}

fn now_unix_secs() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp()).unwrap_or_default()
}

fn format_parts(raw: &str) -> ApiResult<(String, String, String)> {
    admin_endpoint_signature_parts(raw.trim())
        .map(|(signature, family, kind)| {
            (signature.to_string(), family.to_string(), kind.to_string())
        })
        .ok_or_else(|| invalid(format!("无效的 api_format: {raw}")))
}

fn is_redacted(value: &str) -> bool {
    matches!(value.trim(), "***" | "********")
}

fn has_redaction(value: &Value) -> bool {
    match value {
        Value::String(value) => is_redacted(value),
        Value::Array(items) => items.iter().any(has_redaction),
        Value::Object(object) => object.values().any(has_redaction),
        _ => false,
    }
}

fn has_rule_marker(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(has_rule_marker),
        Value::Object(object) => object.iter().any(|(key, value)| {
            matches!(
                key.as_str(),
                "has_value" | "has_pattern" | "has_replacement"
            ) && value.as_bool() == Some(true)
                || has_rule_marker(value)
        }),
        _ => false,
    }
}

/// Drops redaction placeholders (`***`, `has_*` markers) left by a redacted export.
fn strip_placeholders(value: Value) -> Option<Value> {
    match value {
        Value::String(value) if is_redacted(&value) => None,
        Value::Array(items) => Some(Value::Array(
            items
                .into_iter()
                .filter(|item| !has_rule_marker(item))
                .filter_map(strip_placeholders)
                .collect(),
        )),
        Value::Object(object) => Some(Value::Object(
            object
                .into_iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "has_credentials" | "has_value" | "has_pattern" | "has_replacement"
                    )
                })
                .filter_map(|(key, value)| strip_placeholders(value).map(|value| (key, value)))
                .collect(),
        )),
        value => Some(value),
    }
}

/// In a redacted document, restores secrets the export masked from the existing record,
/// and drops placeholders that have nothing to restore from.
fn unredact(existing: Option<&Value>, incoming: Option<Value>, redacted: bool) -> Option<Value> {
    let incoming = incoming?;
    if !redacted {
        return Some(incoming);
    }
    strip_placeholders(match existing {
        Some(existing) => admin_restore_secret_safe_json(Some(existing), &incoming),
        None => incoming,
    })
}

/// [`unredact`] for header/body rule lists: a rule whose masked secret cannot be restored
/// is dropped rather than imported with a placeholder.
fn unredact_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    redacted: bool,
    restore: fn(Option<&Value>, &Value) -> Value,
) -> Option<Value> {
    let incoming = incoming?;
    if !redacted {
        return Some(incoming);
    }
    let restored = existing.map_or_else(
        || incoming.clone(),
        |existing| restore(Some(existing), &incoming),
    );
    let (Some(incoming_rules), Some(restored_rules)) = (incoming.as_array(), restored.as_array())
    else {
        return strip_placeholders(restored);
    };
    Some(Value::Array(
        incoming_rules
            .iter()
            .zip(restored_rules)
            .filter(|(incoming, restored)| {
                let masked = has_rule_marker(incoming) || has_redaction(incoming);
                !(masked && (existing.is_none() || has_redaction(restored)))
            })
            .filter_map(|(_, restored)| strip_placeholders(restored.clone()))
            .collect(),
    ))
}

fn provider_config(
    existing: Option<&Value>,
    incoming: Option<Value>,
    redacted: bool,
) -> ApiResult<Option<Value>> {
    let Some(mut config) = object(unredact(existing, incoming, redacted), "config")? else {
        return Ok(None);
    };
    if let Some(map) = config.as_object_mut() {
        retain_supported_provider_config(map);
        if map.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(config))
}

pub(super) struct ConfigImport {
    request: ConfigRequest,
}

impl ConfigImport {
    pub(super) fn parse(root: Map<String, Value>) -> ApiResult<Self> {
        Ok(Self {
            request: ConfigRequest::parse(root)?,
        })
    }

    pub(super) async fn apply(&self, run: &mut Run<'_>) -> ApiResult<Value> {
        let state = run.state;
        if !state.has_global_model_data_reader()
            || !state.has_global_model_data_writer()
            || !state.has_provider_catalog_data_reader()
            || !state.has_provider_catalog_data_writer()
        {
            return Err(ApiError::unavailable(UNAVAILABLE));
        }
        let mut stats = Stats::default();
        let model_ids = self.global_models(run, &mut stats).await?;
        let mut providers = state
            .list_provider_catalog_providers(false)
            .await?
            .into_iter()
            .map(|provider| (provider.name.clone(), provider))
            .collect::<BTreeMap<_, _>>();
        let raw_providers = raw_items(&self.request.root, "providers");
        for (provider, raw) in self.request.document.providers.iter().zip(raw_providers) {
            self.provider(run, &mut stats, &mut providers, &model_ids, provider, raw)
                .await?;
        }
        self.oauth_providers(run, &mut stats).await?;
        self.system_configs(run, &mut stats).await?;
        Ok(json!({ "message": "配置导入成功", "stats": stats }))
    }

    /// Imports global models and returns every model id by name.
    async fn global_models(
        &self,
        run: &mut Run<'_>,
        stats: &mut Stats,
    ) -> ApiResult<BTreeMap<String, String>> {
        let state = run.state;
        let redacted = self.request.redacted;
        let existing = all_global_models(state)
            .await?
            .into_iter()
            .map(|model| (model.name.clone(), model))
            .collect::<BTreeMap<_, _>>();
        let mut ids = existing
            .iter()
            .map(|(name, model)| (name.clone(), model.id.clone()))
            .collect::<BTreeMap<_, _>>();
        for model in &self.request.document.global_models {
            let name = required(&model.name, "name")?;
            let display_name = required(&model.display_name, "display_name")?;
            let default_price =
                price(model.default_price_per_request, "default_price_per_request")?;
            let current = existing.get(&name);
            let tiered = unredact(
                current.and_then(|model| model.default_tiered_pricing.as_ref()),
                model.default_tiered_pricing.clone(),
                redacted,
            );
            let tiered = object(tiered, "default_tiered_pricing")?;
            let capabilities = normalize_string_list(model.supported_capabilities.clone())
                .map(|items| json!(items));
            let config = unredact(
                current.and_then(|model| model.config.as_ref()),
                model.config.clone(),
                redacted,
            );
            let config = object(config, "config")?;
            let conflict = || format!("GlobalModel '{name}' 已存在");
            match merge(
                self.request.merge_mode,
                ids.get(&name).cloned(),
                &mut stats.global_models,
                conflict,
            )? {
                Merge::Skip(_) => {}
                Merge::Overwrite(id) => {
                    if let Some(current) = current {
                        run.overwriting(Before::GlobalModel(current.clone()));
                    }
                    let mut record = UpdateAdminGlobalModelRecord::new(
                        id,
                        display_name,
                        model.is_active,
                        default_price,
                        tiered,
                        capabilities,
                        config,
                    )
                    .map_err(|error| invalid(error.to_string()))?;
                    record.usage_count = model.usage_count;
                    run.exec(state.update_admin_global_model(&record)).await?;
                    stats.global_models.updated += 1;
                }
                Merge::Create => {
                    let mut record = CreateAdminGlobalModelRecord::new(
                        Uuid::new_v4().to_string(),
                        name.clone(),
                        display_name,
                        model.is_active,
                        default_price,
                        tiered,
                        capabilities,
                        config,
                    )
                    .map_err(|error| invalid(error.to_string()))?;
                    record.usage_count = model.usage_count;
                    let created = async {
                        Ok(state
                            .create_admin_global_model(&record)
                            .await?
                            .map(|model| model.id))
                    };
                    let id = run.write(created, || record.id.clone()).await?;
                    run.created(Undo::GlobalModel(id.clone()));
                    ids.insert(name, id);
                    stats.global_models.created += 1;
                }
            }
        }
        Ok(ids)
    }

    async fn provider(
        &self,
        run: &mut Run<'_>,
        stats: &mut Stats,
        providers: &mut BTreeMap<String, StoredProviderCatalogProvider>,
        model_ids: &BTreeMap<String, String>,
        provider: &Provider,
        raw: &Map<String, Value>,
    ) -> ApiResult<()> {
        let state = run.state;
        let redacted = self.request.redacted;
        let name = required(&provider.name, "name")?;
        let malformed = || invalid(format!("Provider '{name}' 配置格式无效"));
        let conflict = || format!("Provider '{name}' 已存在");
        let row = match merge(
            self.request.merge_mode,
            providers.get(&name).cloned(),
            &mut stats.providers,
            conflict,
        )? {
            Merge::Skip(existing) => existing,
            Merge::Overwrite(existing) => {
                run.overwriting(Before::Provider(existing.clone()));
                let patch =
                    AdminProviderUpdatePatch::from_object(raw.clone()).map_err(|_| malformed())?;
                let mut record = state
                    .build_admin_update_provider_record(&existing, patch)
                    .await
                    .map_err(invalid)?;
                record.config =
                    provider_config(existing.config.as_ref(), provider.config.clone(), redacted)?;
                let updated = run
                    .write(state.update_provider_catalog_provider(&record), || {
                        record.clone()
                    })
                    .await?;
                stats.providers.updated += 1;
                updated
            }
            Merge::Create => {
                let payload = serde_json::from_value::<AdminProviderCreateRequest>(Value::Object(
                    raw.clone(),
                ))
                .map_err(|_| malformed())?;
                let (mut record, shift) = state
                    .build_admin_create_provider_record(payload)
                    .await
                    .map_err(invalid)?;
                record.config = provider_config(None, provider.config.clone(), redacted)?;
                let created = run
                    .write(
                        state.create_provider_catalog_provider(&record, shift),
                        || record.clone(),
                    )
                    .await?;
                run.created(Undo::Provider(created.id.clone()));
                stats.providers.created += 1;
                created
            }
        };
        providers.insert(name.clone(), row.clone());
        let formats = self
            .endpoints(run, stats, &row, &name, provider, raw)
            .await?;
        self.keys(run, stats, &row, &name, &formats, provider, raw)
            .await?;
        self.models(run, stats, &row, &name, model_ids, provider)
            .await
    }

    /// Imports a provider's endpoints and returns the formats it now serves.
    async fn endpoints(
        &self,
        run: &mut Run<'_>,
        stats: &mut Stats,
        provider: &StoredProviderCatalogProvider,
        name: &str,
        imported: &Provider,
        raw: &Map<String, Value>,
    ) -> ApiResult<BTreeSet<String>> {
        let state = run.state;
        let redacted = self.request.redacted;
        let mut endpoints = state
            .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
            .await?
            .into_iter()
            .map(|endpoint| (endpoint.api_format.clone(), endpoint))
            .collect::<BTreeMap<_, _>>();
        for (endpoint, raw) in imported.endpoints.iter().zip(raw_items(raw, "endpoints")) {
            let (format, family, kind) = format_parts(&endpoint.api_format)?;
            let conflict = || format!("Endpoint '{format}' 已存在于 Provider '{name}'");
            let row = match merge(
                self.request.merge_mode,
                endpoints.get(&format).cloned(),
                &mut stats.endpoints,
                conflict,
            )? {
                Merge::Skip(_) => continue,
                Merge::Overwrite(existing) => {
                    run.overwriting(Before::Endpoint(existing.clone()));
                    let patch = AdminProviderEndpointUpdatePatch::from_object(raw.clone())
                        .map_err(|_| invalid("Provider Endpoint 配置格式无效"))?;
                    let (fields, payload) = patch.into_parts();
                    let update = AdminProviderEndpointUpdateFields {
                        base_url: payload
                            .base_url
                            .as_deref()
                            .map(normalize_admin_base_url)
                            .transpose()
                            .map_err(invalid)?,
                        custom_path: payload.custom_path,
                        header_rules: unredact_rules(
                            existing.header_rules.as_ref(),
                            payload.header_rules,
                            redacted,
                            admin_restore_secret_safe_header_rules,
                        ),
                        body_rules: unredact_rules(
                            existing.body_rules.as_ref(),
                            payload.body_rules,
                            redacted,
                            admin_restore_secret_safe_body_rules,
                        ),
                        max_retries: payload.max_retries,
                        is_active: payload.is_active,
                        config: payload.config,
                    };
                    let mut record = apply_admin_provider_endpoint_update_fields(
                        &existing,
                        |field| fields.contains(field),
                        |field| fields.is_null(field),
                        &update,
                    )
                    .map_err(invalid)?;
                    record.api_format = format.clone();
                    record.api_family = Some(family);
                    record.endpoint_kind = Some(kind);
                    record.updated_at_unix_secs = Some(now_unix_secs());
                    let updated = run
                        .write(state.update_provider_catalog_endpoint(&record), || {
                            record.clone()
                        })
                        .await?;
                    stats.endpoints.updated += 1;
                    updated
                }
                Merge::Create => {
                    let mut record = build_admin_provider_endpoint_record(
                        Uuid::new_v4().to_string(),
                        provider.id.clone(),
                        format.clone(),
                        family,
                        kind,
                        normalize_admin_base_url(&endpoint.base_url).map_err(invalid)?,
                        endpoint.custom_path.clone(),
                        unredact_rules(
                            None,
                            endpoint.header_rules.clone(),
                            redacted,
                            admin_restore_secret_safe_header_rules,
                        ),
                        unredact_rules(
                            None,
                            endpoint.body_rules.clone(),
                            redacted,
                            admin_restore_secret_safe_body_rules,
                        ),
                        endpoint.max_retries.unwrap_or(2),
                        endpoint.config.clone(),
                        now_unix_secs(),
                    )
                    .map_err(invalid)?
                    .with_health_score(1.0);
                    record.is_active = endpoint.is_active;
                    let created = run
                        .write(state.create_provider_catalog_endpoint(&record), || {
                            record.clone()
                        })
                        .await?;
                    run.created(Undo::Endpoint {
                        provider_id: provider.id.clone(),
                        id: created.id.clone(),
                    });
                    stats.endpoints.created += 1;
                    created
                }
            };
            endpoints.insert(format, row);
        }
        Ok(endpoints.into_keys().collect())
    }

    #[allow(clippy::too_many_arguments)]
    async fn keys(
        &self,
        run: &mut Run<'_>,
        stats: &mut Stats,
        provider: &StoredProviderCatalogProvider,
        name: &str,
        formats: &BTreeSet<String>,
        imported: &Provider,
        raw: &Map<String, Value>,
    ) -> ApiResult<()> {
        let state = run.state;
        let mut keys = state
            .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
            .await?;
        let mut secrets = BTreeSet::new();
        for (key, raw) in imported.api_keys.iter().zip(raw_items(raw, "api_keys")) {
            let (key_formats, missing) = key_formats(key, formats);
            if !missing.is_empty() {
                stats.errors.push(format!(
                    "Key (Provider: {name}) 的 api_formats 未配置对应 Endpoint，已跳过: {missing:?}"
                ));
            }
            let auth_type = key
                .auth_type
                .as_deref()
                .unwrap_or("api_key")
                .trim()
                .to_ascii_lowercase();
            if key_formats.is_empty() || !matches!(auth_type.as_str(), "api_key" | "bearer") {
                stats.keys.skipped += 1;
                continue;
            }
            let omitted = key.credential_state.as_deref().map(str::trim) == Some(NOT_EXPORTED);
            if key.credential_state.is_some() && !omitted {
                return Err(invalid("Provider Key credential_state 无效"));
            }
            let secret = key
                .api_key
                .as_deref()
                .map(str::trim)
                .filter(|secret| !secret.is_empty());
            if key.api_key.as_deref().is_some_and(is_redacted) || (omitted && secret.is_some()) {
                return Err(invalid("Provider Key 脱敏占位符或未导出的凭据不能导入"));
            }
            if secret.is_some_and(|secret| !secrets.insert(secret.to_string())) {
                return Err(invalid(format!("Provider '{name}' 的凭据在导入文档中重复")));
            }
            let mut payload = raw.clone();
            payload.remove("credential_state");
            if omitted {
                payload.remove("api_key");
            }
            payload.insert("api_formats".into(), json!(key_formats));

            // Keys are matched by secret, or by name when the secret was not exported.
            let index = match (omitted, secret) {
                (true, _) => key
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .and_then(|target| {
                        keys.iter().position(|existing| {
                            existing.auth_type.trim().eq_ignore_ascii_case(&auth_type)
                                && existing.name == target
                        })
                    }),
                (false, Some(secret)) => {
                    let mut found = None;
                    for (index, existing) in keys.iter().enumerate() {
                        let decrypted = state
                            .decrypt_provider_catalog_key_api_key(existing)
                            .map_err(|error| invalid(error.into_message()))?;
                        if decrypted.as_deref() == Some(secret) {
                            found = Some(index);
                            break;
                        }
                    }
                    found
                }
                (false, None) => None,
            };
            if omitted && index.is_none() {
                stats.keys.skipped += 1;
                continue;
            }
            let fingerprint_redacted = self.request.redacted || omitted;
            let malformed = || invalid("Provider Key 配置格式无效");
            let conflict = || format!("Provider '{name}' 中存在重复 Key");
            match merge(self.request.merge_mode, index, &mut stats.keys, conflict)? {
                Merge::Skip(_) => {}
                Merge::Overwrite(index) => {
                    run.overwriting(Before::ProviderKey(keys[index].clone()));
                    let existing = &keys[index];
                    let patch = AdminProviderKeyUpdatePatch::from_object(payload)
                        .map_err(|_| malformed())?;
                    let mut record = state
                        .build_admin_update_provider_key_record(provider, existing, patch)
                        .await
                        .map_err(invalid)?;
                    let fingerprint = unredact(
                        existing.fingerprint.as_ref(),
                        key.fingerprint.clone(),
                        fingerprint_redacted,
                    );
                    record.fingerprint = object(fingerprint, "fingerprint")?;
                    let mut updated = run
                        .write(state.update_provider_catalog_key(&record), || {
                            record.clone()
                        })
                        .await?;
                    if record.learned_rpm_limit != existing.learned_rpm_limit {
                        let learned = state.set_provider_catalog_key_learned_rpm_limit(
                            &record.id,
                            record.learned_rpm_limit,
                            record.updated_at_unix_secs,
                        );
                        updated = run.write(learned, || updated.clone()).await?;
                    }
                    if !run.dry {
                        keys[index] = updated;
                    }
                    stats.keys.updated += 1;
                }
                Merge::Create => {
                    let request = serde_json::from_value::<AdminProviderKeyCreateRequest>(
                        Value::Object(payload),
                    )
                    .map_err(|_| malformed())?;
                    let mut record = state
                        .build_admin_create_provider_key_record(provider, request)
                        .await
                        .map_err(invalid)?;
                    record.is_active = key.is_active;
                    record.global_priority_by_format = object(
                        key.global_priority_by_format.clone(),
                        "global_priority_by_format",
                    )?;
                    let fingerprint = unredact(None, key.fingerprint.clone(), fingerprint_redacted);
                    record.fingerprint = object(fingerprint, "fingerprint")?;
                    let created = run
                        .write(state.create_provider_catalog_key(&record), || {
                            record.clone()
                        })
                        .await?;
                    run.created(Undo::ProviderKey {
                        provider_id: provider.id.clone(),
                        id: created.id.clone(),
                    });
                    if !run.dry {
                        keys.push(created);
                    }
                    stats.keys.created += 1;
                }
            }
        }
        Ok(())
    }

    async fn models(
        &self,
        run: &mut Run<'_>,
        stats: &mut Stats,
        provider: &StoredProviderCatalogProvider,
        name: &str,
        model_ids: &BTreeMap<String, String>,
        imported: &Provider,
    ) -> ApiResult<()> {
        let state = run.state;
        let mut models = all_provider_models(state, &provider.id)
            .await?
            .into_iter()
            .map(|model| (model.provider_model_name.clone(), model))
            .collect::<BTreeMap<_, _>>();
        for model in &imported.models {
            let Some(global_name) = model
                .global_model_name
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                stats.errors.push(format!(
                    "跳过无 global_model_name 的模型 (Provider: {name})"
                ));
                continue;
            };
            let Some(global_id) = model_ids.get(global_name) else {
                stats
                    .errors
                    .push(format!("GlobalModel '{global_name}' 不存在，跳过模型"));
                continue;
            };
            let model_name = required(&model.provider_model_name, "provider_model_name")?;
            let conflict = || format!("Model '{model_name}' 已存在于 Provider '{name}'");
            let existing = models.get(&model_name).cloned();
            let (record, existed) = match merge(
                self.request.merge_mode,
                existing,
                &mut stats.models,
                conflict,
            )? {
                Merge::Skip(_) => continue,
                Merge::Overwrite(existing) => (
                    {
                        run.overwriting(Before::ProviderModel(existing.clone()));
                        self.model_record(provider, Some(&existing), global_id, model)?
                    },
                    true,
                ),
                Merge::Create => (self.model_record(provider, None, global_id, model)?, false),
            };
            if !run.dry {
                let row = match existed {
                    true => state.update_admin_provider_model(&record).await?,
                    false => state.create_admin_provider_model(&record).await?,
                }
                .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))?;
                if !existed {
                    run.created(Undo::ProviderModel {
                        provider_id: provider.id.clone(),
                        id: row.id.clone(),
                    });
                }
                models.insert(model_name, row);
            }
            stats.models.record(existed);
        }
        Ok(())
    }

    fn model_record(
        &self,
        provider: &StoredProviderCatalogProvider,
        existing: Option<&StoredAdminProviderModel>,
        global_model_id: &str,
        model: &ProviderModel,
    ) -> ApiResult<UpsertAdminProviderModelRecord> {
        let redacted = self.request.redacted;
        let restore = |current: Option<&Value>, incoming: &Option<Value>| {
            unredact(current, incoming.clone(), redacted)
        };
        let mappings = restore(
            existing.and_then(|model| model.provider_model_mappings.as_ref()),
            &model.provider_model_mappings,
        );
        let tiered = restore(
            existing.and_then(|model| model.tiered_pricing.as_ref()),
            &model.tiered_pricing,
        );
        let config = restore(
            existing.and_then(|model| model.config.as_ref()),
            &model.config,
        );
        UpsertAdminProviderModelRecord::new(
            existing.map_or_else(|| Uuid::new_v4().to_string(), |model| model.id.clone()),
            provider.id.clone(),
            global_model_id.to_string(),
            required(&model.provider_model_name, "provider_model_name")?,
            normalize_json_array(mappings, "provider_model_mappings").map_err(invalid)?,
            price(model.price_per_request, "price_per_request")?,
            object(tiered, "tiered_pricing")?,
            model.supports_vision,
            model.supports_function_calling,
            model.supports_streaming,
            model.supports_extended_thinking,
            model.supports_image_generation,
            model.is_active,
            true,
            object(config, "config")?,
        )
        .map_err(|error| invalid(error.to_string()))
    }

    async fn oauth_providers(&self, run: &mut Run<'_>, stats: &mut Stats) -> ApiResult<()> {
        let state = run.state;
        let imported = &self.request.document.oauth_providers;
        if imported.is_empty() {
            return Ok(());
        }
        let existing = state
            .list_oauth_provider_configs()
            .await?
            .into_iter()
            .map(|provider| (provider.provider_type.clone(), provider))
            .collect::<BTreeMap<_, _>>();
        let mut seen = existing.keys().cloned().collect::<BTreeSet<_>>();
        for (index, provider) in imported.iter().enumerate() {
            let original_type = provider.provider_type.clone();
            let provider = legacy_oauth_provider(provider.clone(), &self.request.document.version)?;
            let record = oauth_record(&provider)?;
            let provider_type = record.provider_type.clone();
            let existed = seen.contains(&provider_type);
            let conflict = || format!("OAuth Provider '{provider_type}' 已存在");
            if let Merge::Skip(_) = merge(
                self.request.merge_mode,
                existed.then_some(()),
                &mut stats.oauth,
                conflict,
            )? {
                continue;
            }
            if let Some(current) = existing.get(&provider_type) {
                run.overwriting(Before::OAuth(current.clone()));
            }
            let mut record = record;
            // Imported plaintext is bound to the final record, endpoints and redirects included.
            if let Some(secret) = provider.client_secret.as_deref().map(str::trim) {
                if !secret.is_empty() && !is_redacted(secret) {
                    let sealed = seal_identity_oauth_provider_client_secret(state, &record, secret)
                        .map_err(invalid)?;
                    record.client_secret_encrypted = EncryptedSecretUpdate::Set(sealed);
                }
            }
            // A kept secret must not be replayed against a different client or endpoint.
            if matches!(
                record.client_secret_encrypted,
                EncryptedSecretUpdate::Preserve
            ) {
                if let Some(current) = existing.get(&provider_type) {
                    let has_secret = current
                        .client_secret_encrypted
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty());
                    if has_secret
                        && !identity_oauth_provider_secret_binding_matches(current, &record)
                            .map_err(invalid)?
                    {
                        return Err(invalid(
                            "导入 OAuth Provider 时修改了 Client ID、端点或 redirect_uri，必须提供 client_secret",
                        ));
                    }
                }
            }
            let persisted = match run.dry {
                true => true,
                false => state.upsert_oauth_provider_config(&record).await?.is_some(),
            };
            if !persisted {
                stats.oauth.skipped += (imported.len() - index) as u64;
                stats.errors.push(
                    "当前运行环境不支持 OAuth Provider 配置读写，已跳过 oauth_providers".into(),
                );
                break;
            }
            if !existed {
                run.created(Undo::OAuth(provider_type.clone()));
                seen.insert(provider_type);
            }
            stats.oauth.record(existed);
            if !record.is_enabled && imported[index].is_enabled {
                stats.errors.push(format!(
                    "旧版 OAuth Provider '{original_type}' 已安全迁移并停用，请复核域名白名单后重新启用"
                ));
            }
        }
        Ok(())
    }

    async fn system_configs(&self, run: &mut Run<'_>, stats: &mut Stats) -> ApiResult<()> {
        let state = run.state;
        let mut existing = settings::list_entries(state)
            .await?
            .into_iter()
            .map(|entry| (settings::normalize_key(&entry.key), entry))
            .collect::<BTreeMap<_, _>>();
        let mut created = BTreeSet::new();
        let mut entries = self
            .request
            .document
            .system_configs
            .iter()
            .collect::<Vec<_>>();
        // A destination-bound secret is applied after the destination it is bound to.
        entries.sort_by_key(|entry| settings::normalize_key(&entry.key) == "smtp_password");
        for entry in entries {
            let key = settings::normalize_key(&entry.key);
            if self.request.redacted
                && (settings::is_sensitive(&key) || is_private_config_key(&key))
            {
                stats.system_configs.skipped += 1;
                continue;
            }
            let exists = existing.contains_key(&key) || created.contains(&key);
            let conflict = || format!("SystemConfig '{key}' 已存在");
            if let Merge::Skip(_) = merge(
                self.request.merge_mode,
                exists.then_some(()),
                &mut stats.system_configs,
                conflict,
            )? {
                continue;
            }
            if let Some(current) = existing.get(&key) {
                run.overwriting(Before::Config {
                    key: current.key.clone(),
                    value: current.value.clone(),
                    description: current.description.clone(),
                });
            }
            let update =
                ConfigUpdate::parse(&entry.key, entry.value.clone(), entry.description.clone())?;
            if !run.dry {
                settings::apply_update(state, update).await?;
            }
            if !exists {
                run.created(Undo::Config(key.clone()));
                created.insert(key);
            }
            stats.system_configs.record(exists);
        }
        Ok(())
    }
}

/// A key's import formats: declared formats (or the provider's when none are declared),
/// normalized and deduplicated, split into served ones and ones without an endpoint.
fn key_formats(
    key: &ProviderKey,
    endpoint_formats: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let source = key
        .api_formats
        .clone()
        .filter(|items| !items.is_empty())
        .or_else(|| {
            key.supported_endpoints
                .clone()
                .filter(|items| !items.is_empty())
        })
        .unwrap_or_else(|| endpoint_formats.iter().cloned().collect());
    let (mut served, mut missing, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
    for raw in source
        .iter()
        .map(|raw| raw.trim())
        .filter(|raw| !raw.is_empty())
    {
        match format_parts(raw) {
            Err(_) => missing.push(raw.to_string()),
            Ok((format, _, _)) if !seen.insert(format.clone()) => {}
            Ok((format, _, _))
                if !endpoint_formats.is_empty() && !endpoint_formats.contains(&format) =>
            {
                missing.push(format)
            }
            Ok((format, _, _)) => served.push(format),
        }
    }
    (served, missing)
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn oauth_record(provider: &OAuthProvider) -> ApiResult<UpsertOAuthProviderConfigRecord> {
    let record = UpsertOAuthProviderConfigRecord {
        provider_type: required(&provider.provider_type, "provider_type")?,
        display_name: required(&provider.display_name, "display_name")?,
        client_id: required(&provider.client_id, "client_id")?,
        client_secret_encrypted: EncryptedSecretUpdate::Preserve,
        authorization_url_override: trimmed(provider.authorization_url_override.as_deref()),
        token_url_override: trimmed(provider.token_url_override.as_deref()),
        userinfo_url_override: trimmed(provider.userinfo_url_override.as_deref()),
        scopes: normalize_string_list(provider.scopes.clone()),
        redirect_uri: required(&provider.redirect_uri, "redirect_uri")?,
        frontend_callback_url: required(&provider.frontend_callback_url, "frontend_callback_url")?,
        attribute_mapping: object(provider.attribute_mapping.clone(), "attribute_mapping")?,
        extra_config: object(provider.extra_config.clone(), "extra_config")?,
        icon_url: None,
        is_enabled: provider.is_enabled,
    };
    record
        .validate()
        .map_err(|error| invalid(error.to_string()))?;
    Ok(record)
}

/// Documents before 2.3 allowed arbitrary OAuth provider types and no domain allow-list.
/// Such providers become `custom_*` providers restricted to their endpoint domains, and are
/// disabled whenever that changed anything, so an operator reviews them first.
fn legacy_oauth_provider(mut provider: OAuthProvider, version: &str) -> ApiResult<OAuthProvider> {
    if !matches!(version.trim(), "2.0" | "2.1" | "2.2") {
        return Ok(provider);
    }
    let original = required(&provider.provider_type, "provider_type")?.to_ascii_lowercase();
    let custom = original == "custom_oidc"
        || ["custom_oidc_", "custom_", "oidc_"]
            .iter()
            .any(|prefix| original.starts_with(prefix));
    let mut review = false;
    provider.provider_type = match original.as_str() {
        "linuxdo" => {
            return Ok(OAuthProvider {
                provider_type: original,
                ..provider
            })
        }
        _ if custom => original,
        _ => {
            review = true;
            legacy_custom_type(&original)
        }
    };
    let mut extra = match provider.extra_config.take() {
        Some(Value::Object(config)) => config,
        Some(_) => return Err(invalid("extra_config must be an object")),
        None => Map::new(),
    };
    let has_domains = extra
        .get("allowed_domains")
        .or_else(|| extra.get("oauth_allowed_domains"))
        .and_then(Value::as_array)
        .is_some_and(|domains| !domains.is_empty());
    if !has_domains {
        extra.insert("allowed_domains".into(), json!(legacy_domains(&provider)?));
        review = true;
    }
    provider.extra_config = Some(Value::Object(extra));
    provider.is_enabled &= !review;
    Ok(provider)
}

fn legacy_custom_type(original: &str) -> String {
    let mut suffix = String::with_capacity(original.len());
    for character in original.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-' {
            suffix.push(character);
        } else if !suffix.ends_with('_') {
            suffix.push('_');
        }
    }
    let suffix = suffix.trim_matches(['_', '-']);
    let candidate = format!("custom_{suffix}");
    if !suffix.is_empty() && candidate.len() <= 64 {
        return candidate;
    }
    let digest = format!("{:x}", Sha256::digest(original.as_bytes()));
    format!("custom_legacy_{}", &digest[..16])
}

fn legacy_domains(provider: &OAuthProvider) -> ApiResult<Vec<String>> {
    let mut domains = BTreeSet::new();
    for (field, value) in [
        (
            "authorization_url_override",
            &provider.authorization_url_override,
        ),
        ("token_url_override", &provider.token_url_override),
        ("userinfo_url_override", &provider.userinfo_url_override),
    ] {
        let value = trimmed(value.as_deref())
            .ok_or_else(|| invalid(format!("legacy custom OAuth provider is missing {field}")))?;
        let host = url::Url::parse(&value)
            .ok()
            .and_then(|url| {
                url.host_str()
                    .map(|host| host.trim_end_matches('.').to_ascii_lowercase())
            })
            .filter(|host| !host.is_empty())
            .ok_or_else(|| invalid(format!("legacy custom OAuth provider has invalid {field}")))?;
        domains.insert(host);
    }
    Ok(domains.into_iter().collect())
}
