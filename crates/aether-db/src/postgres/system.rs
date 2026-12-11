//! `system_configs` key/values, admin counters and the destructive admin purges.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;

use crate::serde_time::rfc3339_opt;
use crate::DataLayerError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize)]
pub struct SystemConfigEntry {
    pub key: String,
    pub value: Value,
    pub description: Option<String>,
    #[serde(serialize_with = "rfc3339_opt")]
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Default, sqlx::FromRow)]
pub struct SystemStats {
    pub total_users: i64,
    pub active_users: i64,
    pub total_api_keys: i64,
    pub total_requests: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurgeTarget {
    Config,
    Users,
    Usage,
    RequestBodies,
    Stats,
}

/// Rows affected per table (or per named reference-clearing step).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct PurgeSummary {
    pub affected: BTreeMap<String, u64>,
}

impl PurgeSummary {
    pub fn add(&mut self, key: impl Into<String>, count: u64) {
        *self.affected.entry(key.into()).or_insert(0) += count;
    }

    pub fn merge(&mut self, other: &Self) {
        for (key, count) in &other.affected {
            self.add(key.clone(), *count);
        }
    }

    pub fn total(&self) -> u64 {
        self.affected.values().sum()
    }
}

const ENTRY_COLUMNS: &str = "key, value, description, updated_at";

const CONFIG_TABLES: &[&str] = &[
    "api_key_provider_mappings",
    "provider_usage_tracking",
    "billing_rules",
    "dimension_collectors",
    "models",
    "provider_endpoints",
    "provider_api_keys",
    "providers",
    "global_models",
    "user_oauth_links",
    "ldap_configs",
    "oauth_providers",
    "auth_modules",
    "system_configs",
];

const STATS_TABLES: &[&str] = &[
    "stats_user_daily_cost_savings_model_provider",
    "stats_user_daily_cost_savings_model",
    "stats_user_daily_cost_savings_provider",
    "stats_user_daily_cost_savings",
    "stats_daily_cost_savings_model_provider",
    "stats_daily_cost_savings_model",
    "stats_daily_cost_savings_provider",
    "stats_daily_cost_savings",
    "stats_user_daily_model_provider",
    "stats_daily_model_provider",
    "stats_user_daily_api_format",
    "stats_user_daily_provider",
    "stats_hourly_user_model",
    "stats_user_daily_model",
    "stats_user_summary",
    "stats_hourly_user",
    "stats_user_daily",
    "stats_daily_api_key",
    "stats_daily_error",
    "stats_daily_model",
    "stats_daily_provider",
    "stats_hourly_model",
    "stats_hourly_provider",
    "stats_summary",
    "stats_hourly",
    "stats_daily",
];

const USAGE_CHILD_TABLES: &[&str] = &[
    "usage_counter_deltas",
    "usage_body_blobs",
    "usage_http_audits",
    "usage_routing_snapshots",
    "usage_settlement_snapshots",
    "user_model_usage_counts",
];

/// Tables whose rows belong to one user (`user_id`) and go with non-admin users.
const USER_SCOPED_TABLES: &[&str] = &[
    "stats_user_daily_cost_savings_model_provider",
    "stats_user_daily_cost_savings_model",
    "stats_user_daily_cost_savings_provider",
    "stats_user_daily_cost_savings",
    "stats_user_daily_model_provider",
    "stats_user_daily_api_format",
    "stats_user_daily_provider",
    "stats_hourly_user_model",
    "stats_user_daily_model",
    "stats_user_summary",
    "stats_hourly_user",
    "stats_user_daily",
    "user_model_usage_counts",
    "announcement_reads",
    "management_tokens",
    "user_preferences",
    "user_sessions",
    "user_oauth_links",
];

const NON_ADMIN_USERS: &str =
    "SELECT id FROM public.users WHERE COALESCE(role::text, '') <> 'admin'";

const USAGE_BODIES_PRESENT: &str = "request_body IS NOT NULL OR response_body IS NOT NULL \
     OR provider_request_body IS NOT NULL OR client_response_body IS NOT NULL \
     OR request_body_compressed IS NOT NULL OR response_body_compressed IS NOT NULL \
     OR provider_request_body_compressed IS NOT NULL OR client_response_body_compressed IS NOT NULL";
