//! Interactive exports. Credentials never leave the gateway: secrets are redacted,
//! provider keys / API keys / OAuth providers are exported disabled, and every
//! credential-bearing record is marked `credential_state=not_exported`.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, StoredAdminGlobalModel,
    StoredAdminProviderModel,
};
use chrono::Utc;
use serde_json::{json, Map, Value};

use super::document::*;
use crate::api::admin::provider::redaction::{
    admin_secret_safe_body_rules, admin_secret_safe_header_rules, admin_secret_safe_json,
    admin_secret_safe_url,
};
use crate::api::admin::system::settings;
use crate::api::ai::admin_endpoint_signature_parts;
use crate::api::http::ApiResult;
use crate::handlers::shared::unix_secs_to_rfc3339;
use crate::{AppState, GatewayError};

const PAGE: usize = 1_000;

/// Config keys that are not secrets themselves but identify one (e.g. the SMTP login).
pub(super) fn is_private_config_key(key: &str) -> bool {
    key.trim().eq_ignore_ascii_case("smtp_user")
}

fn redact(value: Option<&Value>) -> Option<Value> {
    value.map(|value| admin_secret_safe_json(Some(value)))
}

fn redact_url(value: Option<&str>) -> Option<String> {
    value.and_then(|value| {
        admin_secret_safe_url(Some(value))
            .as_str()
            .map(ToOwned::to_owned)
    })
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    value.and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect()
    })
}

fn format_signature(value: &str) -> Option<String> {
    admin_endpoint_signature_parts(value.trim()).map(|(signature, _, _)| signature.to_string())
}

pub(super) async fn all_global_models(
    state: &AppState,
) -> Result<Vec<StoredAdminGlobalModel>, GatewayError> {
    let mut models = Vec::new();
    loop {
        let query = AdminGlobalModelListQuery {
            offset: models.len(),
            limit: PAGE,
            is_active: None,
            search: None,
        };
        let page = state.list_admin_global_models(&query).await?;
        let done = page.items.is_empty() || models.len() + page.items.len() >= page.total;
        models.extend(page.items);
        if done {
            return Ok(models);
        }
    }
}

pub(super) async fn all_provider_models(
    state: &AppState,
    provider_id: &str,
) -> Result<Vec<StoredAdminProviderModel>, GatewayError> {
    let mut models = Vec::new();
    loop {
        let query = AdminProviderModelListQuery {
            provider_id: provider_id.to_string(),
            is_active: None,
            offset: models.len(),
            limit: PAGE,
        };
        let page = state.list_admin_provider_models(&query).await?;
        let done = page.len() < PAGE;
        models.extend(page);
        if done {
            return Ok(models);
        }
    }
}

pub(super) async fn export_config(state: &AppState) -> ApiResult<Value> {
    let global_models = all_global_models(state).await?;
    let model_names = global_models
        .iter()
        .map(|model| (model.id.clone(), model.name.clone()))
        .collect::<BTreeMap<_, _>>();
    let global_models = global_models
        .into_iter()
        .map(|model| GlobalModel {
            name: model.name,
            display_name: model.display_name,
            usage_count: u64::try_from(model.usage_count).ok(),
            default_price_per_request: model.default_price_per_request,
            default_tiered_pricing: redact(model.default_tiered_pricing.as_ref()),
            supported_capabilities: strings(model.supported_capabilities.as_ref()),
            config: redact(model.config.as_ref()),
            is_active: model.is_active,
        })
        .collect();

    let system_configs = settings::list_entries(state)
        .await?
        .into_iter()
        .filter(|entry| !settings::is_sensitive(&entry.key) && !is_private_config_key(&entry.key))
        .map(|entry| ConfigEntry {
            value: redact(Some(&entry.value)).unwrap_or(Value::Null),
            key: entry.key,
            description: entry.description,
        })
        .collect();

    let oauth_providers = state
        .list_oauth_provider_configs()
        .await?
        .into_iter()
        .map(|provider| OAuthProvider {
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            client_id: provider.client_id,
            client_secret: None,
            authorization_url_override: redact_url(provider.authorization_url_override.as_deref()),
            token_url_override: redact_url(provider.token_url_override.as_deref()),
            userinfo_url_override: redact_url(provider.userinfo_url_override.as_deref()),
            scopes: provider.scopes,
            redirect_uri: redact_url(Some(&provider.redirect_uri)).unwrap_or_default(),
            frontend_callback_url: redact_url(Some(&provider.frontend_callback_url))
                .unwrap_or_default(),
            attribute_mapping: redact(provider.attribute_mapping.as_ref()),
            extra_config: redact(provider.extra_config.as_ref()),
            is_enabled: false,
        })
        .collect();

    let document = ConfigDocument {
        version: CONFIG_VERSION.to_string(),
        exported_at: Utc::now().to_rfc3339(),
        credential_state: Some(NOT_EXPORTED.to_string()),
        global_models,
        providers: export_providers(state, &model_names).await?,
        oauth_providers,
        system_configs,
    };
    Ok(
        serde_json::to_value(document)
            .map_err(|error| GatewayError::Internal(error.to_string()))?,
    )
}

