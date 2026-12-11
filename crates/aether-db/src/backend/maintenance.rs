mod postgres;

use super::{summarize_pool, PostgresBackend};
use crate::contracts::PendingMigrationInfo;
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

    /// Applies pending migrations, upgrading a v0.3.3 database to the baseline first.
    pub async fn run_database_migrations(&self) -> Result<(), MigrateError> {
        crate::postgres::run_migrations(self.pool()).await
    }

    pub async fn pending_database_migrations(
        &self,
    ) -> Result<Vec<PendingMigrationInfo>, MigrateError> {
        crate::postgres::pending_migrations(self.pool()).await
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
