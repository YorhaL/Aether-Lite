use super::StoredAuthApiKeyExportRecord;
use super::{
    AuthApiKeyLookupKey, CreateManagementTokenRecord, DataLayerError,
    GatewayAuthApiKeyExportRecord, GatewayAuthApiKeySnapshot, GatewayDataState, GatewayUserGroup,
    ManagementTokenCounterDelta, ManagementTokenListQuery, RegenerateManagementTokenSecret,
    StoredAuthApiKeySnapshot, StoredManagementToken, StoredManagementTokenListPage,
    StoredManagementTokenWithUser, StoredOAuthProviderConfig, StoredUserAuthRecord,
    StoredUserOAuthLinkSummary, StoredUserPreferenceRecord, StoredUserSessionRecord,
    StoredWalletSnapshot, UpdateManagementTokenRecord, UpsertOAuthProviderConfigRecord,
};
use crate::LocalMutationOutcome;
use aether_db::backend::PrivacyDataState;
use aether_db::repository::auth::ResolvedAuthApiKeySnapshotReader;
use aether_db::repository::users::BindUserOAuthLinkOutcome;
use aether_db::repository::users::BindUserOAuthLinkSessionExpectation;
use aether_db::repository::users::DeleteUserOAuthLinkOutcome;
use aether_db::repository::users::ResolveOAuthLinkedUserOutcome;
use aether_db::repository::wallet::InitializeAuthWalletOutcome;

#[derive(Debug, Clone, Default)]
pub(crate) struct GatewayUserEffectiveListPolicies {
    pub(crate) allowed_providers: Option<Vec<String>>,
    pub(crate) allowed_api_formats: Option<Vec<String>>,
    pub(crate) allowed_models: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct GatewayUserGroupPolicySets {
    pub(crate) assigned_groups: Vec<GatewayUserGroup>,
    pub(crate) effective_groups: Vec<GatewayUserGroup>,
}

impl GatewayDataState {
    pub(crate) async fn record_user_privacy_policy_acceptance(
        &self,
        user_id: &str,
        version: &str,
    ) -> Result<bool, DataLayerError> {
        PrivacyDataState::new(self.backends.as_ref())
            .record_user_privacy_policy_acceptance(user_id, version)
            .await
    }

    pub(crate) async fn is_other_user_auth_email_taken(
        &self,
        email: &str,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(false);
        };
        Ok(repository
            .find_user_auth_by_email(email)
            .await?
            .is_some_and(|user| user.id != user_id))
    }

