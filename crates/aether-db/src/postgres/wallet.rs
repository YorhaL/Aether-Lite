use crate::contracts::repository::wallet::*;
use crate::postgres::tx::PostgresTransactionRunner;
use chrono::Utc;
use sqlx::{postgres::PgRow, PgPool, Row};
use std::collections::BTreeMap;

use crate::contracts::repository::wallet::{
    AdjustWalletBalanceInput, AdminWalletListQuery, StoredAdminWalletListItem,
    StoredAdminWalletListPage, StoredWalletSnapshot, WalletLookupKey,
};
use crate::contracts::DataLayerError;

use crate::postgres::error::SqlxResultExt;

const WALLET_COLUMNS: &str = r#"
SELECT
  id,
  user_id,
  api_key_id,
  CAST(balance AS DOUBLE PRECISION) AS balance,
  limit_mode,
  currency,
  status,
  CAST(total_consumed AS DOUBLE PRECISION) AS total_consumed,
  CAST(EXTRACT(EPOCH FROM updated_at) AS BIGINT) AS updated_at_unix_secs
FROM wallets
"#;

#[derive(Debug, Clone)]
pub struct SqlxWalletRepository {
    pool: PgPool,
    tx_runner: PostgresTransactionRunner,
}

impl SqlxWalletRepository {
    pub fn new(pool: PgPool) -> Self {
        let tx_runner = PostgresTransactionRunner::new(pool.clone());
        Self { pool, tx_runner }
    }
}

impl SqlxWalletRepository {
    pub async fn initialize_auth_user_wallet_with_outcome(
        &self,
        owner_id: &str,
        balance: f64,
        unlimited: bool,
    ) -> Result<
        Option<crate::contracts::repository::wallet::InitializeAuthWalletOutcome>,
        DataLayerError,
    > {
        initialize_wallet_with_outcome(&self.pool, Some(owner_id), None, balance, unlimited).await
    }

