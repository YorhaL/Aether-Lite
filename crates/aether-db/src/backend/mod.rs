//! Backend composition layer for PostgreSQL.

mod leases;
mod maintenance;
mod postgres;
mod privacy;
mod stats;
mod system;
mod transactions;

use crate::maintenance::DatabasePoolSummary;
pub use leases::DataLeaseBackends;
pub use postgres::PostgresBackend;
pub use privacy::PrivacyDataState;
pub use transactions::DataTransactionBackends;

use crate::{DataLayerConfig, DataLayerError, DatabaseDriver};

#[derive(Debug, Clone, Default)]
pub struct DataBackends {
    config: DataLayerConfig,
    postgres: Option<PostgresBackend>,
    leases: DataLeaseBackends,
    transactions: DataTransactionBackends,
}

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

impl DataBackends {
    pub fn from_config(config: DataLayerConfig) -> Result<Self, DataLayerError> {
        config.validate()?;

        let database = config.effective_database();
        let postgres = match database.clone() {
            Some(database) if database.driver == DatabaseDriver::Postgres => Some(
                PostgresBackend::from_config(database.to_postgres_config()?)?,
            ),
            _ => None,
        };

        let leases = DataLeaseBackends::from_postgres(postgres.as_ref())?;
        let transactions = DataTransactionBackends::from_postgres(postgres.as_ref());

        Ok(Self {
            config,
            postgres,
            leases,
            transactions,
        })
    }

    pub fn config(&self) -> &DataLayerConfig {
        &self.config
    }

    pub fn postgres(&self) -> Option<&PostgresBackend> {
        self.postgres.as_ref()
    }

    pub fn database_driver(&self) -> Option<DatabaseDriver> {
        self.config
            .effective_database()
            .map(|database| database.driver)
    }

    pub fn leases(&self) -> &DataLeaseBackends {
        &self.leases
    }

    pub fn transactions(&self) -> &DataTransactionBackends {
        &self.transactions
    }

    pub fn has_runtime_backends(&self) -> bool {
        self.postgres.is_some() || self.leases.has_any() || self.transactions.has_any()
    }
}
