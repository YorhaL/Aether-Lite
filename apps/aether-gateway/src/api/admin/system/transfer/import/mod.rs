use super::ADMIN_SYSTEM_DATA_EXPORT_VERSION;
use super::ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED;
use super::{is_interactive_export_private_system_config_key, SystemExportMode};
use crate::api::admin::core::provider::endpoints as admin_provider_endpoints_pure;
use crate::api::admin::core::provider::models_write as admin_provider_models_write_pure;
use crate::api::admin::core::provider::redaction::{
    admin_restore_secret_safe_body_rules, admin_restore_secret_safe_header_rules,
    admin_restore_secret_safe_json, admin_restore_secret_safe_proxy,
};
use crate::api::admin::provider::endpoints_admin::payloads::AdminProviderEndpointUpdatePatch;
use crate::api::admin::provider::shared::payloads::{
    AdminProviderCreateRequest, AdminProviderKeyCreateRequest, AdminProviderKeyUpdatePatch,
    AdminProviderUpdatePatch,
};
use crate::api::admin::provider::write::keys::build_admin_update_provider_key_record_with_existing_keys;
use crate::api::admin::provider::write::normalize::retain_supported_provider_config;
use crate::api::admin::shared::{
    normalize_json_array, normalize_json_object, normalize_string_list,
};
use crate::api::admin::system::settings::configs::{
    apply_admin_system_config_update, is_sensitive_admin_system_config_key,
};
use crate::api::admin::system::settings::model::{
    normalize_admin_system_config_key, parse_admin_system_config_update,
};
use crate::api::admin::system::transfer::{
    parse_admin_system_config_array, parse_admin_system_config_import_request,
    parse_admin_system_config_nested_array, AdminImportMergeMode,
    AdminSystemConfigEndpoint as ImportedEndpoint, AdminSystemConfigEntry as ImportedSystemConfig,
    AdminSystemConfigGlobalModel as ImportedGlobalModel, AdminSystemConfigImportCounter,
    AdminSystemConfigImportStats, AdminSystemConfigOAuthProvider as ImportedOAuthProvider,
    AdminSystemConfigProvider as ImportedProvider,
    AdminSystemConfigProviderKey as ImportedProviderKey,
    AdminSystemConfigProviderModel as ImportedProviderModel, ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS,
};
use crate::api::admin::users::{
    hash_admin_user_api_key, normalize_admin_feature_settings, normalize_admin_list_policy_mode,
    normalize_admin_rate_limit_policy_mode, normalize_admin_user_api_formats,
    normalize_admin_user_ip_rules, normalize_admin_user_string_list,
};
use crate::api::ai::admin_endpoint_signature_parts;
use crate::handlers::public::normalize_admin_base_url;
use crate::handlers::shared::seal_auth_api_key_secret;
use crate::AppState;
use crate::GatewayError;
use aether_db::repository::admission::{
    AdmissionPolicyScope, AdmissionScopeKind, StoredAdmissionPolicy,
};
use aether_db::repository::global_models::{
    CreateAdminGlobalModelRecord, UpdateAdminGlobalModelRecord, UpsertAdminProviderModelRecord,
};
use aether_db::repository::oauth_providers::{
    EncryptedSecretUpdate, UpsertOAuthProviderConfigRecord,
};
use aether_db::repository::system::{
    AdminSystemStatsUserDailyAggregate, AdminSystemUsageAggregateImportMode,
    AdminSystemUsageAggregateImportSummary, AdminSystemUsageAggregateSnapshot,
};
use aether_db::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use axum::{body::Bytes, http};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const ADMIN_SYSTEM_USERS_RECOVERY_IMPORT_VERSION: (u32, u32) = (1, 5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemImportMode {
    InteractiveUpload,
    RecoveryBackup,
    /// Internal aggregate rollback. Credentials remain redacted, but operational active flags
    /// from the checkpoint are restored exactly like a recovery backup.
    RollbackCheckpoint,
    /// Internal aggregate rollback for a recovery backup. Unlike the interactive checkpoint,
    /// this mode carries the encrypted/decrypted credential fields needed to restore values that
    /// the failed recovery import may already have overwritten.
    RecoveryRollbackCheckpoint,
}

impl SystemImportMode {
    fn restores_credentials(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RecoveryRollbackCheckpoint
        )
    }

    fn preserves_active_state(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RollbackCheckpoint | Self::RecoveryRollbackCheckpoint
        )
    }

    fn is_rollback_checkpoint(self) -> bool {
        matches!(
            self,
            Self::RollbackCheckpoint | Self::RecoveryRollbackCheckpoint
        )
    }

    fn allows_audit_admin_restore(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RecoveryRollbackCheckpoint
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ImportedApiKeyMaterial {
    key_hash: String,
    key_plaintext: Option<String>,
}

#[derive(Debug, Clone)]
struct ExistingWalletMutation {
    before: StoredWalletSnapshot,
    // `None` means the import observed an existing wallet but did not receive a
    // verifiable post-write snapshot. Rollback must report that as a failure
    // rather than guessing or applying an owner-blind overwrite.
    after: Option<StoredWalletSnapshot>,
}

#[derive(Debug, Clone)]
struct ExistingUserMutation {
    before_auth: aether_db::repository::users::StoredUserAuthRecord,
    after_auth: aether_db::repository::users::StoredUserAuthRecord,
    before_export: Option<aether_db::repository::users::StoredUserExportRow>,
    after_export: Option<aether_db::repository::users::StoredUserExportRow>,
    before_model_capability_settings: Option<Value>,
    after_model_capability_settings: Option<Value>,
    before_feature_settings: Option<Value>,
    after_feature_settings: Option<Value>,
    before_group_ids: Vec<String>,
    after_group_ids: Vec<String>,
}

#[derive(Debug, Clone)]
struct ExistingUserGroupMutation {
    before: aether_db::repository::users::StoredUserGroup,
    after: aether_db::repository::users::StoredUserGroup,
}

#[derive(Debug, Clone)]
struct ExistingApiKeyMutation {
    before: aether_db::repository::auth::StoredAuthApiKeyExportRecord,
    after: aether_db::repository::auth::StoredAuthApiKeyExportRecord,
}

#[cfg(test)]
fn synthetic_rollback_export_row(
    auth: &aether_db::repository::users::StoredUserAuthRecord,
    model_capability_settings: Option<Value>,
    feature_settings: Option<Value>,
) -> Result<aether_db::repository::users::StoredUserExportRow, GatewayError> {
    aether_db::repository::users::StoredUserExportRow::new(
        auth.id.clone(),
        auth.email.clone(),
        auth.email_verified,
        auth.username.clone(),
        auth.password_hash.clone(),
        auth.role.clone(),
        auth.auth_source.clone(),
        auth.allowed_providers.clone().map(Value::from),
        auth.allowed_api_formats.clone().map(Value::from),
        auth.allowed_models.clone().map(Value::from),
        None,
        model_capability_settings,
        auth.is_active,
    )
    .map(|row| row.with_feature_settings(feature_settings))
    .and_then(|row| {
        row.with_policy_modes(
            auth.allowed_providers_mode.clone(),
            auth.allowed_api_formats_mode.clone(),
            auth.allowed_models_mode.clone(),
            "system".to_string(),
        )
    })
    .map_err(|err| GatewayError::Internal(err.to_string()))
}

/// Records rows created by one aggregate import invocation.  A post-failure full-table diff is
/// unsafe because ordinary admin mutations may run concurrently with the aggregate operation;
/// only these IDs are eligible for compensation.
#[derive(Debug, Default)]
struct AggregateMutationJournal {
    admission_policies: BTreeMap<
        String,
        (
            AdmissionPolicyScope,
            Option<StoredAdmissionPolicy>,
            Option<StoredAdmissionPolicy>,
        ),
    >,
    global_model_ids: BTreeSet<String>,
    provider_ids: BTreeSet<String>,
    provider_endpoint_ids: BTreeSet<(String, String)>,
    provider_key_ids: BTreeSet<(String, String)>,
    provider_model_ids: BTreeSet<(String, String)>,
    oauth_provider_types: BTreeSet<String>,
    system_config_keys: BTreeSet<String>,
    user_group_ids: BTreeSet<String>,
    user_ids: BTreeSet<String>,
    user_wallet_snapshots: BTreeMap<(String, String), StoredWalletSnapshot>,
    api_key_wallet_snapshots: BTreeMap<(String, String), StoredWalletSnapshot>,
    existing_user_wallets: BTreeMap<(String, String), ExistingWalletMutation>,
    existing_api_key_wallets: BTreeMap<(String, String), ExistingWalletMutation>,
    existing_users: BTreeMap<String, ExistingUserMutation>,
    existing_user_groups: BTreeMap<String, ExistingUserGroupMutation>,
    existing_user_api_keys: BTreeMap<(String, String), ExistingApiKeyMutation>,
    existing_standalone_api_keys: BTreeMap<String, ExistingApiKeyMutation>,
    user_api_key_ids: BTreeSet<(String, String)>,
    standalone_api_key_ids: BTreeSet<String>,
}

fn invalid_request(detail: impl Into<String>) -> (http::StatusCode, Value) {
    (
        http::StatusCode::BAD_REQUEST,
        json!({ "detail": detail.into() }),
    )
}

fn normalize_imported_system_config_key(key: &str) -> String {
    normalize_admin_system_config_key(key)
}

fn build_admin_system_data_import_part_body(
    root: &Map<String, Value>,
    field_name: &str,
    merge_mode: AdminImportMergeMode,
) -> Result<Bytes, (http::StatusCode, Value)> {
    let mut part = match root.get(field_name) {
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(invalid_request(format!("{field_name} 必须是对象"))),
        None => return Err(invalid_request(format!("{field_name} 为必填字段"))),
    };

    let merge_mode_value = serde_json::to_value(merge_mode)
        .map_err(|err| invalid_request(format!("merge_mode 序列化失败: {err}")))?;
    part.insert("merge_mode".to_string(), merge_mode_value);

    serde_json::to_vec(&Value::Object(part))
        .map(Bytes::from)
        .map_err(|err| invalid_request(format!("{field_name} 序列化失败: {err}")))
}

fn build_aggregate_rollback_body_with_options(
    checkpoint: &Value,
    _is_config: bool,
) -> Result<Bytes, GatewayError> {
    let mut object = checkpoint.as_object().cloned().ok_or_else(|| {
        GatewayError::Internal("aggregate rollback checkpoint must be a JSON object".to_string())
    })?;
    object.insert("merge_mode".to_string(), json!("overwrite"));
    serde_json::to_vec(&Value::Object(object))
        .map(Bytes::from)
        .map_err(|err| {
            GatewayError::Internal(format!("serialize aggregate rollback checkpoint: {err}"))
        })
}

fn aggregate_rollback_failure(
    phase: &str,
    original_kind: &'static str,
    rollback: GatewayError,
) -> GatewayError {
    let rollback_kind = gateway_error_kind(&rollback);
    tracing::error!(
        phase,
        original_kind,
        rollback_kind,
        "aggregate system import failed and compensation failed"
    );
    GatewayError::Internal(format!(
        "aggregate system import compensation failed in {phase}"
    ))
}

fn gateway_error_kind(error: &GatewayError) -> &'static str {
    match error {
        GatewayError::UpstreamUnavailable { .. } => "upstream_unavailable",
        GatewayError::ControlUnavailable { .. } => "control_unavailable",
        GatewayError::LocalExecutionPlanningTimeout { .. } => "planning_timeout",
        GatewayError::AdmissionTimeout { .. } => "admission_timeout",
        GatewayError::Client { .. } => "client",

        GatewayError::LastActiveAdminUpdateDenied => "last_admin_update_denied",
        GatewayError::LastActiveAdminDeleteDenied => "last_admin_delete_denied",
        GatewayError::Internal(_) => "internal",
    }
}