    pub async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        owner_id: &str,
        balance: f64,
        unlimited: bool,
    ) -> Result<
        Option<crate::contracts::repository::wallet::InitializeAuthWalletOutcome>,
        DataLayerError,
    > {
        initialize_wallet_with_outcome(&self.pool, None, Some(owner_id), balance, unlimited).await
    }

    pub async fn find(
        &self,
        key: WalletLookupKey<'_>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        let (column, value) = match key {
            WalletLookupKey::WalletId(value) => ("id", value),
            WalletLookupKey::UserId(value) => ("user_id", value),
            WalletLookupKey::ApiKeyId(value) => ("api_key_id", value),
        };
        let row = sqlx::query(&format!("{WALLET_COLUMNS} WHERE {column} = $1 LIMIT 1"))
            .bind(value)
            .fetch_optional(&self.pool)
            .await
            .map_postgres_err()?;
        row.as_ref().map(map_wallet_row).transpose()
    }

    pub async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        self.update_limit_mode("user_id", user_id, limit_mode)
            .await?;
        self.find(WalletLookupKey::UserId(user_id)).await
    }

    pub async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        self.update_limit_mode("api_key_id", api_key_id, limit_mode)
            .await?;
        self.find(WalletLookupKey::ApiKeyId(api_key_id)).await
    }

    pub async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        initialize_wallet(
            &self.pool,
            Some(user_id),
            None,
            initial_balance_usd,
            unlimited,
        )
        .await
    }

    pub async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        initialize_wallet(
            &self.pool,
            None,
            Some(api_key_id),
            initial_balance_usd,
            unlimited,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_snapshot(
            &self.pool,
            "user_id",
            user_id,
            balance,
            limit_mode,
            currency,
            status,
            total_consumed,
            updated_at_unix_secs,
        )
        .await?;
        self.find(WalletLookupKey::UserId(user_id)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        update_wallet_snapshot(
            &self.pool,
            "api_key_id",
            api_key_id,
            balance,
            limit_mode,
            currency,
            status,
            total_consumed,
            updated_at_unix_secs,
        )
        .await?;
        self.find(WalletLookupKey::ApiKeyId(api_key_id)).await
    }

    pub async fn list_wallets_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        list_wallets(&self.pool, "user_id", user_ids).await
    }

    pub async fn list_wallets_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        list_wallets(&self.pool, "api_key_id", api_key_ids).await
    }

    pub async fn list_admin_wallets(
        &self,
        query: &AdminWalletListQuery,
    ) -> Result<StoredAdminWalletListPage, DataLayerError> {
        let total = sqlx::query(
            r#"
SELECT COUNT(*) AS total
FROM wallets
WHERE ($1::TEXT IS NULL OR status = $1)
  AND ($3::TEXT IS NULL OR user_id = $3)
  AND (
    $2::TEXT IS NULL
    OR ($2 = 'user' AND user_id IS NOT NULL)
    OR ($2 = 'api_key' AND api_key_id IS NOT NULL)
  )
"#,
        )
        .bind(query.status.as_deref())
        .bind(query.owner_type.as_deref())
        .bind(query.user_id.as_deref())
        .fetch_one(&self.pool)
        .await
        .map_postgres_err()?
        .try_get::<i64, _>("total")
        .map_postgres_err()?
        .max(0) as u64;

        let rows = sqlx::query(
            r#"
SELECT
  w.id,
  w.user_id,
  w.api_key_id,
  CAST(w.balance AS DOUBLE PRECISION) AS balance,
  w.limit_mode,
  w.currency,
  w.status,
  CAST(w.total_consumed AS DOUBLE PRECISION) AS total_consumed,
  users.username AS user_name,
  api_keys.name AS api_key_name,
  CAST(EXTRACT(EPOCH FROM w.created_at) AS BIGINT) AS created_at_unix_ms,
  CAST(EXTRACT(EPOCH FROM w.updated_at) AS BIGINT) AS updated_at_unix_secs
FROM wallets w
LEFT JOIN users ON users.id = w.user_id
LEFT JOIN api_keys ON api_keys.id = w.api_key_id
WHERE ($1::TEXT IS NULL OR w.status = $1)
  AND ($3::TEXT IS NULL OR w.user_id = $3)
  AND (
    $2::TEXT IS NULL
    OR ($2 = 'user' AND w.user_id IS NOT NULL)
    OR ($2 = 'api_key' AND w.api_key_id IS NOT NULL)
  )
ORDER BY w.updated_at DESC
OFFSET $4
LIMIT $5
"#,
        )
        .bind(query.status.as_deref())
        .bind(query.owner_type.as_deref())
        .bind(query.user_id.as_deref())
        .bind(i64_from_usize(query.offset)?)
        .bind(i64_from_usize(query.limit)?)
        .fetch_all(&self.pool)
        .await
        .map_postgres_err()?;
        let items = rows
            .iter()
            .map(map_admin_wallet_row)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(StoredAdminWalletListPage { items, total })
    }
}

