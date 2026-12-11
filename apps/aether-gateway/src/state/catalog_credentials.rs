use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyCredentialsCasUpdate, StoredProviderCatalogKey,
};

use super::AppState;
use crate::handlers::shared::{
    open_provider_catalog_credential, seal_provider_catalog_credential,
    ProviderCatalogCredentialField, ProviderCatalogCredentialProjection,
};
use crate::GatewayError;

impl AppState {
    pub(super) fn protect_provider_catalog_key_credentials(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Result<StoredProviderCatalogKey, GatewayError> {
        let mut protected = key.clone();
        protected.encrypted_api_key = self
            .project_provider_catalog_key_credential(
                key,
                ProviderCatalogCredentialField::ApiKey,
                key.encrypted_api_key.as_deref(),
            )?
            .map(|projection| projection.protected);
        Ok(protected)
    }

    pub(super) async fn open_provider_catalog_key_credentials_once(
        &self,
        key: &mut StoredProviderCatalogKey,
    ) -> Result<bool, GatewayError> {
        let observed_api_key = key.encrypted_api_key.clone();

        let api_key = self.project_provider_catalog_key_credential(
            key,
            ProviderCatalogCredentialField::ApiKey,
            observed_api_key.as_deref(),
        )?;

        let migration_required = api_key
            .as_ref()
            .is_some_and(|projection| projection.migration_required);
        if !migration_required {
            return Ok(true);
        }
        if !self.has_provider_catalog_data_writer() {
            return Err(provider_catalog_credential_error(
                "stored provider catalog credentials require migration but the catalog writer is unavailable",
            ));
        }

        let protected_api_key = api_key.map(|projection| projection.protected);

        let updated = self
            .data
            .compare_and_swap_provider_catalog_key_credentials(
                &ProviderCatalogKeyCredentialsCasUpdate {
                    key_id: key.id.clone(),
                    expected_provider_id: key.provider_id.clone(),
                    expected_encrypted_api_key: observed_api_key,

                    encrypted_api_key: protected_api_key.clone(),
                },
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if updated {
            key.encrypted_api_key = protected_api_key;
        }
        Ok(updated)
    }

    pub(crate) fn decrypt_provider_catalog_key_api_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Result<Option<String>, GatewayError> {
        self.project_provider_catalog_key_credential(
            key,
            ProviderCatalogCredentialField::ApiKey,
            key.encrypted_api_key.as_deref(),
        )
        .map(|projection| projection.map(|projection| projection.plaintext))
    }

    pub(crate) fn seal_provider_catalog_key_api_key(
        &self,
        provider_id: &str,
        key_id: &str,
        plaintext: &str,
    ) -> Result<String, GatewayError> {
        seal_provider_catalog_credential(
            self,
            provider_id,
            key_id,
            ProviderCatalogCredentialField::ApiKey,
            plaintext,
        )
        .map_err(provider_catalog_credential_error)
    }

    fn project_provider_catalog_key_credential(
        &self,
        key: &StoredProviderCatalogKey,
        field: ProviderCatalogCredentialField,
        stored: Option<&str>,
    ) -> Result<Option<ProviderCatalogCredentialProjection>, GatewayError> {
        let Some(stored) = stored else {
            return Ok(None);
        };
        if stored.is_empty() {
            return Err(provider_catalog_credential_error(
                "stored provider catalog credential is empty",
            ));
        }
        open_provider_catalog_credential(self, &key.provider_id, &key.id, field, stored)
            .map(Some)
            .map_err(provider_catalog_credential_error)
    }
}

fn provider_catalog_credential_error(message: &'static str) -> GatewayError {
    GatewayError::Internal(message.to_string())
}

impl AppState {
    pub(super) async fn open_provider_catalog_keys(
        &self,
        keys: Vec<StoredProviderCatalogKey>,
    ) -> Result<Vec<StoredProviderCatalogKey>, GatewayError> {
        let mut opened = Vec::with_capacity(keys.len());
        for key in keys {
            opened.push(self.open_provider_catalog_key(key).await?);
        }
        Ok(opened)
    }
    pub(super) async fn open_provider_catalog_key(
        &self,
        mut key: StoredProviderCatalogKey,
    ) -> Result<StoredProviderCatalogKey, GatewayError> {
        let provider_id = key.provider_id.clone();
        for _ in 0..8 {
            if self
                .open_provider_catalog_key_credentials_once(&mut key)
                .await?
            {
                return Ok(key);
            }
            key = self
                .data
                .list_provider_catalog_keys_by_ids_strong(std::slice::from_ref(&key.id))
                .await
                .map_err(|err| GatewayError::Internal(err.to_string()))?
                .into_iter()
                .next()
                .ok_or_else(|| {
                    provider_catalog_credential_error(
                        "provider key disappeared during credential migration",
                    )
                })?;
            if key.provider_id != provider_id {
                return Err(provider_catalog_credential_error(
                    "provider key binding changed during credential migration",
                ));
            }
        }
        Err(provider_catalog_credential_error(
            "provider key changed repeatedly during credential migration",
        ))
    }
}
