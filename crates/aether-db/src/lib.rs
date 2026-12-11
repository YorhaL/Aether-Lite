//! Unified PostgreSQL persistence, contracts, migrations, and maintenance for Aether-Lite.

pub mod backend;
mod config;
pub mod contracts;
mod error;
pub mod lifecycle;
pub mod maintenance;
pub mod postgres;
pub mod repository;
pub mod serde_time;

pub use backend::PostgresBackend;
pub use config::DataLayerConfig;
pub use contracts::{
    database, migration, DataLayerError, DatabaseDriver, PendingMigrationInfo, PostgresPoolConfig,
    SqlDatabaseConfig, SqlPoolConfig,
};
pub use maintenance::{
    DatabaseMaintenanceSummary, DatabasePoolSummary, DatabasePostgresActivityGroup,
    DatabasePostgresObservabilitySnapshot, StatsDailyAggregationInput,
    StatsDailyAggregationSummary, StatsHourlyAggregationInput, StatsHourlyAggregationSummary,
};
pub use postgres::{
    announcements, background_tasks, management_tokens, routing_groups, system, usage_aggregates,
};
