use super::{AppState, GatewayError};

impl AppState {
    pub(crate) async fn upsert_oauth_provider_config(
        &self,
        record: &aether_db::repository::oauth_providers::UpsertOAuthProviderConfigRecord,
    ) -> Result<
        Option<aether_db::repository::oauth_providers::StoredOAuthProviderConfig>,
        GatewayError,
    > {
        let _mutation_guard = crate::oauth::lock_identity_oauth_mutation().await;
        let locked_users_snapshot = if record.is_enabled {
            0
        } else {
            self.count_locked_users_if_oauth_provider_disabled(&record.provider_type)
                .await?
        };
        match self
            .data
            .upsert_oauth_provider_config(record, false, locked_users_snapshot)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?
        {
            Some(
                aether_db::repository::oauth_providers::UpsertOAuthProviderConfigOutcome::Upserted(
                    provider,
                ),
            ) => Ok(Some(provider)),
            Some(
                aether_db::repository::oauth_providers::UpsertOAuthProviderConfigOutcome::DisableRequiresConfirmation {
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
        record: &aether_db::repository::oauth_providers::UpsertOAuthProviderConfigRecord,
        force_disable: bool,
    ) -> Result<
        Option<aether_db::repository::oauth_providers::UpsertOAuthProviderConfigOutcome>,
        GatewayError,
    > {
        let _mutation_guard = crate::oauth::lock_identity_oauth_mutation().await;
        let locked_users_snapshot = if record.is_enabled || force_disable {
            0
        } else {
            self.count_locked_users_if_oauth_provider_disabled(&record.provider_type)
                .await?
        };
        self.data
            .upsert_oauth_provider_config(record, force_disable, locked_users_snapshot)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
