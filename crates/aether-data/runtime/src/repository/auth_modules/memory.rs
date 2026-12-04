use std::sync::RwLock;

use async_trait::async_trait;

use super::{AuthModuleReadRepository, StoredOAuthProviderModuleConfig};
use crate::DataLayerError;

#[derive(Debug, Default)]
pub struct InMemoryAuthModuleReadRepository {
    oauth_providers: RwLock<Vec<StoredOAuthProviderModuleConfig>>,
}

impl InMemoryAuthModuleReadRepository {
    pub fn seed<I>(oauth_providers: I) -> Self
    where
        I: IntoIterator<Item = StoredOAuthProviderModuleConfig>,
    {
        Self {
            oauth_providers: RwLock::new(oauth_providers.into_iter().collect()),
        }
    }
}

#[async_trait]
impl AuthModuleReadRepository for InMemoryAuthModuleReadRepository {
    async fn list_enabled_oauth_providers(
        &self,
    ) -> Result<Vec<StoredOAuthProviderModuleConfig>, DataLayerError> {
        Ok(self
            .oauth_providers
            .read()
            .expect("auth module oauth provider repository lock")
            .clone())
    }
}

#[cfg(test)]
mod tests {
    use super::InMemoryAuthModuleReadRepository;
    use crate::repository::auth_modules::{
        AuthModuleReadRepository, StoredOAuthProviderModuleConfig,
    };

    #[tokio::test]
    async fn reads_seeded_auth_module_configs() {
        let repository =
            InMemoryAuthModuleReadRepository::seed(vec![StoredOAuthProviderModuleConfig::new(
                "linuxdo".to_string(),
                "Linux DO".to_string(),
                "client-id".to_string(),
                Some("encrypted".to_string()),
                "https://example.com/callback".to_string(),
            )
            .expect("oauth provider should build")]);

        let oauth = repository
            .list_enabled_oauth_providers()
            .await
            .expect("oauth providers should load");

        assert_eq!(oauth.len(), 1);
        assert_eq!(oauth[0].provider_type, "linuxdo");
    }
}
