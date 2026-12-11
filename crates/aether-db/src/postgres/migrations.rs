//! PostgreSQL schema migrations.
//!
//! `migrations/` starts with the v0.5.0 baseline; later migrations are only
//! appended. A v0.3.3 database still carries the migration history that the
//! baseline replaced: it is upgraded to the baseline in one transaction (see
//! `upgrades/v0_3_3.sql`) before regular migrations run. Older databases must
//! be upgraded to v0.3.3 first.

use std::collections::HashSet;
use std::io;

use sqlx::{
    migrate::{AppliedMigration, Migrate, MigrateError, Migrator},
    query, query_as, query_scalar, Connection, PgConnection, PgPool,
};
use tracing::{error, info};

use crate::contracts::PendingMigrationInfo;

mod cancellation;
mod timeouts;
use cancellation::MigrationAbortGuard;
use timeouts::{with_deadline, MigrationTimeouts};

pub static POSTGRES_MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// The first migration of the current history; earlier versions are v0.3.3's.
const BASELINE_VERSION: i64 = 20261211000000;
/// What a complete v0.3.3 history looks like.
const V0_3_3_LAST_MIGRATION: i64 = 20261208000000;
const V0_3_3_MIGRATIONS: i64 = 85;
const V0_3_3_BACKFILLS: i64 = 7;
const UPGRADE_FROM_V0_3_3: &str = include_str!("../../upgrades/v0_3_3.sql");

const MIGRATIONS_TABLE_EXISTS_SQL: &str =
    "SELECT to_regclass('public._sqlx_migrations') IS NOT NULL";
const V0_3_3_HISTORY_SQL: &str = r#"
SELECT
    count(*) FILTER (WHERE version < $1),
    count(*) FILTER (WHERE version < $1 AND success),
    max(version) FILTER (WHERE version < $1)
FROM _sqlx_migrations
"#;
const V0_3_3_BACKFILLS_SQL: &str = r#"
SELECT CASE WHEN to_regclass('public.schema_backfills') IS NULL THEN 0
    ELSE (SELECT count(*) FROM schema_backfills WHERE success) END
"#;
const V0_3_3_LITE_MIGRATION_SQL: &str = r#"
SELECT to_regclass('aether_lite._aether_lite_migrations') IS NOT NULL
"#;

pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    let timeouts = MigrationTimeouts::from_env()?;
    let mut conn = crate::postgres::pool::acquire_postgres_migration_connection(pool).await?;
    let mut abort_guard = MigrationAbortGuard::new(pool, &mut conn).await?;
    let result = async {
        with_deadline(timeouts.transaction_ms, None, async {
            timeouts.apply(&mut conn, false).await?;
            if POSTGRES_MIGRATOR.locking {
                conn.lock().await?;
            }
            conn.ensure_migrations_table().await?;
            upgrade_from_v0_3_3(&mut conn).await
        })
        .await?;
        run_migrations_locked(&mut conn, timeouts).await?;
        if POSTGRES_MIGRATOR.locking {
            conn.unlock().await?;
        }
        Ok(())
    }
    .await;
    // A dropped SQLx future can leave an active/aborted transaction behind. Do
    // not issue more SQL or return this connection to the pool on any error.
    if result.is_err() {
        abort_guard.abort().await;
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            conn.detach().close_hard(),
        )
        .await;
    } else {
        abort_guard.disarm();
    }
    result
}

pub async fn pending_migrations(pool: &PgPool) -> Result<Vec<PendingMigrationInfo>, MigrateError> {
    let mut conn = pool.acquire().await?;
    pending_migrations_locked(&mut conn).await
}

/// Rewrites a complete v0.3.3 history into the baseline (no-op otherwise).
async fn upgrade_from_v0_3_3(conn: &mut PgConnection) -> Result<(), MigrateError> {
    if !has_v0_3_3_history(conn).await? {
        return Ok(());
    }
    let baseline = baseline()?;
    info!("upgrading the v0.3.3 database schema to the v0.5.0 baseline");
    let mut tx = conn.begin().await?;
    sqlx::raw_sql(UPGRADE_FROM_V0_3_3).execute(&mut *tx).await?;
    query("DELETE FROM _sqlx_migrations")
        .execute(&mut *tx)
        .await?;
    query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES ($1, $2, TRUE, $3, 0)",
    )
    .bind(baseline.version)
    .bind(baseline.description.as_ref())
    .bind(baseline.checksum.as_ref())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    info!("database schema upgraded from v0.3.3");
    Ok(())
}