    pub(crate) async fn is_other_user_auth_username_taken(
        &self,
        username: &str,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(false);
        };
        Ok(repository
            .find_user_auth_by_username(username)
            .await?
            .is_some_and(|user| user.id != user_id))
    }

    pub(crate) async fn list_user_groups(&self) -> Result<Vec<GatewayUserGroup>, DataLayerError> {
        let groups = match self.pg() {
            Some(pg) => pg.users().list_user_groups().await?,
            None => Vec::new(),
        };
        self.enrich_user_groups(groups).await
    }

    pub(crate) async fn find_user_group_by_id(
        &self,
        group_id: &str,
    ) -> Result<Option<GatewayUserGroup>, DataLayerError> {
        let group = match self.pg() {
            Some(pg) => pg.users().find_user_group_by_id(group_id).await?,
            None => None,
        };
        Ok(self
            .enrich_user_groups(group.into_iter().collect())
            .await?
            .into_iter()
            .next())
    }

    pub(crate) async fn list_user_groups_by_ids(
        &self,
        group_ids: &[String],
    ) -> Result<Vec<GatewayUserGroup>, DataLayerError> {
        let groups = match self.pg() {
            Some(pg) => pg.users().list_user_groups_by_ids(group_ids).await?,
            None => Vec::new(),
        };
        self.enrich_user_groups(groups).await
    }

    pub(crate) async fn create_user_group(
        &self,
        record: aether_db::repository::users::UpsertUserGroupRecord,
        admission_policy: aether_db::repository::admission::AdmissionPolicyDocument,
    ) -> Result<Option<GatewayUserGroup>, DataLayerError> {
        let created = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.create_user_group(record).await,
            None => Ok(None),
        }?;
        let Some(created) = created else {
            return Ok(None);
        };
        if let Err(error) = self
            .store_scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::UserGroup,
                &created.id,
                &admission_policy,
            )
            .await
        {
            if let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) {
                let _ = repository.delete_user_group(&created.id).await;
            }
            return Err(error);
        }
        Ok(self
            .enrich_user_groups(vec![created])
            .await?
            .into_iter()
            .next())
    }

    pub(crate) async fn update_user_group(
        &self,
        group_id: &str,
        record: aether_db::repository::users::UpsertUserGroupRecord,
        admission_policy: aether_db::repository::admission::AdmissionPolicyDocument,
    ) -> Result<Option<GatewayUserGroup>, DataLayerError> {
        let updated = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.update_user_group(group_id, record).await,
            None => Ok(None),
        }?;
        let Some(updated) = updated else {
            return Ok(None);
        };
        self.store_scoped_admission_document(
            aether_db::repository::admission::AdmissionScopeKind::UserGroup,
            group_id,
            &admission_policy,
        )
        .await?;
        Ok(self
            .enrich_user_groups(vec![updated])
            .await?
            .into_iter()
            .next())
    }

    pub(crate) async fn delete_user_group(&self, group_id: &str) -> Result<bool, DataLayerError> {
        let deleted = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.delete_user_group(group_id).await,
            None => Ok(false),
        }?;
        if deleted {
            self.delete_admission_policy(&aether_db::repository::admission::AdmissionPolicyScope {
                kind: aether_db::repository::admission::AdmissionScopeKind::UserGroup,
                subject_id: group_id.to_string(),
            })
            .await?;
        }
        Ok(deleted)
    }

    pub(crate) async fn list_user_groups_for_user(
        &self,
        user_id: &str,
    ) -> Result<Vec<GatewayUserGroup>, DataLayerError> {
        let groups = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.list_user_groups_for_user(user_id).await,
            None => Ok(Vec::new()),
        }?;
        self.enrich_user_groups(groups).await
    }

    pub(crate) async fn replace_user_groups_for_user(
        &self,
        user_id: &str,
        group_ids: &[String],
    ) -> Result<Vec<GatewayUserGroup>, DataLayerError> {
        let groups = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => {
                repository
                    .replace_user_groups_for_user(user_id, group_ids)
                    .await
            }
            None => Ok(Vec::new()),
        }?;
        self.enrich_user_groups(groups).await
    }

    pub(crate) async fn delete_user_oauth_link(
        &self,
        user_id: &str,
        provider_type: &str,
        local_password_login_allowed: bool,
        enabled_provider_types_snapshot: &[String],
    ) -> Result<DeleteUserOAuthLinkOutcome, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(DeleteUserOAuthLinkOutcome::NotFound);
        };
        let _ = enabled_provider_types_snapshot;
        repository
            .delete_user_oauth_link(user_id, provider_type, local_password_login_allowed)
            .await
    }

    pub(crate) async fn find_active_provider_name(
        &self,
        provider_id: &str,
    ) -> Result<Option<String>, DataLayerError> {
        let providers = self.list_provider_catalog_providers(true).await?;
        Ok(providers
            .into_iter()
            .find(|provider| provider.id == provider_id)
            .map(|provider| provider.name))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_local_auth_user_with_settings(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        role: String,
        allowed_providers: Option<Vec<String>>,
        allowed_api_formats: Option<Vec<String>>,
        allowed_models: Option<Vec<String>>,
        rate_limit: Option<i32>,
    ) -> Result<Option<StoredUserAuthRecord>, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(None);
        };
        let user = repository
            .create_local_auth_user_with_settings(
                email,
                email_verified,
                username,
                password_hash,
                role,
                allowed_providers,
                allowed_api_formats,
                allowed_models,
                None,
            )
            .await?;
        let Some(user) = user else {
            return Ok(None);
        };
        if let Some(rate_limit) = rate_limit {
            let document = aether_db::repository::admission::AdmissionPolicyDocument::default()
                .with_requests_per_minute(Some(rate_limit.max(0) as u32));
            if let Err(error) = self
                .store_scoped_admission_document(
                    aether_db::repository::admission::AdmissionScopeKind::User,
                    &user.id,
                    &document,
                )
                .await
            {
                let _ = repository.delete_local_auth_user(&user.id).await;
                return Err(error);
            }
        }
        Ok(Some(user))
    }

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
    ) -> Result<Option<StoredUserAuthRecord>, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(None);
        };
        let updated = repository
            .update_local_auth_user_admin_fields(
                user_id,
                role,
                allowed_providers_present,
                allowed_providers,
                allowed_api_formats_present,
                allowed_api_formats,
                allowed_models_present,
                allowed_models,
                false,
                None,
                is_active,
            )
            .await?;
        if updated.is_some() && rate_limit_present {
            let mut document = self
                .scoped_admission_document(
                    aether_db::repository::admission::AdmissionScopeKind::User,
                    user_id,
                )
                .await?;
            document =
                document.with_requests_per_minute(rate_limit.map(|value| value.max(0) as u32));
            self.store_scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::User,
                user_id,
                &document,
            )
            .await?;
        }
        Ok(updated)
    }

    pub(crate) async fn update_local_auth_user_policy_modes(
        &self,
        user_id: &str,
        allowed_providers_mode: Option<String>,
        allowed_api_formats_mode: Option<String>,
        allowed_models_mode: Option<String>,
        rate_limit_mode: Option<String>,
    ) -> Result<Option<StoredUserAuthRecord>, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(None);
        };
        let updated = repository
            .update_local_auth_user_policy_modes(
                user_id,
                allowed_providers_mode,
                allowed_api_formats_mode,
                allowed_models_mode,
                None,
            )
            .await?;
        if updated.is_some()
            && rate_limit_mode
                .as_deref()
                .is_some_and(|mode| mode != "custom")
        {
            let document = self
                .scoped_admission_document(
                    aether_db::repository::admission::AdmissionScopeKind::User,
                    user_id,
                )
                .await?
                .with_requests_per_minute(None);
            self.store_scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::User,
                user_id,
                &document,
            )
            .await?;
        }
        Ok(updated)
    }

    pub(crate) async fn delete_local_auth_user(
        &self,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(false);
        };
        let api_keys = self
            .list_auth_api_key_export_records_by_user_ids(&[user_id.to_string()])
            .await?;
        let deleted = repository.delete_local_auth_user(user_id).await?;
        if deleted {
            let scopes = std::iter::once(aether_db::repository::admission::AdmissionPolicyScope {
                kind: aether_db::repository::admission::AdmissionScopeKind::User,
                subject_id: user_id.to_string(),
            })
            .chain(api_keys.into_iter().map(|api_key| {
                aether_db::repository::admission::AdmissionPolicyScope {
                    kind: aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                    subject_id: api_key.into_stored().api_key_id,
                }
            }))
            .collect::<Vec<_>>();
            self.delete_admission_policies(&scopes).await?;
        }
        Ok(deleted)
    }

    pub(crate) async fn upsert_oauth_provider_config(
        &self,
        record: &UpsertOAuthProviderConfigRecord,
        force_disable: bool,
        locked_users_snapshot: usize,
    ) -> Result<
        Option<aether_db::repository::oauth_providers::UpsertOAuthProviderConfigOutcome>,
        DataLayerError,
    > {
        match self.pg().map(aether_db::PostgresBackend::oauth_providers) {
            Some(repository) => repository
                .upsert_oauth_provider_config_guarded(
                    record,
                    false,
                    force_disable,
                    locked_users_snapshot,
                )
                .await
                .map(Some),
            None => Ok(None),
        }
    }

    fn map_opt_mutation<T>(
        result: Result<Option<T>, DataLayerError>,
    ) -> Result<LocalMutationOutcome<T>, DataLayerError> {
        match result {
            Ok(Some(value)) => Ok(LocalMutationOutcome::Applied(value)),
            Ok(None) => Ok(LocalMutationOutcome::NotFound),
            Err(DataLayerError::InvalidInput(detail)) => Ok(LocalMutationOutcome::Invalid(detail)),
            Err(err) => Err(err),
        }
    }

    pub(crate) async fn create_management_token(
        &self,
        record: &CreateManagementTokenRecord,
    ) -> Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError> {
        let Some(pg) = self.pg() else {
            return Ok(LocalMutationOutcome::Unavailable);
        };
        Self::map_opt_mutation(
            pg.management_tokens()
                .create_management_token(record)
                .await
                .map(Some),
        )
    }

    pub(crate) async fn update_management_token(
        &self,
        record: &UpdateManagementTokenRecord,
    ) -> Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError> {
        let Some(pg) = self.pg() else {
            return Ok(LocalMutationOutcome::Unavailable);
        };
        Self::map_opt_mutation(pg.management_tokens().update_management_token(record).await)
    }

    pub(crate) async fn record_management_token_usage(
        &self,
        token_id: &str,
        last_used_ip: Option<&str>,
    ) -> Result<Option<StoredManagementToken>, DataLayerError> {
        if let Some(pg) = self.pg() {
            let enqueued = pg
                .usage()
                .enqueue_management_token_counter_delta(ManagementTokenCounterDelta {
                    token_id: token_id.to_string(),
                    usage_count_delta: 1,
                    last_used_at_unix_secs: Some(chrono::Utc::now().timestamp().max(0) as u64),
                    last_used_ip: last_used_ip.map(ToOwned::to_owned),
                })
                .await?;
            if enqueued {
                return Ok(None);
            }
            return pg
                .management_tokens()
                .record_management_token_usage(token_id, last_used_ip)
                .await;
        }
        Ok(None)
    }

    pub(crate) async fn regenerate_management_token_secret(
        &self,
        mutation: &RegenerateManagementTokenSecret,
    ) -> Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError> {
        let Some(pg) = self.pg() else {
            return Ok(LocalMutationOutcome::Unavailable);
        };
        Self::map_opt_mutation(
            pg.management_tokens()
                .regenerate_management_token_secret(mutation)
                .await,
        )
    }

    pub(crate) async fn read_auth_api_key_feature_settings(
        &self,
        user_id: &str,
        api_key_id: &str,
        is_standalone: bool,
    ) -> Result<Option<serde_json::Value>, DataLayerError> {
        if is_standalone {
            return Ok(self
                .find_auth_api_key_export_standalone_record_by_id(api_key_id)
                .await?
                .and_then(|record| record.into_stored().feature_settings));
        }

        Ok(self
            .list_auth_api_key_export_records_by_ids(&[api_key_id.to_string()])
            .await?
            .into_iter()
            .find(|record| record.user_id == user_id && !record.is_standalone)
            .and_then(|record| record.into_stored().feature_settings))
    }

    pub(crate) async fn create_user_api_key(
        &self,
        record: aether_db::repository::auth::CreateUserApiKeyRecord,
        daily_usage_limit_usd: Option<f64>,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let scope_id = record.api_key_id.clone();
        let user_id = record.user_id.clone();
        let document = aether_db::repository::admission::AdmissionPolicyDocument::default()
            .with_requests_per_minute(Some(record.rate_limit.max(0) as u32))
            .with_concurrent_requests(record.concurrent_limit.map(|value| value.max(0) as u32))
            .with_daily_usage_limit_usd(daily_usage_limit_usd);
        let created = match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => repository.create_user_api_key(record).await,
            None => Ok(None),
        }?;
        let Some(created) = created else {
            return Ok(None);
        };
        if let Err(error) = self
            .store_scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                &scope_id,
                &document,
            )
            .await
        {
            if let Some(repository) = self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
                let _ = repository.delete_user_api_key(&user_id, &scope_id).await;
            }
            return Err(error);
        }
        self.enrich_api_key_export_record(created).await.map(Some)
    }

    pub(crate) async fn create_standalone_api_key(
        &self,
        record: aether_db::repository::auth::CreateStandaloneApiKeyRecord,
        daily_usage_limit_usd: Option<f64>,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let scope_id = record.api_key_id.clone();
        let document = aether_db::repository::admission::AdmissionPolicyDocument::default()
            .with_requests_per_minute(record.rate_limit.map(|value| value.max(0) as u32))
            .with_concurrent_requests(record.concurrent_limit.map(|value| value.max(0) as u32))
            .with_daily_usage_limit_usd(daily_usage_limit_usd);
        let created = match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => repository.create_standalone_api_key(record).await,
            None => Ok(None),
        }?;
        let Some(created) = created else {
            return Ok(None);
        };
        if let Err(error) = self
            .store_scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                &scope_id,
                &document,
            )
            .await
        {
            if let Some(repository) = self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
                let _ = repository.delete_standalone_api_key(&scope_id).await;
            }
            return Err(error);
        }
        self.enrich_api_key_export_record(created).await.map(Some)
    }

    pub(crate) async fn update_user_api_key_basic(
        &self,
        record: aether_db::repository::auth::UpdateUserApiKeyBasicRecord,
        daily_usage_limit_usd: Option<Option<f64>>,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let mut document = self
            .scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                &record.api_key_id,
            )
            .await?;
        if record.rate_limit_present {
            document =
                document.with_requests_per_minute(record.rate_limit.map(|v| v.max(0) as u32));
        }
        if record.concurrent_limit_present {
            document =
                document.with_concurrent_requests(record.concurrent_limit.map(|v| v.max(0) as u32));
        }
        if let Some(daily_usage_limit_usd) = daily_usage_limit_usd {
            document = document.with_daily_usage_limit_usd(daily_usage_limit_usd);
        }
        let api_key_id = record.api_key_id.clone();
        let updated = match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => repository.update_user_api_key_basic(record).await,
            None => Ok(None),
        }?;
        let Some(updated) = updated else {
            return Ok(None);
        };
        self.store_scoped_admission_document(
            aether_db::repository::admission::AdmissionScopeKind::ApiKey,
            &api_key_id,
            &document,
        )
        .await?;
        self.enrich_api_key_export_record(updated).await.map(Some)
    }

    pub(crate) async fn update_standalone_api_key_basic(
        &self,
        record: aether_db::repository::auth::UpdateStandaloneApiKeyBasicRecord,
        daily_usage_limit_usd: Option<Option<f64>>,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let mut document = self
            .scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                &record.api_key_id,
            )
            .await?;
        if record.rate_limit_present {
            document = document
                .with_requests_per_minute(record.rate_limit.map(|value| value.max(0) as u32));
        }
        if record.concurrent_limit_present {
            document = document
                .with_concurrent_requests(record.concurrent_limit.map(|value| value.max(0) as u32));
        }
        if let Some(daily_usage_limit_usd) = daily_usage_limit_usd {
            document = document.with_daily_usage_limit_usd(daily_usage_limit_usd);
        }
        let api_key_id = record.api_key_id.clone();
        let updated = match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => repository.update_standalone_api_key_basic(record).await,
            None => Ok(None),
        }?;
        let Some(updated) = updated else {
            return Ok(None);
        };
        self.store_scoped_admission_document(
            aether_db::repository::admission::AdmissionScopeKind::ApiKey,
            &api_key_id,
            &document,
        )
        .await?;
        self.enrich_api_key_export_record(updated).await.map(Some)
    }

    async fn delete_api_key_admission_policy(
        &self,
        api_key_id: &str,
    ) -> Result<(), DataLayerError> {
        self.delete_admission_policy(&aether_db::repository::admission::AdmissionPolicyScope {
            kind: aether_db::repository::admission::AdmissionScopeKind::ApiKey,
            subject_id: api_key_id.to_string(),
        })
        .await?;
        Ok(())
    }

    pub(crate) async fn delete_user_api_key(
        &self,
        user_id: &str,
        api_key_id: &str,
    ) -> Result<bool, DataLayerError> {
        let deleted = match self.pg() {
            Some(pg) => {
                pg.auth_api_keys()
                    .delete_user_api_key(user_id, api_key_id)
                    .await?
            }
            None => false,
        };
        if deleted {
            self.delete_api_key_admission_policy(api_key_id).await?;
        }
        Ok(deleted)
    }

    pub(crate) async fn delete_standalone_api_key(
        &self,
        api_key_id: &str,
    ) -> Result<bool, DataLayerError> {
        let deleted = match self.pg() {
            Some(pg) => {
                pg.auth_api_keys()
                    .delete_standalone_api_key(api_key_id)
                    .await?
            }
            None => false,
        };
        if deleted {
            self.delete_api_key_admission_policy(api_key_id).await?;
        }
        Ok(deleted)
    }

    pub(crate) async fn read_auth_api_key_snapshot(
        &self,
        user_id: &str,
        api_key_id: &str,
        now_unix_secs: u64,
    ) -> Result<Option<GatewayAuthApiKeySnapshot>, DataLayerError> {
        let snapshot = crate::request_diagnostics::observe_db_operation(
            "auth_api_key_snapshot",
            self.database_pool_summary(),
            self.find_stored_auth_api_key_snapshot(AuthApiKeyLookupKey::UserApiKeyIds {
                user_id,
                api_key_id,
            }),
        )
        .await?;
        self.apply_user_group_effective_policies(snapshot, now_unix_secs)
            .await
    }

    pub(crate) async fn read_auth_api_key_snapshot_by_key_hash(
        &self,
        key_hash: &str,
        now_unix_secs: u64,
    ) -> Result<Option<GatewayAuthApiKeySnapshot>, DataLayerError> {
        let snapshot = crate::request_diagnostics::observe_db_operation(
            "auth_api_key_snapshot_by_hash",
            self.database_pool_summary(),
            self.find_stored_auth_api_key_snapshot(AuthApiKeyLookupKey::KeyHash(key_hash)),
        )
        .await?;
        self.apply_user_group_effective_policies(snapshot, now_unix_secs)
            .await
    }

    async fn apply_user_group_effective_policies(
        &self,
        snapshot: Option<StoredAuthApiKeySnapshot>,
        now_unix_secs: u64,
    ) -> Result<Option<GatewayAuthApiKeySnapshot>, DataLayerError> {
        let Some(mut snapshot) = snapshot else {
            return Ok(None);
        };
        let groups = if let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) {
            if let Some(user) = crate::request_diagnostics::observe_db_operation(
                "auth_user_policy",
                self.database_pool_summary(),
                repository.find_user_auth_by_id(&snapshot.user_id),
            )
            .await?
            {
                snapshot.user_role = user.role;
            }
            self.effective_user_groups_for_user(&snapshot.user_id)
                .await?
        } else {
            Vec::new()
        };

        let GatewayUserEffectiveListPolicies {
            allowed_providers,
            allowed_api_formats,
            allowed_models,
        } = resolve_group_effective_list_policies(&groups);
        snapshot.user_allowed_providers = allowed_providers;
        snapshot.user_allowed_api_formats = allowed_api_formats;
        snapshot.user_allowed_models = allowed_models;
        let admission_policy = self
            .resolve_admission_policy(
                &snapshot.user_id,
                &snapshot.api_key_id,
                &groups
                    .iter()
                    .map(|group| group.id.clone())
                    .collect::<Vec<_>>(),
                snapshot.api_key_is_standalone,
            )
            .await?;
        let mut resolved = GatewayAuthApiKeySnapshot::from_stored(snapshot, now_unix_secs);
        resolved.apply_admission_policy(admission_policy);
        Ok(Some(resolved))
    }

    pub(crate) async fn resolve_user_effective_list_policies(
        &self,
        user: &StoredUserAuthRecord,
    ) -> Result<GatewayUserEffectiveListPolicies, DataLayerError> {
        if user.role.eq_ignore_ascii_case("admin") {
            return Ok(GatewayUserEffectiveListPolicies::default());
        }

        let groups = if self.pg().is_some() {
            self.effective_user_groups_for_user(&user.id).await?
        } else {
            Vec::new()
        };
        Ok(resolve_group_effective_list_policies(&groups))
    }

    async fn effective_user_groups_for_user(
        &self,
        user_id: &str,
    ) -> Result<Vec<aether_db::repository::users::StoredUserGroup>, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(Vec::new());
        };
        let mut groups = repository.list_user_groups_for_user(user_id).await?;
        groups.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(groups)
    }

    pub(crate) async fn user_group_policy_sets_for_user(
        &self,
        user_id: &str,
    ) -> Result<GatewayUserGroupPolicySets, DataLayerError> {
        Ok(self
            .user_group_policy_sets_for_users(&[user_id.to_string()])
            .await?
            .remove(user_id)
            .unwrap_or_default())
    }

    pub(crate) async fn user_group_policy_sets_for_users(
        &self,
        user_ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, GatewayUserGroupPolicySets>, DataLayerError>
    {
        let mut group_ids_by_user = user_ids
            .iter()
            .cloned()
            .map(|user_id| (user_id, std::collections::BTreeSet::new()))
            .collect::<std::collections::BTreeMap<_, _>>();
        if user_ids.is_empty() {
            return Ok(std::collections::BTreeMap::new());
        }
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(group_ids_by_user
                .into_keys()
                .map(|user_id| (user_id, GatewayUserGroupPolicySets::default()))
                .collect());
        };

        for membership in repository
            .list_user_group_memberships_by_user_ids(user_ids)
            .await?
        {
            if let Some(group_ids) = group_ids_by_user.get_mut(&membership.user_id) {
                group_ids.insert(membership.group_id);
            }
        }

        let all_group_ids = group_ids_by_user
            .values()
            .flatten()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let groups_by_id = self
            .enrich_user_groups(repository.list_user_groups_by_ids(&all_group_ids).await?)
            .await?
            .into_iter()
            .map(|group| (group.id.clone(), group))
            .collect::<std::collections::BTreeMap<_, _>>();

        Ok(group_ids_by_user
            .into_iter()
            .map(|(user_id, group_ids)| {
                let mut groups = group_ids
                    .into_iter()
                    .filter_map(|group_id| groups_by_id.get(&group_id).cloned())
                    .collect::<Vec<_>>();
                groups.sort_by(|left, right| {
                    left.name
                        .cmp(&right.name)
                        .then_with(|| left.id.cmp(&right.id))
                });
                (
                    user_id,
                    GatewayUserGroupPolicySets {
                        assigned_groups: groups.clone(),
                        effective_groups: groups,
                    },
                )
            })
            .collect())
    }
}

