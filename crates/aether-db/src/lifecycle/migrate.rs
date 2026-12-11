//! Runtime database migration entry points.
//!
//! Each driver owns its migrator and startup preparation. This module adds the
//! Postgres empty-database bootstrap and exposes the application entry points.
mod postgres;

pub use crate::contracts::PendingMigrationInfo;
pub use postgres::{pending_migrations, prepare_database_for_startup, run_migrations};

#[cfg(test)]
mod tests;