fn aggregate_rollback_error(
    phase: &str,
    original: GatewayError,
    rollback: GatewayError,
) -> GatewayError {
    aggregate_rollback_failure(phase, gateway_error_kind(&original), rollback)
}

fn aggregate_rollback_http_error(
    phase: &str,
    original: &(http::StatusCode, Value),
    rollback: GatewayError,
) -> GatewayError {
    let original_kind = if original.0.is_client_error() {
        "http_client_error"
    } else {
        "http_server_error"
    };
    aggregate_rollback_failure(phase, original_kind, rollback)
}

fn combine_rollback_results(
    first: Result<(), GatewayError>,
    second: Result<(), GatewayError>,
    phase: &str,
) -> Result<(), GatewayError> {
    match (first, second) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Err(_), Err(_)) => Err(GatewayError::Internal(format!(
            "multiple aggregate rollback operations failed in {phase}"
        ))),
    }
}

fn trim_required(value: &str, field_name: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field_name} 不能为空"));
    }
    Ok(trimmed.to_string())
}

fn normalize_optional_price(value: Option<f64>, field_name: &str) -> Result<Option<f64>, String> {
    let value = admin_provider_models_write_pure::normalize_optional_price(value, field_name)?;
    if let Some(value) = value {
        validate_imported_decimal_storage(value, field_name)?;
    }
    Ok(value)
}

fn normalize_supported_capabilities(value: Option<Vec<String>>) -> Option<Value> {
    normalize_string_list(value).map(|items| json!(items))
}

fn normalize_imported_provider_config(config: Option<Value>) -> Result<Option<Value>, String> {
    let Some(mut config) = normalize_json_object(config, "config")? else {
        return Ok(None);
    };
    if let Some(config_map) = config.as_object_mut() {
        retain_supported_provider_config(config_map);
        if config_map.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(config))
}

fn normalize_import_endpoint_format(value: &str) -> Result<String, String> {
    admin_endpoint_signature_parts(value.trim())
        .map(|(signature, _, _)| signature.to_string())
        .ok_or_else(|| format!("无效的 api_format: {value}"))
}

fn normalize_import_key_formats(
    item: &ImportedProviderKey,
    provider_endpoint_formats: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let source = item
        .api_formats
        .clone()
        .filter(|items| !items.is_empty())
        .or_else(|| {
            item.supported_endpoints
                .clone()
                .filter(|items| !items.is_empty())
        })
        .unwrap_or_else(|| provider_endpoint_formats.iter().cloned().collect());

    let mut normalized = Vec::new();
    let mut missing = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in source {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(api_format) = normalize_import_endpoint_format(trimmed) else {
            missing.push(trimmed.to_string());
            continue;
        };
        if !seen.insert(api_format.clone()) {
            continue;
        }
        if !provider_endpoint_formats.is_empty() && !provider_endpoint_formats.contains(&api_format)
        {
            missing.push(api_format);
            continue;
        }
        normalized.push(api_format);
    }

    (normalized, missing)
}

fn imported_key_auth_type(item: &ImportedProviderKey) -> String {
    item.auth_type
        .as_deref()
        .unwrap_or("api_key")
        .trim()
        .to_ascii_lowercase()
}

