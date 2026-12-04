use std::time::Duration;

use crate::{AppState, GatewayError};

const USER_RUNTIME_JSON_CACHE_TTL: Duration = Duration::from_secs(30);

impl AppState {
    pub(crate) async fn read_user_model_capability_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        #[cfg(test)]
        if let Some(store) = self.auth_user_model_capability_store.as_ref() {
            if let Some(settings) = store
                .lock()
                .expect("auth user model capability store should lock")
                .get(user_id)
                .cloned()
            {
                return Ok(Some(settings));
            }
        }

        let cache_key = user_id.to_string();
        self.user_model_capability_settings_cache
            .get_or_load(cache_key, USER_RUNTIME_JSON_CACHE_TTL, || async move {
                Ok(self
                    .data
                    .find_export_user_by_id(user_id)
                    .await
                    .map_err(|err| GatewayError::Internal(err.to_string()))?
                    .and_then(|user| user.model_capability_settings))
            })
            .await
    }

    pub(crate) async fn update_user_model_capability_settings(
        &self,
        user_id: &str,
        settings: Option<serde_json::Value>,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_user_model_capability_store.as_ref() {
            let mut guard = store
                .lock()
                .expect("auth user model capability store should lock");
            match settings {
                Some(value) => {
                    guard.insert(user_id.to_string(), value.clone());
                    return Ok(Some(value));
                }
                None => {
                    guard.remove(user_id);
                    return Ok(None);
                }
            }
        }

        self.data
            .update_user_model_capability_settings(user_id, settings)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_user_feature_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        let cache_key = user_id.to_string();
        self.user_feature_settings_cache
            .get_or_load(cache_key, USER_RUNTIME_JSON_CACHE_TTL, || async move {
                self.data
                    .read_user_feature_settings(user_id)
                    .await
                    .map_err(|err| GatewayError::Internal(err.to_string()))
            })
            .await
    }

    pub(crate) async fn update_user_feature_settings(
        &self,
        user_id: &str,
        settings: Option<serde_json::Value>,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let updated = self
            .data
            .update_user_feature_settings(user_id, settings)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if updated.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(updated)
    }

    pub(crate) async fn find_active_provider_name(
        &self,
        provider_id: &str,
    ) -> Result<Option<String>, GatewayError> {
        self.data
            .find_active_provider_name(provider_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let balance = if unlimited {
                0.0
            } else {
                initial_balance_usd.max(0.0)
            };
            let now_unix_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let wallet = aether_data::repository::wallet::StoredWalletSnapshot::new(
                uuid::Uuid::new_v4().to_string(),
                Some(user_id.to_string()),
                None,
                balance,
                if unlimited {
                    "unlimited".to_string()
                } else {
                    "finite".to_string()
                },
                "USD".to_string(),
                "active".to_string(),
                0.0,
                now_unix_secs,
            )
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
            store
                .lock()
                .expect("auth wallet store should lock")
                .insert(wallet.id.clone(), wallet.clone());
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .initialize_auth_user_wallet(user_id, initial_balance_usd, unlimited)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }

    pub(crate) async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_balance_usd: f64,
        unlimited: bool,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let balance = if unlimited {
                0.0
            } else {
                initial_balance_usd.max(0.0)
            };
            let now_unix_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let wallet = aether_data::repository::wallet::StoredWalletSnapshot::new(
                uuid::Uuid::new_v4().to_string(),
                None,
                Some(api_key_id.to_string()),
                balance,
                if unlimited {
                    "unlimited".to_string()
                } else {
                    "finite".to_string()
                },
                "USD".to_string(),
                "active".to_string(),
                0.0,
                now_unix_secs,
            )
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
            store
                .lock()
                .expect("auth wallet store should lock")
                .insert(wallet.id.clone(), wallet.clone());
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .initialize_auth_api_key_wallet(api_key_id, initial_balance_usd, unlimited)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }

    pub(crate) async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some((wallet_id, wallet)) = guard
                .iter_mut()
                .find(|(_, wallet)| wallet.user_id.as_deref() == Some(user_id))
            else {
                return Ok(None);
            };
            let _ = wallet_id;
            wallet.limit_mode = limit_mode.to_string();
            wallet.updated_at_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
            let wallet = wallet.clone();
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .update_auth_user_wallet_limit_mode(user_id, limit_mode)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }

    pub(crate) async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some((wallet_id, wallet)) = guard
                .iter_mut()
                .find(|(_, wallet)| wallet.api_key_id.as_deref() == Some(api_key_id))
            else {
                return Ok(None);
            };
            let _ = wallet_id;
            wallet.limit_mode = limit_mode.to_string();
            wallet.updated_at_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
            let wallet = wallet.clone();
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .update_auth_api_key_wallet_limit_mode(api_key_id, limit_mode)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some((_, wallet)) = guard
                .iter_mut()
                .find(|(_, wallet)| wallet.user_id.as_deref() == Some(user_id))
            else {
                return Ok(None);
            };
            wallet.balance = balance;
            wallet.limit_mode = limit_mode.to_string();
            wallet.currency = currency.to_string();
            wallet.status = status.to_string();
            wallet.total_consumed = total_consumed;
            if let Some(updated_at_unix_secs) = updated_at_unix_secs {
                wallet.updated_at_unix_secs = updated_at_unix_secs;
            }
            let wallet = wallet.clone();
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .update_auth_user_wallet_snapshot(
                user_id,
                balance,
                limit_mode,
                currency,
                status,
                total_consumed,
                updated_at_unix_secs,
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_consumed: f64,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<Option<aether_data::repository::wallet::StoredWalletSnapshot>, GatewayError> {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some((_, wallet)) = guard
                .iter_mut()
                .find(|(_, wallet)| wallet.api_key_id.as_deref() == Some(api_key_id))
            else {
                return Ok(None);
            };
            wallet.balance = balance;
            wallet.limit_mode = limit_mode.to_string();
            wallet.currency = currency.to_string();
            wallet.status = status.to_string();
            wallet.total_consumed = total_consumed;
            if let Some(updated_at_unix_secs) = updated_at_unix_secs {
                wallet.updated_at_unix_secs = updated_at_unix_secs;
            }
            let wallet = wallet.clone();
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(Some(wallet));
        }

        let wallet = self
            .data
            .update_auth_api_key_wallet_snapshot(
                api_key_id,
                balance,
                limit_mode,
                currency,
                status,
                total_consumed,
                updated_at_unix_secs,
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if wallet.is_some() {
            self.invalidate_auth_context_cache();
        }
        Ok(wallet)
    }
}

