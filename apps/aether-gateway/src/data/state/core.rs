use aether_db::repository::candidate_selection::MinimalCandidateSelectionReadRepository;
use aether_db::repository::candidates::RequestCandidateReadRepository;
use aether_db::repository::provider_catalog::ProviderCatalogReadRepository;
use aether_db::{DataLayerError, DatabaseDriver, PostgresBackend};
use aether_runtime_state::{RuntimeQueueStore, RuntimeState};
use std::sync::Arc;
use std::time::Duration;

use super::{GatewayDataConfig, GatewayDataState};

impl GatewayDataState {
    pub(crate) fn disabled() -> Self {
        Self::default()
    }

    pub(crate) fn from_config(config: GatewayDataConfig) -> Result<Self, DataLayerError> {
        if !config.is_enabled() {
            return Ok(Self {
                config,
                ..Self::default()
            });
        }

        let postgres = PostgresBackend::from_data_layer_config(&config.to_data_layer_config())?;
        let pg = postgres.as_ref();
        let auth_api_key_reader = pg.map(|pg| {
            Arc::new(
                super::auth_api_key_cache::CachedAuthApiKeyReadRepository::new(Arc::new(
                    pg.auth_api_keys(),
                )),
            ) as Arc<dyn aether_db::repository::auth::AuthApiKeyReadRepository>
        });
        let minimal_candidate_selection_reader = pg.map(|pg| {
            Arc::new(
                super::candidate_cache::CachedMinimalCandidateSelectionReadRepository::new(
                    Arc::new(pg.minimal_candidate_selection()),
                ),
            ) as Arc<dyn MinimalCandidateSelectionReadRepository>
        });
        let request_candidate_reader = pg.map(|pg| {
            Arc::new(
                super::request_candidate_cache::CachedRequestCandidateReadRepository::new(
                    Arc::new(pg.request_candidates()),
                ),
            ) as Arc<dyn RequestCandidateReadRepository>
        });
        let provider_catalog_reader = pg.map(|pg| {
            Arc::new(
                super::provider_catalog_cache::CachedProviderCatalogReadRepository::new(Arc::new(
                    pg.provider_catalog(),
                )),
            ) as Arc<dyn ProviderCatalogReadRepository>
        });
        let routing_groups = pg.map(|pg| {
            Arc::new(super::routing_group_cache::RoutingGroupCache::new(
                pg.routing_groups(),
            ))
        });

        Ok(Self {
            config,
            postgres,
            backend_identity: Some(Arc::new(())),
            auth_api_key_reader,
            minimal_candidate_selection_reader,
            request_candidate_reader,
            provider_catalog_reader,
            routing_groups,
            ..Self::default()
        })
    }

    pub(crate) fn pg(&self) -> Option<&PostgresBackend> {
        self.postgres.as_ref()
    }

    pub(crate) fn has_backends(&self) -> bool {
        self.postgres.is_some()
    }

    pub(crate) fn with_usage_runtime_state(mut self, runtime_state: Arc<RuntimeState>) -> Self {
        let queue: Arc<dyn RuntimeQueueStore> = runtime_state.clone();
        self.usage_worker_queue = Some(queue);
        self.daily_usage_runtime_state = Some(runtime_state);
        self
    }

    pub(crate) fn has_database_maintenance_backend(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_database_pool_summary(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_stats_hourly_aggregation_backend(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_stats_daily_aggregation_backend(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_auth_api_key_reader(&self) -> bool {
        self.auth_api_key_reader.is_some()
    }

    pub(crate) fn has_auth_api_key_writer(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_global_model_reader(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_global_model_writer(&self) -> bool {
        self.pg().is_some()
    }

    #[allow(dead_code)]
    pub(crate) fn has_minimal_candidate_selection_reader(&self) -> bool {
        self.minimal_candidate_selection_reader.is_some()
    }

    pub(crate) fn clear_minimal_candidate_selection_cache(&self) {
        if let Some(repository) = &self.minimal_candidate_selection_reader {
            repository.clear_local_cache();
        }
    }

    pub(crate) fn clear_routing_group_cache(&self) {
        if let Some(cache) = &self.routing_groups {
            cache.clear();
        }
    }

    pub(crate) fn clear_provider_catalog_cache(&self) {
        if let Some(repository) = &self.provider_catalog_reader {
            repository.clear_local_cache();
        }
    }

    pub(crate) fn has_request_candidate_reader(&self) -> bool {
        self.request_candidate_reader.is_some()
    }

    pub(crate) fn has_request_candidate_writer(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn request_candidate_writer(
        &self,
    ) -> Option<Arc<dyn aether_db::repository::candidates::RequestCandidateWriteRepository>> {
        self.pg().map(|pg| {
            Arc::new(pg.request_candidates())
                as Arc<dyn aether_db::repository::candidates::RequestCandidateWriteRepository>
        })
    }

    /// Cached routing group reads; `None` without a database.
    pub(crate) fn routing_groups(&self) -> Option<&Arc<crate::data::RoutingGroupCache>> {
        self.routing_groups.as_ref()
    }

    pub(crate) fn has_provider_catalog_reader(&self) -> bool {
        self.provider_catalog_reader.is_some()
    }

    pub(crate) fn has_provider_catalog_writer(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn database_driver(&self) -> Option<DatabaseDriver> {
        self.pg().map(|_| DatabaseDriver::Postgres)
    }

    pub(crate) fn has_usage_reader(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_user_reader(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_usage_writer(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_usage_counter_flush_backend(&self) -> bool {
        self.has_usage_writer()
            && database_driver_supports_usage_counter_flush(self.database_driver())
    }

    pub(crate) fn has_usage_worker_queue(&self) -> bool {
        self.usage_worker_queue.is_some()
    }

    pub(crate) fn has_wallet_reader(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_wallet_writer(&self) -> bool {
        self.pg().is_some()
    }

    pub(crate) fn has_settlement_writer(&self) -> bool {
        self.pg().is_some()
    }

    #[allow(dead_code)]
    pub(crate) fn encryption_key(&self) -> Option<&str> {
        self.config.encryption_key()
    }
}

fn database_driver_supports_usage_counter_flush(driver: Option<DatabaseDriver>) -> bool {
    matches!(driver, Some(DatabaseDriver::Postgres))
}

#[cfg(test)]
mod usage_counter_flush_backend_tests {
    use super::database_driver_supports_usage_counter_flush;
    use aether_db::DatabaseDriver;

    #[test]
    fn every_sql_driver_supports_usage_counter_flush() {
        assert!(database_driver_supports_usage_counter_flush(Some(
            DatabaseDriver::Postgres
        )));
        assert!(!database_driver_supports_usage_counter_flush(None));
    }
}
