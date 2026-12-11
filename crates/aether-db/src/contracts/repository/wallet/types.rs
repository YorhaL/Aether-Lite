#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletLookupKey<'a> {
    WalletId(&'a str),
    UserId(&'a str),
    ApiKeyId(&'a str),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredWalletSnapshot {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub balance: f64,
    pub limit_mode: String,
    pub currency: String,
    pub status: String,
    pub total_consumed: f64,
    pub updated_at_unix_secs: u64,
}

/// Result of an idempotent authentication-wallet initialization.
///
/// Callers that may need to compensate a partially completed operation must
/// know whether the returned row was created by that operation or was already
/// present.  Returning this bit from the same atomic repository operation
/// avoids the racy `find -> initialize` ownership inference used previously.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InitializeAuthWalletOutcome {
    pub wallet: StoredWalletSnapshot,
    pub created: bool,
}

impl StoredWalletSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        user_id: Option<String>,
        api_key_id: Option<String>,
        balance: f64,
        limit_mode: String,
        currency: String,
        status: String,
        total_consumed: f64,
        updated_at_unix_secs: i64,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        if id.trim().is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "wallet.id is empty".to_string(),
            ));
        }
        if limit_mode.trim().is_empty() || currency.trim().is_empty() || status.trim().is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "wallet state is incomplete".to_string(),
            ));
        }
        if !balance.is_finite() || !total_consumed.is_finite() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "wallet numeric value is not finite".to_string(),
            ));
        }
        Ok(Self {
            id,
            user_id,
            api_key_id,
            balance,
            limit_mode,
            currency,
            status,
            total_consumed,
            updated_at_unix_secs: u64::try_from(updated_at_unix_secs).map_err(|_| {
                crate::contracts::DataLayerError::UnexpectedValue(
                    "wallet.updated_at_unix_secs is negative".to_string(),
                )
            })?,
        })
    }
}

/// A wallet as the admin console shows it, with its owner resolved.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow, serde::Serialize, ts_rs::TS)]
pub struct AdminWallet {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    #[ts(type = "'user' | 'api_key' | 'orphaned'")]
    pub owner_type: String,
    pub owner_name: Option<String>,
    pub balance: f64,
    pub currency: String,
    pub status: String,
    #[ts(type = "'finite' | 'unlimited'")]
    pub limit_mode: String,
    pub unlimited: bool,
    pub total_consumed: f64,
    #[serde(serialize_with = "crate::serde_time::rfc3339_opt")]
    pub created_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(serialize_with = "crate::serde_time::rfc3339")]
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct AdminWalletFilter {
    pub user_id: Option<String>,
    pub status: Option<String>,
    /// `user` or `api_key`.
    pub owner_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdjustWalletBalanceInput {
    pub wallet_id: String,
    pub amount_usd: f64,
    #[serde(default)]
    pub clamp_deduction_to_available_balance: bool,
    #[serde(default)]
    pub batch_context: Option<AdminUserWalletBalanceBatchContext>,
}

pub fn stored_timestamp_unix_secs(value: u64) -> u64 {
    const MILLIS_THRESHOLD: u64 = 10_000_000_000;
    if value >= MILLIS_THRESHOLD {
        value / 1000
    } else {
        value
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdminUserWalletBalanceBatchContext {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub user_id: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PrepareAdminUserWalletBalanceBatchInput {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub target_user_ids: Vec<String>,
    pub missing_user_ids: Vec<String>,
    pub warnings: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredAdminUserWalletBalanceBatch {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub target_user_ids: Vec<String>,
    pub missing_user_ids: Vec<String>,
    pub warnings: Vec<serde_json::Value>,
    pub user_outcomes: std::collections::BTreeMap<String, AdminUserWalletBalanceBatchUserOutcome>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PrepareAdminUserWalletBalanceBatchOutcome {
    Ready(StoredAdminUserWalletBalanceBatch),
    Conflict,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum AdminUserWalletBalanceBatchUserOutcome {
    Succeeded,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AdjustWalletBalanceInBatchInput {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub user_id: String,
    pub adjustment: AdjustWalletBalanceInput,
}