impl AppState {
    pub(crate) async fn delete_wallet_if_unreferenced(
        &self,
        wallet_id: &str,
        owner: aether_data::repository::wallet::WalletLookupKey<'_>,
    ) -> Result<bool, GatewayError> {
        if wallet_id.trim().is_empty() {
            return Ok(false);
        }

        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let owner_matches =
                |wallet: &aether_data::repository::wallet::StoredWalletSnapshot| match owner {
                    aether_data::repository::wallet::WalletLookupKey::UserId(user_id) => {
                        !user_id.trim().is_empty()
                            && wallet.id == wallet_id
                            && wallet.user_id.as_deref() == Some(user_id)
                            && wallet.api_key_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id) => {
                        !api_key_id.trim().is_empty()
                            && wallet.id == wallet_id
                            && wallet.api_key_id.as_deref() == Some(api_key_id)
                            && wallet.user_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::WalletId(_) => false,
                };
            if matches!(
                owner,
                aether_data::repository::wallet::WalletLookupKey::WalletId(_)
            ) {
                return Err(GatewayError::Internal(
                    "wallet compensation requires an explicit user or API-key owner".to_string(),
                ));
            }
            let wallet = store
                .lock()
                .expect("auth wallet store should lock")
                .values()
                .find(|wallet| owner_matches(wallet))
                .cloned();
            let Some(wallet) = wallet else {
                return Ok(false);
            };
            let untouched = wallet.balance == 0.0
                && wallet.total_consumed == 0.0
                && matches!(wallet.limit_mode.as_str(), "finite" | "unlimited")
                && wallet.currency == "USD"
                && wallet.status == "active";
            if !untouched {
                return Ok(false);
            }
            let mut wallets = store.lock().expect("auth wallet store should lock");
            if !wallets
                .get(&wallet.id)
                .is_some_and(|current| owner_matches(current))
            {
                return Ok(false);
            }
            let removed = wallets.remove(&wallet.id).is_some();
            if removed {
                self.invalidate_auth_context_cache();
            }
            return Ok(removed);
        }

        self.data
            .delete_wallet_if_unreferenced(wallet_id, owner)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}

impl AppState {
    pub(crate) async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &aether_data::repository::wallet::StoredWalletSnapshot,
        owner: aether_data::repository::wallet::WalletLookupKey<'_>,
    ) -> Result<bool, GatewayError> {
        if expected.id.trim().is_empty() {
            return Ok(false);
        }

        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let owner_matches =
                |wallet: &aether_data::repository::wallet::StoredWalletSnapshot| match owner {
                    aether_data::repository::wallet::WalletLookupKey::UserId(user_id) => {
                        !user_id.trim().is_empty()
                            && wallet.id == expected.id
                            && wallet.user_id.as_deref() == Some(user_id)
                            && wallet.api_key_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id) => {
                        !api_key_id.trim().is_empty()
                            && wallet.id == expected.id
                            && wallet.api_key_id.as_deref() == Some(api_key_id)
                            && wallet.user_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::WalletId(_) => false,
                };
            if matches!(
                owner,
                aether_data::repository::wallet::WalletLookupKey::WalletId(_)
            ) {
                return Err(GatewayError::Internal(
                    "wallet compensation requires an explicit user or API-key owner".to_string(),
                ));
            }
            let current = store
                .lock()
                .expect("auth wallet store should lock")
                .values()
                .find(|wallet| owner_matches(wallet))
                .cloned();
            if current.as_ref() != Some(expected) {
                return Ok(false);
            }
            let mut wallets = store.lock().expect("auth wallet store should lock");
            if wallets
                .get(&expected.id)
                .is_some_and(|current| owner_matches(current) && current == expected)
            {
                let removed = wallets.remove(&expected.id).is_some();
                if removed {
                    self.invalidate_auth_context_cache();
                }
                return Ok(removed);
            }
            return Ok(false);
        }

        self.data
            .delete_wallet_if_snapshot_matches_and_unreferenced(expected, owner)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}

impl AppState {
    pub(crate) async fn restore_wallet_if_snapshot_matches(
        &self,
        before: &aether_data::repository::wallet::StoredWalletSnapshot,
        after: &aether_data::repository::wallet::StoredWalletSnapshot,
        owner: aether_data::repository::wallet::WalletLookupKey<'_>,
    ) -> Result<bool, GatewayError> {
        if before.id.trim().is_empty() || after.id.trim().is_empty() {
            return Ok(false);
        }
        if before.id != after.id {
            return Err(GatewayError::Internal(
                "wallet restore snapshots must reference the same wallet".to_string(),
            ));
        }

        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let owner_matches =
                |wallet: &aether_data::repository::wallet::StoredWalletSnapshot| match owner {
                    aether_data::repository::wallet::WalletLookupKey::UserId(user_id) => {
                        !user_id.trim().is_empty()
                            && wallet.user_id.as_deref() == Some(user_id)
                            && wallet.api_key_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id) => {
                        !api_key_id.trim().is_empty()
                            && wallet.api_key_id.as_deref() == Some(api_key_id)
                            && wallet.user_id.is_none()
                    }
                    aether_data::repository::wallet::WalletLookupKey::WalletId(_) => false,
                };
            if matches!(
                owner,
                aether_data::repository::wallet::WalletLookupKey::WalletId(_)
            ) {
                return Err(GatewayError::Internal(
                    "wallet restore requires an explicit user or API-key owner".to_string(),
                ));
            }
            if !owner_matches(before) || !owner_matches(after) {
                return Ok(false);
            }
            let mut guard = store.lock().expect("auth wallet store should lock");
            let Some(current) = guard.get(&after.id) else {
                return Ok(false);
            };
            if current != after {
                return Ok(false);
            }
            guard.insert(before.id.clone(), before.clone());
            drop(guard);
            self.invalidate_auth_context_cache();
            return Ok(true);
        }

