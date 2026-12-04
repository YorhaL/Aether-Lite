use async_trait::async_trait;

fn redacted_optional_secret<T>(value: &Option<T>) -> Option<&'static str> {
    value.as_ref().map(|_| "[REDACTED]")
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredOAuthProviderModuleConfig {
    pub provider_type: String,
    pub display_name: String,
    pub client_id: String,
    pub client_secret_encrypted: Option<String>,
    pub redirect_uri: String,
}

impl std::fmt::Debug for StoredOAuthProviderModuleConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredOAuthProviderModuleConfig")
            .field("provider_type", &self.provider_type)
            .field("display_name", &self.display_name)
            .field("client_id", &self.client_id)
            .field(
                "client_secret_encrypted",
                &redacted_optional_secret(&self.client_secret_encrypted),
            )
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

impl StoredOAuthProviderModuleConfig {
    pub fn new(
        provider_type: String,
        display_name: String,
        client_id: String,
        client_secret_encrypted: Option<String>,
        redirect_uri: String,
    ) -> Result<Self, crate::DataLayerError> {
        if provider_type.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "oauth_providers.provider_type is empty".to_string(),
            ));
        }
        if display_name.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "oauth_providers.display_name is empty".to_string(),
            ));
        }
        Ok(Self {
            provider_type,
            display_name,
            client_id,
            client_secret_encrypted,
            redirect_uri,
        })
    }
}

#[async_trait]
pub trait AuthModuleReadRepository: Send + Sync {
    async fn list_enabled_oauth_providers(
        &self,
    ) -> Result<Vec<StoredOAuthProviderModuleConfig>, crate::DataLayerError>;
}

#[cfg(test)]
mod tests {
    use super::StoredOAuthProviderModuleConfig;

    #[test]
    fn auth_module_debug_output_redacts_encrypted_secrets() {
        let oauth_secret = "debug-secret-oauth-ciphertext";
        let oauth = StoredOAuthProviderModuleConfig::new(
            "linuxdo".to_string(),
            "Linux.do".to_string(),
            "client-id".to_string(),
            Some(oauth_secret.to_string()),
            "https://example.com/callback".to_string(),
        )
        .expect("OAuth module config should build");

        let rendered = format!("{oauth:?}");
        assert!(!rendered.contains(oauth_secret));
        assert!(rendered.contains("[REDACTED]"));
    }
}