impl SqlxWalletRepository {
    async fn update_limit_mode(
        &self,
        column: &str,
        owner_id: &str,
        limit_mode: &str,
    ) -> Result<(), DataLayerError> {
        sqlx::query(&format!(
            "UPDATE wallets SET limit_mode = $2, updated_at = NOW() WHERE {column} = $1"
        ))
        .bind(owner_id)
        .bind(limit_mode)
        .execute(&self.pool)
        .await
        .map_postgres_err()?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
async fn update_wallet_snapshot(
    pool: &PgPool,
    column: &str,
    owner_id: &str,
    balance: f64,
    limit_mode: &str,
    currency: &str,
    status: &str,
    total_consumed: f64,
    updated_at_unix_secs: Option<u64>,
) -> Result<(), DataLayerError> {
    let updated_at = updated_at_unix_secs
        .map(i64::try_from)
        .transpose()
        .map_err(|_| DataLayerError::InvalidInput("wallet timestamp is too large".to_string()))?;
    sqlx::query(&format!(
        r#"
UPDATE wallets
SET balance = $2,
    limit_mode = $3,
    currency = $4,
    status = $5,
    total_consumed = $6,
    updated_at = COALESCE(to_timestamp($7), NOW())
WHERE {column} = $1
"#
    ))
    .bind(owner_id)
    .bind(balance)
    .bind(limit_mode)
    .bind(currency)
    .bind(status)
    .bind(total_consumed)
    .bind(updated_at)
    .execute(pool)
    .await
    .map_postgres_err()?;
    Ok(())
}

async fn list_wallets(
    pool: &PgPool,
    column: &str,
    ids: &[String],
) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(&format!("{WALLET_COLUMNS} WHERE {column} = ANY($1)"))
        .bind(ids)
        .fetch_all(pool)
        .await
        .map_postgres_err()?;
    rows.iter().map(map_wallet_row).collect()
}

fn map_wallet_row(row: &PgRow) -> Result<StoredWalletSnapshot, DataLayerError> {
    StoredWalletSnapshot::new(
        row.try_get("id").map_postgres_err()?,
        row.try_get("user_id").map_postgres_err()?,
        row.try_get("api_key_id").map_postgres_err()?,
        row.try_get("balance").map_postgres_err()?,
        row.try_get("limit_mode").map_postgres_err()?,
        row.try_get("currency").map_postgres_err()?,
        row.try_get("status").map_postgres_err()?,
        row.try_get("total_consumed").map_postgres_err()?,
        row.try_get("updated_at_unix_secs").map_postgres_err()?,
    )
}

fn map_admin_wallet_row(row: &PgRow) -> Result<StoredAdminWalletListItem, DataLayerError> {
    Ok(StoredAdminWalletListItem {
        id: row.try_get("id").map_postgres_err()?,
        user_id: row.try_get("user_id").map_postgres_err()?,
        api_key_id: row.try_get("api_key_id").map_postgres_err()?,
        balance: row.try_get("balance").map_postgres_err()?,
        limit_mode: row.try_get("limit_mode").map_postgres_err()?,
        currency: row.try_get("currency").map_postgres_err()?,
        status: row.try_get("status").map_postgres_err()?,
        total_consumed: row.try_get("total_consumed").map_postgres_err()?,
        user_name: row.try_get("user_name").map_postgres_err()?,
        api_key_name: row.try_get("api_key_name").map_postgres_err()?,
        created_at_unix_ms: optional_u64(row, "created_at_unix_ms")?,
        updated_at_unix_secs: optional_u64(row, "updated_at_unix_secs")?,
    })
}

fn optional_u64(row: &PgRow, column: &str) -> Result<Option<u64>, DataLayerError> {
    row.try_get::<Option<i64>, _>(column)
        .map_postgres_err()?
        .map(|value| {
            u64::try_from(value)
                .map_err(|_| DataLayerError::UnexpectedValue(format!("{column} is negative")))
        })
        .transpose()
}

fn i64_from_usize(value: usize) -> Result<i64, DataLayerError> {
    i64::try_from(value)
        .map_err(|_| DataLayerError::InvalidInput("wallet page value is too large".to_string()))
}

fn effective_wallet_adjustment_amount(input: &AdjustWalletBalanceInput, before_total: f64) -> f64 {
    if input.clamp_deduction_to_available_balance && input.amount_usd < 0.0 {
        if before_total < 0.0 {
            // Clear legacy negative totals to zero and record the actual ledger delta.
            -before_total
        } else {
            -(-input.amount_usd).min(before_total)
        }
    } else {
        input.amount_usd
    }
}

async fn persist_admin_wallet_batch_outcomes(
    connection: &mut sqlx::PgConnection,
    context: &AdminUserWalletBalanceBatchContext,
    outcomes: &BTreeMap<String, AdminUserWalletBalanceBatchUserOutcome>,
) -> Result<(), DataLayerError> {
    let outcomes = serde_json::to_value(outcomes).map_err(|error| {
        DataLayerError::UnexpectedValue(format!("admin wallet batch outcomes are invalid: {error}"))
    })?;
    sqlx::query(
        r#"
UPDATE admin_user_wallet_balance_batches
SET user_outcomes = $3, updated_at_unix_secs = $4
WHERE admin_user_id = $1 AND idempotency_key = $2
        "#,
    )
    .bind(&context.admin_user_id)
    .bind(&context.idempotency_key)
    .bind(outcomes)
    .bind(Utc::now().timestamp().max(0))
    .execute(connection)
    .await
    .map_postgres_err()?;
    Ok(())
}

fn row_get<T>(row: &PgRow, column: &str) -> Result<T, DataLayerError>
where
    for<'r> T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column).map_postgres_err()
}

impl SqlxWalletRepository {
    pub async fn delete_wallet_if_unreferenced(
        &self,
        id: &str,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(id, owner, None, None, true).await
    }