// Per-user list policy columns are retained only for legacy import/export compatibility.
// Runtime authorization and user-facing catalogs must both treat group policies as authoritative.
fn resolve_group_effective_list_policies(
    groups: &[aether_db::repository::users::StoredUserGroup],
) -> GatewayUserEffectiveListPolicies {
    GatewayUserEffectiveListPolicies {
        allowed_providers: resolve_effective_list_policy(None, "unrestricted", groups, |group| {
            (
                &group.allowed_providers_mode,
                group.allowed_providers.clone(),
            )
        }),
        allowed_api_formats: resolve_effective_api_format_policy(
            None,
            "unrestricted",
            groups,
            |group| {
                (
                    &group.allowed_api_formats_mode,
                    group.allowed_api_formats.clone(),
                )
            },
        ),
        allowed_models: resolve_effective_list_policy(None, "unrestricted", groups, |group| {
            (&group.allowed_models_mode, group.allowed_models.clone())
        }),
    }
}

fn resolve_effective_list_policy(
    user_values: Option<Vec<String>>,
    user_mode: &str,
    groups: &[aether_db::repository::users::StoredUserGroup],
    group_field: impl Fn(&aether_db::repository::users::StoredUserGroup) -> (&str, Option<Vec<String>>),
) -> Option<Vec<String>> {
    let group_policy = union_group_list_policies(groups, group_field);
    let user_policy = list_restriction_from_mode(user_mode, user_values);
    intersect_list_policies(group_policy, user_policy)
}

