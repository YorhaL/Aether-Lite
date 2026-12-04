use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdminUserWalletBalanceBatchContext,
    AdminUserWalletBalanceBatchUserOutcome, PrepareAdminUserWalletBalanceBatchInput,
    PrepareAdminUserWalletBalanceBatchOutcome, StoredAdminUserWalletBalanceBatch,
};
use std::collections::BTreeMap;
use std::sync::RwLock;

use async_trait::async_trait;

use super::{
    AdjustWalletBalanceInput, AdminWalletListQuery, StoredAdminWalletListItem,
    StoredAdminWalletListPage, StoredWalletSnapshot, WalletLookupKey, WalletReadRepository,
    WalletWriteRepository,
};
use crate::DataLayerError;

#[derive(Debug, Default)]
pub struct InMemoryWalletRepository {
    batches: RwLock<BTreeMap<(String, String), StoredAdminUserWalletBalanceBatch>>,
    wallets_by_id: RwLock<BTreeMap<String, StoredWalletSnapshot>>,
}

impl InMemoryWalletRepository {
    pub fn seed<I>(items: I) -> Self
    where
        I: IntoIterator<Item = StoredWalletSnapshot>,
    {
        Self {
            batches: RwLock::default(),
            wallets_by_id: RwLock::new(
                items
                    .into_iter()
                    .map(|wallet| (wallet.id.clone(), wallet))
                    .collect(),
            ),
        }
    }

    pub(crate) fn with_wallets_mut<R>(
        &self,
        f: impl FnOnce(&mut BTreeMap<String, StoredWalletSnapshot>) -> R,
    ) -> R {
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        f(&mut wallets)
    }
}

fn current_unix_secs() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

fn update_by_owner(
    wallets: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    matches: impl Fn(&StoredWalletSnapshot) -> bool,
    update: impl FnOnce(&mut StoredWalletSnapshot),
) -> Option<StoredWalletSnapshot> {
    let mut wallets = wallets.write().expect("wallet repo lock");
    let wallet = wallets.values_mut().find(|wallet| matches(wallet))?;
    update(wallet);
    Some(wallet.clone())
}