fn build_import_key_match_name(item: &ImportedProviderKey) -> Option<String> {
    item.name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn build_import_provider_model_record(
    provider_id: &str,
    existing_id: Option<&str>,
    existing: Option<&aether_db::repository::global_models::StoredAdminProviderModel>,
    global_model_id: &str,
    item: &ImportedProviderModel,
    credentials_not_exported: bool,
) -> Result<UpsertAdminProviderModelRecord, String> {
    let provider_model_name = trim_required(&item.provider_model_name, "provider_model_name")?;
    let provider_model_mappings = normalize_json_array(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.provider_model_mappings.as_ref()),
            item.provider_model_mappings.clone(),
            credentials_not_exported,
        ),
        "provider_model_mappings",
    )?;
    let price_per_request = normalize_optional_price(item.price_per_request, "price_per_request")?;
    let tiered_pricing = normalize_json_object(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.tiered_pricing.as_ref()),
            item.tiered_pricing.clone(),
            credentials_not_exported,
        ),
        "tiered_pricing",
    )?;
    let config = normalize_json_object(
        prepare_imported_secret_safe_json(
            existing.and_then(|model| model.config.as_ref()),
            item.config.clone(),
            credentials_not_exported,
        ),
        "config",
    )?;

    UpsertAdminProviderModelRecord::new(
        existing_id
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        provider_id.to_string(),
        global_model_id.to_string(),
        provider_model_name,
        provider_model_mappings,
        price_per_request,
        tiered_pricing,
        item.supports_vision,
        item.supports_function_calling,
        item.supports_streaming,
        item.supports_extended_thinking,
        item.supports_image_generation,
        item.is_active,
        true,
        config,
    )
    .map_err(|err| err.to_string())
}

fn build_imported_oauth_provider_record(
    oauth_provider: &ImportedOAuthProvider,
    client_secret_encrypted: EncryptedSecretUpdate,
) -> Result<UpsertOAuthProviderConfigRecord, String> {
    let record = UpsertOAuthProviderConfigRecord {
        provider_type: trim_required(&oauth_provider.provider_type, "provider_type")?,
        display_name: trim_required(&oauth_provider.display_name, "display_name")?,
        client_id: trim_required(&oauth_provider.client_id, "client_id")?,
        client_secret_encrypted,
        authorization_url_override: oauth_provider
            .authorization_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        token_url_override: oauth_provider
            .token_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        userinfo_url_override: oauth_provider
            .userinfo_url_override
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        scopes: normalize_string_list(oauth_provider.scopes.clone()),
        redirect_uri: trim_required(&oauth_provider.redirect_uri, "redirect_uri")?,
        frontend_callback_url: trim_required(
            &oauth_provider.frontend_callback_url,
            "frontend_callback_url",
        )?,
        attribute_mapping: normalize_json_object(
            oauth_provider.attribute_mapping.clone(),
            "attribute_mapping",
        )?,
        extra_config: normalize_json_object(oauth_provider.extra_config.clone(), "extra_config")?,
        icon_url: None,
        is_enabled: oauth_provider.is_enabled,
    };
    record.validate().map_err(|err| err.to_string())?;
    Ok(record)
}

fn is_custom_identity_oauth_provider_type(provider_type: &str) -> bool {
    let provider_type = provider_type.trim().to_ascii_lowercase();
    provider_type == "custom_oidc"
        || provider_type.starts_with("custom_oidc_")
        || provider_type.starts_with("custom_")
        || provider_type.starts_with("oidc_")
}

fn legacy_custom_oauth_provider_type(provider_type: &str) -> String {
    let normalized = provider_type.trim().to_ascii_lowercase();
    let mut suffix = String::with_capacity(normalized.len());
    let mut previous_was_separator = false;
    for character in normalized.chars() {
        if character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-' {
            suffix.push(character);
            previous_was_separator = false;
        } else if !previous_was_separator {
            suffix.push('_');
            previous_was_separator = true;
        }
    }
    let suffix = suffix.trim_matches(['_', '-']);
    let candidate = format!("custom_{suffix}");
    if !suffix.is_empty() && candidate.len() <= 64 {
        candidate
    } else {
        let digest = format!("{:x}", Sha256::digest(normalized.as_bytes()));
        format!("custom_legacy_{}", &digest[..16])
    }
}

fn legacy_oauth_endpoint_domains(
    oauth_provider: &ImportedOAuthProvider,
) -> Result<Vec<String>, String> {
    let mut domains = BTreeSet::new();
    for (field, value) in [
        (
            "authorization_url_override",
            oauth_provider.authorization_url_override.as_deref(),
        ),
        (
            "token_url_override",
            oauth_provider.token_url_override.as_deref(),
        ),
        (
            "userinfo_url_override",
            oauth_provider.userinfo_url_override.as_deref(),
        ),
    ] {
        let value = value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("legacy custom OAuth provider is missing {field}"))?;
        let parsed = url::Url::parse(value)
            .map_err(|_| format!("legacy custom OAuth provider has invalid {field}"))?;
        let host = parsed
            .host_str()
            .map(|host| host.trim_end_matches('.').to_ascii_lowercase())
            .filter(|host| !host.is_empty())
            .ok_or_else(|| format!("legacy custom OAuth provider has invalid {field}"))?;
        domains.insert(host);
    }
    Ok(domains.into_iter().collect())
}

fn normalize_legacy_imported_oauth_provider(
    mut oauth_provider: ImportedOAuthProvider,
    source_version: &str,
) -> Result<ImportedOAuthProvider, String> {
    if !matches!(source_version.trim(), "2.0" | "2.1" | "2.2") {
        return Ok(oauth_provider);
    }

    let original_provider_type =
        trim_required(&oauth_provider.provider_type, "provider_type")?.to_ascii_lowercase();
    if original_provider_type == "linuxdo" {
        oauth_provider.provider_type = original_provider_type;
        return Ok(oauth_provider);
    }

    let mut requires_review = false;
    if is_custom_identity_oauth_provider_type(&original_provider_type) {
        oauth_provider.provider_type = original_provider_type;
    } else {
        oauth_provider.provider_type = legacy_custom_oauth_provider_type(&original_provider_type);
        requires_review = true;
    }

    let mut extra_config = match oauth_provider.extra_config.take() {
        Some(Value::Object(config)) => config,
        Some(_) => return Err("extra_config must be an object".to_string()),
        None => Map::new(),
    };
    let has_allowed_domains = extra_config
        .get("allowed_domains")
        .or_else(|| extra_config.get("oauth_allowed_domains"))
        .and_then(Value::as_array)
        .is_some_and(|domains| !domains.is_empty());
    if !has_allowed_domains {
        extra_config.insert(
            "allowed_domains".to_string(),
            serde_json::to_value(legacy_oauth_endpoint_domains(&oauth_provider)?)
                .map_err(|err| err.to_string())?,
        );
        requires_review = true;
    }
    oauth_provider.extra_config = Some(Value::Object(extra_config));
    if requires_review {
        oauth_provider.is_enabled = false;
    }
    Ok(oauth_provider)
}

fn find_imported_provider_key_index(
    state: &AppState,
    imported_key: &ImportedProviderKey,
    auth_type: &str,
    existing_keys: &[aether_db::repository::provider_catalog::StoredProviderCatalogKey],
) -> Result<Option<usize>, String> {
    if matches!(auth_type, "api_key" | "bearer") {
        let target_key = imported_key
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        for (index, existing_key) in existing_keys.iter().enumerate() {
            let decrypted_existing = state
                .decrypt_provider_catalog_key_api_key(existing_key)
                .map_err(GatewayError::into_message)?;
            if target_key
                .zip(decrypted_existing.as_deref())
                .is_some_and(|(target, decrypted)| decrypted == target)
            {
                return Ok(Some(index));
            }
        }
        Ok(None)
    } else {
        Err("Lite 仅支持 API Key 或 Bearer 凭据".to_string())
    }
}