        let restored = self
            .data
            .restore_wallet_if_snapshot_matches(before, after, owner)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if restored {
            self.invalidate_auth_context_cache();
        }
        Ok(restored)
    }
}

impl AppState {
    pub(crate) async fn rollback_provisional_auth_user(
        &self,
        user_id: &str,
    ) -> Result<(), GatewayError> {
        self.rollback_provisional_auth_user_with_wallet(user_id, None)
            .await
    }
}

impl AppState {
    pub(crate) async fn rollback_provisional_auth_user_with_wallet(
        &self,
        user_id: &str,
        wallet_id: Option<&str>,
    ) -> Result<(), GatewayError> {
        if wallet_id.is_some_and(|wallet_id| wallet_id.trim().is_empty()) {
            return Err(GatewayError::Internal(
                "wallet compensation wallet id cannot be empty".to_string(),
            ));
        }
        // Keep this ordering: wallets reference the user with SET NULL, so
        // purge the guarded provisioning wallet before deleting its owner.

        self.data
            .rollback_provisional_auth_user_with_wallet(user_id, wallet_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        Ok(())
    }
}
impl AppState {
    pub(crate) async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<aether_data::repository::wallet::InitializeAuthWalletOutcome>, GatewayError>
    {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            if user_id.trim().is_empty() {
                return Err(GatewayError::Internal(
                    "user id is required to initialize a wallet".to_string(),
                ));
            }
            if !initial_gift_usd.is_finite() {
                return Err(GatewayError::Internal(
                    "initial gift amount must be finite".to_string(),
                ));
            }
            let gift_balance = if unlimited {
                0.0
            } else {
                initial_gift_usd.max(0.0)
            };
            let now_unix_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let wallet = aether_data::repository::wallet::StoredWalletSnapshot::new(
                uuid::Uuid::new_v4().to_string(),
                Some(user_id.to_string()),
                None,
                gift_balance,
                if unlimited {
                    "unlimited".to_string()
                } else {
                    "finite".to_string()
                },
                "USD".to_string(),
                "active".to_string(),
                0.0,
                now_unix_secs,
            )
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
            let mut wallets = store.lock().expect("auth wallet store should lock");
            if let Some(existing) = wallets.values().find(|existing| {
                existing.user_id.as_deref() == Some(user_id) && existing.api_key_id.is_none()
            }) {
                return Ok(Some(
                    aether_data::repository::wallet::InitializeAuthWalletOutcome {
                        wallet: existing.clone(),
                        created: false,
                    },
                ));
            }
            wallets.insert(wallet.id.clone(), wallet.clone());
            drop(wallets);

            self.invalidate_auth_context_cache();
            return Ok(Some(
                aether_data::repository::wallet::InitializeAuthWalletOutcome {
                    wallet,
                    created: true,
                },
            ));
        }