async fn export_providers(
    state: &AppState,
    model_names: &BTreeMap<String, String>,
) -> Result<Vec<Provider>, GatewayError> {
    let providers = state.list_provider_catalog_providers(false).await?;
    let ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let mut endpoints = BTreeMap::<String, Vec<_>>::new();
    for endpoint in state
        .list_provider_catalog_endpoints_by_provider_ids(&ids)
        .await?
    {
        endpoints
            .entry(endpoint.provider_id.clone())
            .or_default()
            .push(endpoint);
    }
    let mut keys = BTreeMap::<String, Vec<_>>::new();
    for key in state
        .list_provider_catalog_keys_by_provider_ids(&ids)
        .await?
    {
        keys.entry(key.provider_id.clone()).or_default().push(key);
    }

    let mut exported = Vec::with_capacity(providers.len());
    for provider in providers {
        let endpoints = endpoints.remove(&provider.id).unwrap_or_default();
        let endpoint_formats = endpoints
            .iter()
            .filter_map(|endpoint| format_signature(&endpoint.api_format))
            .collect::<BTreeSet<_>>();
        let mut keys = keys.remove(&provider.id).unwrap_or_default();
        keys.sort_by(|left, right| {
            (
                left.internal_priority,
                left.created_at_unix_ms.unwrap_or(0),
                &left.id,
            )
                .cmp(&(
                    right.internal_priority,
                    right.created_at_unix_ms.unwrap_or(0),
                    &right.id,
                ))
        });
        let models = all_provider_models(state, &provider.id).await?;
        exported.push(Provider {
            name: provider.name,
            description: provider.description,
            website: redact_url(provider.website.as_deref()),
            provider_priority: Some(provider.provider_priority),
            is_active: provider.is_active,
            concurrent_limit: provider.concurrent_limit,
            max_retries: provider.max_retries,
            stream_first_byte_timeout: provider.stream_first_byte_timeout_secs,
            request_timeout: provider.request_timeout_secs,
            config: redact(provider.config.as_ref()),
            endpoints: endpoints
                .into_iter()
                .map(|endpoint| Endpoint {
                    base_url: redact_url(Some(&endpoint.base_url)).unwrap_or_default(),
                    header_rules: endpoint
                        .header_rules
                        .as_ref()
                        .map(|rules| admin_secret_safe_header_rules(Some(rules))),
                    body_rules: endpoint
                        .body_rules
                        .as_ref()
                        .map(|rules| admin_secret_safe_body_rules(Some(rules))),
                    config: redact(endpoint.config.as_ref()),
                    api_format: endpoint.api_format,
                    max_retries: endpoint.max_retries,
                    is_active: endpoint.is_active,
                    custom_path: endpoint.custom_path,
                })
                .collect(),
            api_keys: keys
                .into_iter()
                .map(|key| {
                    let api_formats = key_formats(key.api_formats.as_ref(), &endpoint_formats);
                    ProviderKey {
                        api_key: None,
                        auth_type: Some(key.auth_type),
                        name: Some(key.name),
                        note: key.note,
                        supported_endpoints: Some(api_formats.clone()),
                        api_formats: Some(api_formats),
                        rate_multipliers: redact(key.rate_multipliers.as_ref()),
                        internal_priority: Some(key.internal_priority),
                        global_priority_by_format: redact(key.global_priority_by_format.as_ref()),
                        rpm_limit: key.rpm_limit,
                        allowed_models: strings(key.allowed_models.as_ref()),
                        capabilities: redact(key.capabilities.as_ref()),
                        cache_ttl_minutes: Some(key.cache_ttl_minutes),
                        max_probe_interval_minutes: Some(key.max_probe_interval_minutes),
                        auto_fetch_models: Some(key.auto_fetch_models),
                        locked_models: strings(key.locked_models.as_ref()),
                        model_include_patterns: strings(key.model_include_patterns.as_ref()),
                        model_exclude_patterns: strings(key.model_exclude_patterns.as_ref()),
                        is_active: false,
                        fingerprint: redact(key.fingerprint.as_ref()),
                        credential_state: Some(NOT_EXPORTED.to_string()),
                    }
                })
                .collect(),
            models: models
                .into_iter()
                .map(|model| ProviderModel {
                    global_model_name: model_names.get(&model.global_model_id).cloned(),
                    provider_model_name: model.provider_model_name,
                    provider_model_mappings: redact(model.provider_model_mappings.as_ref()),
                    price_per_request: model.price_per_request,
                    tiered_pricing: redact(model.tiered_pricing.as_ref()),
                    supports_vision: model.supports_vision,
                    supports_function_calling: model.supports_function_calling,
                    supports_streaming: model.supports_streaming,
                    supports_extended_thinking: model.supports_extended_thinking,
                    supports_image_generation: model.supports_image_generation,
                    is_active: model.is_active,
                    config: redact(model.config.as_ref()),
                })
                .collect(),
        });
    }
    Ok(exported)
}