fn prevalidate_imported_provider_key_uniqueness(
    state: &AppState,
    imported_key: &ImportedProviderKey,
    auth_type: &str,
    existing_keys: &[aether_db::repository::provider_catalog::StoredProviderCatalogKey],
) -> Result<(), String> {
    if matches!(auth_type, "api_key" | "bearer") {
        let Some(target_key) = imported_key
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Ok(());
        };
        let target_key = target_key.to_string();
        for existing in existing_keys.iter().filter(|existing| {
            matches!(
                existing.auth_type.trim().to_ascii_lowercase().as_str(),
                "api_key" | "bearer"
            )
        }) {
            let Some(decrypted) = state
                .decrypt_provider_catalog_key_api_key(existing)
                .map_err(GatewayError::into_message)?
            else {
                continue;
            };
            if decrypted != "__placeholder__" && decrypted == target_key {
                return Err(format!(
                    "该 API Key 已存在于当前 Provider 中（名称: {}）",
                    existing.name
                ));
            }
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Default, serde::Serialize)]
struct AdminSystemUsersImportStats {
    user_groups: AdminSystemConfigImportCounter,
    users: AdminSystemConfigImportCounter,
    api_keys: AdminSystemConfigImportCounter,
    standalone_keys: AdminSystemConfigImportCounter,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_aggregates: Option<AdminSystemUsageAggregateImportSummary>,
    errors: Vec<String>,
}

#[derive(Debug, Clone)]
struct ImportedWalletTarget {
    balance: f64,
    limit_mode: String,
    currency: String,
    status: String,
    updated_at_unix_secs: Option<u64>,
}

#[derive(Debug, Clone)]
struct SimulatedImportedUser {
    id: String,
    email: Option<String>,
    username: String,
    role: String,
    existed_before_import: bool,
}

#[derive(Debug, Clone)]
struct SimulatedImportedApiKey {
    owner_id: String,
    is_standalone: bool,
    target_id: String,
    existed_before_import: bool,
}

fn replace_simulated_imported_user(
    users_by_id: &mut BTreeMap<String, SimulatedImportedUser>,
    email_owners: &mut BTreeMap<String, String>,
    username_owners: &mut BTreeMap<String, String>,
    released_emails: &mut BTreeSet<String>,
    released_usernames: &mut BTreeSet<String>,
    user: SimulatedImportedUser,
) {
    if let Some(previous) = users_by_id.remove(&user.id) {
        if previous.email != user.email {
            if previous
                .email
                .as_ref()
                .is_some_and(|email| email_owners.get(email) == Some(&previous.id))
            {
                let previous_email = previous.email.as_deref().unwrap();
                email_owners.remove(previous_email);
                released_emails.insert(previous_email.to_string());
            }
        }
        if previous.username != user.username
            && username_owners.get(&previous.username) == Some(&previous.id)
        {
            username_owners.remove(&previous.username);
            released_usernames.insert(previous.username);
        }
    }
    if let Some(email) = user.email.as_ref() {
        released_emails.remove(email);
        email_owners.insert(email.clone(), user.id.clone());
    }
    released_usernames.remove(&user.username);
    username_owners.insert(user.username.clone(), user.id.clone());
    users_by_id.insert(user.id.clone(), user);
}

fn simulated_imported_user_id_by_identifier(
    email_owners: &BTreeMap<String, String>,
    username_owners: &BTreeMap<String, String>,
    identifier: &str,
) -> Option<String> {
    email_owners
        .get(identifier)
        .or_else(|| username_owners.get(identifier))
        .cloned()
}

fn simulated_imported_user_from_auth_record(
    user: &aether_db::repository::users::StoredUserAuthRecord,
) -> SimulatedImportedUser {
    SimulatedImportedUser {
        id: user.id.clone(),
        email: user.email.clone(),
        username: user.username.clone(),
        role: user.role.clone(),
        existed_before_import: true,
    }
}

fn imported_system_export_version(version: Option<&Value>) -> Result<(u32, u32), String> {
    let Some(Value::String(version)) = version else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let version = version.trim();
    if version.is_empty() {
        return Err("version 必须是 x.y 字符串".to_string());
    }
    let mut parts = version.split('.');
    let Some(major) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let Some(minor) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    Ok((major, minor))
}

fn validate_imported_system_users_export_version(
    version: Option<&Value>,
) -> Result<(u32, u32), String> {
    let Some(Value::String(raw_version)) = version else {
        return Err("version 必须是 x.y 字符串".to_string());
    };
    let normalized = raw_version.trim();
    if normalized.is_empty() {
        return Err("version 必须是 x.y 字符串".to_string());
    }
    let parsed = imported_system_export_version(version)?;
    if !ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS.contains(&normalized) {
        return Err(format!(
            "不支持的用户数据版本: {normalized}，支持的版本: {}",
            ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS.join(", ")
        ));
    }
    Ok(parsed)
}

fn validate_imported_system_users_export_version_for_mode(
    version: Option<&Value>,
    mode: SystemImportMode,
) -> Result<(u32, u32), String> {
    let parsed = validate_imported_system_users_export_version(version)?;
    if mode.restores_credentials() && parsed != ADMIN_SYSTEM_USERS_RECOVERY_IMPORT_VERSION {
        return Err(format!(
            "恢复备份仅支持用户数据版本 {}.{}",
            ADMIN_SYSTEM_USERS_RECOVERY_IMPORT_VERSION.0,
            ADMIN_SYSTEM_USERS_RECOVERY_IMPORT_VERSION.1,
        ));
    }
    Ok(parsed)
}

fn usage_aggregate_import_mode(
    merge_mode: AdminImportMergeMode,
) -> AdminSystemUsageAggregateImportMode {
    match merge_mode {
        AdminImportMergeMode::Skip => AdminSystemUsageAggregateImportMode::Skip,
        AdminImportMergeMode::Overwrite => AdminSystemUsageAggregateImportMode::Overwrite,
        AdminImportMergeMode::Error => AdminSystemUsageAggregateImportMode::Error,
    }
}

fn imported_object_field<'a>(
    value: &'a Value,
    field_name: &str,
) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{field_name} 必须是对象"))
}

fn imported_optional_string(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        _ => Err("字段必须是字符串".to_string()),
    }
}

fn normalize_imported_system_user_role(
    value: Option<&Value>,
    mode: SystemImportMode,
) -> Result<Option<String>, String> {
    let raw_role = imported_optional_string(value)?.unwrap_or_else(|| "user".to_string());
    let role = crate::roles::normalize_assignable_user_role(&raw_role)
        .ok_or_else(|| format!("不支持的用户角色: {raw_role}"))?;

    if crate::roles::is_full_admin_role(role)
        || (crate::roles::is_audit_admin_role(role) && !mode.allows_audit_admin_restore())
    {
        return Ok(None);
    }

    Ok(Some(role.to_string()))
}

fn imported_existing_user_is_protected(role: &str, mode: SystemImportMode) -> bool {
    crate::roles::is_full_admin_role(role)
        || (crate::roles::is_audit_admin_role(role) && !mode.allows_audit_admin_restore())
}

fn validate_rollback_user_source_id(
    mode: SystemImportMode,
    source_user_id: Option<&str>,
) -> Result<(), String> {
    if mode.is_rollback_checkpoint() && source_user_id.is_none() {
        return Err(
            "回滚检查点中的用户必须包含稳定的 users[].id；拒绝按 email/username 猜测用户"
                .to_string(),
        );
    }
    Ok(())
}

const IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX: &str = "$aether-import-revoked$";

fn imported_credential_tombstone(identity: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(identity.as_bytes()));
    let digest_length = 64usize.saturating_sub(IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX.len());
    format!(
        "{IMPORTED_CREDENTIAL_TOMBSTONE_PREFIX}{}",
        &digest[..digest_length]
    )
}

fn imported_api_key_tombstone(api_key_id: &str) -> String {
    imported_credential_tombstone(&format!("api-key-id:{api_key_id}"))
}

