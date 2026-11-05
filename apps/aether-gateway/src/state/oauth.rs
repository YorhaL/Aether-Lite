use super::{AppState, GatewayError};

impl AppState {
    pub(crate) async fn list_enabled_oauth_module_providers(
        &self,
    ) -> Result<
        Vec<aether_data::repository::auth_modules::StoredOAuthProviderModuleConfig>,
        GatewayError,
    > {
        self.data
            .list_enabled_oauth_module_providers()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn get_ldap_module_config(
        &self,
    ) -> Result<Option<aether_data::repository::auth_modules::StoredLdapModuleConfig>, GatewayError>
    {
        self.data
            .get_ldap_module_config()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn compare_and_swap_ldap_module_config(
        &self,
        expected: Option<&aether_data::repository::auth_modules::StoredLdapModuleConfig>,
        replacement: &aether_data::repository::auth_modules::StoredLdapModuleConfig,
        bind_password_update: &aether_data::repository::auth_modules::LdapBindPasswordUpdate,
    ) -> Result<
        Option<aether_data::repository::auth_modules::CompareAndSwapLdapConfigResult>,
        GatewayError,
    > {
        self.data
            .compare_and_swap_ldap_module_config(expected, replacement, bind_password_update)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn delete_ldap_module_config_if_matches(
        &self,
        expected: &aether_data::repository::auth_modules::StoredLdapModuleConfig,
    ) -> Result<bool, GatewayError> {
        self.data
            .delete_ldap_module_config_if_matches(expected)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn compare_and_swap_ldap_bind_password(
        &self,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, GatewayError> {
        self.data
            .compare_and_swap_ldap_bind_password(expected, replacement)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn count_active_local_admin_users_with_valid_password(
        &self,
    ) -> Result<u64, GatewayError> {
        self.data
            .count_active_local_admin_users_with_valid_password()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn list_oauth_provider_configs(
        &self,
    ) -> Result<
        Vec<aether_data::repository::oauth_providers::StoredOAuthProviderConfig>,
        GatewayError,
    > {
        self.data
            .list_oauth_provider_configs()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn has_oauth_links_for_provider(
        &self,
        provider_type: &str,
    ) -> Result<bool, GatewayError> {
        self.data
            .has_oauth_links_for_provider(provider_type)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> Result<
        Option<aether_data::repository::oauth_providers::StoredOAuthProviderConfig>,
        GatewayError,
    > {
        self.data
            .get_oauth_provider_config(provider_type)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn compare_and_swap_oauth_provider_client_secret(
        &self,
        provider_type: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, GatewayError> {
        self.data
            .compare_and_swap_oauth_provider_client_secret(provider_type, expected, replacement)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn count_locked_users_if_oauth_provider_disabled(
        &self,
        provider_type: &str,
        ldap_exclusive: bool,
    ) -> Result<usize, GatewayError> {
        self.data
            .count_locked_users_if_oauth_provider_disabled(provider_type, ldap_exclusive)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn upsert_oauth_provider_config(
        &self,
        record: &aether_data::repository::oauth_providers::UpsertOAuthProviderConfigRecord,
    ) -> Result<
        Option<aether_data::repository::oauth_providers::StoredOAuthProviderConfig>,
        GatewayError,
    > {
        let _mutation_guard = crate::oauth::lock_identity_oauth_mutation().await;
        let ldap_exclusive = self.get_ldap_module_config().await?.is_some_and(|config| {
            config.is_enabled
                && config.is_exclusive
                && config
                    .bind_password_encrypted
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|value| !value.is_empty())
        });
        let locked_users_snapshot = if record.is_enabled {
            0
        } else {
            self.count_locked_users_if_oauth_provider_disabled(
                &record.provider_type,
                ldap_exclusive,
            )
            .await?
        };
        match self
            .data
            .upsert_oauth_provider_config(record, ldap_exclusive, false, locked_users_snapshot)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?
        {
            Some(
                aether_data::repository::oauth_providers::UpsertOAuthProviderConfigOutcome::Upserted(
                    provider,
                ),
            ) => Ok(Some(provider)),
            Some(
                aether_data::repository::oauth_providers::UpsertOAuthProviderConfigOutcome::DisableRequiresConfirmation {
                    affected_count,
                },
            ) => Err(GatewayError::Client {
                status: axum::http::StatusCode::CONFLICT,
                message: format!(
                    "禁用 OAuth Provider '{}' 会导致 {affected_count} 个用户无法登录",
                    record.provider_type
                ),
            }),
            None => Ok(None),
        }
    }

    pub(crate) async fn upsert_oauth_provider_config_with_force_disable(
        &self,
        record: &aether_data::repository::oauth_providers::UpsertOAuthProviderConfigRecord,
        force_disable: bool,
    ) -> Result<
        Option<aether_data::repository::oauth_providers::UpsertOAuthProviderConfigOutcome>,
        GatewayError,
    > {
        let _mutation_guard = crate::oauth::lock_identity_oauth_mutation().await;
        let ldap_exclusive = self.get_ldap_module_config().await?.is_some_and(|config| {
            config.is_enabled
                && config.is_exclusive
                && config
                    .bind_password_encrypted
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|value| !value.is_empty())
        });
        let locked_users_snapshot = if record.is_enabled || force_disable {
            0
        } else {
            self.count_locked_users_if_oauth_provider_disabled(
                &record.provider_type,
                ldap_exclusive,
            )
            .await?
        };
        self.data
            .upsert_oauth_provider_config(
                record,
                ldap_exclusive,
                force_disable,
                locked_users_snapshot,
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn delete_oauth_provider_config_if_unlinked(
        &self,
        provider_type: &str,
    ) -> Result<bool, GatewayError> {
        self.data
            .delete_oauth_provider_config_if_unlinked(provider_type)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) fn encryption_key(&self) -> Option<&str> {
        self.data.encryption_key()
    }

    pub(crate) fn has_auth_module_writer(&self) -> bool {
        self.data.has_auth_module_writer()
    }
}