#[async_trait]
impl WalletReadRepository for InMemoryWalletRepository {
    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        owner_id: &str,
        balance: f64,
        unlimited: bool,
    ) -> Result<
        Option<aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome>,
        DataLayerError,
    > {
        initialize_wallet_with_outcome(
            &self.wallets_by_id,
            Some(owner_id),
            None,
            balance,
            unlimited,
        )
    }

    async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        owner_id: &str,
        balance: f64,
        unlimited: bool,
    ) -> Result<
        Option<aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome>,
        DataLayerError,
    > {
        initialize_wallet_with_outcome(
            &self.wallets_by_id,
            None,
            Some(owner_id),
            balance,
            unlimited,
        )
    }

    async fn find(
        &self,
        key: WalletLookupKey<'_>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(match key {
            WalletLookupKey::WalletId(id) => wallets.get(id).cloned(),
            WalletLookupKey::UserId(id) => wallets
                .values()
                .find(|wallet| wallet.user_id.as_deref() == Some(id))
                .cloned(),
            WalletLookupKey::ApiKeyId(id) => wallets
                .values()
                .find(|wallet| wallet.api_key_id.as_deref() == Some(id))
                .cloned(),
        })
    }

    async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        Ok(update_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.user_id.as_deref() == Some(user_id),
            |wallet| {
                wallet.limit_mode = limit_mode.to_string();
                wallet.updated_at_unix_secs = current_unix_secs();
            },
        ))
    }

    async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        Ok(update_by_owner(
            &self.wallets_by_id,
            |wallet| wallet.api_key_id.as_deref() == Some(api_key_id),
            |wallet| {
                wallet.limit_mode = limit_mode.to_string();
                wallet.updated_at_unix_secs = current_unix_secs();
            },
        ))
    }

    async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        initialize_wallet(
            &self.wallets_by_id,
            Some(user_id),
            None,
            initial_balance_usd,
            unlimited,
        )
    }

    async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        initialize_wallet(
            &self.wallets_by_id,
            None,
            Some(api_key_id),
            initial_balance_usd,
            unlimited,
        )
    }

    async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        Ok(update_snapshot(
            &self.wallets_by_id,
            |wallet| wallet.user_id.as_deref() == Some(user_id),
            balance,
            limit_mode,
            currency,
            status,
            total_consumed,
            updated_at_unix_secs,
        ))
    }

    async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        Ok(update_snapshot(
            &self.wallets_by_id,
            |wallet| wallet.api_key_id.as_deref() == Some(api_key_id),
            balance,
            limit_mode,
            currency,
            status,
            total_consumed,
            updated_at_unix_secs,
        ))
    }

    async fn list_wallets_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(wallets
            .values()
            .filter(|wallet| {
                wallet
                    .user_id
                    .as_ref()
                    .is_some_and(|id| user_ids.contains(id))
            })
            .cloned()
            .collect())
    }

    async fn list_wallets_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        Ok(wallets
            .values()
            .filter(|wallet| {
                wallet
                    .api_key_id
                    .as_ref()
                    .is_some_and(|id| api_key_ids.contains(id))
            })
            .cloned()
            .collect())
    }

    async fn list_admin_wallets(
        &self,
        query: &AdminWalletListQuery,
    ) -> Result<StoredAdminWalletListPage, DataLayerError> {
        let wallets = self.wallets_by_id.read().expect("wallet repo lock");
        let mut items = wallets
            .values()
            .filter(|wallet| {
                query
                    .user_id
                    .as_deref()
                    .is_none_or(|value| wallet.user_id.as_deref() == Some(value))
            })
            .filter(|wallet| {
                query
                    .status
                    .as_deref()
                    .is_none_or(|value| wallet.status == value)
            })
            .filter(|wallet| match query.owner_type.as_deref() {
                Some("user") => wallet.user_id.is_some(),
                Some("api_key") => wallet.api_key_id.is_some(),
                _ => true,
            })
            .map(|wallet| StoredAdminWalletListItem {
                id: wallet.id.clone(),
                user_id: wallet.user_id.clone(),
                api_key_id: wallet.api_key_id.clone(),
                balance: wallet.balance,
                limit_mode: wallet.limit_mode.clone(),
                currency: wallet.currency.clone(),
                status: wallet.status.clone(),
                total_consumed: wallet.total_consumed,
                user_name: None,
                api_key_name: None,
                created_at_unix_ms: None,
                updated_at_unix_secs: Some(wallet.updated_at_unix_secs),
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|item| std::cmp::Reverse(item.updated_at_unix_secs));
        let total = items.len() as u64;
        let items = items
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .collect();
        Ok(StoredAdminWalletListPage { items, total })
    }
}