fn imported_api_key_id_for_mode(source_api_key_id: Option<&str>, mode: SystemImportMode) -> String {
    if mode.is_rollback_checkpoint() {
        if let Some(source_api_key_id) = source_api_key_id {
            return source_api_key_id.to_string();
        }
    }
    Uuid::new_v4().to_string()
}

fn imported_password_tombstone() -> String {
    imported_credential_tombstone(&format!("password:{}", Uuid::new_v4()))
}

fn resolve_imported_password_hash(
    user: &Map<String, Value>,
    users_export_version: (u32, u32),
    mode: SystemImportMode,
) -> Result<Option<String>, String> {
    if users_export_version >= (1, 6) && user.contains_key("password_hash") {
        return Err("用户数据 1.6+ 不允许包含 password_hash 凭据字段".to_string());
    }
    let password_hash = imported_optional_string(user.get("password_hash"))?;
    if !mode.restores_credentials() {
        return Ok(password_hash.map(|_| imported_password_tombstone()));
    }
    if password_hash
        .as_deref()
        .is_some_and(|value| !aether_db::repository::users::is_valid_bcrypt_hash(value))
    {
        return Err("恢复备份中的 password_hash 不是有效的 bcrypt 哈希".to_string());
    }
    Ok(password_hash)
}

fn imported_optional_bool(value: Option<&Value>) -> Result<Option<bool>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        _ => Err("字段必须是布尔值".to_string()),
    }
}

fn imported_optional_i32(value: Option<&Value>, field_name: &str) -> Result<Option<i32>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| format!("{field_name} 必须是整数"))
            .and_then(|value| i32::try_from(value).map_err(|_| format!("{field_name} 超出范围")))
            .map(Some),
        _ => Err(format!("{field_name} 必须是整数")),
    }
}

fn imported_optional_u64(value: Option<&Value>, field_name: &str) -> Result<Option<u64>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| format!("{field_name} 必须是非负整数"))
            .map(Some),
        _ => Err(format!("{field_name} 必须是非负整数")),
    }
}

fn imported_optional_u32(value: Option<&Value>, field_name: &str) -> Result<Option<u32>, String> {
    imported_optional_u64(value, field_name)?
        .map(|value| u32::try_from(value).map_err(|_| format!("{field_name} 超出范围")))
        .transpose()
}

fn imported_optional_f64(value: Option<&Value>, field_name: &str) -> Result<Option<f64>, String> {
    let parsed = match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{field_name} 必须是有限数值"))
            .map(Some),
        Some(Value::String(value)) => value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{field_name} 必须是有限数值"))
            .map(Some),
        _ => Err(format!("{field_name} 必须是有限数值")),
    }?;
    if let Some(value) = parsed {
        validate_imported_decimal_storage(value, field_name)?;
    }
    Ok(parsed)
}

fn imported_optional_json_object(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(Value::Object(map.clone()))),
        _ => Err(format!("{field_name} 必须是对象")),
    }
}

fn imported_optional_value(value: Option<&Value>) -> Option<Value> {
    value.cloned().filter(|value| !value.is_null())
}

fn imported_optional_list_policy_mode(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let value = value.to_ascii_lowercase();
    normalize_admin_list_policy_mode(&value)
        .map(Some)
        .map_err(|_| format!("{field_name} 不合法"))
}

fn imported_optional_rate_limit_policy_mode(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let value = value.to_ascii_lowercase();
    normalize_admin_rate_limit_policy_mode(&value)
        .map(Some)
        .map_err(|_| format!("{field_name} 不合法"))
}

fn legacy_imported_list_policy_mode(values: &Option<Vec<String>>) -> String {
    if values.as_ref().is_some_and(|items| !items.is_empty()) {
        "specific".to_string()
    } else {
        "unrestricted".to_string()
    }
}

fn legacy_imported_rate_limit_policy_mode(value: Option<i32>) -> String {
    if value.is_some() {
        "custom".to_string()
    } else {
        "system".to_string()
    }
}

fn imported_user_list_policy_mode(
    object: &Map<String, Value>,
    mode_field: &str,
    value_field: &str,
    values: &Option<Vec<String>>,
) -> Result<Option<String>, String> {
    imported_optional_list_policy_mode(object.get(mode_field), mode_field).map(|mode| {
        mode.or_else(|| {
            object
                .contains_key(value_field)
                .then(|| legacy_imported_list_policy_mode(values))
        })
    })
}

fn imported_user_rate_limit_policy_mode(
    object: &Map<String, Value>,
    mode_field: &str,
    value_field: &str,
    value: Option<i32>,
) -> Result<Option<String>, String> {
    imported_optional_rate_limit_policy_mode(object.get(mode_field), mode_field).map(|mode| {
        mode.or_else(|| {
            object
                .contains_key(value_field)
                .then(|| legacy_imported_rate_limit_policy_mode(value))
        })
    })
}

fn build_imported_user_usage_total_aggregates(
    users: &[Value],
    exported_at: Option<&Value>,
) -> Result<Vec<AdminSystemStatsUserDailyAggregate>, String> {
    let date_unix_secs = imported_export_day_unix_secs(exported_at);
    let mut rows = Vec::new();
    for (index, raw_user) in users.iter().enumerate() {
        let user = imported_object_field(raw_user, &format!("users[{index}]"))?;
        let Some(user_id) = imported_optional_string(user.get("id"))? else {
            continue;
        };
        let request_count = imported_optional_u64(user.get("request_count"), "request_count")?;
        let total_tokens = imported_optional_u64(user.get("total_tokens"), "total_tokens")?;
        if request_count.is_none() && total_tokens.is_none() {
            continue;
        }
        let total_requests = request_count.unwrap_or(0);
        let input_tokens = total_tokens.unwrap_or(0);
        if total_requests == 0 && input_tokens == 0 {
            continue;
        }
        rows.push(AdminSystemStatsUserDailyAggregate {
            user_id,
            username: imported_optional_string(user.get("username"))?,
            date_unix_secs,
            total_requests,
            success_requests: total_requests,
            error_requests: 0,
            input_tokens,
            output_tokens: 0,
            cache_creation_tokens: 0,
            cache_read_tokens: 0,
            total_cost: 0.0,
        });
    }
    Ok(rows)
}

fn build_imported_usage_aggregate_snapshot(
    value: Option<&Value>,
    supplemental_user_daily: &[AdminSystemStatsUserDailyAggregate],
) -> Result<AdminSystemUsageAggregateSnapshot, String> {
    let mut snapshot = match value {
        Some(value) if !value.is_null() => {
            serde_json::from_value::<AdminSystemUsageAggregateSnapshot>(value.clone())
                .map_err(|err| format!("usage_aggregates 格式无效: {err}"))?
        }
        _ => AdminSystemUsageAggregateSnapshot::default(),
    };
    let mut existing_user_totals = BTreeMap::<String, (u64, u64)>::new();
    for row in &snapshot.stats_user_daily {
        let total_tokens = row
            .input_tokens
            .saturating_add(row.output_tokens)
            .saturating_add(row.cache_creation_tokens)
            .saturating_add(row.cache_read_tokens);
        let entry = existing_user_totals
            .entry(row.user_id.clone())
            .or_insert((0, 0));
        entry.0 = entry.0.saturating_add(row.total_requests);
        entry.1 = entry.1.saturating_add(total_tokens);
    }
    for row in supplemental_user_daily {
        let existing = existing_user_totals
            .get(&row.user_id)
            .copied()
            .unwrap_or_default();
        let request_delta = row.total_requests.saturating_sub(existing.0);
        let token_delta = row.input_tokens.saturating_sub(existing.1);
        if request_delta == 0 && token_delta == 0 {
            continue;
        }
        if let Some(existing_row) = snapshot
            .stats_user_daily
            .iter_mut()
            .rev()
            .find(|existing_row| existing_row.user_id == row.user_id)
        {
            existing_row.total_requests = existing_row.total_requests.saturating_add(request_delta);
            existing_row.success_requests =
                existing_row.success_requests.saturating_add(request_delta);
            existing_row.input_tokens = existing_row.input_tokens.saturating_add(token_delta);
        } else {
            let mut row = row.clone();
            row.total_requests = request_delta;
            row.success_requests = request_delta;
            row.input_tokens = token_delta;
            snapshot.stats_user_daily.push(row);
        }
    }
    Ok(snapshot)
}