const USAGE_BODIES_CLEARED: &str = "request_body = NULL, response_body = NULL, \
     provider_request_body = NULL, client_response_body = NULL, request_body_compressed = NULL, \
     response_body_compressed = NULL, provider_request_body_compressed = NULL, \
     client_response_body_compressed = NULL";
const AUDIT_BODIES_PRESENT: &str = "request_body_ref IS NOT NULL \
     OR provider_request_body_ref IS NOT NULL OR response_body_ref IS NOT NULL \
     OR client_response_body_ref IS NOT NULL OR request_body_state IS NOT NULL \
     OR provider_request_body_state IS NOT NULL OR response_body_state IS NOT NULL \
     OR client_response_body_state IS NOT NULL OR body_capture_mode <> 'none'";
const AUDIT_BODIES_CLEARED: &str = "request_body_ref = NULL, provider_request_body_ref = NULL, \
     response_body_ref = NULL, client_response_body_ref = NULL, request_body_state = NULL, \
     provider_request_body_state = NULL, response_body_state = NULL, \
     client_response_body_state = NULL, body_capture_mode = 'none', updated_at = NOW()";

fn delete_all(table: &str) -> (String, String) {
    (table.into(), format!("DELETE FROM public.\"{table}\""))
}

/// Clears `columns` on `table` wherever any of them is set.
fn clear_refs(key: &str, table: &str, columns: &[&str]) -> (String, String) {
    let set = columns.iter().map(|column| format!("{column} = NULL"));
    let present = columns.iter().map(|column| format!("{column} IS NOT NULL"));
    let sql = format!(
        "UPDATE public.{table} SET {} WHERE {}",
        set.collect::<Vec<_>>().join(", "),
        present.collect::<Vec<_>>().join(" OR ")
    );
    (key.into(), sql)
}

/// Nulls the user/API-key references of non-admin users on a table that keeps its rows.
fn detach_users(key: &str, table: &str) -> (String, String) {
    let keys = format!("SELECT id FROM public.api_keys WHERE user_id IN ({NON_ADMIN_USERS})");
    let sql = format!(
        "UPDATE public.{table} \
         SET user_id = CASE WHEN user_id IN ({NON_ADMIN_USERS}) THEN NULL ELSE user_id END, \
             api_key_id = CASE WHEN api_key_id IN ({keys}) THEN NULL ELSE api_key_id END \
         WHERE user_id IN ({NON_ADMIN_USERS}) OR api_key_id IN ({keys})"
    );
    (key.into(), sql)
}