#[async_trait]
impl WalletWriteRepository for InMemoryWalletRepository {
    async fn delete_wallet_if_unreferenced(
        &self,
        id: &str,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(id, owner, None, None, true)
    }
    async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(&expected.id, owner, Some(expected), None, false)
    }
    async fn restore_wallet_if_snapshot_matches(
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
    }
    async fn delete_provisional_auth_user_wallet(
        &self,
        id: &str,
        user_id: &str,
    ) -> Result<bool, DataLayerError> {
        self.compensate_wallet(id, WalletLookupKey::UserId(user_id), None, None, false)
    }

    async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
        if !input.amount_usd.is_finite() || input.amount_usd == 0.0 {
            return Err(DataLayerError::InvalidInput(
                "wallet adjustment must be finite and non-zero".into(),
            ));
        }
        let mut batches = self.batches.write().expect("wallet batch lock");
        let batch = if let Some(context) = &input.batch_context {
            let batch = batches
                .get_mut(&(
                    context.admin_user_id.clone(),
                    context.idempotency_key.clone(),
                ))
                .ok_or_else(|| {
                    DataLayerError::InvalidInput("admin wallet batch was not prepared".into())
                })?;
            if !batch.target_user_ids.contains(&context.user_id) {
                return Err(DataLayerError::InvalidInput(
                    "user is outside the prepared admin wallet batch".into(),
                ));
            }
            if matches!(
                batch.user_outcomes.get(&context.user_id),
                Some(AdminUserWalletBalanceBatchUserOutcome::Failed(_))
            ) {
                return Ok(None);
            }
            Some(batch)
        } else {
            None
        };
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        let Some(wallet) = wallets.get_mut(&input.wallet_id) else {
            return Ok(None);
        };
        if input
            .batch_context
            .as_ref()
            .is_some_and(|context| wallet.user_id.as_deref() != Some(context.user_id.as_str()))
        {
            return Ok(None);
        }
        if let (Some(context), Some(batch)) = (&input.batch_context, batch.as_ref()) {
            if batch.user_outcomes.contains_key(&context.user_id) {
                return Ok(Some(wallet.clone()));
            }
        }
        let balance = if input.clamp_deduction_to_available_balance && input.amount_usd < 0.0 {
            (wallet.balance + input.amount_usd).max(0.0)
        } else {
            wallet.balance + input.amount_usd
        };
        if !wallet.balance.is_finite() || !balance.is_finite() {
            return Err(DataLayerError::InvalidInput(
                "wallet balance overflow".into(),
            ));
        }
        wallet.balance = balance;
        wallet.updated_at_unix_secs = current_unix_secs();
        if let (Some(context), Some(batch)) = (&input.batch_context, batch) {
            batch.user_outcomes.insert(
                context.user_id.clone(),
                AdminUserWalletBalanceBatchUserOutcome::Succeeded,
            );
        }
        Ok(Some(wallet.clone()))
    }

    async fn prepare_admin_user_wallet_balance_batch(
        &self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, DataLayerError> {
        let mut batches = self.batches.write().expect("wallet batch lock");
        let batch = batches
            .entry((input.admin_user_id.clone(), input.idempotency_key.clone()))
            .or_insert_with(|| StoredAdminUserWalletBalanceBatch {
                admin_user_id: input.admin_user_id,
                idempotency_key: input.idempotency_key,
                request_fingerprint: input.request_fingerprint.clone(),
                target_user_ids: input.target_user_ids,
                missing_user_ids: input.missing_user_ids,
                warnings: input.warnings,
                user_outcomes: BTreeMap::new(),
            });
        Ok(if batch.request_fingerprint == input.request_fingerprint {
            PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch.clone())
        } else {
            PrepareAdminUserWalletBalanceBatchOutcome::Conflict
        })
    }
    async fn get_admin_user_wallet_balance_batch(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, DataLayerError> {
        Ok(self
            .batches
            .read()
            .expect("wallet batch lock")
            .get(&(admin_user_id.to_owned(), idempotency_key.to_owned()))
            .map(|batch| {
                if batch.request_fingerprint == fingerprint {
                    PrepareAdminUserWalletBalanceBatchOutcome::Ready(batch.clone())
                } else {
                    PrepareAdminUserWalletBalanceBatchOutcome::Conflict
                }
            }))
    }
    async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        admin_user_id: &str,
        idempotency_key: &str,
        user_id: &str,
        reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let mut batches = self.batches.write().expect("wallet batch lock");
        let batch = batches
            .get_mut(&(admin_user_id.to_owned(), idempotency_key.to_owned()))
            .ok_or_else(|| {
                DataLayerError::InvalidInput("admin wallet batch was not prepared".into())
            })?;
        if !batch.target_user_ids.iter().any(|id| id == user_id) {
            return Err(DataLayerError::InvalidInput(
                "user is outside the prepared admin wallet batch".into(),
            ));
        }
        Ok(batch
            .user_outcomes
            .entry(user_id.to_owned())
            .or_insert_with(|| AdminUserWalletBalanceBatchUserOutcome::Failed(reason.to_owned()))
            .clone())
    }
    async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, DataLayerError> {
        let mut adjustment = input.adjustment;
        adjustment.batch_context = Some(AdminUserWalletBalanceBatchContext {
            admin_user_id: input.admin_user_id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            user_id: input.user_id.clone(),
        });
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
}