fn validate_imported_usage_aggregate_storage(
    snapshot: &AdminSystemUsageAggregateSnapshot,
) -> Result<(), String> {
    macro_rules! validate_fields {
        ($row:expr, $prefix:expr, [$($field:ident),+ $(,)?]) => {
            $(validate_imported_u64_storage(
                $row.$field,
                &format!("{}.{}", $prefix, stringify!($field)),
            )?;)+
        };
    }

    for (index, row) in snapshot.stats_daily.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_daily[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        if let Some(value) = row.aggregated_at_unix_secs {
            validate_imported_timestamp(value, &format!("{prefix}.aggregated_at_unix_secs"))?;
        }
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
        validate_imported_decimal_storage(
            row.actual_total_cost,
            &format!("{prefix}.actual_total_cost"),
        )?;
    }
    for (index, row) in snapshot.stats_user_daily.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_user_daily[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
    }
    for (index, row) in snapshot.stats_daily_api_key.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_daily_api_key[{index}]");
        validate_imported_timestamp(row.date_unix_secs, &format!("{prefix}.date_unix_secs"))?;
        validate_imported_request_count(row.total_requests, &format!("{prefix}.total_requests"))?;
        validate_imported_request_count(
            row.success_requests,
            &format!("{prefix}.success_requests"),
        )?;
        validate_imported_request_count(row.error_requests, &format!("{prefix}.error_requests"))?;
        validate_fields!(
            row,
            prefix,
            [
                input_tokens,
                output_tokens,
                cache_creation_tokens,
                cache_read_tokens,
            ]
        );
        validate_imported_decimal_storage(row.total_cost, &format!("{prefix}.total_cost"))?;
    }
    Ok(())
}