fn resolve_effective_api_format_policy(
    user_values: Option<Vec<String>>,
    user_mode: &str,
    groups: &[aether_db::repository::users::StoredUserGroup],
    group_field: impl Fn(&aether_db::repository::users::StoredUserGroup) -> (&str, Option<Vec<String>>),
) -> Option<Vec<String>> {
    let group_policy = union_group_list_policies(groups, group_field);
    let user_policy = list_restriction_from_mode(user_mode, user_values);
    intersect_api_format_list_policies(group_policy, user_policy)
}

fn union_group_list_policies(
    groups: &[aether_db::repository::users::StoredUserGroup],
    group_field: impl Fn(&aether_db::repository::users::StoredUserGroup) -> (&str, Option<Vec<String>>),
) -> Option<Vec<String>> {
    let mut saw_restrictive_group = false;
    let mut values = std::collections::BTreeSet::new();

    for group in groups {
        let (mode, group_values) = group_field(group);
        match mode {
            "unrestricted" => return None,
            "specific" => {
                saw_restrictive_group = true;
                values.extend(group_values.unwrap_or_default());
            }
            "deny_all" => {
                saw_restrictive_group = true;
            }
            _ => {}
        }
    }

    saw_restrictive_group.then(|| values.into_iter().collect())
}

fn list_restriction_from_mode(mode: &str, values: Option<Vec<String>>) -> Option<Vec<String>> {
    match mode {
        "specific" => Some(values.unwrap_or_default()),
        "deny_all" => Some(Vec::new()),
        _ => None,
    }
}

fn intersect_list_policies(
    left: Option<Vec<String>>,
    right: Option<Vec<String>>,
) -> Option<Vec<String>> {
    match (left, right) {
        (None, None) => None,
        (Some(values), None) | (None, Some(values)) => Some(values),
        (Some(left_values), Some(right_values)) => {
            let right_values = right_values
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>();
            Some(
                left_values
                    .into_iter()
                    .filter(|value| right_values.contains(value))
                    .collect(),
            )
        }
    }
}

fn intersect_api_format_list_policies(
    left: Option<Vec<String>>,
    right: Option<Vec<String>>,
) -> Option<Vec<String>> {
    match (left, right) {
        (None, None) => None,
        (Some(values), None) | (None, Some(values)) => Some(values),
        (Some(left_values), Some(right_values)) => Some(
            crate::ai_serving::intersect_api_format_allowed_lists(&left_values, &right_values),
        ),
    }
}

impl GatewayDataState {
    pub(crate) async fn delete_oauth_provider_config_if_unlinked(
        &self,
        provider_type: &str,
    ) -> Result<bool, DataLayerError> {
        let has_links_snapshot = self.has_oauth_links_for_provider(provider_type).await?;
        match self.pg().map(aether_db::PostgresBackend::oauth_providers) {
            Some(repository) => {
                repository
                    .delete_oauth_provider_config_if_unlinked(provider_type, has_links_snapshot)
                    .await
            }
            None => Ok(false),
        }
    }
}

impl GatewayDataState {
    pub(crate) async fn delete_user_api_key_if_unlocked(
        &self,
        user_id: &str,
        api_key_id: &str,
    ) -> Result<bool, DataLayerError> {
        let deleted = match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => {
                repository
                    .delete_user_api_key_if_unlocked(user_id, api_key_id)
                    .await
            }
            None => Ok(false),
        }?;
        if deleted {
            self.delete_admission_policy(&aether_db::repository::admission::AdmissionPolicyScope {
                kind: aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                subject_id: api_key_id.to_string(),
            })
            .await?;
        }
        Ok(deleted)
    }
}

