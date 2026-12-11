use crate::postgres::{
    PostgresAdmissionPolicyRepository, PostgresLeaseRunner, PostgresLeaseRunnerConfig,
    PostgresPool, PostgresPoolConfig, PostgresPoolFactory, PostgresRoutingGroupRepository,
    PostgresTransactionRunner, SqlxAnnouncementReadRepository,
    SqlxAuthApiKeySnapshotReadRepository, SqlxBackgroundTaskRepository, SqlxBillingReadRepository,
    SqlxGlobalModelReadRepository, SqlxManagementTokenRepository,
    SqlxMinimalCandidateSelectionReadRepository, SqlxOAuthProviderRepository,
    SqlxProviderCatalogReadRepository, SqlxRequestCandidateReadRepository,
    SqlxSettlementRepository, SqlxUsageReadRepository, SqlxUserReadRepository,
    SqlxWalletRepository,
};
use crate::DataLayerError;

#[derive(Debug, Clone)]
pub struct PostgresBackend {
    config: PostgresPoolConfig,
    pool: PostgresPool,
}

impl PostgresBackend {
    pub fn from_config(config: PostgresPoolConfig) -> Result<Self, DataLayerError> {
        let factory = PostgresPoolFactory::new(config.clone())?;
        let pool = factory.connect_lazy()?;

        Ok(Self { config, pool })
    }

    pub fn config(&self) -> &PostgresPoolConfig {
        &self.config
    }

    pub fn pool(&self) -> &PostgresPool {
        &self.pool
    }

    pub fn pool_clone(&self) -> PostgresPool {
        self.pool.clone()
    }

    pub fn admission_policies(&self) -> PostgresAdmissionPolicyRepository {
        PostgresAdmissionPolicyRepository::new(self.pool_clone())
    }

    pub fn announcements(&self) -> SqlxAnnouncementReadRepository {
        SqlxAnnouncementReadRepository::new(self.pool_clone())
    }

    pub fn auth_api_keys(&self) -> SqlxAuthApiKeySnapshotReadRepository {
        SqlxAuthApiKeySnapshotReadRepository::new(self.pool_clone())
    }

    pub fn background_tasks(&self) -> SqlxBackgroundTaskRepository {
        SqlxBackgroundTaskRepository::new(self.pool_clone())
    }

    pub fn billing(&self) -> SqlxBillingReadRepository {
        SqlxBillingReadRepository::new(self.pool_clone())
    }

    pub fn minimal_candidate_selection(&self) -> SqlxMinimalCandidateSelectionReadRepository {
        SqlxMinimalCandidateSelectionReadRepository::new(self.pool_clone())
    }

    pub fn request_candidates(&self) -> SqlxRequestCandidateReadRepository {
        SqlxRequestCandidateReadRepository::new(self.pool_clone())
    }

    pub fn global_models(&self) -> SqlxGlobalModelReadRepository {
        SqlxGlobalModelReadRepository::new(self.pool_clone())
    }

    pub fn management_tokens(&self) -> SqlxManagementTokenRepository {
        SqlxManagementTokenRepository::new(self.pool_clone())
    }

    pub fn oauth_providers(&self) -> SqlxOAuthProviderRepository {
        SqlxOAuthProviderRepository::new(self.pool_clone())
    }

    pub fn provider_catalog(&self) -> SqlxProviderCatalogReadRepository {
        SqlxProviderCatalogReadRepository::new(self.pool_clone())
    }

    pub fn routing_groups(&self) -> PostgresRoutingGroupRepository {
        PostgresRoutingGroupRepository::new(self.pool_clone())
    }

    pub fn settlement(&self) -> SqlxSettlementRepository {
        SqlxSettlementRepository::new(self.pool_clone())
    }

    pub fn usage(&self) -> SqlxUsageReadRepository {
        SqlxUsageReadRepository::new(self.pool_clone())
    }

    pub fn users(&self) -> SqlxUserReadRepository {
        SqlxUserReadRepository::new(self.pool_clone())
    }

    pub fn wallets(&self) -> SqlxWalletRepository {
        SqlxWalletRepository::new(self.pool_clone())
    }

    pub fn transaction_runner(&self) -> PostgresTransactionRunner {
        PostgresTransactionRunner::new(self.pool_clone())
    }

    pub fn lease_runner(
        &self,
        config: PostgresLeaseRunnerConfig,
    ) -> Result<PostgresLeaseRunner, DataLayerError> {
        PostgresLeaseRunner::new(self.transaction_runner(), config)
    }
}
