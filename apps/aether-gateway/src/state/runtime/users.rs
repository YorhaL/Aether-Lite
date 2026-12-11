//! Users, groups, API keys and their wallets as seen by request handling.
//!
//! Reads go straight to the data layer (through `Deref`); the methods here
//! exist only where a mutation must clear the auth caches, a read is cached,
//! or a rule spans several stores (default-group membership).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use aether_db::repository::auth::{AuthApiKeyLookupKey, ResolvedAuthApiKeySnapshotReader};
use aether_db::repository::users::{
    is_last_active_admin_delete_denied, is_last_active_admin_update_denied, StoredUserAuthRecord,
    StoredUserSummary,
};
use aether_db::repository::wallet::{
    InitializeAuthWalletOutcome, StoredWalletSnapshot, WalletLookupKey,
};
use serde_json::Value;

use crate::cache::{AuthApiKeyFeatureCacheKey, AuthApiKeyIdentityCacheKey, AuthSnapshotCacheKey};
use crate::constants::{BUILTIN_DEFAULT_USER_GROUP_ID, DEFAULT_USER_GROUP_CONFIG_KEY};
use crate::data::auth::GatewayAuthApiKeySnapshot;
use crate::data::{GatewayAuthApiKeyExportRecord, GatewayUserGroup};
use crate::state::cache::{AUTH_API_KEY_LAST_USED_MAX_ENTRIES, AUTH_API_KEY_LAST_USED_TTL};
use crate::{AppState, GatewayError};

/// Runtime reads of per-user/per-key JSON settings and snapshots.
const RUNTIME_CACHE_TTL: Duration = Duration::from_secs(30);

