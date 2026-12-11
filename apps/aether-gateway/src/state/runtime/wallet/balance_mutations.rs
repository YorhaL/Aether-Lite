use crate::{AppState, GatewayError};
use aether_db::repository::wallet::AdjustWalletBalanceInBatchInput;
use aether_db::repository::wallet::AdminUserWalletBalanceBatchUserOutcome;
use aether_db::repository::wallet::PrepareAdminUserWalletBalanceBatchInput;
use aether_db::repository::wallet::PrepareAdminUserWalletBalanceBatchOutcome;
use aether_db::repository::wallet::StoredAdminUserWalletBalanceBatch;
use std::collections::BTreeMap;

impl AppState {
    pub(crate) async fn prepare_admin_user_wallet_balance_batch(
        &self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, GatewayError> {
        self.data
            .prepare_admin_user_wallet_balance_batch(input)
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?
            .ok_or_else(|| {
                GatewayError::Internal("admin wallet batch storage is unavailable".to_string())
            })
    }

    pub(crate) async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, GatewayError> {
        self.data
            .adjust_admin_user_wallet_balance_batch_user(input)
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?
            .ok_or_else(|| {
                GatewayError::Internal("admin wallet batch storage is unavailable".to_string())
            })
    }

    pub(crate) async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        user_id: &str,
        reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, GatewayError> {
        self.data
            .record_admin_user_wallet_balance_batch_failure(
                admin_user_id,
                idempotency_key,
                user_id,
                reason,
            )
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?
            .ok_or_else(|| {
                GatewayError::Internal("admin wallet batch storage is unavailable".to_string())
            })
    }
}