/// Whether the database carries the pre-baseline history; errors unless that
/// history is exactly v0.3.3's.
async fn has_v0_3_3_history(conn: &mut PgConnection) -> Result<bool, MigrateError> {
    let (count, succeeded, last): (i64, i64, Option<i64>) = query_as(V0_3_3_HISTORY_SQL)
        .bind(BASELINE_VERSION)
        .fetch_one(&mut *conn)
        .await?;
    if count == 0 {
        return Ok(false);
    }
    let backfills: i64 = query_scalar(V0_3_3_BACKFILLS_SQL)
        .fetch_one(&mut *conn)
        .await?;
    let lite: bool = query_scalar(V0_3_3_LITE_MIGRATION_SQL)
        .fetch_one(&mut *conn)
        .await?;
    let complete = count == V0_3_3_MIGRATIONS
        && succeeded == V0_3_3_MIGRATIONS
        && last == Some(V0_3_3_LAST_MIGRATION)
        && backfills == V0_3_3_BACKFILLS
        && lite;
    if !complete {
        error!(
            count,
            succeeded, last, backfills, lite, "database is not at Aether Lite v0.3.3"
        );
        return Err(MigrateError::Source(Box::new(io::Error::new(
            io::ErrorKind::InvalidData,
            "this database predates Aether Lite v0.3.3; upgrade it to v0.3.3 first, then to this version",
        ))));
    }
    Ok(true)
}

fn baseline() -> Result<&'static sqlx::migrate::Migration, MigrateError> {
    POSTGRES_MIGRATOR
        .iter()
        .find(|migration| migration.version == BASELINE_VERSION)
        .ok_or(MigrateError::VersionMissing(BASELINE_VERSION))
}

async fn run_migrations_locked(
    conn: &mut PgConnection,
    timeouts: MigrationTimeouts,
) -> Result<(), MigrateError> {
    timeouts.apply(conn, false).await?;
    if let Some(version) = conn.dirty_version().await? {
        error!(version, "database migration state is dirty");
        return Err(MigrateError::Dirty(version));
    }
    let applied = conn.list_applied_migrations().await?;
    validate_applied_migrations(&applied)?;
    let pending = pending_up_migrations(&applied);
    if pending.is_empty() {
        info!("database migrations already up to date");
        return Ok(());
    }
    for (index, migration) in pending.iter().enumerate() {
        info!(
            current = index + 1,
            total = pending.len(),
            version = migration.version,
            description = %migration.description,
            "applying database migration"
        );
        let elapsed = with_deadline(
            timeouts.execution_ms(migration.no_tx),
            Some(migration.version),
            async {
                timeouts.apply(conn, migration.no_tx).await?;
                conn.apply(migration).await
            },
        )
        .await?;
        info!(
            version = migration.version,
            elapsed_ms = elapsed.as_millis() as u64,
            "applied database migration"
        );
    }
    info!("database migrations complete");
    Ok(())
}

async fn pending_migrations_locked(
    conn: &mut PgConnection,
) -> Result<Vec<PendingMigrationInfo>, MigrateError> {
    let exists: bool = query_scalar(MIGRATIONS_TABLE_EXISTS_SQL)
        .fetch_one(&mut *conn)
        .await?;
    if !exists {
        return Ok(pending_from_applied(&[]));
    }
    if let Some(version) = conn.dirty_version().await? {
        error!(version, "database migration state is dirty");
        return Err(MigrateError::Dirty(version));
    }
    if has_v0_3_3_history(conn).await? {
        // The upgrade replaces the whole history: everything from the baseline on is pending.
        return Ok(pending_from_applied(&[]));
    }
    let applied = conn.list_applied_migrations().await?;
    validate_applied_migrations(&applied)?;
    Ok(pending_from_applied(&applied))
}

fn pending_up_migrations(applied: &[AppliedMigration]) -> Vec<&'static sqlx::migrate::Migration> {
    let applied = applied
        .iter()
        .map(|migration| migration.version)
        .collect::<HashSet<_>>();
    POSTGRES_MIGRATOR
        .iter()
        .filter(|migration| migration.migration_type.is_up_migration())
        .filter(|migration| !applied.contains(&migration.version))
        .collect()
}

fn pending_from_applied(applied: &[AppliedMigration]) -> Vec<PendingMigrationInfo> {
    pending_up_migrations(applied)
        .into_iter()
        .map(|migration| PendingMigrationInfo {
            version: migration.version,
            description: migration.description.to_string(),
        })
        .collect()
}

fn validate_applied_migrations(applied: &[AppliedMigration]) -> Result<(), MigrateError> {
    for migration in applied {
        let Some(embedded) = POSTGRES_MIGRATOR
            .iter()
            .find(|embedded| embedded.version == migration.version)
        else {
            error!(
                version = migration.version,
                "applied database migration is missing from embedded migrations"
            );
            return Err(MigrateError::VersionMissing(migration.version));
        };
        if embedded.checksum != migration.checksum {
            return Err(MigrateError::VersionMismatch(migration.version));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