    pub async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(&expected.id, owner, Some(expected), None, false)
            .await
    }

    pub async fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        if before.id != after.id
            || before.user_id != after.user_id
            || before.api_key_id != after.api_key_id
        {
            return Ok(false);
        }
        self.compensate_wallet(&after.id, owner, Some(after), Some(before), false)
            .await
    }

    pub async fn delete_provisional_auth_user_wallet(
        &self,
        id: &str,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(id, WalletLookupKey::UserId(user_id), None, None, false)
            .await
    }

    pub async fn prepare_admin_user_wallet_balance_batch(
        &self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, DataLayerError> {
        let target_user_ids = serde_json::to_value(&input.target_user_ids).map_err(|error| {
            DataLayerError::InvalidInput(format!("invalid batch target users: {error}"))
        })?;
        let missing_user_ids = serde_json::to_value(&input.missing_user_ids).map_err(|error| {
            DataLayerError::InvalidInput(format!("invalid missing batch users: {error}"))
        })?;
        let warnings = serde_json::to_value(&input.warnings).map_err(|error| {
            DataLayerError::InvalidInput(format!("invalid batch warnings: {error}"))
        })?;
        let now = Utc::now().timestamp().max(0);
        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    sqlx::query(
                        r#"
INSERT INTO admin_user_wallet_balance_batches (
  admin_user_id, idempotency_key, request_fingerprint, target_user_ids,
  missing_user_ids, warnings, user_outcomes, created_at_unix_secs, updated_at_unix_secs
)
VALUES ($1, $2, $3, $4, $5, $6, '{}'::jsonb, $7, $7)
ON CONFLICT (admin_user_id, idempotency_key) DO NOTHING
                        "#,
                    )
                    .bind(&input.admin_user_id)
                    .bind(&input.idempotency_key)
                    .bind(&input.request_fingerprint)
                    .bind(target_user_ids)
                    .bind(missing_user_ids)
                    .bind(warnings)
                    .bind(now)
                    .execute(&mut **tx)
                    .await
                    .map_postgres_err()?;

                    let row = sqlx::query(
                        r#"
SELECT admin_user_id, idempotency_key, request_fingerprint, target_user_ids,
       missing_user_ids, warnings, user_outcomes
FROM admin_user_wallet_balance_batches
WHERE admin_user_id = $1 AND idempotency_key = $2
FOR UPDATE
                        "#,
                    )
                    .bind(&input.admin_user_id)
                    .bind(&input.idempotency_key)
                    .fetch_one(&mut **tx)
                    .await
                    .map_postgres_err()?;
                    let request_fingerprint: String = row_get(&row, "request_fingerprint")?;
                    if request_fingerprint != input.request_fingerprint {
                        return Ok(PrepareAdminUserWalletBalanceBatchOutcome::Conflict);
                    }

                    let read_json = |column: &str| -> Result<serde_json::Value, DataLayerError> {
                        row_get(&row, column)
                    };
                    let batch = StoredAdminUserWalletBalanceBatch {
                        admin_user_id: row_get(&row, "admin_user_id")?,
                        idempotency_key: row_get(&row, "idempotency_key")?,
                        request_fingerprint,
                        target_user_ids: serde_json::from_value(read_json("target_user_ids")?)
                            .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
                        missing_user_ids: serde_json::from_value(read_json("missing_user_ids")?)
                            .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
                        warnings: serde_json::from_value(read_json("warnings")?)
                            .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
                        user_outcomes: serde_json::from_value(read_json("user_outcomes")?)
                            .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
                    };
                    Ok(PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch))
                })
            })
            .await
    }

    pub async fn get_admin_user_wallet_balance_batch(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        expected_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, DataLayerError> {
        let row = sqlx::query(
            r#"
SELECT admin_user_id, idempotency_key, request_fingerprint, target_user_ids,
       missing_user_ids, warnings, user_outcomes
FROM admin_user_wallet_balance_batches
WHERE admin_user_id = $1 AND idempotency_key = $2
            "#,
        )
        .bind(admin_user_id)
        .bind(idempotency_key)
        .fetch_optional(&self.pool)
        .await
        .map_postgres_err()?;
        let Some(row) = row else {
            return Ok(None);
        };
        let request_fingerprint: String = row_get(&row, "request_fingerprint")?;
        if request_fingerprint != expected_fingerprint {
            return Ok(Some(PrepareAdminUserWalletBalanceBatchOutcome::Conflict));
        }
        let read_json =
            |column: &str| -> Result<serde_json::Value, DataLayerError> { row_get(&row, column) };
        let batch = StoredAdminUserWalletBalanceBatch {
            admin_user_id: row_get(&row, "admin_user_id")?,
            idempotency_key: row_get(&row, "idempotency_key")?,
            request_fingerprint,
            target_user_ids: serde_json::from_value(read_json("target_user_ids")?)
                .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
            missing_user_ids: serde_json::from_value(read_json("missing_user_ids")?)
                .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
            warnings: serde_json::from_value(read_json("warnings")?)
                .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
            user_outcomes: serde_json::from_value(read_json("user_outcomes")?)
                .map_err(|error| DataLayerError::UnexpectedValue(error.to_string()))?,
        };
        Ok(Some(PrepareAdminUserWalletBalanceBatchOutcome::Ready(
            batch,
        )))
    }

    pub async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let context = AdminUserWalletBalanceBatchContext {
            admin_user_id: input.admin_user_id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            user_id: input.user_id.clone(),
        };
        let mut adjustment = input.adjustment;
        adjustment.batch_context = Some(context);
        if self.adjust_wallet_balance(adjustment).await?.is_some() {
            return Ok(AdminUserWalletBalanceBatchUserOutcome::Succeeded);
        }
        self.record_admin_user_wallet_balance_batch_failure(
            &input.admin_user_id,
            &input.idempotency_key,
            &input.user_id,
            "用户钱包不可用",
        )
        .await
    }

    pub async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        user_id: &str,
        reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let admin_user_id = admin_user_id.to_string();
        let idempotency_key = idempotency_key.to_string();
        let user_id = user_id.to_string();
        let reason = reason.to_string();
        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    let row = sqlx::query(
                        r#"
SELECT target_user_ids, user_outcomes
FROM admin_user_wallet_balance_batches
WHERE admin_user_id = $1 AND idempotency_key = $2
FOR UPDATE
                        "#,
                    )
                    .bind(&admin_user_id)
                    .bind(&idempotency_key)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_postgres_err()?
                    .ok_or_else(|| {
                        DataLayerError::InvalidInput(
                            "admin wallet batch was not prepared".to_string(),
                        )
                    })?;
                    let target_user_ids: Vec<String> =
                        serde_json::from_value(row_get(&row, "target_user_ids")?).map_err(
                            |error| {
                                DataLayerError::UnexpectedValue(format!(
                                    "admin wallet batch target list is invalid: {error}"
                                ))
                            },
                        )?;
                    if !target_user_ids.iter().any(|id| id == &user_id) {
                        return Err(DataLayerError::InvalidInput(
                            "user is outside the prepared admin wallet batch".to_string(),
                        ));
                    }
                    let mut outcomes: BTreeMap<String, AdminUserWalletBalanceBatchUserOutcome> =
                        serde_json::from_value(row_get(&row, "user_outcomes")?).map_err(
                            |error| {
                                DataLayerError::UnexpectedValue(format!(
                                    "admin wallet batch outcomes are invalid: {error}"
                                ))
                            },
                        )?;
                    if let Some(outcome) = outcomes.get(&user_id) {
                        return Ok(outcome.clone());
                    }
                    let outcome = AdminUserWalletBalanceBatchUserOutcome::Failed(reason);
                    outcomes.insert(user_id, outcome.clone());
                    let value = serde_json::to_value(&outcomes).map_err(|error| {
                        DataLayerError::UnexpectedValue(format!(
                            "admin wallet batch outcomes are invalid: {error}"
                        ))
                    })?;
                    sqlx::query(
                        r#"
UPDATE admin_user_wallet_balance_batches
SET user_outcomes = $3, updated_at_unix_secs = $4
WHERE admin_user_id = $1 AND idempotency_key = $2
                        "#,
                    )
                    .bind(&admin_user_id)
                    .bind(&idempotency_key)
                    .bind(value)
                    .bind(Utc::now().timestamp().max(0))
                    .execute(&mut **tx)
                    .await
                    .map_postgres_err()?;
                    Ok(outcome)
                })
            })
            .await
    }

    pub async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        if !input.amount_usd.is_finite() || input.amount_usd == 0.0 {
            return Err(DataLayerError::InvalidInput(
                "wallet adjustment must be finite and non-zero".into(),
            ));
        }
        self.tx_runner.run_read_write(|tx| Box::pin(async move {
            let mut batch_outcomes = if let Some(context) = &input.batch_context {
                let row = sqlx::query("SELECT target_user_ids, user_outcomes FROM admin_user_wallet_balance_batches WHERE admin_user_id = $1 AND idempotency_key = $2 FOR UPDATE")
                    .bind(&context.admin_user_id).bind(&context.idempotency_key).fetch_optional(&mut **tx).await.map_postgres_err()?
                    .ok_or_else(|| DataLayerError::InvalidInput("admin wallet batch was not prepared".into()))?;
                let targets: Vec<String> = serde_json::from_value(row_get(&row, "target_user_ids")?).map_err(|e| DataLayerError::UnexpectedValue(e.to_string()))?;
                if !targets.contains(&context.user_id) { return Err(DataLayerError::InvalidInput("user is outside the prepared admin wallet batch".into())); }
                let outcomes: BTreeMap<String, AdminUserWalletBalanceBatchUserOutcome> = serde_json::from_value(row_get(&row, "user_outcomes")?).map_err(|e| DataLayerError::UnexpectedValue(e.to_string()))?;
                if matches!(outcomes.get(&context.user_id), Some(AdminUserWalletBalanceBatchUserOutcome::Failed(_))) { return Ok(None); }
                Some(outcomes)
            } else { None };
            let query = format!("{WALLET_COLUMNS} WHERE id = $1 AND ($2::text IS NULL OR user_id = $2) FOR UPDATE");
            let Some(row) = sqlx::query(&query).bind(&input.wallet_id).bind(input.batch_context.as_ref().map(|c| c.user_id.as_str())).fetch_optional(&mut **tx).await.map_postgres_err()? else { return Ok(None); };
            let mut wallet = map_wallet_row(&row)?;
            if input.batch_context.as_ref().is_some_and(|c| batch_outcomes.as_ref().is_some_and(|o| o.contains_key(&c.user_id))) { return Ok(Some(wallet)); }
            let delta = effective_wallet_adjustment_amount(&input, wallet.balance);
            let after = wallet.balance + delta;
            if !after.is_finite() { return Err(DataLayerError::InvalidInput("wallet balance overflow".into())); }
            // Mark zero-delta deductions completed too, so a retry after a top-up cannot deduct again.
            let updated_at: i64 = sqlx::query_scalar("UPDATE wallets SET balance = $2, updated_at = NOW() WHERE id = $1 RETURNING CAST(EXTRACT(EPOCH FROM updated_at) AS BIGINT)")
                .bind(&input.wallet_id).bind(after).fetch_one(&mut **tx).await.map_postgres_err()?;
            wallet.balance = after;
            wallet.updated_at_unix_secs = u64::try_from(updated_at).map_err(|_| DataLayerError::UnexpectedValue("negative wallet timestamp".into()))?;
            if let (Some(context), Some(outcomes)) = (&input.batch_context, batch_outcomes.as_mut()) {
                outcomes.insert(context.user_id.clone(), AdminUserWalletBalanceBatchUserOutcome::Succeeded);
                persist_admin_wallet_batch_outcomes(tx, context, outcomes).await?;
            }
            Ok(Some(wallet))
        })).await
    }
}