#[allow(clippy::too_many_arguments)]
fn update_snapshot(
    wallets: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    matches: impl Fn(&StoredWalletSnapshot) -> bool,
    balance: f64,
    limit_mode: &str,
    currency: &str,
    status: &str,
    total_consumed: f64,
    updated_at_unix_secs: Option<u64>,
) -> Option<StoredWalletSnapshot> {
    update_by_owner(wallets, matches, |wallet| {
        wallet.balance = balance;
        wallet.limit_mode = limit_mode.to_string();
        wallet.currency = currency.to_string();
        wallet.status = status.to_string();
        wallet.total_consumed = total_consumed;
        wallet.updated_at_unix_secs = updated_at_unix_secs.unwrap_or_else(current_unix_secs);
    })
}

fn initialize_wallet(
    storage: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    balance: f64,
    unlimited: bool,
) -> Result<Option<StoredWalletSnapshot>, DataLayerError> {
    initialize_wallet_with_outcome(storage, user_id, api_key_id, balance, unlimited)
        .map(|value| value.map(|outcome| outcome.wallet))
}

fn initialize_wallet_with_outcome(
    storage: &RwLock<BTreeMap<String, StoredWalletSnapshot>>,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    balance: f64,
    unlimited: bool,
) -> Result<
    Option<aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome>,
    DataLayerError,
> {
    use aether_data_contracts::repository::wallet::InitializeAuthWalletOutcome;
    if !balance.is_finite()
        || user_id.is_some() == api_key_id.is_some()
        || user_id.or(api_key_id).is_none_or(|id| id.trim().is_empty())
    {
        return Err(DataLayerError::InvalidInput(
            "wallet initialization requires a finite balance and exactly one owner".into(),
        ));
    }
    let mut wallets = storage.write().expect("wallet repo lock");
    if let Some(wallet) = wallets
        .values()
        .find(|w| w.user_id.as_deref() == user_id && w.api_key_id.as_deref() == api_key_id)
    {
        return Ok(Some(InitializeAuthWalletOutcome {
            wallet: wallet.clone(),
            created: false,
        }));
    }
    let wallet = StoredWalletSnapshot::new(
        uuid::Uuid::new_v4().to_string(),
        user_id.map(str::to_owned),
        api_key_id.map(str::to_owned),
        balance,
        if unlimited { "unlimited" } else { "finite" }.to_owned(),
        "USD".into(),
        "active".into(),
        0.0,
        current_unix_secs() as i64,
    )?;
    wallets.insert(wallet.id.clone(), wallet.clone());
    Ok(Some(InitializeAuthWalletOutcome {
        wallet,
        created: true,
    }))
}

impl InMemoryWalletRepository {
    fn compensate_wallet(
        &self,
        id: &str,
        owner: WalletLookupKey<'_>,
        expected: Option<&StoredWalletSnapshot>,
        restore: Option<&StoredWalletSnapshot>,
        require_zero: bool,
    ) -> Result<bool, DataLayerError> {
        let mut wallets = self.wallets_by_id.write().expect("wallet repo lock");
        let Some(wallet) = wallets.get(id) else {
            return Ok(false);
        };
        let owner_matches = match owner {
            WalletLookupKey::UserId(owner) => {
                wallet.user_id.as_deref() == Some(owner) && wallet.api_key_id.is_none()
            }
            WalletLookupKey::ApiKeyId(owner) => {
                wallet.api_key_id.as_deref() == Some(owner) && wallet.user_id.is_none()
            }
            WalletLookupKey::WalletId(_) => {
                return Err(DataLayerError::InvalidInput(
                    "wallet compensation requires explicit owner".into(),
                ))
            }
        };
        if !owner_matches
            || expected.is_some_and(|value| value != wallet)
            || (require_zero && wallet.balance != 0.0)
        {
            return Ok(false);
        }
        if let Some(before) = restore {
            if !before.balance.is_finite() || !before.total_consumed.is_finite() {
                return Err(DataLayerError::InvalidInput(
                    "invalid wallet restoration snapshot".into(),
                ));
            }
            wallets.insert(id.to_owned(), before.clone());
        } else {
            if wallet.total_consumed != 0.0 {
                return Ok(false);
            }
            wallets.remove(id);
        }
        Ok(true)
    }
}