fn validate_imported_usage_aggregate_dimensions(
    snapshot: &AdminSystemUsageAggregateSnapshot,
    user_id_map: &BTreeMap<String, String>,
    api_key_id_map: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut seen_daily = BTreeSet::new();
    for row in &snapshot.stats_daily {
        if !seen_daily.insert(row.date_unix_secs) {
            return Err(format!(
                "stats_daily aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    let mut seen_user_daily = BTreeSet::new();
    for row in &snapshot.stats_user_daily {
        let Some(target_user_id) = user_id_map.get(&row.user_id) else {
            continue;
        };
        if !seen_user_daily.insert((target_user_id.clone(), row.date_unix_secs)) {
            return Err(format!(
                "stats_user_daily aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    let mut seen_api_key_daily = BTreeSet::new();
    for row in &snapshot.stats_daily_api_key {
        let Some(target_api_key_id) = api_key_id_map.get(&row.api_key_id) else {
            continue;
        };
        if !seen_api_key_daily.insert((target_api_key_id.clone(), row.date_unix_secs)) {
            return Err(format!(
                "stats_daily_api_key aggregate already exists for date_unix_secs={}",
                row.date_unix_secs
            ));
        }
    }
    Ok(())
}

fn insert_imported_id_mapping(
    mappings: &mut BTreeMap<String, String>,
    source_id: String,
    target_id: String,
    field_name: &str,
) -> Result<(), String> {
    if mappings.contains_key(&source_id) {
        return Err(format!("{field_name} 在导入文档中重复: {source_id}"));
    }
    mappings.insert(source_id, target_id);
    Ok(())
}

fn imported_export_day_unix_secs(exported_at: Option<&Value>) -> u64 {
    imported_optional_string(exported_at)
        .ok()
        .flatten()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
        .map(|value| unix_day_start_secs(value.timestamp()))
        .unwrap_or_else(|| unix_day_start_secs(chrono::Utc::now().timestamp()))
}

fn unix_day_start_secs(timestamp: i64) -> u64 {
    let timestamp = timestamp.max(0) as u64;
    timestamp - (timestamp % 86_400)
}

fn imported_rfc3339_to_unix_secs(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<u64>, String> {
    let Some(value) = imported_optional_string(value)? else {
        return Ok(None);
    };
    let parsed_timestamp = chrono::DateTime::parse_from_rfc3339(&value)
        .map(|parsed| parsed.timestamp())
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|parsed| parsed.and_utc().timestamp())
        })
        .map_err(|_| format!("{field_name} 必须是 RFC3339 时间"))?;
    Ok(Some(parsed_timestamp.max(0) as u64))
}

fn imported_string_list_from_value(
    value: Option<&Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Array(items) => Ok(Some(
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
        )),
        _ => Err(format!("{field_name} 必须是字符串列表")),
    }
}

fn normalize_imported_user_string_list(
    object: &Map<String, Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    normalize_admin_user_string_list(
        imported_string_list_from_value(object.get(field_name), field_name)?,
        field_name,
    )
}

fn normalize_imported_user_api_formats(
    object: &Map<String, Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, String> {
    normalize_admin_user_api_formats(imported_string_list_from_value(
        object.get(field_name),
        field_name,
    )?)
}

fn imported_ip_rules_field<'a>(
    object: &'a Map<String, Value>,
) -> (&'static str, Option<&'a Value>) {
    if let Some(value) = object.get("ip_rules") {
        ("ip_rules", Some(value))
    } else {
        ("allowed_ips", object.get("allowed_ips"))
    }
}

fn imported_ip_rules_present(object: &Map<String, Value>) -> bool {
    object.contains_key("ip_rules") || object.contains_key("allowed_ips")
}

fn normalize_imported_user_ip_rules(
    object: &Map<String, Value>,
) -> Result<Option<Vec<String>>, String> {
    let (field_name, value) = imported_ip_rules_field(object);
    normalize_admin_user_ip_rules(imported_string_list_from_value(value, field_name)?)
}

fn build_imported_user_group_record(
    group: &Map<String, Value>,
    field_name: &str,
) -> Result<
    (
        Option<String>,
        String,
        aether_db::repository::users::UpsertUserGroupRecord,
        aether_db::repository::admission::AdmissionPolicyDocument,
    ),
    String,
> {
    let export_id = imported_optional_string(group.get("id"))?;
    let name = imported_optional_string(group.get("name"))?
        .ok_or_else(|| format!("{field_name}.name 不能为空"))?;
    let name = aether_db::repository::users::normalize_user_group_name(&name);
    if name.is_empty() {
        return Err(format!("{field_name}.name 不能为空"));
    }
    let description = imported_optional_string(group.get("description"))?;
    let allowed_providers = normalize_imported_user_string_list(group, "allowed_providers")?;
    let allowed_api_formats = normalize_imported_user_api_formats(group, "allowed_api_formats")?;
    let allowed_models = normalize_imported_user_string_list(group, "allowed_models")?;
    let rate_limit = imported_optional_i32(group.get("rate_limit"), "rate_limit")?;
    if rate_limit.is_some_and(|value| value < 0) {
        return Err(format!("{field_name}.rate_limit 必须大于等于 0"));
    }
    let daily_usage_limit_usd =
        imported_optional_f64(group.get("daily_usage_limit_usd"), "daily_usage_limit_usd")?;
    if daily_usage_limit_usd.is_some_and(|value| value < 0.0) {
        return Err(format!("{field_name}.daily_usage_limit_usd 必须大于等于 0"));
    }
    let concurrent_limit =
        imported_optional_u32(group.get("concurrent_limit"), "concurrent_limit")?;

    let allowed_providers_mode = imported_optional_list_policy_mode(
        group.get("allowed_providers_mode"),
        "allowed_providers_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_providers") {
            legacy_imported_list_policy_mode(&allowed_providers)
        } else {
            "inherit".to_string()
        }
    });
    let allowed_api_formats_mode = imported_optional_list_policy_mode(
        group.get("allowed_api_formats_mode"),
        "allowed_api_formats_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_api_formats") {
            legacy_imported_list_policy_mode(&allowed_api_formats)
        } else {
            "inherit".to_string()
        }
    });
    let allowed_models_mode = imported_optional_list_policy_mode(
        group.get("allowed_models_mode"),
        "allowed_models_mode",
    )?
    .unwrap_or_else(|| {
        if group.contains_key("allowed_models") {
            legacy_imported_list_policy_mode(&allowed_models)
        } else {
            "inherit".to_string()
        }
    });
    let rate_limit_mode =
        imported_optional_rate_limit_policy_mode(group.get("rate_limit_mode"), "rate_limit_mode")?
            .unwrap_or_else(|| {
                if group.contains_key("rate_limit") {
                    legacy_imported_rate_limit_policy_mode(rate_limit)
                } else {
                    "inherit".to_string()
                }
            });
    let daily_usage_limit_mode = imported_optional_rate_limit_policy_mode(
        group.get("daily_usage_limit_mode"),
        "daily_usage_limit_mode",
    )?
    .unwrap_or_else(|| {
        if daily_usage_limit_usd.is_some() {
            "custom".to_string()
        } else {
            "inherit".to_string()
        }
    });
    let admission_daily_usage_limit_usd = (daily_usage_limit_mode == "custom")
        .then_some(daily_usage_limit_usd.unwrap_or(0.0).max(0.0));
    let concurrent_limit_mode = imported_optional_rate_limit_policy_mode(
        group.get("concurrent_limit_mode"),
        "concurrent_limit_mode",
    )?
    .unwrap_or_else(|| {
        if concurrent_limit.is_some() {
            "custom".to_string()
        } else {
            "inherit".to_string()
        }
    });
    let admission_concurrent_limit =
        (concurrent_limit_mode == "custom").then_some(concurrent_limit.unwrap_or(0));
    let admission_request_limit =
        (rate_limit_mode == "custom").then_some(rate_limit.unwrap_or(0).max(0) as u32);
    let admission_policy = aether_db::repository::admission::AdmissionPolicyDocument::default()
        .with_requests_per_minute(admission_request_limit)
        .with_daily_usage_limit_usd(admission_daily_usage_limit_usd)
        .with_concurrent_requests(admission_concurrent_limit);

    let normalized_name = name.to_ascii_lowercase();

    Ok((
        export_id,
        normalized_name,
        aether_db::repository::users::UpsertUserGroupRecord {
            name,
            description,
            priority: 0,
            allowed_providers,
            allowed_providers_mode,
            allowed_api_formats,
            allowed_api_formats_mode,
            allowed_models,
            allowed_models_mode,
            rate_limit,
            rate_limit_mode,
        },
        admission_policy,
    ))
}

fn resolve_imported_user_group_ids(
    user: &Map<String, Value>,
    imported_group_id_map: &BTreeMap<String, String>,
    imported_group_name_map: &BTreeMap<String, String>,
    groups_by_name: &BTreeMap<String, crate::data::GatewayUserGroup>,
) -> Result<Vec<String>, String> {
    let raw_group_ids =
        imported_string_list_from_value(user.get("group_ids"), "group_ids")?.unwrap_or_default();
    let raw_group_names = imported_string_list_from_value(user.get("group_names"), "group_names")?
        .unwrap_or_default();
    let mut group_ids = BTreeSet::new();
    for raw_group_id in raw_group_ids {
        if let Some(group_id) = imported_group_id_map.get(&raw_group_id) {
            group_ids.insert(group_id.clone());
            continue;
        }
        group_ids.insert(raw_group_id);
    }
    for raw_group_name in raw_group_names {
        let normalized_name =
            aether_db::repository::users::normalize_user_group_name(&raw_group_name)
                .to_ascii_lowercase();
        if normalized_name.is_empty() {
            continue;
        }
        if let Some(group_id) = imported_group_name_map.get(&normalized_name) {
            group_ids.insert(group_id.clone());
            continue;
        }
        if let Some(group) = groups_by_name.get(&normalized_name) {
            group_ids.insert(group.id.clone());
        }
    }
    Ok(group_ids.into_iter().collect())
}

fn normalize_imported_wallet_target(
    wallet: Option<&Map<String, Value>>,
    unlimited: bool,
) -> Result<ImportedWalletTarget, String> {
    let balance =
        imported_optional_f64(wallet.and_then(|map| map.get("balance")), "wallet.balance")?
            .unwrap_or(0.0);
    let limit_mode = if let Some(map) = wallet {
        if let Some(mode) = imported_optional_string(map.get("limit_mode"))? {
            match mode.to_ascii_lowercase().as_str() {
                "finite" => "finite".to_string(),
                "unlimited" => "unlimited".to_string(),
                _ => return Err("wallet.limit_mode 仅支持 finite / unlimited".to_string()),
            }
        } else if imported_optional_bool(map.get("unlimited"))?.unwrap_or(unlimited) {
            "unlimited".to_string()
        } else {
            "finite".to_string()
        }
    } else if unlimited {
        "unlimited".to_string()
    } else {
        "finite".to_string()
    };
    let currency = imported_optional_string(wallet.and_then(|map| map.get("currency")))?
        .unwrap_or_else(|| "USD".to_string());
    let status = imported_optional_string(wallet.and_then(|map| map.get("status")))?
        .unwrap_or_else(|| "active".to_string());
    let updated_at_unix_secs = imported_rfc3339_to_unix_secs(
        wallet.and_then(|map| map.get("updated_at")),
        "wallet.updated_at",
    )?;

    validate_imported_decimal_storage(balance, "wallet.balance")?;

    Ok(ImportedWalletTarget {
        balance,
        limit_mode,
        currency,
        status,
        updated_at_unix_secs,
    })
}

mod config;
mod data;
mod prevalidate;
mod users;

#[derive(Clone, Copy)]
enum WalletOwner<'a> {
    User(&'a str),
    ApiKey(&'a str),
}

fn validate_imported_decimal_storage(value: f64, field_name: &str) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!("{field_name} 必须是有限数值"));
    }
    // PostgreSQL persists imported monetary values as NUMERIC(20,8).
    if value.abs() >= 1_000_000_000_000.0 {
        return Err(format!("{field_name} 超出数据库金额范围"));
    }
    Ok(())
}

fn validate_imported_timestamp(value: u64, field_name: &str) -> Result<(), String> {
    validate_imported_u64_storage(value, field_name)?;
    chrono::DateTime::<chrono::Utc>::from_timestamp(value as i64, 0)
        .map(|_| ())
        .ok_or_else(|| format!("{field_name} 超出数据库时间范围"))
}

fn validate_imported_request_count(value: u64, field_name: &str) -> Result<(), String> {
    i32::try_from(value)
        .map(|_| ())
        .map_err(|_| format!("{field_name} 超出数据库请求计数范围"))
}

fn validate_imported_u64_storage(value: u64, field_name: &str) -> Result<(), String> {
    i64::try_from(value)
        .map(|_| ())
        .map_err(|_| format!("{field_name} 超出数据库整数范围"))
}