async fn initialize_wallet(
    storage: &PgPool,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    balance: f64,
    unlimited: bool,
) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
    initialize_wallet_with_outcome(storage, user_id, api_key_id, balance, unlimited)
        .await
        .map(|value| value.map(|outcome| outcome.wallet))
}

async fn initialize_wallet_with_outcome(
    pool: &PgPool,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    balance: f64,
    unlimited: bool,
) -> Result<Option<InitializeAuthWalletOutcome>, DataLayerError> {
    if !balance.is_finite()
        || user_id.is_some() == api_key_id.is_some()
        || user_id.or(api_key_id).is_none_or(|id| id.trim().is_empty())
    {
        return Err(DataLayerError::InvalidInput(
            "wallet initialization requires a finite balance and exactly one owner".into(),
        ));
    }
    let mut tx = pool.begin().await.map_postgres_err()?;
    let created = sqlx::query("INSERT INTO wallets (id, user_id, api_key_id, balance, limit_mode, currency, status, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,'USD','active',NOW(),NOW()) ON CONFLICT DO NOTHING")
        .bind(uuid::Uuid::new_v4().to_string()).bind(user_id).bind(api_key_id).bind(balance).bind(if unlimited { "unlimited" } else { "finite" })
        .execute(&mut *tx).await.map_postgres_err()?.rows_affected() == 1;
    let query = format!("{WALLET_COLUMNS} WHERE user_id IS NOT DISTINCT FROM $1 AND api_key_id IS NOT DISTINCT FROM $2 FOR UPDATE");
    let row = sqlx::query(&query)
        .bind(user_id)
        .bind(api_key_id)
        .fetch_optional(&mut *tx)
        .await
        .map_postgres_err()?;
    let result = row
        .as_ref()
        .map(map_wallet_row)
        .transpose()?
        .map(|wallet| InitializeAuthWalletOutcome { wallet, created });
    tx.commit().await.map_postgres_err()?;
    Ok(result)
}