/// Data-layer mutations that change what authentication resolves to; each
/// clears the auth caches once it has run.
macro_rules! invalidating {
    ($( $(#[$meta:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty; )*) => {
        impl AppState {$(
            $(#[$meta])*
            pub(crate) async fn $name(&self, $($arg: $ty),*) -> Result<$ret, GatewayError> {
                let output = self.data.$name($($arg),*).await?;
                self.invalidate_auth_context_cache();
                Ok(output)
            }
        )*}
    };
}

type Group = aether_db::repository::users::StoredUserGroup;
type ApiKey = Option<GatewayAuthApiKeyExportRecord>;
type StoredApiKey = aether_db::repository::auth::StoredAuthApiKeyExportRecord;
type Wallet = Option<StoredWalletSnapshot>;
type Time = chrono::DateTime<chrono::Utc>;

invalidating! {
    fn create_user_group(record: aether_db::repository::users::UpsertUserGroupRecord, policy: aether_db::repository::admission::AdmissionPolicyDocument) -> Option<GatewayUserGroup>;
    fn update_user_group(group_id: &str, record: aether_db::repository::users::UpsertUserGroupRecord, policy: aether_db::repository::admission::AdmissionPolicyDocument) -> Option<GatewayUserGroup>;
    fn restore_user_group_if_matches(expected: &Group, restored: &Group) -> bool;
    fn delete_user_group(group_id: &str) -> bool;
    fn replace_user_groups_for_user(user_id: &str, group_ids: &[String]) -> Vec<GatewayUserGroup>;
    fn restore_user_groups_if_matches(user_id: &str, expected: &[String], restored: &[String]) -> bool;
    fn add_user_to_group(group_id: &str, user_id: &str) -> bool;
    fn update_local_auth_user_profile(user_id: &str, email_present: bool, email: Option<String>, email_verified: Option<bool>, username: Option<String>) -> Option<StoredUserAuthRecord>;
    #[allow(clippy::too_many_arguments)]
    fn restore_local_auth_user_state_if_matches(expected_auth: &StoredUserAuthRecord, restored_auth: &StoredUserAuthRecord, expected_export: &aether_db::repository::users::StoredUserExportRow, restored_export: &aether_db::repository::users::StoredUserExportRow, expected_model: Option<&Value>, restored_model: Option<Value>, expected_feature: Option<&Value>, restored_feature: Option<Value>) -> bool;
    fn restore_local_auth_user_password_hash_if_matches(user_id: &str, expected: Option<&str>, password_hash: Option<String>, updated_at: Time) -> bool;
    fn reset_local_auth_user_password_and_revoke_sessions(user_id: &str, password_hash: String, changed_at: Time) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn create_local_auth_user_with_settings(email: Option<String>, email_verified: bool, username: String, password_hash: String, role: String, allowed_providers: Option<Vec<String>>, allowed_api_formats: Option<Vec<String>>, allowed_models: Option<Vec<String>>, rate_limit: Option<i32>) -> Option<StoredUserAuthRecord>;
    fn update_local_auth_user_policy_modes(user_id: &str, providers: Option<String>, api_formats: Option<String>, models: Option<String>, rate_limit: Option<String>) -> Option<StoredUserAuthRecord>;
    fn update_user_model_capability_settings(user_id: &str, settings: Option<Value>) -> Option<Value>;
    fn update_user_feature_settings(user_id: &str, settings: Option<Value>) -> Option<Value>;
    fn write_user_preferences(preferences: &aether_db::repository::users::StoredUserPreferenceRecord) -> Option<aether_db::repository::users::StoredUserPreferenceRecord>;
    fn initialize_auth_user_wallet(user_id: &str, balance: f64, unlimited: bool) -> Wallet;
    fn initialize_auth_api_key_wallet(api_key_id: &str, balance: f64, unlimited: bool) -> Wallet;
    fn initialize_auth_user_wallet_with_outcome(user_id: &str, gift: f64, unlimited: bool) -> Option<InitializeAuthWalletOutcome>;
    fn initialize_auth_api_key_wallet_with_outcome(api_key_id: &str, gift: f64, unlimited: bool) -> Option<InitializeAuthWalletOutcome>;
    fn update_auth_user_wallet_limit_mode(user_id: &str, limit_mode: &str) -> Wallet;
    fn update_auth_api_key_wallet_limit_mode(api_key_id: &str, limit_mode: &str) -> Wallet;
    #[allow(clippy::too_many_arguments)]
    fn update_auth_user_wallet_snapshot(user_id: &str, balance: f64, limit_mode: &str, currency: &str, status: &str, total_consumed: f64, updated_at_unix_secs: Option<u64>) -> Wallet;
    #[allow(clippy::too_many_arguments)]
    fn update_auth_api_key_wallet_snapshot(api_key_id: &str, balance: f64, limit_mode: &str, currency: &str, status: &str, total_consumed: f64, updated_at_unix_secs: Option<u64>) -> Wallet;
    fn delete_wallet_if_unreferenced(wallet_id: &str, owner: WalletLookupKey<'_>) -> bool;
    fn delete_wallet_if_snapshot_matches_and_unreferenced(expected: &StoredWalletSnapshot, owner: WalletLookupKey<'_>) -> bool;
    fn restore_wallet_if_snapshot_matches(before: &StoredWalletSnapshot, after: &StoredWalletSnapshot, owner: WalletLookupKey<'_>) -> bool;
    fn rollback_provisional_auth_user_with_wallet(user_id: &str, wallet_id: Option<&str>) -> bool;
    fn create_user_api_key(record: aether_db::repository::auth::CreateUserApiKeyRecord, daily_usage_limit_usd: Option<f64>) -> ApiKey;
    fn create_standalone_api_key(record: aether_db::repository::auth::CreateStandaloneApiKeyRecord, daily_usage_limit_usd: Option<f64>) -> ApiKey;
    fn update_user_api_key_basic(record: aether_db::repository::auth::UpdateUserApiKeyBasicRecord, daily_usage_limit_usd: Option<Option<f64>>) -> ApiKey;
    fn update_user_api_key_basic_if_unlocked(record: aether_db::repository::auth::UpdateUserApiKeyBasicRecord, daily_usage_limit_usd: Option<Option<f64>>) -> ApiKey;
    fn update_standalone_api_key_basic(record: aether_db::repository::auth::UpdateStandaloneApiKeyBasicRecord, daily_usage_limit_usd: Option<Option<f64>>) -> ApiKey;
    fn restore_api_key_if_matches(expected: &StoredApiKey, restored: &StoredApiKey) -> bool;
    fn set_user_api_key_active(user_id: &str, api_key_id: &str, is_active: bool) -> ApiKey;
    fn set_user_api_key_active_if_unlocked(user_id: &str, api_key_id: &str, is_active: bool) -> Option<StoredApiKey>;
    fn set_standalone_api_key_active(api_key_id: &str, is_active: bool) -> ApiKey;
    fn set_user_api_key_locked(user_id: &str, api_key_id: &str, is_locked: bool) -> bool;
    fn set_user_api_key_allowed_providers(user_id: &str, api_key_id: &str, providers: Option<Vec<String>>) -> ApiKey;
    fn set_user_api_key_allowed_providers_if_unlocked(user_id: &str, api_key_id: &str, providers: Option<Vec<String>>) -> Option<StoredApiKey>;
    fn set_user_api_key_force_capabilities(user_id: &str, api_key_id: &str, capabilities: Option<Value>) -> ApiKey;
    fn set_user_api_key_force_capabilities_if_unlocked(user_id: &str, api_key_id: &str, capabilities: Option<Value>) -> Option<StoredApiKey>;
    fn set_user_api_key_feature_settings(user_id: &str, api_key_id: &str, settings: Option<Value>) -> ApiKey;
    fn set_api_key_usage_totals(api_key_id: &str, total_requests: u64, total_tokens: u64, total_cost_usd: f64) -> ApiKey;
    fn set_standalone_api_key_feature_settings(api_key_id: &str, settings: Option<Value>) -> ApiKey;
    fn delete_user_api_key(user_id: &str, api_key_id: &str) -> bool;
    fn delete_user_api_key_if_unlocked(user_id: &str, api_key_id: &str) -> bool;
    fn delete_standalone_api_key(api_key_id: &str) -> bool;
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn update_local_auth_user_admin_fields(
        &self,
        user_id: &str,
        role: Option<String>,
        allowed_providers_present: bool,
        allowed_providers: Option<Vec<String>>,
        allowed_api_formats_present: bool,
        allowed_api_formats: Option<Vec<String>>,
        allowed_models_present: bool,
        allowed_models: Option<Vec<String>>,
        rate_limit_present: bool,
        rate_limit: Option<i32>,
        is_active: Option<bool>,
    ) -> Result<Option<StoredUserAuthRecord>, GatewayError> {
        let user = self
            .data
            .update_local_auth_user_admin_fields(
                user_id,
                role,
                allowed_providers_present,
                allowed_providers,
                allowed_api_formats_present,
                allowed_api_formats,
                allowed_models_present,
                allowed_models,
                rate_limit_present,
                rate_limit,
                is_active,
            )
            .await
            .map_err(|error| match is_last_active_admin_update_denied(&error) {
                true => GatewayError::LastActiveAdminUpdateDenied,
                false => error.into(),
            })?;
        self.invalidate_auth_context_cache();
        Ok(user)
    }

    pub(crate) async fn delete_local_auth_user(&self, user_id: &str) -> Result<bool, GatewayError> {
        let deleted = self
            .data
            .delete_local_auth_user(user_id)
            .await
            .map_err(|error| match is_last_active_admin_delete_denied(&error) {
                true => GatewayError::LastActiveAdminDeleteDenied,
                false => error.into(),
            })?;
        self.invalidate_auth_context_cache();
        Ok(deleted)
    }

    /// Group memberships, cached briefly: the routing path reads them per request.
    pub(crate) async fn list_user_groups_for_user(
        &self,
        user_id: &str,
    ) -> Result<Vec<GatewayUserGroup>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(Vec::new());
        }
        self.user_groups_for_user_cache
            .get_or_load(user_id.to_string(), RUNTIME_CACHE_TTL, || async move {
                Ok(Some(self.data.list_user_groups_for_user(user_id).await?))
            })
            .await
            .map(Option::unwrap_or_default)
    }

    pub(crate) async fn read_user_model_capability_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<Value>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        self.user_model_capability_settings_cache
            .get_or_load(user_id.to_string(), RUNTIME_CACHE_TTL, || async move {
                let user = self.data.find_export_user_by_id(user_id).await?;
                Ok(user.and_then(|user| user.model_capability_settings))
            })
            .await
    }

    pub(crate) async fn read_user_feature_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<Value>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        self.user_feature_settings_cache
            .get_or_load(user_id.to_string(), RUNTIME_CACHE_TTL, || async move {
                Ok(self.data.read_user_feature_settings(user_id).await?)
            })
            .await
    }

    pub(crate) async fn read_auth_api_key_force_capabilities(
        &self,
        user_id: &str,
        api_key_id: &str,
    ) -> Result<Option<Value>, GatewayError> {
        let key = AuthApiKeyIdentityCacheKey::new(user_id, api_key_id);
        if key.is_empty() {
            return Ok(None);
        }
        self.auth_api_key_force_capabilities_cache
            .get_or_load(key, RUNTIME_CACHE_TTL, || async move {
                let records = self
                    .list_auth_api_key_export_records_by_ids(&[api_key_id.to_string()])
                    .await?;
                Ok(records
                    .into_iter()
                    .find(|record| record.api_key_id == api_key_id && record.user_id == user_id)
                    .and_then(|record| record.into_stored().force_capabilities))
            })
            .await
    }

    pub(crate) async fn read_auth_api_key_feature_settings(
        &self,
        user_id: &str,
        api_key_id: &str,
        is_standalone: bool,
    ) -> Result<Option<Value>, GatewayError> {
        let key = AuthApiKeyFeatureCacheKey::new(user_id, api_key_id, is_standalone);
        if key.is_empty() {
            return Ok(None);
        }
        self.auth_api_key_feature_settings_cache
            .get_or_load(key, RUNTIME_CACHE_TTL, || async move {
                Ok(self
                    .data
                    .read_auth_api_key_feature_settings(user_id, api_key_id, is_standalone)
                    .await?)
            })
            .await
    }

    pub(crate) async fn acquire_auth_snapshot_load_gate(
        &self,
    ) -> Result<Option<aether_common::runtime::ConcurrencyPermit>, GatewayError> {
        let Some(gate) = self.auth_snapshot_load_gate.as_ref() else {
            return Ok(None);
        };
        gate.acquire()
            .await
            .map(Some)
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_cached_auth_api_key_snapshot(
        &self,
        user_id: &str,
        api_key_id: &str,
        now_unix_secs: u64,
    ) -> Result<Option<GatewayAuthApiKeySnapshot>, GatewayError> {
        let key = AuthSnapshotCacheKey::user_api_key_ids(user_id, api_key_id);
        if key.is_empty() {
            return Ok(None);
        }
        self.auth_snapshot_cache
            .get_or_load(key, RUNTIME_CACHE_TTL, || async move {
                let _permit = self.acquire_auth_snapshot_load_gate().await?;
                Ok(self
                    .data
                    .read_auth_api_key_snapshot(user_id, api_key_id, now_unix_secs)
                    .await?)
            })
            .await
    }

    pub(crate) async fn touch_auth_api_key_last_used_best_effort(&self, api_key_id: &str) {
        let api_key_id = api_key_id.trim();
        if api_key_id.is_empty()
            || !self.data.has_auth_api_key_writer()
            || !self.auth_api_key_last_used_cache.should_touch(
                api_key_id,
                AUTH_API_KEY_LAST_USED_TTL,
                AUTH_API_KEY_LAST_USED_MAX_ENTRIES,
            )
        {
            return;
        }
        if let Err(err) = self.data.touch_auth_api_key_last_used(api_key_id).await {
            tracing::warn!(api_key_id, error = ?err, "gateway auth api key last_used_at touch failed");
        }
    }

    pub(crate) async fn resolve_auth_api_key_names_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<BTreeMap<String, String>, GatewayError> {
        let ids = trimmed_unique(api_key_ids);
        if ids.is_empty() || !self.has_auth_api_key_data_reader() {
            return Ok(BTreeMap::new());
        }
        let mut names: BTreeMap<_, _> = self
            .data
            .list_auth_api_key_snapshots_by_ids(&ids)
            .await?
            .into_iter()
            .filter_map(|snapshot| Some((snapshot.api_key_id, snapshot.api_key_name?)))
            .collect();
        let missing: Vec<&String> = ids.iter().filter(|id| !names.contains_key(*id)).collect();
        for id in missing {
            let snapshot = self
                .data
                .find_stored_auth_api_key_snapshot(AuthApiKeyLookupKey::ApiKeyId(id))
                .await?;
            if let Some(name) = snapshot.and_then(|snapshot| snapshot.api_key_name) {
                names.insert(id.clone(), name);
            }
        }
        Ok(names)
    }

    pub(crate) async fn resolve_auth_user_summaries_by_ids(
        &self,
        user_ids: &[String],
    ) -> Result<BTreeMap<String, StoredUserSummary>, GatewayError> {
        let ids = trimmed_unique(user_ids);
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        Ok(self
            .data
            .list_users_by_ids(&ids)
            .await?
            .into_iter()
            .map(|user| (user.id.clone(), user))
            .collect())
    }

    pub(crate) async fn search_auth_user_summaries_by_username(
        &self,
        username_search: &str,
    ) -> Result<Vec<StoredUserSummary>, GatewayError> {
        let username_search = username_search.trim();
        if username_search.is_empty() || !self.has_user_data_reader() {
            return Ok(Vec::new());
        }
        Ok(self
            .data
            .list_users_by_username_search(username_search)
            .await?)
    }

    pub(crate) async fn configured_default_user_group_id(
        &self,
    ) -> Result<Option<String>, GatewayError> {
        let value = self
            .read_system_config_json_value(DEFAULT_USER_GROUP_CONFIG_KEY)
            .await?;
        Ok(value
            .as_ref()
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string))
    }

    /// The configured default group, else the built-in one when it exists.
    pub(crate) async fn effective_default_user_group_id(
        &self,
    ) -> Result<Option<String>, GatewayError> {
        if let Some(group_id) = self.configured_default_user_group_id().await? {
            if self.data.find_user_group_by_id(&group_id).await?.is_none() {
                return Err(GatewayError::Internal(format!(
                    "{DEFAULT_USER_GROUP_CONFIG_KEY} points to missing group: {group_id}"
                )));
            }
            return Ok(Some(group_id));
        }
        let builtin = self
            .data
            .find_user_group_by_id(BUILTIN_DEFAULT_USER_GROUP_ID)
            .await?;
        Ok(builtin.map(|_| BUILTIN_DEFAULT_USER_GROUP_ID.to_string()))
    }

    pub(crate) async fn include_default_user_group_ids(
        &self,
        group_ids: &[String],
    ) -> Result<Vec<String>, GatewayError> {
        self.include_default_user_group_ids_for_role(group_ids, "user")
            .await
    }

    /// Ordinary users always belong to the default group; admins never do.
    pub(crate) async fn include_default_user_group_ids_for_role(
        &self,
        group_ids: &[String],
        role: &str,
    ) -> Result<Vec<String>, GatewayError> {
        let mut ids: BTreeSet<String> = trimmed_unique(group_ids).into_iter().collect();
        if crate::roles::can_access_admin_console(role) {
            if let Some(default_id) = self.configured_default_user_group_id().await? {
                ids.remove(&default_id);
            }
            ids.remove(BUILTIN_DEFAULT_USER_GROUP_ID);
        } else if let Some(default_id) = self.effective_default_user_group_id().await? {
            ids.insert(default_id);
        }
        Ok(ids.into_iter().collect())
    }

    pub(crate) async fn assign_default_group_to_self_registered_user(
        &self,
        user_id: &str,
    ) -> Result<(), GatewayError> {
        let Some(group_id) = self.effective_default_user_group_id().await? else {
            return Ok(());
        };
        if !self.add_user_to_group(&group_id, user_id).await? {
            return Err(GatewayError::Internal(format!(
                "failed to add user {user_id} to default group {group_id}"
            )));
        }
        Ok(())
    }
}

/// Trimmed, non-empty, sorted and de-duplicated ids.
pub(crate) fn trimmed_unique(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
