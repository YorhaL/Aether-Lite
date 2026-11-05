use crate::{AppState, GatewayError};
use aether_data::repository::wallet::AdjustWalletBalanceInBatchInput;
use aether_data::repository::wallet::AdminUserWalletBalanceBatchUserOutcome;
use aether_data::repository::wallet::PrepareAdminUserWalletBalanceBatchInput;
use aether_data::repository::wallet::PrepareAdminUserWalletBalanceBatchOutcome;
use aether_data::repository::wallet::StoredAdminUserWalletBalanceBatch;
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

    pub(crate) async fn get_admin_user_wallet_balance_batch(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        request_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, GatewayError> {
        self.data
            .get_admin_user_wallet_balance_batch(
                admin_user_id,
                idempotency_key,
                request_fingerprint,
            )
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))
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

    pub(crate) async fn admin_adjust_wallet_balance(
        &self,
        wallet_id: &str,
        amount_usd: f64,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some(wallet) = guard.get_mut(wallet_id) else {
                return Ok(None);
            };
            wallet.balance += amount_usd;
            wallet.updated_at_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
            let wallet = wallet.clone();
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let result = self
            .data
            .adjust_wallet_balance(aether_data::repository::wallet::AdjustWalletBalanceInput {
                clamp_deduction_to_available_balance: false,
                batch_context: None,
                wallet_id: wallet_id.to_string(),
                amount_usd,
            })
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if result.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(result)
    }
}
