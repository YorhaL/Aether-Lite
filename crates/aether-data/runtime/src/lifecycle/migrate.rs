//! Runtime database migration entry points.
//!
//! Each driver owns its migrator and startup preparation. This module adds the
//! Postgres empty-database bootstrap and exposes the application entry points.

#[cfg(feature = "postgres")]
mod postgres;

pub use aether_data_contracts::PendingMigrationInfo;

#[cfg(feature = "postgres")]
pub use postgres::{pending_migrations, prepare_database_for_startup, run_migrations};

#[cfg(all(test, feature = "postgres"))]
mod tests;