impl GatewayDataState {
    pub(crate) async fn regenerate_management_token_secret_for_user(
        &self,
        mutation: &RegenerateManagementTokenSecret,
        user_id: &str,
    ) -> Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError> {
        match self.pg().map(aether_db::PostgresBackend::management_tokens) {
            Some(repository) => match repository
                .regenerate_management_token_secret_for_user(mutation, user_id)
                .await
            {
                Ok(Some(token)) => Ok(LocalMutationOutcome::Applied(token)),
                Ok(None) => Ok(LocalMutationOutcome::NotFound),
                Err(DataLayerError::InvalidInput(detail)) => {
                    Ok(LocalMutationOutcome::Invalid(detail))
                }
                Err(err) => Err(err),
            },
            None => Ok(LocalMutationOutcome::Unavailable),
        }
    }
}

impl GatewayDataState {
    pub(crate) async fn register_local_auth_user_with_wallet_outcome(
        &self,
        email: Option<String>,
        email_verified: bool,
        username: String,
        password_hash: String,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<(StoredUserAuthRecord, StoredWalletSnapshot, bool)>, DataLayerError> {
        let Some(user) = self
            .create_local_auth_user(email, email_verified, username, password_hash)
            .await?
        else {
            return Ok(None);
        };

        let initialized = match self
            .initialize_auth_user_wallet_with_outcome(&user.id, initial_gift_usd, unlimited)
            .await
        {
            Ok(Some(initialized)) => initialized,
            Ok(None) => {
                let _ = self
                    .rollback_provisional_auth_user_with_wallet(&user.id, None)
                    .await;
                return Ok(None);
            }
            Err(err) => {
                let _ = self
                    .rollback_provisional_auth_user_with_wallet(&user.id, None)
                    .await;
                return Err(err);
            }
        };

        // A local account may only be paired with a user-owned wallet. Keep
        // this contract check at the data boundary: custom or legacy
        // repositories must not be able to hand a caller an API-key wallet (or
        // another user's wallet) as its new account balance.
        let wallet_is_user_owned = auth_user_wallet_matches(&initialized.wallet, &user.id);
        if !wallet_is_user_owned {
            let owned_wallet_id = initialized.created.then(|| initialized.wallet.id.clone());
            let _ = self
                .rollback_provisional_auth_user_with_wallet(&user.id, owned_wallet_id.as_deref())
                .await;
            return Err(DataLayerError::UnexpectedValue(
                "local user wallet owner does not match the provisioned user".to_string(),
            ));
        }
        Ok(Some((user, initialized.wallet, initialized.created)))
    }
}

impl GatewayDataState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn resolve_enabled_oauth_linked_user(
        &self,
        provider_type: &str,
        provider_user_id: &str,
        provider_username: Option<&str>,
        provider_email: Option<&str>,
        extra_data: Option<serde_json::Value>,
        verified_email: Option<&str>,
        touched_at: chrono::DateTime<chrono::Utc>,
        provider_enabled_snapshot: bool,
    ) -> Result<ResolveOAuthLinkedUserOutcome, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::users) else {
            return Ok(ResolveOAuthLinkedUserOutcome::ProviderUnavailable);
        };
        let _ = provider_enabled_snapshot;
        repository
            .resolve_enabled_oauth_linked_user(
                provider_type,
                provider_user_id,
                provider_username,
                provider_email,
                extra_data,
                verified_email,
                touched_at,
            )
            .await
    }
}

impl GatewayDataState {
    pub(crate) async fn update_management_token_for_user(
        &self,
        record: &UpdateManagementTokenRecord,
        user_id: &str,
    ) -> Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError> {
        let Some(pg) = self.pg() else {
            return Ok(LocalMutationOutcome::Unavailable);
        };
        Self::map_opt_mutation(
            pg.management_tokens()
                .update_management_token_for_user(record, user_id)
                .await,
        )
    }
}

impl GatewayDataState {
    pub(crate) async fn update_user_api_key_basic_if_unlocked(
        &self,
        record: aether_db::repository::auth::UpdateUserApiKeyBasicRecord,
        daily: Option<Option<f64>>,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let mut document = self
            .scoped_admission_document(
                aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                &record.api_key_id,
            )
            .await?;
        if record.rate_limit_present {
            document =
                document.with_requests_per_minute(record.rate_limit.map(|v| v.max(0) as u32));
        }
        if record.concurrent_limit_present {
            document =
                document.with_concurrent_requests(record.concurrent_limit.map(|v| v.max(0) as u32));
        }
        if let Some(daily) = daily {
            document = document.with_daily_usage_limit_usd(daily);
        }
        document.validate()?;
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::auth_api_keys) else {
            return Ok(None);
        };
        let id = record.api_key_id.clone();
        let updated = if self.backends.is_some() {
            repository
                .update_user_api_key_with_admission_if_unlocked(record, &document)
                .await?
        } else {
            let updated = repository
                .update_user_api_key_basic_if_unlocked(record)
                .await?;
            if updated.is_some() {
                self.store_scoped_admission_document(
                    aether_db::repository::admission::AdmissionScopeKind::ApiKey,
                    &id,
                    &document,
                )
                .await?;
            }
            updated
        };
        self.enrich_optional_api_key_export_record(updated).await
    }
}

macro_rules! auth_api_key_reader_delegate {
    ($(
        $vis:vis $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty
            => $method:ident($($call:expr),*) else $default:expr;
    )*) => {
        impl GatewayDataState {
            $(
                $vis async fn $name(&self, $($arg: $ty),*) -> Result<$ret, DataLayerError> {
                    match &self.auth_api_key_reader {
                        Some(repository) => repository.$method($($call),*).await,
                        None => $default,
                    }
                }
            )*
        }
    };
}

macro_rules! auth_api_key_enriched_reader_delegate {
    ($(
        $name:ident($($arg:ident: $ty:ty),* $(,)?) => $method:ident($($call:expr),*);
    )*) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $name(
                    &self,
                    $($arg: $ty),*
                ) -> Result<Vec<GatewayAuthApiKeyExportRecord>, DataLayerError> {
                    let records = match &self.auth_api_key_reader {
                        Some(repository) => repository.$method($($call),*).await?,
                        None => Vec::new(),
                    };
                    self.enrich_api_key_export_records(records).await
                }
            )*
        }
    };
}

macro_rules! auth_api_key_enriched_pg_delegate {
    ($(
        $name:ident($($arg:ident: $ty:ty),* $(,)?) => $method:ident($($call:expr),*);
    )*) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $name(
                    &self,
                    $($arg: $ty),*
                ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
                    let record = match self.pg() {
                        Some(pg) => pg.auth_api_keys().$method($($call),*).await?,
                        None => None,
                    };
                    self.enrich_optional_api_key_export_record(record).await
                }
            )*
        }
    };
}