        self.data
            .initialize_auth_user_wallet_with_outcome(user_id, initial_gift_usd, unlimited)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
impl AppState {
    pub(crate) async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<aether_data::repository::wallet::InitializeAuthWalletOutcome>, GatewayError>
    {
        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            if api_key_id.trim().is_empty() {
                return Err(GatewayError::Internal(
                    "api key id is required to initialize a wallet".to_string(),
                ));
            }
            if !initial_gift_usd.is_finite() {
                return Err(GatewayError::Internal(
                    "initial gift amount must be finite".to_string(),
                ));
            }
            let gift_balance = if unlimited {
                0.0
            } else {
                initial_gift_usd.max(0.0)
            };
            let now_unix_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let wallet = aether_data::repository::wallet::StoredWalletSnapshot::new(
                uuid::Uuid::new_v4().to_string(),
                None,
                Some(api_key_id.to_string()),
                gift_balance,
                if unlimited {
                    "unlimited".to_string()
                } else {
                    "finite".to_string()
                },
                "USD".to_string(),
                "active".to_string(),
                0.0,
                now_unix_secs,
            )
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
            let mut wallets = store.lock().expect("auth wallet store should lock");
            if let Some(existing) = wallets.values().find(|existing| {
                existing.api_key_id.as_deref() == Some(api_key_id) && existing.user_id.is_none()
            }) {
                return Ok(Some(
                    aether_data::repository::wallet::InitializeAuthWalletOutcome {
                        wallet: existing.clone(),
                        created: false,
                    },
                ));
            }
            wallets.insert(wallet.id.clone(), wallet.clone());
            drop(wallets);
            self.invalidate_auth_context_cache();
            return Ok(Some(
                aether_data::repository::wallet::InitializeAuthWalletOutcome {
                    wallet,
                    created: true,
                },
            ));
        }

        self.data
            .initialize_auth_api_key_wallet_with_outcome(api_key_id, initial_gift_usd, unlimited)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
