//! Daily usage aggregates (`stats_daily`, `stats_user_daily`, `stats_daily_api_key`)
//! carried by the admin users export and restored by its import.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::DataLayerError;

/// Counters shared by every aggregate row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Totals {
    pub total_requests: i64,
    pub success_requests: i64,
    pub error_requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_creation_tokens: i64,
    pub cache_read_tokens: i64,
    pub total_cost: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DailyRow {
    pub date_unix_secs: i64,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub totals: Totals,
    pub actual_total_cost: f64,
    pub is_complete: bool,
    pub aggregated_at_unix_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct UserDailyRow {
    pub user_id: String,
    pub username: Option<String>,
    pub date_unix_secs: i64,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub totals: Totals,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct ApiKeyDailyRow {
    pub api_key_id: String,
    pub api_key_name: Option<String>,
    pub date_unix_secs: i64,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub totals: Totals,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageAggregates {
    #[serde(default)]
    pub stats_daily: Vec<DailyRow>,
    #[serde(default)]
    pub stats_user_daily: Vec<UserDailyRow>,
    #[serde(default)]
    pub stats_daily_api_key: Vec<ApiKeyDailyRow>,
}

impl UsageAggregates {
    pub fn is_empty(&self) -> bool {
        self.stats_daily.is_empty()
            && self.stats_user_daily.is_empty()
            && self.stats_daily_api_key.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ImportCounter {
    pub created: u64,
    pub updated: u64,
    pub skipped: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportSummary {
    pub stats_daily: ImportCounter,
    pub stats_user_daily: ImportCounter,
    pub stats_daily_api_key: ImportCounter,
    pub skipped_unmapped_user_daily: u64,
    pub skipped_unmapped_api_key_daily: u64,
}

/// What to do with a row whose `(owner, date)` already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    Skip,
    Overwrite,
    Error,
}

const TOTALS: [&str; 8] = [
    "total_requests",
    "success_requests",
    "error_requests",
    "input_tokens",
    "output_tokens",
    "cache_creation_tokens",
    "cache_read_tokens",
    "total_cost",
];

const NON_ZERO: &str = "(total_requests <> 0 OR input_tokens <> 0 OR output_tokens <> 0 \
     OR cache_creation_tokens <> 0 OR cache_read_tokens <> 0 OR total_cost <> 0)";

fn select_sql(table: &str, owner: &[&str], extra: &str) -> String {
    let totals = TOTALS[..7]
        .iter()
        .map(|column| format!("COALESCE({column}, 0)::BIGINT AS {column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let owner_columns = owner
        .iter()
        .map(|column| format!("{column}, "))
        .collect::<String>();
    let owner_filter = owner
        .first()
        .map(|column| format!("{column} IS NOT NULL AND "))
        .unwrap_or_default();
    let order = owner
        .first()
        .map(|column| format!("{column} ASC, "))
        .unwrap_or_default();
    format!(
        "SELECT {owner_columns}CAST(EXTRACT(EPOCH FROM date) AS BIGINT) AS date_unix_secs, {totals}, \
         COALESCE(CAST(total_cost AS DOUBLE PRECISION), 0) AS total_cost{extra} \
         FROM {table} WHERE {owner_filter}{NON_ZERO} ORDER BY {order}date ASC"
    )
}

/// `INSERT ... ON CONFLICT DO UPDATE ... WHERE <overwrite>` returning whether the row was new;
/// no row back means it existed and was left alone.
fn upsert_sql(table: &str, owner: &[&str], extra: &[&str]) -> String {
    let mut columns = vec!["id"];
    columns.extend(owner);
    columns.push("date");
    columns.extend(TOTALS);
    columns.extend(extra);
    let values = (1..=columns.len())
        .map(|index| match columns[index - 1] {
            "date" | "aggregated_at" => format!("TO_TIMESTAMP(${index}::double precision)"),
            _ => format!("${index}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let conflict = match owner.first() {
        Some(owner) => format!("date, {owner}"),
        None => "date".to_string(),
    };
    let updates = columns[1..]
        .iter()
        .filter(|column| !matches!(**column, "date" | "user_id" | "api_key_id"))
        .map(|column| format!("{column} = EXCLUDED.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "INSERT INTO {table} ({}, created_at, updated_at) VALUES ({values}, NOW(), NOW()) \
         ON CONFLICT ({conflict}) DO UPDATE SET {updates}, updated_at = NOW() WHERE ${} \
         RETURNING (xmax = 0)",
        columns.join(", "),
        columns.len() + 1,
    )
}

macro_rules! bind_totals {
    ($query:expr, $totals:expr) => {
        $query
            .bind($totals.total_requests)
            .bind($totals.success_requests)
            .bind($totals.error_requests)
            .bind($totals.input_tokens)
            .bind($totals.output_tokens)
            .bind($totals.cache_creation_tokens)
            .bind($totals.cache_read_tokens)
            .bind($totals.total_cost)
    };
}

fn count(
    counter: &mut ImportCounter,
    inserted: Option<bool>,
    on_conflict: OnConflict,
    table: &str,
    date: i64,
) -> Result<(), DataLayerError> {
    match inserted {
        Some(true) => counter.created += 1,
        Some(false) => counter.updated += 1,
        None if on_conflict == OnConflict::Error => {
            return Err(DataLayerError::InvalidInput(format!(
                "{table} aggregate already exists for date_unix_secs={date}"
            )))
        }
        None => counter.skipped += 1,
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct UsageAggregateStore {
    pool: PgPool,
}

impl UsageAggregateStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Every non-empty aggregate row, ordered by owner and date.
    pub async fn export(&self) -> Result<UsageAggregates, DataLayerError> {
        let daily = select_sql(
            "stats_daily",
            &[],
            ", COALESCE(CAST(actual_total_cost AS DOUBLE PRECISION), 0) AS actual_total_cost, \
             COALESCE(is_complete, FALSE) AS is_complete, \
             CAST(EXTRACT(EPOCH FROM aggregated_at) AS BIGINT) AS aggregated_at_unix_secs",
        );
        let users = select_sql("stats_user_daily", &["user_id", "username"], "");
        let keys = select_sql("stats_daily_api_key", &["api_key_id", "api_key_name"], "");
        Ok(UsageAggregates {
            stats_daily: sqlx::query_as(&daily).fetch_all(&self.pool).await?,
            stats_user_daily: sqlx::query_as(&users).fetch_all(&self.pool).await?,
            stats_daily_api_key: sqlx::query_as(&keys).fetch_all(&self.pool).await?,
        })
    }

    /// Writes `aggregates` in one transaction, re-keying user and API-key rows through the
    /// id maps (unmapped rows are skipped). `validate_only` rolls the transaction back, so it
    /// only reports conflicts.
    pub async fn import(
        &self,
        aggregates: &UsageAggregates,
        user_ids: &BTreeMap<String, String>,
        api_key_ids: &BTreeMap<String, String>,
        on_conflict: OnConflict,
        validate_only: bool,
    ) -> Result<ImportSummary, DataLayerError> {
        let overwrite = on_conflict == OnConflict::Overwrite;
        let mut summary = ImportSummary::default();
        let mut tx = self.pool.begin().await?;

        let sql = upsert_sql(
            "stats_daily",
            &[],
            &["actual_total_cost", "is_complete", "aggregated_at"],
        );
        for row in &aggregates.stats_daily {
            let query = sqlx::query_scalar(&sql)
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(row.date_unix_secs);
            let inserted = bind_totals!(query, row.totals)
                .bind(row.actual_total_cost)
                .bind(row.is_complete || row.totals.total_requests > 0)
                .bind(row.aggregated_at_unix_secs)
                .bind(overwrite)
                .fetch_optional(&mut *tx)
                .await?;
            let counter = &mut summary.stats_daily;
            count(
                counter,
                inserted,
                on_conflict,
                "stats_daily",
                row.date_unix_secs,
            )?;
        }

        let sql = upsert_sql("stats_user_daily", &["user_id", "username"], &[]);
        for row in &aggregates.stats_user_daily {
            let Some(user_id) = user_ids.get(&row.user_id) else {
                summary.skipped_unmapped_user_daily += 1;
                summary.stats_user_daily.skipped += 1;
                continue;
            };
            let query = sqlx::query_scalar(&sql)
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(user_id)
                .bind(&row.username)
                .bind(row.date_unix_secs);
            let inserted = bind_totals!(query, row.totals)
                .bind(overwrite)
                .fetch_optional(&mut *tx)
                .await?;
            let counter = &mut summary.stats_user_daily;
            count(
                counter,
                inserted,
                on_conflict,
                "stats_user_daily",
                row.date_unix_secs,
            )?;
        }

        let sql = upsert_sql("stats_daily_api_key", &["api_key_id", "api_key_name"], &[]);
        for row in &aggregates.stats_daily_api_key {
            let Some(api_key_id) = api_key_ids.get(&row.api_key_id) else {
                summary.skipped_unmapped_api_key_daily += 1;
                summary.stats_daily_api_key.skipped += 1;
                continue;
            };
            let query = sqlx::query_scalar(&sql)
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(api_key_id)
                .bind(&row.api_key_name)
                .bind(row.date_unix_secs);
            let inserted = bind_totals!(query, row.totals)
                .bind(overwrite)
                .fetch_optional(&mut *tx)
                .await?;
            let counter = &mut summary.stats_daily_api_key;
            count(
                counter,
                inserted,
                on_conflict,
                "stats_daily_api_key",
                row.date_unix_secs,
            )?;
        }

        if validate_only {
            tx.rollback().await?;
        } else {
            tx.commit().await?;
        }
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_sql_binds_owner_date_totals_extra_then_overwrite_flag() {
        let sql = upsert_sql("stats_user_daily", &["user_id", "username"], &[]);
        assert!(sql.starts_with(
            "INSERT INTO stats_user_daily (id, user_id, username, date, total_requests,"
        ));
        assert!(sql.contains("$1, $2, $3, TO_TIMESTAMP($4::double precision), $5,"));
        assert!(
            sql.contains("ON CONFLICT (date, user_id) DO UPDATE SET username = EXCLUDED.username")
        );
        assert!(sql.ends_with("WHERE $13 RETURNING (xmax = 0)"));
        let daily = upsert_sql(
            "stats_daily",
            &[],
            &["actual_total_cost", "is_complete", "aggregated_at"],
        );
        assert!(daily.contains("TO_TIMESTAMP($13::double precision)"));
        assert!(daily.contains("ON CONFLICT (date) DO UPDATE"));
        assert!(daily.ends_with("WHERE $14 RETURNING (xmax = 0)"));
    }
}
