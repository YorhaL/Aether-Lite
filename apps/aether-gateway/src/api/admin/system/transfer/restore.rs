//! Before-images of records an import overwrites, re-applied when the import fails.
//! User and API-key restores compare against the current row, so a concurrent change made
//! after the import wrote is kept (and logged) rather than clobbered.

use aether_db::repository::admission::{AdmissionPolicyDocument, AdmissionScopeKind};
use aether_db::repository::auth::StoredAuthApiKeyExportRecord;
use aether_db::repository::global_models::{
    StoredAdminGlobalModel, StoredAdminProviderModel, UpdateAdminGlobalModelRecord,
    UpsertAdminProviderModelRecord,
};
use aether_db::repository::oauth_providers::{
    EncryptedSecretUpdate, StoredOAuthProviderConfig, UpsertOAuthProviderConfigRecord,
};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_db::repository::users::{
    StoredUserAuthRecord, StoredUserExportRow, StoredUserGroup, UpsertUserGroupRecord,
};
use serde_json::Value;

use crate::api::admin::system::settings::{self, ConfigUpdate};
use crate::{AppState, GatewayError};

pub(crate) enum Before {
    GlobalModel(StoredAdminGlobalModel),
    Provider(StoredProviderCatalogProvider),
    Endpoint(StoredProviderCatalogEndpoint),
    ProviderKey(StoredProviderCatalogKey),
    ProviderModel(StoredAdminProviderModel),
    OAuth(StoredOAuthProviderConfig),
    Config {
        key: String,
        value: Value,
        description: Option<String>,
    },
    Group(StoredUserGroup, AdmissionPolicyDocument),
    Admission(AdmissionScopeKind, String, AdmissionPolicyDocument),
    User(UserSnapshot),
    ApiKey(StoredAuthApiKeyExportRecord),
}

pub(crate) struct UserSnapshot {
    auth: StoredUserAuthRecord,
    export: Option<StoredUserExportRow>,
    capabilities: Option<Value>,
    features: Option<Value>,
    groups: Vec<String>,
}

fn internal(error: impl ToString) -> GatewayError {
    GatewayError::Internal(error.to_string())
}

pub(crate) async fn admission(
    state: &AppState,
    kind: AdmissionScopeKind,
    id: &str,
) -> Result<Before, GatewayError> {
    let document = state.data.scoped_admission_document(kind, id).await?;
    Ok(Before::Admission(kind, id.to_string(), document))
}

pub(crate) async fn group(
    state: &AppState,
    group: StoredUserGroup,
) -> Result<Before, GatewayError> {
    let kind = AdmissionScopeKind::UserGroup;
    let document = state
        .data
        .scoped_admission_document(kind, &group.id)
        .await?;
    Ok(Before::Group(group, document))
}

pub(crate) async fn user(state: &AppState, id: &str) -> Result<Option<UserSnapshot>, GatewayError> {
    let Some(auth) = state.find_user_auth_by_id(id).await? else {
        return Ok(None);
    };
    // The export row reads the rate limit from the admission policy, restored on its own.
    let export = state.data.find_export_user_by_id(id).await?.map(|mut row| {
        row.rate_limit = None;
        row.rate_limit_mode = "inherit".into();
        row
    });
    let features = match export.as_ref().and_then(|row| row.feature_settings.clone()) {
        Some(features) => Some(features),
        None => state.read_user_feature_settings(id).await?,
    };
    let mut groups = state
        .list_user_groups_for_user(id)
        .await?
        .iter()
        .map(|group| group.id.clone())
        .collect::<Vec<_>>();
    groups.sort();
    groups.dedup();
    Ok(Some(UserSnapshot {
        capabilities: state.read_user_model_capability_settings(id).await?,
        auth,
        export,
        features,
        groups,
    }))
}

