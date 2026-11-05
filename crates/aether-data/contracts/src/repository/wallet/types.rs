use async_trait::async_trait;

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
    ) -> Result<Self, crate::DataLayerError> {
        if id.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet.id is empty".to_string(),
            ));
        }
        if limit_mode.trim().is_empty() || currency.trim().is_empty() || status.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet state is incomplete".to_string(),
            ));
        }
        if !balance.is_finite() || !total_consumed.is_finite() {
            return Err(crate::DataLayerError::UnexpectedValue(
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
                crate::DataLayerError::UnexpectedValue(
                    "wallet.updated_at_unix_secs is negative".to_string(),
                )
            })?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AdminWalletListQuery {
    pub user_id: Option<String>,
    pub status: Option<String>,
    pub owner_type: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredAdminWalletListItem {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub balance: f64,
    pub limit_mode: String,
    pub currency: String,
    pub status: String,
    pub total_consumed: f64,
    pub user_name: Option<String>,
    pub api_key_name: Option<String>,
    pub created_at_unix_ms: Option<u64>,
    pub updated_at_unix_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct StoredAdminWalletListPage {
    pub items: Vec<StoredAdminWalletListItem>,
    pub total: u64,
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

#[async_trait]
pub trait WalletReadRepository: Send + Sync {
    async fn find(
        &self,
        key: WalletLookupKey<'_>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    /// Atomically initialize a user wallet and report whether this call won
    /// the create race. Implementations that cannot provide the creation bit
    /// must fail explicitly; callers use it to decide whether compensation is
    /// allowed during an aggregate import rollback.
    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, crate::DataLayerError>;

    async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    /// Atomically initialize an API-key wallet and report whether this call
    /// created the row. See the user-wallet variant for the rollback contract.
    async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, crate::DataLayerError>;

    #[allow(clippy::too_many_arguments)]
    async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    #[allow(clippy::too_many_arguments)]
    async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_wallets_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_wallets_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_admin_wallets(
        &self,
        query: &AdminWalletListQuery,
    ) -> Result<StoredAdminWalletListPage, crate::DataLayerError>;
}

#[async_trait]
pub trait WalletWriteRepository: Send + Sync {
    async fn delete_wallet_if_unreferenced(
        &self,
        wallet_id: &str,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;
    async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;
    async fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;
    async fn delete_provisional_auth_user_wallet(
        &self,
        wallet_id: &str,
        user_id: &str,
    ) -> Result<bool, crate::DataLayerError>;
    async fn prepare_admin_user_wallet_balance_batch(
        &self,
        _input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, crate::DataLayerError>;
    async fn get_admin_user_wallet_balance_batch(
        &self,
        _admin_user_id: &str,
        _idempotency_key: &str,
        _request_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, crate::DataLayerError>;
    async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        _input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, crate::DataLayerError>;
    async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        _admin_user_id: &str,
        _idempotency_key: &str,
        _user_id: &str,
        _reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, crate::DataLayerError>;
    async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;
}

pub trait WalletRepository: WalletReadRepository + WalletWriteRepository + Send + Sync {}

impl<T> WalletRepository for T where T: WalletReadRepository + WalletWriteRepository + Send + Sync {}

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