/// A key's declared formats (normalized, deduplicated); a key that never declared
/// any serves every endpoint of its provider.
fn key_formats(raw: Option<&Value>, endpoint_formats: &BTreeSet<String>) -> Vec<String> {
    let Some(raw) = raw else {
        return endpoint_formats.iter().cloned().collect();
    };
    let mut seen = BTreeSet::new();
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(format_signature)
        .filter(|format| seen.insert(format.clone()))
        .collect()
}

pub(super) async fn export_users(state: &AppState) -> ApiResult<Value> {
    let users = state.list_non_admin_export_users().await?;
    let user_ids = users.iter().map(|user| user.id.clone()).collect::<Vec<_>>();
    let usage = state
        .summarize_usage_totals_by_user_ids(&user_ids)
        .await?
        .into_iter()
        .map(|totals| (totals.user_id.clone(), totals))
        .collect::<BTreeMap<_, _>>();
    let wallets = state
        .list_wallet_snapshots_by_user_ids(&user_ids)
        .await?
        .into_iter()
        .filter_map(|wallet| Some((wallet.user_id.clone()?, wallet)))
        .collect::<BTreeMap<_, _>>();
    let mut api_keys = BTreeMap::<String, Vec<_>>::new();
    for key in state
        .list_auth_api_key_export_records_by_user_ids(&user_ids)
        .await?
    {
        if !key.is_standalone {
            api_keys.entry(key.user_id.clone()).or_default().push(key);
        }
    }
    let mut memberships = BTreeMap::<String, Vec<_>>::new();
    for membership in state
        .list_user_group_memberships_by_user_ids(&user_ids)
        .await?
    {
        memberships
            .entry(membership.user_id.clone())
            .or_default()
            .push(membership);
    }
    let standalone = state.list_auth_api_key_export_standalone_records().await?;
    let standalone_ids = standalone
        .iter()
        .map(|key| key.api_key_id.clone())
        .collect::<Vec<_>>();
    let standalone_wallets = state
        .list_wallet_snapshots_by_api_key_ids(&standalone_ids)
        .await?
        .into_iter()
        .filter_map(|wallet| Some((wallet.api_key_id.clone()?, wallet)))
        .collect::<BTreeMap<_, _>>();

    let user_groups = state
        .list_user_groups()
        .await?
        .into_iter()
        .map(|group| {
            json!({
                "id": group.id,
                "name": group.name,
                "description": group.description,
                "allowed_providers": group.allowed_providers,
                "allowed_providers_mode": group.allowed_providers_mode,
                "allowed_api_formats": group.allowed_api_formats,
                "allowed_api_formats_mode": group.allowed_api_formats_mode,
                "allowed_models": group.allowed_models,
                "allowed_models_mode": group.allowed_models_mode,
                "rate_limit": group.rate_limit,
                "rate_limit_mode": group.rate_limit_mode,
            })
        })
        .collect::<Vec<_>>();

    let users = users
        .into_iter()
        .map(|user| {
            let wallet = wallets.get(&user.id);
            let groups = memberships.remove(&user.id).unwrap_or_default();
            let totals = usage.get(&user.id);
            let keys = api_keys.remove(&user.id).unwrap_or_default();
            json!({
                "id": user.id,
                "email": user.email,
                "email_verified": user.email_verified,
                "username": user.username,
                "role": user.role,
                "allowed_providers": user.allowed_providers,
                "allowed_providers_mode": user.allowed_providers_mode,
                "allowed_api_formats": user.allowed_api_formats,
                "allowed_api_formats_mode": user.allowed_api_formats_mode,
                "allowed_models": user.allowed_models,
                "allowed_models_mode": user.allowed_models_mode,
                "rate_limit": user.rate_limit,
                "rate_limit_mode": user.rate_limit_mode,
                "model_capability_settings": user.model_capability_settings,
                "feature_settings": user.feature_settings,
                "group_ids": groups.iter().map(|group| &group.group_id).collect::<Vec<_>>(),
                "group_names": groups.iter().map(|group| &group.group_name).collect::<Vec<_>>(),
                "unlimited": wallet.is_some_and(|wallet| wallet.limit_mode.eq_ignore_ascii_case("unlimited")),
                "wallet": serialize_admin_system_users_export_wallet(wallet),
                "is_active": user.is_active,
                "request_count": totals.map_or(0, |totals| totals.request_count),
                "total_tokens": totals.map_or(0, |totals| totals.total_tokens),
                "api_keys": keys.iter().map(|key| api_key_json(key, None, true)).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    let standalone_keys = standalone
        .iter()
        .map(|key| api_key_json(key, standalone_wallets.get(&key.api_key_id), false))
        .collect::<Vec<_>>();

    Ok(json!({
        "version": USERS_VERSION,
        "exported_at": Utc::now().to_rfc3339(),
        "user_groups": user_groups,
        "users": users,
        "standalone_keys": standalone_keys,
        "usage_aggregates": state.db()?.usage_aggregates().export().await?,
    }))
}

fn api_key_json(
    key: &aether_db::repository::auth::StoredAuthApiKeyExportRecord,
    wallet: Option<&aether_db::repository::wallet::StoredWalletSnapshot>,
    with_standalone_flag: bool,
) -> Value {
    let mut payload = Map::from_iter([
        ("api_key_id".into(), json!(key.api_key_id)),
        ("name".into(), json!(key.name)),
        ("allowed_providers".into(), json!(key.allowed_providers)),
        ("allowed_api_formats".into(), json!(key.allowed_api_formats)),
        ("allowed_models".into(), json!(key.allowed_models)),
        ("ip_rules".into(), json!(key.ip_rules)),
        ("rate_limit".into(), json!(key.rate_limit)),
        ("concurrent_limit".into(), json!(key.concurrent_limit)),
        ("force_capabilities".into(), json!(key.force_capabilities)),
        ("feature_settings".into(), json!(key.feature_settings)),
        ("is_active".into(), json!(false)),
        (
            "expires_at".into(),
            json!(key.expires_at_unix_secs.and_then(unix_secs_to_rfc3339)),
        ),
        (
            "auto_delete_on_expiry".into(),
            json!(key.auto_delete_on_expiry),
        ),
        ("total_requests".into(), json!(key.total_requests)),
        ("total_tokens".into(), json!(key.total_tokens)),
        ("total_cost_usd".into(), json!(key.total_cost_usd)),
        (
            "wallet".into(),
            serialize_admin_system_users_export_wallet(wallet).unwrap_or(Value::Null),
        ),
        ("credential_state".into(), json!(NOT_EXPORTED)),
    ]);
    if with_standalone_flag {
        payload.insert("is_standalone".into(), json!(key.is_standalone));
    }
    Value::Object(payload)
}

pub(super) async fn export_data(state: &AppState) -> ApiResult<Value> {
    Ok(json!({
        "version": DATA_VERSION,
        "exported_at": Utc::now().to_rfc3339(),
        "config_data": export_config(state).await?,
        "user_data": export_users(state).await?,
    }))
}
