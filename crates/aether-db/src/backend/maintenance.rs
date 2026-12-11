mod postgres;

use super::{summarize_pool, DataBackends};
use crate::maintenance::{
    DatabaseMaintenanceSummary, DatabasePoolSummary, DatabasePostgresActivityGroup,
    DatabasePostgresObservabilitySnapshot, StatsDailyAggregationInput,
    StatsDailyAggregationSummary, StatsHourlyAggregationInput, StatsHourlyAggregationSummary,
};
use crate::repository::system::{
    AdminSystemPurgeSummary, AdminSystemPurgeTarget, AdminSystemStats,
    AdminSystemUsageAggregateImportMode, AdminSystemUsageAggregateImportSummary,
    AdminSystemUsageAggregateSnapshot, StoredSystemConfigEntry,
};
use crate::DataLayerError;
use sqlx::migrate::MigrateError;

async fn warm_pool<DB>(pool: &sqlx::Pool<DB>, min_connections: u32) -> Result<(), DataLayerError>
where
    DB: sqlx::Database,
{
    let mut connections = Vec::with_capacity(min_connections as usize);
    for _ in 0..min_connections {
        connections.push(pool.acquire().await.map_err(DataLayerError::sql)?);
    }
    Ok(())
}

pub(super) fn maintenance_identifier(value: &str) -> Result<&str, DataLayerError> {
    let valid = !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if valid {
        Ok(value)
    } else {
        Err(DataLayerError::InvalidInput(format!(
            "invalid maintenance table name: {value}"
        )))
    }
}

impl DataBackends {
    pub fn has_database_maintenance_backend(&self) -> bool {
        self.postgres().is_some()
    }

    pub fn has_database_pool_summary(&self) -> bool {
        self.postgres().is_some()
    }

    /// Establishes the configured minimum number of SQL connections before the service reports
    /// ready. Driver pools are built lazily, so relying on request traffic to grow them can make
    /// the first concurrency ramp consume nearly every connection in the small cold pool.
    pub async fn warm_database_pool(&self) -> Result<(), DataLayerError> {
        match self.postgres() {
            Some(postgres) => warm_pool(postgres.pool(), postgres.config().min_connections).await,
            None => Ok(()),
        }
    }

    pub fn has_system_config_backend(&self) -> bool {
        self.postgres().is_some()
    }

    pub fn has_stats_hourly_aggregation_backend(&self) -> bool {
        self.postgres().is_some()
    }

    pub fn has_stats_daily_aggregation_backend(&self) -> bool {
        self.postgres().is_some()
    }