impl SqlxWalletRepository {
    async fn compensate_wallet(
        &self,
        id: &str,
        owner: WalletLookupKey<'_>,
        expected: Option<&StoredWalletSnapshot>,
        restore: Option<&StoredWalletSnapshot>,
        require_zero: bool,
    ) -> Result<bool, DataLayerError> {
        let (column, owner_id) = match owner {
            WalletLookupKey::UserId(id) => ("user_id", id.to_owned()),
            WalletLookupKey::ApiKeyId(id) => ("api_key_id", id.to_owned()),
            WalletLookupKey::WalletId(_) => {
                return Err(DataLayerError::InvalidInput(
                    "wallet compensation requires explicit owner".into(),
                ))
            }
        };
        if id.trim().is_empty() || owner_id.trim().is_empty() {
            return Ok(false);
        }
        let id = id.to_owned();
        let expected = expected.cloned();
        let restore = restore.cloned();
        self.tx_runner.run_read_write(|tx| Box::pin(async move {
            let query = format!("{WALLET_COLUMNS} WHERE id = $1 AND {column} = $2 FOR UPDATE");
            let Some(row) = sqlx::query(&query).bind(&id).bind(&owner_id).fetch_optional(&mut **tx).await.map_postgres_err()? else { return Ok(false); };
            let wallet = map_wallet_row(&row)?;
            if expected.as_ref().is_some_and(|value| value != &wallet) || (require_zero && wallet.balance != 0.0) { return Ok(false); }
            if let Some(before) = restore {
                if !before.balance.is_finite() || !before.total_consumed.is_finite() { return Err(DataLayerError::InvalidInput("invalid wallet restoration snapshot".into())); }
                let timestamp = i64::try_from(before.updated_at_unix_secs).map_err(|_| DataLayerError::InvalidInput("wallet timestamp overflow".into()))?;
                sqlx::query("UPDATE wallets SET balance=$2, limit_mode=$3, currency=$4, status=$5, total_consumed=$6, updated_at=to_timestamp($7) WHERE id=$1")
                    .bind(&id).bind(before.balance).bind(before.limit_mode).bind(before.currency).bind(before.status).bind(before.total_consumed).bind(timestamp)
                    .execute(&mut **tx).await.map_postgres_err()?;
                return Ok(true);
            }
            if wallet.total_consumed != 0.0 { return Ok(false); }
            // Retain wallets with usage; historical foreign keys also prevent unsafe deletion.
            let removed = sqlx::query("DELETE FROM wallets w WHERE id=$1 AND NOT EXISTS (SELECT 1 FROM usage u WHERE u.wallet_id=w.id) AND NOT EXISTS (SELECT 1 FROM usage_settlement_snapshots s WHERE s.wallet_id=w.id)")
                .bind(&id).execute(&mut **tx).await.map_postgres_err()?.rows_affected();
            Ok(removed == 1)
        })).await
    }
}