/// `(summary key, statement)` pairs run in order inside one transaction.
fn purge_statements(target: PurgeTarget) -> Vec<(String, String)> {
    let mut steps = Vec::new();
    match target {
        PurgeTarget::Config => {
            steps.push(clear_refs(
                "usage_provider_refs_cleared",
                "usage",
                &["provider_id", "provider_endpoint_id", "provider_api_key_id"],
            ));
            steps.push(clear_refs(
                "usage_routing_provider_refs_cleared",
                "usage_routing_snapshots",
                &[
                    "selected_provider_id",
                    "selected_endpoint_id",
                    "selected_provider_api_key_id",
                ],
            ));
            for (key, table) in [
                (
                    "request_candidate_provider_refs_cleared",
                    "request_candidates",
                ),
                ("video_task_provider_refs_cleared", "video_tasks"),
            ] {
                steps.push(clear_refs(
                    key,
                    table,
                    &["provider_id", "endpoint_id", "key_id"],
                ));
            }
            steps.push(clear_refs(
                "user_default_provider_refs_cleared",
                "user_preferences",
                &["default_provider_id"],
            ));
            steps.extend(CONFIG_TABLES.iter().map(|table| delete_all(table)));
        }
        PurgeTarget::Users => {
            let keys =
                format!("SELECT id FROM public.api_keys WHERE user_id IN ({NON_ADMIN_USERS})");
            steps.push((
                "api_key_provider_mappings".into(),
                format!(
                    "DELETE FROM public.api_key_provider_mappings WHERE api_key_id IN ({keys})"
                ),
            ));
            steps.push(detach_users("usage_user_refs_cleared", "usage"));
            steps.push(detach_users(
                "request_candidate_user_refs_cleared",
                "request_candidates",
            ));
            steps.push(detach_users("wallet_user_refs_cleared", "wallets"));
            steps.push((
                "announcement_author_refs_cleared".into(),
                format!(
                    "UPDATE public.announcements SET author_id = NULL \
                     WHERE author_id IN ({NON_ADMIN_USERS})"
                ),
            ));
            steps.push((
                "stats_daily_api_key".into(),
                format!("DELETE FROM public.stats_daily_api_key WHERE api_key_id IN ({keys})"),
            ));
            steps.extend(USER_SCOPED_TABLES.iter().map(|table| {
                let sql =
                    format!("DELETE FROM public.\"{table}\" WHERE user_id IN ({NON_ADMIN_USERS})");
                ((*table).to_string(), sql)
            }));
            steps.push((
                "api_keys".into(),
                format!("DELETE FROM public.api_keys WHERE user_id IN ({NON_ADMIN_USERS})"),
            ));
            steps.push((
                "users".into(),
                "DELETE FROM public.users WHERE COALESCE(role::text, '') <> 'admin'".into(),
            ));
        }
        PurgeTarget::Usage => {
            steps.push(delete_all("request_candidates"));
            steps.extend(USAGE_CHILD_TABLES.iter().map(|table| delete_all(table)));
            steps.push(delete_all("usage"));
            steps.push((
                "api_key_usage_stats_reset".into(),
                "UPDATE public.api_keys SET total_requests = 0, total_tokens = 0, \
                 total_cost_usd = 0, last_used_at = NULL \
                 WHERE total_requests <> 0 OR total_tokens <> 0 OR total_cost_usd <> 0 \
                 OR last_used_at IS NOT NULL"
                    .into(),
            ));
            steps.push((
                "provider_key_usage_stats_reset".into(),
                "UPDATE public.provider_api_keys SET request_count = 0, success_count = 0, \
                 error_count = 0, total_tokens = 0, total_cost_usd = 0, \
                 total_response_time_ms = 0, last_used_at = NULL \
                 WHERE request_count <> 0 OR success_count <> 0 OR error_count <> 0 \
                 OR total_tokens <> 0 OR total_cost_usd <> 0 OR total_response_time_ms <> 0 \
                 OR last_used_at IS NOT NULL"
                    .into(),
            ));
            steps.push((
                "global_model_usage_stats_reset".into(),
                "UPDATE public.global_models SET usage_count = 0 WHERE usage_count <> 0".into(),
            ));
        }
        PurgeTarget::RequestBodies => {
            steps.push(delete_all("usage_body_blobs"));
            steps.push((
                "usage_body_fields_cleaned".into(),
                format!(
                    "UPDATE public.usage SET {USAGE_BODIES_CLEARED} WHERE {USAGE_BODIES_PRESENT}"
                ),
            ));
            steps.push((
                "usage_http_audit_body_refs_cleaned".into(),
                format!(
                    "UPDATE public.usage_http_audits SET {AUDIT_BODIES_CLEARED} \
                     WHERE {AUDIT_BODIES_PRESENT}"
                ),
            ));
        }
        PurgeTarget::Stats => steps.extend(STATS_TABLES.iter().map(|table| delete_all(table))),
    }
    steps
}