    pub async fn run_database_maintenance(
        &self,
        table_names: &[&str],
    ) -> Result<DatabaseMaintenanceSummary, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.run_table_maintenance(table_names).await,
            None => Ok(DatabaseMaintenanceSummary::default()),
        }
    }

    pub async fn run_database_migrations(&self) -> Result<bool, MigrateError> {
        match self.postgres() {
            Some(postgres) => {
                crate::lifecycle::migrate::run_migrations(postgres.pool()).await?;
                crate::lifecycle::lite_migrate::run_postgres_migrations(postgres.pool()).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn run_database_backfills(&self) -> Result<bool, MigrateError> {
        match self.postgres() {
            Some(postgres) => {
                crate::lifecycle::backfill::run_backfills(postgres.pool()).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn pending_database_migrations(
        &self,
    ) -> Result<Option<Vec<crate::lifecycle::migrate::PendingMigrationInfo>>, MigrateError> {
        match self.postgres() {
            Some(postgres) => {
                let mut pending =
                    crate::lifecycle::migrate::pending_migrations(postgres.pool()).await?;
                pending.extend(
                    crate::lifecycle::lite_migrate::pending_postgres_migrations(postgres.pool())
                        .await?,
                );
                Ok(Some(pending))
            }
            None => Ok(None),
        }
    }

    pub async fn prepare_database_for_startup(
        &self,
    ) -> Result<Option<Vec<crate::lifecycle::migrate::PendingMigrationInfo>>, MigrateError> {
        match self.postgres() {
            Some(postgres) => {
                let mut pending =
                    crate::lifecycle::migrate::prepare_database_for_startup(postgres.pool())
                        .await?;
                pending.extend(
                    crate::lifecycle::lite_migrate::pending_postgres_migrations(postgres.pool())
                        .await?,
                );
                Ok(Some(pending))
            }
            None => Ok(None),
        }
    }

    pub async fn pending_database_backfills(
        &self,
    ) -> Result<Option<Vec<crate::lifecycle::backfill::PendingBackfillInfo>>, MigrateError> {
        match self.postgres() {
            Some(postgres) => Ok(Some(
                crate::lifecycle::backfill::pending_backfills(postgres.pool()).await?,
            )),
            None => Ok(None),
        }
    }

    pub fn database_pool_summary(&self) -> Option<DatabasePoolSummary> {
        self.postgres().map(|postgres| {
            summarize_pool(
                crate::DatabaseDriver::Postgres,
                usize::try_from(postgres.pool().size()).unwrap_or(usize::MAX),
                postgres.pool().num_idle(),
                postgres.config().max_connections,
            )
        })
    }

    pub async fn postgres_observability_snapshot(
        &self,
    ) -> Result<Option<DatabasePostgresObservabilitySnapshot>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.postgres_observability_snapshot().await.map(Some),
            None => Ok(None),
        }
    }

    pub async fn postgres_activity_groups(
        &self,
        limit: i64,
    ) -> Result<Vec<DatabasePostgresActivityGroup>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.postgres_activity_groups(limit).await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn aggregate_stats_hourly(
        &self,
        input: &StatsHourlyAggregationInput,
    ) -> Result<Option<StatsHourlyAggregationSummary>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.aggregate_stats_hourly(input).await,
            None => Ok(None),
        }
    }

    pub async fn aggregate_stats_daily(
        &self,
        input: &StatsDailyAggregationInput,
    ) -> Result<Option<StatsDailyAggregationSummary>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.aggregate_stats_daily(input).await,
            None => Ok(None),
        }
    }

    pub async fn find_system_config_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.find_system_config_value(key).await,
            None => Ok(None),
        }
    }

    pub async fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, DataLayerError> {
        match self.postgres() {
            Some(postgres) => {
                postgres
                    .compare_and_set_system_config_string_value(key, expected, replacement)
                    .await
            }
            None => Ok(false),
        }
    }

    pub async fn list_system_config_entries(
        &self,
    ) -> Result<Vec<StoredSystemConfigEntry>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.list_system_config_entries().await,
            None => Ok(Vec::new()),
        }
    }

    pub async fn upsert_system_config_entry(
        &self,
        key: &str,
        value: &serde_json::Value,
        description: Option<&str>,
    ) -> Result<Option<StoredSystemConfigEntry>, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres
                .upsert_system_config_entry(key, value, description)
                .await
                .map(Some),
            None => Ok(None),
        }
    }

    pub async fn delete_system_config_value(&self, key: &str) -> Result<bool, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.delete_system_config_value(key).await,
            None => Ok(false),
        }
    }

    pub async fn read_admin_system_stats(&self) -> Result<AdminSystemStats, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.read_admin_system_stats().await,
            None => Ok(AdminSystemStats::default()),
        }
    }

    pub async fn purge_admin_system_data(
        &self,
        target: AdminSystemPurgeTarget,
    ) -> Result<AdminSystemPurgeSummary, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.purge_admin_system_data(target).await,
            None => Ok(AdminSystemPurgeSummary::default()),
        }
    }

    pub async fn export_admin_system_usage_aggregates(
        &self,
    ) -> Result<AdminSystemUsageAggregateSnapshot, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.export_admin_system_usage_aggregates().await,
            None => Ok(AdminSystemUsageAggregateSnapshot::default()),
        }
    }

    pub async fn import_admin_system_usage_aggregates(
        &self,
        snapshot: &AdminSystemUsageAggregateSnapshot,
        user_id_map: &std::collections::BTreeMap<String, String>,
        api_key_id_map: &std::collections::BTreeMap<String, String>,
        mode: AdminSystemUsageAggregateImportMode,
    ) -> Result<AdminSystemUsageAggregateImportSummary, DataLayerError> {
        match self.postgres() {
            Some(postgres) => {
                postgres
                    .import_admin_system_usage_aggregates(
                        snapshot,
                        user_id_map,
                        api_key_id_map,
                        mode,
                    )
                    .await
            }
            None => Ok(AdminSystemUsageAggregateImportSummary::default()),
        }
    }

    pub async fn purge_admin_request_bodies_batch(
        &self,
        batch_size: usize,
    ) -> Result<AdminSystemPurgeSummary, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.purge_admin_request_bodies_batch(batch_size).await,
            None => Ok(AdminSystemPurgeSummary::default()),
        }
    }

    pub async fn rebuild_overview_buckets(
        &self,
        input: &StatsHourlyAggregationInput,
    ) -> Result<usize, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.rebuild_overview_buckets(input).await,
            None => Ok(0),
        }
    }

    pub async fn drain_overview_dirty_events(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<u64, DataLayerError> {
        match self.postgres() {
            Some(postgres) => postgres.drain_overview_dirty_events(now).await,
            None => Ok(0),
        }
    }
}
