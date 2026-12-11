mod postgres;

use super::{summarize_pool, PostgresBackend};
use crate::lifecycle::backfill::PendingBackfillInfo;
use crate::lifecycle::migrate::PendingMigrationInfo;
use crate::maintenance::DatabasePoolSummary;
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

impl PostgresBackend {
    /// Establishes the configured minimum number of SQL connections before the service reports
    /// ready. Driver pools are built lazily, so relying on request traffic to grow them can make
    /// the first concurrency ramp consume nearly every connection in the small cold pool.
    pub async fn warm_database_pool(&self) -> Result<(), DataLayerError> {
        warm_pool(self.pool(), self.config().min_connections).await
    }

    pub async fn run_database_migrations(&self) -> Result<(), MigrateError> {
        crate::lifecycle::migrate::run_migrations(self.pool()).await?;
        crate::lifecycle::lite_migrate::run_postgres_migrations(self.pool()).await?;
        Ok(())
    }

    pub async fn run_database_backfills(&self) -> Result<(), MigrateError> {
        crate::lifecycle::backfill::run_backfills(self.pool()).await?;
        Ok(())
    }

    pub async fn pending_database_migrations(
        &self,
    ) -> Result<Vec<PendingMigrationInfo>, MigrateError> {
        let mut pending = crate::lifecycle::migrate::pending_migrations(self.pool()).await?;
        pending.extend(
            crate::lifecycle::lite_migrate::pending_postgres_migrations(self.pool()).await?,
        );
        Ok(pending)
    }

    pub async fn prepare_database_for_startup(
        &self,
    ) -> Result<Vec<PendingMigrationInfo>, MigrateError> {
        let mut pending =
            crate::lifecycle::migrate::prepare_database_for_startup(self.pool()).await?;
        pending.extend(
            crate::lifecycle::lite_migrate::pending_postgres_migrations(self.pool()).await?,
        );
        Ok(pending)
    }

    pub async fn pending_database_backfills(
        &self,
    ) -> Result<Vec<PendingBackfillInfo>, MigrateError> {
        crate::lifecycle::backfill::pending_backfills(self.pool()).await
    }

    pub fn database_pool_summary(&self) -> DatabasePoolSummary {
        summarize_pool(
            crate::DatabaseDriver::Postgres,
            usize::try_from(self.pool().size()).unwrap_or(usize::MAX),
            self.pool().num_idle(),
            self.config().max_connections,
        )
    }
}