auth_api_key_reader_delegate! {
    pub(in crate::data) find_auth_api_key_snapshot(key: AuthApiKeyLookupKey<'_>) -> Option<StoredAuthApiKeySnapshot> => find_api_key_snapshot(key) else Ok(None);
    pub(crate) list_auth_api_key_snapshots_by_ids(api_key_ids: &[String]) -> Vec<StoredAuthApiKeySnapshot> => list_api_key_snapshots_by_ids(api_key_ids) else Ok(Vec::new());
    pub(crate) count_auth_api_key_export_standalone_records(is_active: Option<bool>) -> u64 => count_export_standalone_api_keys(is_active) else Ok(0);
    pub(crate) summarize_auth_api_key_export_records_by_user_ids(user_ids: &[String], now_unix_secs: u64) -> aether_db::repository::auth::AuthApiKeyExportSummary => summarize_export_api_keys_by_user_ids(user_ids, now_unix_secs) else Ok(aether_db::repository::auth::AuthApiKeyExportSummary::default());
    pub(crate) summarize_auth_api_key_export_non_standalone_records(now_unix_secs: u64) -> aether_db::repository::auth::AuthApiKeyExportSummary => summarize_export_non_standalone_api_keys(now_unix_secs) else Ok(aether_db::repository::auth::AuthApiKeyExportSummary::default());
    pub(crate) summarize_auth_api_key_export_standalone_records(now_unix_secs: u64) -> aether_db::repository::auth::AuthApiKeyExportSummary => summarize_export_standalone_api_keys(now_unix_secs) else Ok(aether_db::repository::auth::AuthApiKeyExportSummary::default());
}

auth_api_key_enriched_reader_delegate! {
    list_auth_api_key_export_records_by_user_ids(user_ids: &[String]) => list_export_api_keys_by_user_ids(user_ids);
    list_auth_api_key_export_records_by_ids(api_key_ids: &[String]) => list_export_api_keys_by_ids(api_key_ids);
    list_auth_api_key_export_records_by_name_search(name_search: &str) => list_export_api_keys_by_name_search(name_search);
    list_auth_api_key_export_standalone_records_page(query: &aether_db::repository::auth::StandaloneApiKeyExportListQuery) => list_export_standalone_api_keys_page(query);
    list_auth_api_key_export_standalone_records() => list_export_standalone_api_keys();
}

auth_api_key_enriched_pg_delegate! {
    set_user_api_key_active(user_id: &str, api_key_id: &str, is_active: bool) => set_user_api_key_active(user_id, api_key_id, is_active);
    set_standalone_api_key_active(api_key_id: &str, is_active: bool) => set_standalone_api_key_active(api_key_id, is_active);
    set_user_api_key_allowed_providers(user_id: &str, api_key_id: &str, allowed_providers: Option<Vec<String>>) => set_user_api_key_allowed_providers(user_id, api_key_id, allowed_providers);
    set_user_api_key_force_capabilities(user_id: &str, api_key_id: &str, force_capabilities: Option<serde_json::Value>) => set_user_api_key_force_capabilities(user_id, api_key_id, force_capabilities);
    set_user_api_key_feature_settings(user_id: &str, api_key_id: &str, feature_settings: Option<serde_json::Value>) => set_user_api_key_feature_settings(user_id, api_key_id, feature_settings);
    set_api_key_usage_totals(api_key_id: &str, total_requests: u64, total_tokens: u64, total_cost_usd: f64) => set_api_key_usage_totals(api_key_id, total_requests, total_tokens, total_cost_usd);
    set_standalone_api_key_feature_settings(api_key_id: &str, feature_settings: Option<serde_json::Value>) => set_standalone_api_key_feature_settings(api_key_id, feature_settings);
}

impl GatewayDataState {
    pub(crate) async fn find_auth_api_key_export_standalone_record_by_id(
        &self,
        api_key_id: &str,
    ) -> Result<Option<GatewayAuthApiKeyExportRecord>, DataLayerError> {
        let record = match &self.auth_api_key_reader {
            Some(repository) => {
                repository
                    .find_export_standalone_api_key_by_id(api_key_id)
                    .await?
            }
            None => None,
        };
        self.enrich_optional_api_key_export_record(record).await
    }
}

pg_delegate! {
    delete_wallet_if_unreferenced(wallet_id: &str, owner: aether_db::repository::wallet::WalletLookupKey<'_>) -> bool => wallets.delete_wallet_if_unreferenced(wallet_id, owner) else Ok(false);
    delete_wallet_if_snapshot_matches_and_unreferenced(expected: &StoredWalletSnapshot, owner: aether_db::repository::wallet::WalletLookupKey<'_>) -> bool => wallets.delete_wallet_if_snapshot_matches_and_unreferenced(expected, owner) else Ok(false);
    restore_wallet_if_snapshot_matches(before: &StoredWalletSnapshot, after: &StoredWalletSnapshot, owner: aether_db::repository::wallet::WalletLookupKey<'_>) -> bool => wallets.restore_wallet_if_snapshot_matches(before, after, owner) else Ok(false);
}

impl GatewayDataState {
    pub(crate) async fn rollback_provisional_auth_user_with_wallet(
        &self,
        user_id: &str,
        wallet_id: Option<&str>,
    ) -> Result<bool, DataLayerError> {
        if user_id.trim().is_empty() {
            return Ok(false);
        }
        if wallet_id.is_some_and(|wallet_id| wallet_id.trim().is_empty()) {
            return Err(DataLayerError::InvalidInput(
                "wallet compensation wallet id cannot be empty".to_string(),
            ));
        }

        let database_backend_has_atomic_guard = self.backends.is_some();
        let wallet_removed = if let Some(wallet_id) = wallet_id {
            let removed = self
                .delete_provisional_auth_user_wallet(wallet_id, user_id)
                .await?;
            if !removed {
                // The caller supplied an ownership token for a specific
                // wallet. If that row still exists, an owner-only lookup is
                // not enough to justify deleting the user: the row may be
                // funded, attached to another owner, or simply ineligible
                // for provisional cleanup.
                let exact_wallet_exists = match self.pg().map(aether_db::PostgresBackend::wallets) {
                    Some(repository) => repository
                        .find(aether_db::repository::wallet::WalletLookupKey::WalletId(
                            wallet_id,
                        ))
                        .await?
                        .is_some(),
                    None => self.pg().is_some(),
                };
                if exact_wallet_exists {
                    return Err(DataLayerError::UnexpectedValue(format!(
                        "refusing to delete provisional auth user {user_id}: supplied wallet still exists"
                    )));
                }
                let wallet_exists = self.wallet_exists_for_user_or_api_key(user_id).await?;
                if wallet_exists {
                    return Err(DataLayerError::UnexpectedValue(format!(
                        "refusing to delete provisional auth user {user_id}: wallet is not eligible for rollback"
                    )));
                }
            }
            // Removing the supplied wallet does not prove that it was the
            // user's only financial reference. Check again before falling
            // through to the user deletion path when no SQL atomic guard is
            // available (notably in-memory/test repositories).
            if removed && !database_backend_has_atomic_guard {
                if self.wallet_exists_for_user_or_api_key(user_id).await? {
                    return Err(DataLayerError::UnexpectedValue(format!(
                        "refusing to delete provisional auth user {user_id}: another wallet reference exists"
                    )));
                }
            }
            removed
        } else if database_backend_has_atomic_guard {
            // The SQL user repository performs the wallet-absence check in the
            // same transaction as deletion.  A separate read here would
            // reintroduce the provisioning TOCTOU race.
            false
        } else {
            let wallet_exists = self.wallet_exists_for_user_or_api_key(user_id).await?;
            if wallet_exists {
                return Err(DataLayerError::UnexpectedValue(format!(
                    "refusing to delete provisional auth user {user_id}: wallet ownership is unknown"
                )));
            }
            false
        };
        let _ = wallet_removed;
        if database_backend_has_atomic_guard {
            self.delete_local_auth_user_if_wallet_absent(user_id).await
        } else {
            self.delete_local_auth_user(user_id).await
        }
    }
}

fn auth_user_wallet_matches(wallet: &StoredWalletSnapshot, user_id: &str) -> bool {
    wallet.user_id.as_deref() == Some(user_id) && wallet.api_key_id.is_none()
}

impl GatewayDataState {
    async fn wallet_exists_for_user_or_api_key(
        &self,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        let Some(repository) = self.pg().map(aether_db::PostgresBackend::wallets) else {
            // A writer without a reader cannot prove wallet absence. Preserve
            // the existing conservative behavior used by rollback callers.
            return Ok(self.pg().is_some());
        };

        if repository
            .find(aether_db::repository::wallet::WalletLookupKey::UserId(
                user_id,
            ))
            .await?
            .is_some()
        {
            return Ok(true);
        }

        if self.has_auth_api_key_reader() {
            let user_ids = vec![user_id.to_string()];
            let api_key_ids = self
                .list_auth_api_key_export_records_by_user_ids(&user_ids)
                .await?
                .into_iter()
                .map(|record| record.api_key_id.clone())
                .collect::<Vec<_>>();
            if api_key_ids.is_empty() {
                return Ok(false);
            }
            return Ok(!repository
                .list_wallets_by_api_key_ids(&api_key_ids)
                .await?
                .is_empty());
        }

        // Without an auth-key reader, inspect the wallet owner type directly.
        // A single-row page is enough to establish that an API-key wallet
        // exists while avoiding an unbounded read during error compensation.
        let page = repository
            .list_admin_wallets(&aether_db::repository::wallet::AdminWalletListQuery {
                user_id: None,
                status: None,
                owner_type: Some("api_key".to_string()),
                limit: 1,
                offset: 0,
            })
            .await?;
        Ok(page.total > 0)
    }
}

pg_delegate! {
    find_active_user_auth_by_email_ci(email: &str) -> Option<StoredUserAuthRecord> => users.find_active_user_auth_by_email_ci(email) else Ok(None);
    find_user_auth_by_username(username: &str) -> Option<StoredUserAuthRecord> => users.find_user_auth_by_username(username) else Ok(None);
    find_user_auth_by_id(user_id: &str) -> Option<StoredUserAuthRecord> => users.find_user_auth_by_id(user_id) else Ok(None);
    find_user_auth_by_identifier(identifier: &str) -> Option<StoredUserAuthRecord> => users.find_user_auth_by_identifier(identifier) else Ok(None);
    list_user_group_members(group_id: &str) -> Vec<aether_db::repository::users::StoredUserGroupMember> => users.list_user_group_members(group_id) else Ok(Vec::new());
    replace_user_group_members(group_id: &str, user_ids: &[String]) -> Vec<aether_db::repository::users::StoredUserGroupMember> => users.replace_user_group_members(group_id, user_ids) else Ok(Vec::new());
    list_user_group_memberships_by_user_ids(user_ids: &[String]) -> Vec<aether_db::repository::users::StoredUserGroupMembership> => users.list_user_group_memberships_by_user_ids(user_ids) else Ok(Vec::new());
    add_user_to_group(group_id: &str, user_id: &str) -> bool => users.add_user_to_group(group_id, user_id) else Ok(false);
    list_user_oauth_links(user_id: &str) -> Vec<StoredUserOAuthLinkSummary> => users.list_user_oauth_links(user_id) else Ok(Vec::new());
    create_oauth_auth_user(email: Option<String>, email_verified: bool, username: String, created_at: chrono::DateTime<chrono::Utc>) -> Option<StoredUserAuthRecord> => users.create_oauth_auth_user(email, email_verified, username, created_at) else Ok(None);
    read_user_preferences(user_id: &str) -> Option<StoredUserPreferenceRecord> => users.read_user_preferences(user_id) else Ok(None);
    write_user_preferences(preferences: &StoredUserPreferenceRecord) -> Option<StoredUserPreferenceRecord> => users.write_user_preferences(preferences) else Ok(None);
    find_user_session(user_id: &str, session_id: &str) -> Option<StoredUserSessionRecord> => users.find_user_session(user_id, session_id) else Ok(None);
    list_user_sessions(user_id: &str) -> Vec<StoredUserSessionRecord> => users.list_user_sessions(user_id) else Ok(Vec::new());
    create_user_session(session: &StoredUserSessionRecord) -> Option<StoredUserSessionRecord> => users.create_user_session(session) else Ok(None);
    update_user_model_capability_settings(user_id: &str, settings: Option<serde_json::Value>) -> Option<serde_json::Value> => users.update_user_model_capability_settings(user_id, settings) else Ok(None);
    update_user_feature_settings(user_id: &str, settings: Option<serde_json::Value>) -> Option<serde_json::Value> => users.update_user_feature_settings(user_id, settings) else Ok(None);
    update_local_auth_user_profile(user_id: &str, email_present: bool, email: Option<String>, email_verified: Option<bool>, username: Option<String>) -> Option<StoredUserAuthRecord> => users.update_local_auth_user_profile(user_id, email_present, email, email_verified, username) else Ok(None);
    #[allow(dead_code)]
    create_local_auth_user(email: Option<String>, email_verified: bool, username: String, password_hash: String) -> Option<StoredUserAuthRecord> => users.create_local_auth_user(email, email_verified, username, password_hash) else Ok(None);
    touch_auth_user_last_login(user_id: &str, logged_in_at: chrono::DateTime<chrono::Utc>) -> bool => users.touch_auth_user_last_login(user_id, logged_in_at) else Ok(false);
    #[allow(dead_code)]
    initialize_auth_user_wallet(user_id: &str, initial_balance_usd: f64, unlimited: bool) -> Option<StoredWalletSnapshot> => wallets.initialize_auth_user_wallet(user_id, initial_balance_usd, unlimited) else Ok(None);
    initialize_auth_api_key_wallet(api_key_id: &str, initial_balance_usd: f64, unlimited: bool) -> Option<StoredWalletSnapshot> => wallets.initialize_auth_api_key_wallet(api_key_id, initial_balance_usd, unlimited) else Ok(None);
    update_auth_user_wallet_limit_mode(user_id: &str, limit_mode: &str) -> Option<StoredWalletSnapshot> => wallets.update_auth_user_wallet_limit_mode(user_id, limit_mode) else Ok(None);
    update_auth_api_key_wallet_limit_mode(api_key_id: &str, limit_mode: &str) -> Option<StoredWalletSnapshot> => wallets.update_auth_api_key_wallet_limit_mode(api_key_id, limit_mode) else Ok(None);
    #[allow(clippy::too_many_arguments)]
    update_auth_user_wallet_snapshot(user_id: &str, balance: f64, limit_mode: &str, currency: &str, status: &str, total_consumed: f64, updated_at_unix_secs: Option<u64>) -> Option<StoredWalletSnapshot> => wallets.update_auth_user_wallet_snapshot(user_id, balance, limit_mode, currency, status, total_consumed, updated_at_unix_secs) else Ok(None);
    #[allow(clippy::too_many_arguments)]
    update_auth_api_key_wallet_snapshot(api_key_id: &str, balance: f64, limit_mode: &str, currency: &str, status: &str, total_consumed: f64, updated_at_unix_secs: Option<u64>) -> Option<StoredWalletSnapshot> => wallets.update_auth_api_key_wallet_snapshot(api_key_id, balance, limit_mode, currency, status, total_consumed, updated_at_unix_secs) else Ok(None);
    count_active_admin_users() -> u64 => users.count_active_admin_users() else Ok(0);
    touch_user_session(user_id: &str, session_id: &str, touched_at: chrono::DateTime<chrono::Utc>, ip_address: Option<&str>, user_agent: Option<&str>) -> bool => users.touch_user_session(user_id, session_id, touched_at, ip_address, user_agent) else Ok(false);
    update_user_session_device_label(user_id: &str, session_id: &str, device_label: &str, updated_at: chrono::DateTime<chrono::Utc>) -> bool => users.update_user_session_device_label(user_id, session_id, device_label, updated_at) else Ok(false);
    #[allow(clippy::too_many_arguments)]
    rotate_user_session_refresh_token(user_id: &str, session_id: &str, previous_refresh_token_hash: &str, next_refresh_token_hash: &str, rotated_at: chrono::DateTime<chrono::Utc>, expires_at: chrono::DateTime<chrono::Utc>, ip_address: Option<&str>, user_agent: Option<&str>) -> bool => users.rotate_user_session_refresh_token(user_id, session_id, previous_refresh_token_hash, next_refresh_token_hash, rotated_at, expires_at, ip_address, user_agent) else Ok(false);
    revoke_user_session(user_id: &str, session_id: &str, revoked_at: chrono::DateTime<chrono::Utc>, reason: &str) -> bool => users.revoke_user_session(user_id, session_id, revoked_at, reason) else Ok(false);
    revoke_all_user_sessions(user_id: &str, revoked_at: chrono::DateTime<chrono::Utc>, reason: &str) -> u64 => users.revoke_all_user_sessions(user_id, revoked_at, reason) else Ok(0);
    list_oauth_provider_configs() -> Vec<StoredOAuthProviderConfig> => oauth_providers.list_oauth_provider_configs() else Ok(Vec::new());
    get_oauth_provider_config(provider_type: &str) -> Option<StoredOAuthProviderConfig> => oauth_providers.get_oauth_provider_config(provider_type) else Ok(None);
    count_locked_users_if_oauth_provider_disabled(provider_type: &str) -> usize => oauth_providers.count_locked_users_if_provider_disabled(provider_type, false) else Ok(0);
    list_management_tokens(query: &ManagementTokenListQuery) -> StoredManagementTokenListPage => management_tokens.list_management_tokens(query) else Ok(StoredManagementTokenListPage { items: Vec::new(), total: 0, });
    get_management_token_with_user(token_id: &str) -> Option<StoredManagementTokenWithUser> => management_tokens.get_management_token_with_user(token_id) else Ok(None);
    get_management_token_with_user_by_hash(token_hash: &str) -> Option<StoredManagementTokenWithUser> => management_tokens.get_management_token_with_user_by_hash(token_hash) else Ok(None);
    delete_management_token(token_id: &str) -> bool => management_tokens.delete_management_token(token_id) else Ok(false);
    set_management_token_active(token_id: &str, is_active: bool) -> Option<StoredManagementToken> => management_tokens.set_management_token_active(token_id, is_active) else Ok(None);
    set_user_api_key_locked(user_id: &str, api_key_id: &str, is_locked: bool) -> bool => auth_api_keys.set_user_api_key_locked(user_id, api_key_id, is_locked) else Ok(false);
    #[allow(clippy::too_many_arguments)]
    bind_user_oauth_link(user_id: &str, provider_type: &str, provider_user_id: &str, provider_username: Option<&str>, provider_email: Option<&str>, extra_data: Option<serde_json::Value>, linked_at: chrono::DateTime<chrono::Utc>, provider_enabled_snapshot: bool, session_expectation: Option<&BindUserOAuthLinkSessionExpectation>) -> BindUserOAuthLinkOutcome => users.bind_user_oauth_link_if_provider_enabled(user_id, provider_type, provider_user_id, provider_username, provider_email, extra_data, linked_at, provider_enabled_snapshot, session_expectation) else Ok(BindUserOAuthLinkOutcome::UserNotFound);
    change_local_auth_password_and_revoke_sessions(user_id: &str, current_session_id: &str, expected_password_hash: Option<&str>, next_password_hash: String, changed_at: chrono::DateTime<chrono::Utc>) -> bool => users.change_local_auth_password_and_revoke_sessions(user_id, current_session_id, expected_password_hash, next_password_hash, changed_at) else Ok(false);
    compare_and_swap_api_key_ciphertext(mutation: &aether_db::repository::auth::CompareAndSwapAuthApiKeyCiphertext) -> bool => auth_api_keys.compare_and_swap_api_key_ciphertext(mutation) else Ok(false);
    compare_and_swap_oauth_provider_client_secret(provider_type: &str, expected: &str, replacement: &str) -> bool => oauth_providers.compare_and_swap_oauth_provider_client_secret(provider_type, expected, replacement) else Ok(false);
    create_user_session_if_password_matches(session: &StoredUserSessionRecord, expected_password_hash: &str) -> Option<StoredUserSessionRecord> => users.create_user_session_if_password_matches(session, expected_password_hash) else Ok(None);
    delete_management_token_for_user(token_id: &str, user_id: &str) -> bool => management_tokens.delete_management_token_for_user(token_id, user_id) else Ok(false);
    has_oauth_links_for_provider(provider_type: &str) -> bool => users.has_oauth_links_for_provider(provider_type) else Ok(false);
    reset_local_auth_user_password_and_revoke_sessions(user_id: &str, password_hash: String, changed_at: chrono::DateTime<chrono::Utc>) -> bool => users.reset_local_auth_user_password_and_revoke_sessions(user_id, password_hash, changed_at) else Ok(false);
    restore_api_key_if_matches(expected: &StoredAuthApiKeyExportRecord, restored: &StoredAuthApiKeyExportRecord) -> bool => auth_api_keys.restore_api_key_if_matches(expected, restored) else Ok(false);
    restore_local_auth_user_password_hash_if_matches(user_id: &str, expected_password_hash: Option<&str>, password_hash: Option<String>, updated_at: chrono::DateTime<chrono::Utc>) -> bool => users.restore_local_auth_user_password_hash_if_matches(user_id, expected_password_hash, password_hash, updated_at) else Ok(false);
    #[allow(clippy::too_many_arguments)]
    restore_local_auth_user_state_if_matches(expected_auth: &aether_db::repository::users::StoredUserAuthRecord, restored_auth: &aether_db::repository::users::StoredUserAuthRecord, expected_export: &aether_db::repository::users::StoredUserExportRow, restored_export: &aether_db::repository::users::StoredUserExportRow, expected_model_capability_settings: Option<&serde_json::Value>, restored_model_capability_settings: Option<serde_json::Value>, expected_feature_settings: Option<&serde_json::Value>, restored_feature_settings: Option<serde_json::Value>) -> bool => users.restore_local_auth_user_state_if_matches(expected_auth, restored_auth, expected_export, restored_export, expected_model_capability_settings, restored_model_capability_settings, expected_feature_settings, restored_feature_settings) else Ok(false);
    restore_user_group_if_matches(expected: &aether_db::repository::users::StoredUserGroup, restored: &aether_db::repository::users::StoredUserGroup) -> bool => users.restore_user_group_if_matches(expected, restored) else Ok(false);
    restore_user_groups_if_matches(user_id: &str, expected_group_ids: &[String], restored_group_ids: &[String]) -> bool => users.restore_user_groups_if_matches(user_id, expected_group_ids, restored_group_ids) else Ok(false);
    set_management_token_active_for_user(token_id: &str, user_id: &str, is_active: bool) -> Option<StoredManagementToken> => management_tokens.set_management_token_active_for_user(token_id, user_id, is_active) else Ok(None);
    set_user_api_key_active_if_unlocked(user_id: &str, api_key_id: &str, is_active: bool) -> Option<StoredAuthApiKeyExportRecord> => auth_api_keys.set_user_api_key_active_if_unlocked(user_id, api_key_id, is_active) else Ok(None);
    set_user_api_key_allowed_providers_if_unlocked(user_id: &str, api_key_id: &str, allowed_providers: Option<Vec<String>>) -> Option<StoredAuthApiKeyExportRecord> => auth_api_keys.set_user_api_key_allowed_providers_if_unlocked(user_id, api_key_id, allowed_providers) else Ok(None);
    set_user_api_key_force_capabilities_if_unlocked(user_id: &str, api_key_id: &str, force_capabilities: Option<serde_json::Value>) -> Option<StoredAuthApiKeyExportRecord> => auth_api_keys.set_user_api_key_force_capabilities_if_unlocked(user_id, api_key_id, force_capabilities) else Ok(None);
    upgrade_oauth_email_verification_if_matches(user_id: &str, verified_email: &str, verified_at: chrono::DateTime<chrono::Utc>) -> bool => users.upgrade_oauth_email_verification_if_matches(user_id, verified_email, verified_at) else Ok(false);
    initialize_auth_user_wallet_with_outcome(user_id: &str, initial_gift_usd: f64, unlimited: bool) -> Option<InitializeAuthWalletOutcome> => wallets.initialize_auth_user_wallet_with_outcome(user_id, initial_gift_usd, unlimited) else Ok(None);
    initialize_auth_api_key_wallet_with_outcome(api_key_id: &str, initial_gift_usd: f64, unlimited: bool) -> Option<InitializeAuthWalletOutcome> => wallets.initialize_auth_api_key_wallet_with_outcome(api_key_id, initial_gift_usd, unlimited) else Ok(None);
    delete_provisional_auth_user_wallet(wallet_id: &str, user_id: &str) -> bool => wallets.delete_provisional_auth_user_wallet(wallet_id, user_id) else Ok(false);
    delete_local_auth_user_if_wallet_absent(user_id: &str) -> bool => users.delete_local_auth_user_if_wallet_absent(user_id) else Ok(false);
}