/// Re-applies `before`; `Ok(false)` means the row changed or vanished meanwhile.
pub(crate) async fn apply(state: &AppState, before: &Before) -> Result<bool, GatewayError> {
    Ok(match before {
        Before::GlobalModel(model) => {
            let mut record = UpdateAdminGlobalModelRecord::new(
                model.id.clone(),
                model.display_name.clone(),
                model.is_active,
                model.default_price_per_request,
                model.default_tiered_pricing.clone(),
                model.supported_capabilities.clone(),
                model.config.clone(),
            )
            .map_err(internal)?;
            record.usage_count = u64::try_from(model.usage_count).ok();
            state.update_admin_global_model(&record).await?.is_some()
        }
        Before::Provider(provider) => state
            .update_provider_catalog_provider(provider)
            .await?
            .is_some(),
        Before::Endpoint(endpoint) => state
            .update_provider_catalog_endpoint(endpoint)
            .await?
            .is_some(),
        Before::ProviderKey(key) => state.update_provider_catalog_key(key).await?.is_some(),
        Before::ProviderModel(model) => {
            let record = UpsertAdminProviderModelRecord::new(
                model.id.clone(),
                model.provider_id.clone(),
                model.global_model_id.clone(),
                model.provider_model_name.clone(),
                model.provider_model_mappings.clone(),
                model.price_per_request,
                model.tiered_pricing.clone(),
                model.supports_vision,
                model.supports_function_calling,
                model.supports_streaming,
                model.supports_extended_thinking,
                model.supports_image_generation,
                model.is_active,
                model.is_available,
                model.config.clone(),
            )
            .map_err(internal)?;
            state.update_admin_provider_model(&record).await?.is_some()
        }
        Before::OAuth(provider) => {
            let record = UpsertOAuthProviderConfigRecord {
                provider_type: provider.provider_type.clone(),
                display_name: provider.display_name.clone(),
                client_id: provider.client_id.clone(),
                client_secret_encrypted: match &provider.client_secret_encrypted {
                    Some(secret) => EncryptedSecretUpdate::Set(secret.clone()),
                    None => EncryptedSecretUpdate::Clear,
                },
                authorization_url_override: provider.authorization_url_override.clone(),
                token_url_override: provider.token_url_override.clone(),
                userinfo_url_override: provider.userinfo_url_override.clone(),
                scopes: provider.scopes.clone(),
                redirect_uri: provider.redirect_uri.clone(),
                frontend_callback_url: provider.frontend_callback_url.clone(),
                attribute_mapping: provider.attribute_mapping.clone(),
                extra_config: provider.extra_config.clone(),
                icon_url: provider.icon_url.clone(),
                is_enabled: provider.is_enabled,
            };
            state.upsert_oauth_provider_config(&record).await?.is_some()
        }
        // Secrets are stored sealed: write the sealed value back as-is.
        Before::Config {
            key,
            value,
            description,
        } if settings::is_sensitive(key) => {
            state
                .upsert_system_config_entry(key, value, description.as_deref())
                .await?;
            true
        }
        Before::Config {
            key,
            value,
            description,
        } => {
            let update = ConfigUpdate::parse(key, value.clone(), description.clone())
                .map_err(|_| internal(format!("system config {key} cannot be restored")))?;
            settings::apply_update(state, update)
                .await
                .map_err(|_| internal(format!("system config {key} cannot be restored")))?;
            true
        }
        Before::Group(group, policy) => {
            let record = UpsertUserGroupRecord {
                name: group.name.clone(),
                description: group.description.clone(),
                priority: group.priority,
                allowed_providers: group.allowed_providers.clone(),
                allowed_providers_mode: group.allowed_providers_mode.clone(),
                allowed_api_formats: group.allowed_api_formats.clone(),
                allowed_api_formats_mode: group.allowed_api_formats_mode.clone(),
                allowed_models: group.allowed_models.clone(),
                allowed_models_mode: group.allowed_models_mode.clone(),
                rate_limit: group.rate_limit,
                rate_limit_mode: group.rate_limit_mode.clone(),
            };
            state
                .update_user_group(&group.id, record, policy.clone())
                .await?
                .is_some()
        }
        Before::Admission(kind, id, document) => {
            state
                .data
                .store_scoped_admission_document(*kind, id, document)
                .await?;
            true
        }
        Before::User(before) => {
            let id = &before.auth.id;
            let Some(now) = user(state, id).await? else {
                return Ok(false);
            };
            let restored = match (&now.export, &before.export) {
                (Some(expected), Some(restored)) => {
                    state
                        .restore_local_auth_user_state_if_matches(
                            &now.auth,
                            &before.auth,
                            expected,
                            restored,
                            now.capabilities.as_ref(),
                            before.capabilities.clone(),
                            now.features.as_ref(),
                            before.features.clone(),
                        )
                        .await?
                }
                _ => false,
            };
            let password = now.auth.password_hash == before.auth.password_hash
                || state
                    .restore_local_auth_user_password_hash_if_matches(
                        id,
                        now.auth.password_hash.as_deref(),
                        before.auth.password_hash.clone(),
                        chrono::Utc::now(),
                    )
                    .await?;
            let groups = now.groups == before.groups
                || state
                    .restore_user_groups_if_matches(id, &now.groups, &before.groups)
                    .await?;
            restored && password && groups
        }
        Before::ApiKey(before) => {
            let current = state
                .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&before.user_id))
                .await?
                .into_iter()
                .find(|key| key.api_key_id == before.api_key_id);
            match current {
                Some(current) => {
                    let current = current.into_stored();
                    current == *before || state.restore_api_key_if_matches(&current, before).await?
                }
                None => false,
            }
        }
    })
}