/// One bounded batch of the request-body purge; each statement binds the batch size as `$1`.
fn request_body_batch_statements() -> [(&'static str, String); 3] {
    [
        (
            "usage_body_blobs",
            "WITH doomed AS (SELECT body_ref FROM public.usage_body_blobs \
             ORDER BY body_ref ASC LIMIT $1) \
             DELETE FROM public.usage_body_blobs AS blobs USING doomed \
             WHERE blobs.body_ref = doomed.body_ref"
                .into(),
        ),
        (
            "usage_body_fields_cleaned",
            format!(
                "WITH batch AS (SELECT request_id FROM public.usage WHERE {USAGE_BODIES_PRESENT} \
                 ORDER BY created_at_unix_ms ASC, request_id ASC LIMIT $1) \
                 UPDATE public.usage AS usage_rows SET {USAGE_BODIES_CLEARED} \
                 FROM batch WHERE usage_rows.request_id = batch.request_id"
            ),
        ),
        (
            "usage_http_audit_body_refs_cleaned",
            format!(
                "WITH batch AS (SELECT request_id FROM public.usage_http_audits \
                 WHERE {AUDIT_BODIES_PRESENT} ORDER BY request_id ASC LIMIT $1) \
                 UPDATE public.usage_http_audits AS audits SET {AUDIT_BODIES_CLEARED} \
                 FROM batch WHERE audits.request_id = batch.request_id"
            ),
        ),
    ]
}

#[derive(Debug, Clone)]
pub struct SystemStore {
    pool: PgPool,
}

impl SystemStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn find_value(&self, key: &str) -> Result<Option<Value>, DataLayerError> {
        Ok(
            sqlx::query_scalar("SELECT value FROM system_configs WHERE key = $1 LIMIT 1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Replaces a string value only while it still equals `expected`.
    pub async fn compare_and_set_string(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, DataLayerError> {
        let result = sqlx::query(
            "UPDATE system_configs SET value = TO_JSON($3::text), updated_at = NOW() \
             WHERE key = $1 AND JSON_TYPEOF(value) = 'string' AND value #>> '{}' = $2",
        )
        .bind(key)
        .bind(expected)
        .bind(replacement)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn list_entries(&self) -> Result<Vec<SystemConfigEntry>, DataLayerError> {
        let sql = format!("SELECT {ENTRY_COLUMNS} FROM system_configs ORDER BY key ASC");
        Ok(sqlx::query_as(&sql).fetch_all(&self.pool).await?)
    }

    /// Writes `value`; a `None` description keeps the stored one.
    pub async fn upsert_entry(
        &self,
        key: &str,
        value: &Value,
        description: Option<&str>,
    ) -> Result<SystemConfigEntry, DataLayerError> {
        let sql = format!(
            "INSERT INTO system_configs (id, key, value, description, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, NOW(), NOW()) \
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, \
                 description = COALESCE(EXCLUDED.description, system_configs.description), \
                 updated_at = NOW() \
             RETURNING {ENTRY_COLUMNS}"
        );
        Ok(sqlx::query_as(&sql)
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(key)
            .bind(value)
            .bind(description)
            .fetch_one(&self.pool)
            .await?)
    }

    pub async fn delete(&self, key: &str) -> Result<bool, DataLayerError> {
        let result = sqlx::query("DELETE FROM system_configs WHERE key = $1")
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn stats(&self) -> Result<SystemStats, DataLayerError> {
        Ok(sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM users) AS total_users, \
             (SELECT COUNT(*) FROM users WHERE is_active IS TRUE) AS active_users, \
             (SELECT COUNT(*) FROM api_keys) AS total_api_keys, \
             (SELECT COUNT(*) FROM usage) AS total_requests",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn purge(&self, target: PurgeTarget) -> Result<PurgeSummary, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        let mut summary = PurgeSummary::default();
        for (key, sql) in purge_statements(target) {
            let rows = sqlx::query(&sql).execute(&mut *tx).await?.rows_affected();
            summary.add(key, rows);
        }
        tx.commit().await?;
        Ok(summary)
    }

    /// Purges at most `batch_size` rows per body-bearing table; an empty summary total means done.
    pub async fn purge_request_bodies_batch(
        &self,
        batch_size: usize,
    ) -> Result<PurgeSummary, DataLayerError> {
        let mut summary = PurgeSummary::default();
        if batch_size == 0 {
            return Ok(summary);
        }
        let limit = i64::try_from(batch_size).unwrap_or(i64::MAX);
        let mut tx = self.pool.begin().await?;
        for (key, sql) in request_body_batch_statements() {
            let rows = sqlx::query(&sql)
                .bind(limit)
                .execute(&mut *tx)
                .await?
                .rows_affected();
            summary.add(key, rows);
        }
        tx.commit().await?;
        Ok(summary)
    }
}
