//! PostgreSQL repositories, pool/transaction primitives, leases, and migrations.

mod admission;
pub mod announcements;
mod auth;
pub mod background_tasks;
mod billing;
mod candidate_selection;
mod candidates;
mod error;
pub(crate) mod global_models;
mod lease;
pub mod management_tokens;
mod migrations;
mod oauth_providers;
mod pool;
mod provider_catalog;
mod query;
pub mod routing_groups;
mod settlement;
#[cfg(test)]
mod sql_contract_tests;
pub mod system;
mod tx;
mod types;
mod usage;
pub mod usage_aggregates;
mod users;
mod wallet;

pub use crate::contracts::{DataLayerError, PostgresPoolConfig};
pub use admission::PostgresAdmissionPolicyRepository;
pub use auth::SqlxAuthApiKeySnapshotReadRepository;
pub use billing::SqlxBillingReadRepository;
pub use candidate_selection::SqlxMinimalCandidateSelectionReadRepository;
pub use candidates::SqlxRequestCandidateReadRepository;
pub use global_models::SqlxGlobalModelReadRepository;
pub use lease::{
    build_postgres_lease_claim_sql, build_postgres_lease_release_sql,
    build_postgres_lease_renew_sql, PostgresLeaseClaimOptions, PostgresLeaseClaimSpec,
    PostgresLeaseRunner, PostgresLeaseRunnerConfig,
};
pub use migrations::{
    all_up_migrations, pending_migrations, pending_migrations_from_applied,
    prepare_database_for_startup, run_migrations, POSTGRES_MIGRATOR,
};
pub use oauth_providers::SqlxOAuthProviderRepository;
pub use pool::{acquire_postgres_migration_connection, PostgresPool, PostgresPoolFactory};
pub use provider_catalog::SqlxProviderCatalogReadRepository;
pub use settlement::SqlxSettlementRepository;
pub use tx::{
    PostgresTransaction, PostgresTransactionOptions, PostgresTransactionRunner, TransactionMode,
};
pub use types::DatabaseRecordId;
pub use usage::{cleanup, SqlxUsageReadRepository};
pub use users::SqlxUserReadRepository;
pub use wallet::SqlxWalletRepository;
