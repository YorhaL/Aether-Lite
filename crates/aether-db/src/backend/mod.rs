//! Backend composition layer for PostgreSQL.

mod maintenance;
mod postgres;
mod privacy;
mod stats;
mod system;

use crate::maintenance::DatabasePoolSummary;
pub use postgres::PostgresBackend;
pub use privacy::PrivacyDataState;

use crate::{DataLayerConfig, DataLayerError, DatabaseDriver};

fn summarize_pool(
    driver: DatabaseDriver,
    pool_size: usize,
    idle: usize,
    max_connections: u32,
) -> DatabasePoolSummary {
    let max_connections = max_connections.max(1);
    let checked_out = pool_size.saturating_sub(idle);
    let usage_rate = checked_out as f64 / f64::from(max_connections) * 100.0;

    DatabasePoolSummary {
        driver,
        checked_out,
        pool_size,
        idle,
        max_connections,
        usage_rate,
    }
}

impl PostgresBackend {
    /// Builds the backend for `config`, or `None` when no database is configured.
    pub fn from_data_layer_config(
        config: &DataLayerConfig,
    ) -> Result<Option<Self>, DataLayerError> {
        config.validate()?;
        match config.effective_database() {
            Some(database) if database.driver == DatabaseDriver::Postgres => {
                Self::from_config(database.to_postgres_config()?).map(Some)
            }
            _ => Ok(None),
        }
    }
}