fn imported_config_credentials_not_exported(root: &Map<String, Value>) -> Result<bool, String> {
    let Some(value) = root.get("credential_state") else {
        return Ok(false);
    };
    match value {
        Value::String(value) if value.trim() == ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED => {
            Ok(true)
        }
        _ => Err("配置导出 credential_state 无效".to_string()),
    }
}

fn prepare_imported_secret_safe_json(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    let incoming = incoming?;
    if !credentials_not_exported {
        return Some(incoming);
    }
    if let Some(existing) = existing {
        return strip_imported_redaction_placeholders(admin_restore_secret_safe_json(
            Some(existing),
            &incoming,
        ));
    }
    strip_imported_redaction_placeholders(incoming)
}

fn prepare_imported_secret_safe_header_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    prepare_imported_secret_safe_rules(
        existing,
        incoming,
        credentials_not_exported,
        admin_restore_secret_safe_header_rules,
    )
}

fn prepare_imported_secret_safe_body_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Option<Value> {
    prepare_imported_secret_safe_rules(
        existing,
        incoming,
        credentials_not_exported,
        admin_restore_secret_safe_body_rules,
    )
}

fn is_imported_redacted_secret(value: &str) -> bool {
    matches!(value.trim(), "***" | "********")
}

fn prepare_imported_secret_safe_rules(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
    restore: fn(Option<&Value>, &Value) -> Value,
) -> Option<Value> {
    let incoming = incoming?;
    if !credentials_not_exported {
        return Some(incoming);
    }

    let restored = existing
        .map(|existing| restore(Some(existing), &incoming))
        .unwrap_or_else(|| incoming.clone());
    let (Some(incoming_rules), Some(restored_rules)) = (incoming.as_array(), restored.as_array())
    else {
        return strip_imported_redaction_placeholders(restored);
    };

    Some(Value::Array(
        incoming_rules
            .iter()
            .zip(restored_rules)
            .filter_map(|(incoming_rule, restored_rule)| {
                let contains_placeholder = contains_rule_redaction_marker(incoming_rule)
                    || imported_value_contains_redacted_secret(incoming_rule);
                if contains_placeholder
                    && (existing.is_none()
                        || imported_value_contains_redacted_secret(restored_rule))
                {
                    return None;
                }
                strip_imported_redaction_placeholders(restored_rule.clone())
            })
            .collect(),
    ))
}

fn imported_provider_key_credentials_not_exported(item: &ImportedProviderKey) -> bool {
    item.credential_state.as_deref().map(str::trim)
        == Some(ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED)
}

fn validate_imported_provider_key_credential_state(
    item: &ImportedProviderKey,
) -> Result<bool, String> {
    let omitted = imported_provider_key_credentials_not_exported(item);
    if item.credential_state.is_some() && !omitted {
        return Err("Provider Key credential_state 无效".to_string());
    }
    if !matches!(imported_key_auth_type(item).as_str(), "api_key" | "bearer") {
        return Err("Lite 仅支持 API Key 或 Bearer 凭据".to_string());
    }
    if item
        .api_key
        .as_deref()
        .is_some_and(|key| (omitted && !key.trim().is_empty()) || is_imported_redacted_secret(key))
    {
        return Err("Provider Key 脱敏占位符或未导出的凭据不能导入".to_string());
    }
    Ok(omitted)
}
fn imported_provider_credential_identity(
    item: &ImportedProviderKey,
    _auth_type: &str,
) -> Option<String> {
    item.api_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| format!("secret:{key}"))
}
fn normalize_import_key_raw_payload(
    raw: &Map<String, Value>,
    _auth_type: &str,
    formats: &[String],
    omitted: bool,
) -> Map<String, Value> {
    let mut payload = raw.clone();
    payload.remove("credential_state");
    if omitted {
        payload.remove("api_key");
    }
    payload.insert("api_formats".to_string(), json!(formats));
    payload
}
fn prepare_lite_imported_provider_config(
    existing: Option<&Value>,
    incoming: Option<Value>,
    credentials_not_exported: bool,
) -> Result<Option<Value>, String> {
    normalize_imported_provider_config(prepare_imported_secret_safe_json(
        existing,
        incoming,
        credentials_not_exported,
    ))
}

fn strip_imported_redaction_placeholders(value: Value) -> Option<Value> {
    match value {
        Value::String(value) if is_imported_redacted_secret(&value) => None,
        Value::Array(items) => Some(Value::Array(
            items
                .into_iter()
                .filter(|item| !contains_rule_redaction_marker(item))
                .filter_map(strip_imported_redaction_placeholders)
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
                .filter_map(|(key, value)| {
                    strip_imported_redaction_placeholders(value).map(|value| (key, value))
                })
                .collect(),
        )),
        value => Some(value),
    }
}

fn contains_rule_redaction_marker(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(contains_rule_redaction_marker),
        Value::Object(object) => {
            object.iter().any(|(key, value)| {
                matches!(
                    key.as_str(),
                    "has_value" | "has_pattern" | "has_replacement"
                ) && value.as_bool() == Some(true)
            }) || object.values().any(contains_rule_redaction_marker)
        }
        _ => false,
    }
}

fn imported_value_contains_redacted_secret(value: &Value) -> bool {
    match value {
        Value::String(value) => is_imported_redacted_secret(value),
        Value::Array(items) => items.iter().any(imported_value_contains_redacted_secret),
        Value::Object(object) => object.values().any(imported_value_contains_redacted_secret),
        _ => false,
    }
}

#[cfg(test)]
mod lite_admission_rollback_tests {
    use super::*;
    use aether_db::repository::admission::AdmissionPolicyDocument;

    #[tokio::test]
    async fn import_rolls_back_only_its_own_admission_changes() {
        let app = crate::AppState::new().unwrap();
        let state = &app;
        let mut journal = AggregateMutationJournal::default();
        for kind in [
            AdmissionScopeKind::User,
            AdmissionScopeKind::UserGroup,
            AdmissionScopeKind::ApiKey,
        ] {
            let scope = AdmissionPolicyScope {
                kind,
                subject_id: "existing".into(),
            };
            let before = AdmissionPolicyDocument::default()
                .with_daily_usage_limit_usd(Some(12.0))
                .with_concurrent_requests(Some(2));
            app.data
                .put_admission_policy(&scope, &before)
                .await
                .unwrap();
            state
                .capture_import_admission_policy(&mut journal, kind, "existing")
                .await
                .unwrap();
            app.data
                .put_admission_policy(&scope, &before.clone().with_requests_per_minute(Some(50)))
                .await
                .unwrap();
            state
                .refresh_import_admission_policy(&mut journal, kind, "existing")
                .await
                .unwrap();
        }
        let concurrent_scope = AdmissionPolicyScope {
            kind: AdmissionScopeKind::ApiKey,
            subject_id: "existing".into(),
        };
        let concurrent = AdmissionPolicyDocument::default().with_daily_usage_limit_usd(Some(99.0));
        app.data
            .put_admission_policy(&concurrent_scope, &concurrent)
            .await
            .unwrap();
        state
            .rollback_import_admission_policies(&journal)
            .await
            .unwrap();
        for kind in [AdmissionScopeKind::User, AdmissionScopeKind::UserGroup] {
            let scope = AdmissionPolicyScope {
                kind,
                subject_id: "existing".into(),
            };
            let restored = app
                .data
                .get_admission_policy(&scope)
                .await
                .unwrap()
                .unwrap()
                .document;
            assert_eq!(restored.requests_per_minute(), None);
            assert_eq!(restored.daily_usage_limit_usd(), Some(12.0));
            assert_eq!(restored.concurrent_requests(), Some(2));
        }
        assert_eq!(
            app.data
                .get_admission_policy(&concurrent_scope)
                .await
                .unwrap()
                .unwrap()
                .document,
            concurrent
        );
    }
}
