use super::{
    read_decision_trace, read_provider_transport_snapshot, read_request_candidate_trace,
    AdjustWalletBalanceInput, AdminWalletListQuery, AnnouncementListQuery, BackgroundTaskListQuery,
    BackgroundTaskSummary, BillingModelContextCacheKey, BillingModelContextCacheState,
    BillingModelContextInflightState, CreateAnnouncementRecord, DataLayerError,
    DatabaseMaintenanceSummary, DecisionTrace, GatewayDataState, GatewayProviderTransportSnapshot,
    RequestAuditBundle, RequestCandidateTrace, StoredAdminWalletListPage, StoredAnnouncement,
    StoredAnnouncementPage, StoredBackgroundTaskEvent, StoredBackgroundTaskRun,
    StoredBackgroundTaskRunPage, StoredBillingModelContext, StoredRequestUsageAudit,
    StoredUsageSettlement, StoredUserAuthRecord, StoredUserExportRow, StoredUserSummary,
    StoredWalletSnapshot, UpdateAnnouncementRecord, UpsertBackgroundTaskEvent,
    UpsertBackgroundTaskRun, UpsertUsageRecord, UsageSettlementInput, WalletLookupKey,
};
use aether_db::repository::candidates::RequestCandidateWriteRepository as _;
use aether_db::repository::usage::{
    PendingUsageCleanupSummary, StoredUsageDailyActualCostRollup, StoredUsageDailySummary,
    UsageAuditListQuery, UsageCleanupExecutionMode, UsageCleanupSummary, UsageCleanupTargets,
    UsageCleanupWindow, UsageCounterFlushSummary, UsageCounterHealthSnapshot,
    UsageCounterPendingHealthSnapshot, UsageDailyActualCostRollupQuery, UsageDailyHeatmapQuery,
};
use aether_db::repository::wallet::AdjustWalletBalanceInBatchInput;
use aether_db::repository::wallet::AdminUserWalletBalanceBatchUserOutcome;
use aether_db::repository::wallet::PrepareAdminUserWalletBalanceBatchInput;
use aether_db::repository::wallet::PrepareAdminUserWalletBalanceBatchOutcome;
use aether_runtime_state::RuntimeQueueStore;
use std::time::{Duration, Instant};
use tokio::time::timeout;

fn normalize_billing_context_cache_part(value: &str) -> String {
    value.trim().to_string()
}

fn normalize_optional_billing_context_cache_part(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

enum BillingModelContextInflightRegistration<'a> {
    Leader(BillingModelContextInflightGuard<'a>),
    Follower(std::sync::Arc<BillingModelContextInflightState>),
    Saturated,
}

struct BillingModelContextInflightGuard<'a> {
    state: &'a GatewayDataState,
    key: Option<BillingModelContextCacheKey>,
    inflight_state: std::sync::Arc<BillingModelContextInflightState>,
    admission: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl<'a> BillingModelContextInflightGuard<'a> {
    fn new(
        state: &'a GatewayDataState,
        key: BillingModelContextCacheKey,
        inflight_state: std::sync::Arc<BillingModelContextInflightState>,
        admission: tokio::sync::OwnedSemaphorePermit,
    ) -> Self {
        Self {
            state,
            key: Some(key),
            inflight_state,
            admission: Some(admission),
        }
    }

    fn epoch(&self) -> u64 {
        self.inflight_state.epoch
    }

    fn finish(&mut self, error: Option<DataLayerError>) {
        let removed = self.key.take().and_then(|key| {
            self.state.finish_billing_model_context_inflight(
                &key,
                &self.inflight_state,
                self.admission.take(),
            )
        });
        self.admission.take();
        if let Some(removed) = removed {
            removed.complete(error.map_or(Ok(()), Err));
        }
    }
}

impl Drop for BillingModelContextInflightGuard<'_> {
    fn drop(&mut self) {
        self.finish(None);
    }
}

impl BillingModelContextInflightState {
    fn complete(&self, result: Result<(), DataLayerError>) {
        if self.completion.set(result).is_ok() {
            self.notify.notify_waiters();
        }
    }

    async fn wait(&self) -> Result<(), DataLayerError> {
        loop {
            if let Some(result) = self.completion.get() {
                return result.clone();
            }

            let mut notified = Box::pin(self.notify.notified());
            notified.as_mut().enable();
            if let Some(result) = self.completion.get() {
                return result.clone();
            }
            notified.await;
        }
    }
}

impl Default for BillingModelContextCacheState {
    fn default() -> Self {
        Self {
            entries: aether_common::cache::ExpiringMap::default(),
            inflight: std::sync::Mutex::new(std::collections::HashMap::new()),
            epoch: std::sync::atomic::AtomicU64::new(0),
            mutation: std::sync::Mutex::new(()),
            admission: std::sync::Arc::new(tokio::sync::Semaphore::new(
                GatewayDataState::BILLING_MODEL_CONTEXT_CACHE_MAX_INFLIGHT,
            )),
        }
    }
}

impl GatewayDataState {
    const MAINTENANCE_POOL_IDLE_RESERVE_ENV: &'static str =
        "AETHER_GATEWAY_MAINTENANCE_POOL_IDLE_RESERVE";
    const MAINTENANCE_POOL_PRESSURE_MAX_DEFER: Duration = Duration::from_secs(30);
    const BILLING_MODEL_CONTEXT_CACHE_TTL: Duration = Duration::from_secs(30);
    const BILLING_MODEL_CONTEXT_CACHE_MAX_ENTRIES: usize = 4096;
    const BILLING_MODEL_CONTEXT_CACHE_MAX_INFLIGHT: usize = 4096;
    #[cfg(not(test))]
    const BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT: Duration = Duration::from_secs(10);
    #[cfg(test)]
    const BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT: Duration = Duration::from_millis(100);

    pub(crate) fn database_pool_summary(&self) -> Option<aether_db::DatabasePoolSummary> {
        self.pg()
            .map(aether_db::PostgresBackend::database_pool_summary)
    }

    pub(crate) fn database_pool_summary_under_maintenance_pressure(
        summary: &aether_db::DatabasePoolSummary,
    ) -> bool {
        summary.checked_out > 0
            && Self::database_pool_available_capacity(summary)
                <= Self::maintenance_pool_idle_reserve(summary)
    }

    pub(crate) fn database_pool_summary_under_usage_worker_pressure(
        summary: &aether_db::DatabasePoolSummary,
    ) -> bool {
        summary.checked_out > 0
            && Self::database_pool_available_capacity(summary)
                <= Self::usage_worker_pool_idle_reserve(summary)
    }

    fn database_pool_available_capacity(summary: &aether_db::DatabasePoolSummary) -> usize {
        let unopened = (summary.max_connections as usize).saturating_sub(summary.pool_size);
        summary.idle.saturating_add(unopened)
    }

    pub(crate) fn maintenance_pool_idle_reserve(summary: &aether_db::DatabasePoolSummary) -> usize {
        if let Some(override_value) = std::env::var(Self::MAINTENANCE_POOL_IDLE_RESERVE_ENV)
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
        {
            return override_value;
        }

        let max_connections = summary.max_connections as usize;
        if max_connections == 0 {
            return 0;
        }

        let ten_percent_ceil = (max_connections + 9) / 10;
        ten_percent_ceil.clamp(2, 10).min(max_connections)
    }

    fn usage_worker_pool_idle_reserve(summary: &aether_db::DatabasePoolSummary) -> usize {
        if summary.max_connections <= 1 {
            return 0;
        }
        1
    }

    pub(crate) fn should_defer_maintenance_for_pool_pressure_state(
        pool_under_pressure: bool,
        deferred_since: &mut Option<Instant>,
    ) -> bool {
        if !pool_under_pressure {
            *deferred_since = None;
            return false;
        }

        let now = Instant::now();
        let since = deferred_since.get_or_insert(now);
        if now.duration_since(*since) >= Self::MAINTENANCE_POOL_PRESSURE_MAX_DEFER {
            *deferred_since = None;
            return false;
        }

        true
    }

    #[allow(dead_code)]
    pub(crate) async fn upsert_usage(
        &self,
        usage: UpsertUsageRecord,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "usage_upsert",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::usage) {
                    Some(repository) => repository.upsert(usage).await.map(Some),
                    None => Ok(None),
                }
            },
        )
        .await
    }

    pub(crate) async fn upsert_first_byte_usage(
        &self,
        usage: UpsertUsageRecord,
    ) -> Result<(), DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "usage_first_byte_upsert",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::usage) {
                    Some(repository) => repository.upsert_first_byte(usage).await,
                    None => Ok(()),
                }
            },
        )
        .await
    }

    pub(crate) async fn upsert_first_byte_usage_many(
        &self,
        usages: Vec<UpsertUsageRecord>,
    ) -> Result<(), DataLayerError> {
        if usages.is_empty() {
            return Ok(());
        }
        crate::request_diagnostics::observe_db_operation(
            "usage_first_byte_upsert_batch",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::usage) {
                    Some(repository) => repository.upsert_first_byte_many(usages).await,
                    None => Ok(()),
                }
            },
        )
        .await
    }

    pub(crate) async fn upsert_pending_usage_many(
        &self,
        usages: Vec<UpsertUsageRecord>,
    ) -> Result<(), DataLayerError> {
        if usages.is_empty() {
            return Ok(());
        }
        crate::request_diagnostics::observe_db_operation(
            "usage_pending_upsert_batch",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::usage) {
                    Some(repository) => repository.upsert_pending_many(usages).await,
                    None => Ok(()),
                }
            },
        )
        .await
    }

    pub(crate) async fn list_export_users(
        &self,
    ) -> Result<Vec<StoredUserExportRow>, DataLayerError> {
        let rows = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.list_export_users().await,
            None => Ok(Vec::new()),
        }?;
        self.enrich_user_export_rows(rows).await
    }

    pub(crate) async fn list_export_users_page(
        &self,
        query: &aether_db::repository::users::UserExportListQuery,
    ) -> Result<Vec<StoredUserExportRow>, DataLayerError> {
        let rows = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.list_export_users_page(query).await,
            None => Ok(Vec::new()),
        }?;
        self.enrich_user_export_rows(rows).await
    }

    pub(crate) async fn find_export_user_by_id(
        &self,
        user_id: &str,
    ) -> Result<Option<StoredUserExportRow>, DataLayerError> {
        let row = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.find_export_user_by_id(user_id).await,
            None => Ok(None),
        }?;
        Ok(self
            .enrich_user_export_rows(row.into_iter().collect())
            .await?
            .into_iter()
            .next())
    }

    pub(crate) async fn read_user_feature_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<serde_json::Value>, DataLayerError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        if let Some(user) = self.find_export_user_by_id(user_id).await? {
            return Ok(user.feature_settings);
        }
        Ok(None)
    }

    pub(crate) async fn list_non_admin_export_users(
        &self,
    ) -> Result<Vec<StoredUserExportRow>, DataLayerError> {
        let rows = match self.pg().map(aether_db::PostgresBackend::users) {
            Some(repository) => repository.list_non_admin_export_users().await,
            None => Ok(Vec::new()),
        }?;
        self.enrich_user_export_rows(rows).await
    }

    pub(crate) fn usage_worker_queue(&self) -> Option<std::sync::Arc<dyn RuntimeQueueStore>> {
        self.usage_worker_queue.clone()
    }

    pub(crate) async fn find_billing_model_context(
        &self,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        global_model_name: &str,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        let key = BillingModelContextCacheKey::ByGlobalModelName {
            provider_id: normalize_billing_context_cache_part(provider_id),
            provider_api_key_id: normalize_optional_billing_context_cache_part(provider_api_key_id),
            global_model_name: normalize_billing_context_cache_part(global_model_name),
        };
        if let Some(value) = self.cached_billing_model_context(&key) {
            return Ok(value);
        }
        loop {
            match self.register_billing_model_context_inflight(&key) {
                BillingModelContextInflightRegistration::Saturated => {
                    return Err(DataLayerError::TimedOut(format!(
                        "billing model context cache admission saturated for {key:?}"
                    )));
                }
                BillingModelContextInflightRegistration::Follower(inflight_state) => {
                    match timeout(
                        Self::BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT,
                        inflight_state.wait(),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return Err(error),
                        Err(_) => self.expire_billing_model_context_inflight(&key, &inflight_state),
                    }
                    if let Some(value) = self.cached_billing_model_context(&key) {
                        return Ok(value);
                    }
                    continue;
                }
                BillingModelContextInflightRegistration::Leader(mut guard) => {
                    if let Some(value) = self.cached_billing_model_context(&key) {
                        return Ok(value);
                    }
                    let load_epoch = guard.epoch();
                    let result = match timeout(
                        Self::BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT,
                        self.load_billing_model_context_by_name(
                            key,
                            provider_id,
                            provider_api_key_id,
                            global_model_name,
                            load_epoch,
                            &guard.inflight_state,
                        ),
                    )
                    .await
                    {
                        Ok(result) => result,
                        Err(_) => Err(DataLayerError::TimedOut(
                            "billing model context load timed out".to_string(),
                        )),
                    };
                    guard.finish(result.as_ref().err().cloned());
                    return result;
                }
            }
        }
    }

    pub(crate) async fn find_billing_model_context_by_model_id(
        &self,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        model_id: &str,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        let key = BillingModelContextCacheKey::ByModelId {
            provider_id: normalize_billing_context_cache_part(provider_id),
            provider_api_key_id: normalize_optional_billing_context_cache_part(provider_api_key_id),
            model_id: normalize_billing_context_cache_part(model_id),
        };
        if let Some(value) = self.cached_billing_model_context(&key) {
            return Ok(value);
        }
        loop {
            match self.register_billing_model_context_inflight(&key) {
                BillingModelContextInflightRegistration::Saturated => {
                    return Err(DataLayerError::TimedOut(format!(
                        "billing model context cache admission saturated for {key:?}"
                    )));
                }
                BillingModelContextInflightRegistration::Follower(inflight_state) => {
                    match timeout(
                        Self::BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT,
                        inflight_state.wait(),
                    )
                    .await
                    {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return Err(error),
                        Err(_) => self.expire_billing_model_context_inflight(&key, &inflight_state),
                    }
                    if let Some(value) = self.cached_billing_model_context(&key) {
                        return Ok(value);
                    }
                    continue;
                }
                BillingModelContextInflightRegistration::Leader(mut guard) => {
                    if let Some(value) = self.cached_billing_model_context(&key) {
                        return Ok(value);
                    }
                    let load_epoch = guard.epoch();
                    let result = match timeout(
                        Self::BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT,
                        self.load_billing_model_context_by_model_id(
                            key,
                            provider_id,
                            provider_api_key_id,
                            model_id,
                            load_epoch,
                            &guard.inflight_state,
                        ),
                    )
                    .await
                    {
                        Ok(result) => result,
                        Err(_) => Err(DataLayerError::TimedOut(
                            "billing model context load timed out".to_string(),
                        )),
                    };
                    guard.finish(result.as_ref().err().cloned());
                    return result;
                }
            }
        }
    }

    async fn load_billing_model_context_by_name(
        &self,
        key: BillingModelContextCacheKey,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        global_model_name: &str,
        load_epoch: u64,
        load_flight: &std::sync::Arc<BillingModelContextInflightState>,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "billing_model_context",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::billing) {
                    Some(repository) => {
                        let value = repository
                            .find_model_context(provider_id, provider_api_key_id, global_model_name)
                            .await?;
                        self.remember_billing_model_context(
                            key,
                            value.clone(),
                            load_epoch,
                            load_flight,
                        );
                        Ok(value)
                    }
                    None => {
                        self.remember_billing_model_context(key, None, load_epoch, load_flight);
                        Ok(None)
                    }
                }
            },
        )
        .await
    }

    async fn load_billing_model_context_by_model_id(
        &self,
        key: BillingModelContextCacheKey,
        provider_id: &str,
        provider_api_key_id: Option<&str>,
        model_id: &str,
        load_epoch: u64,
        load_flight: &std::sync::Arc<BillingModelContextInflightState>,
    ) -> Result<Option<StoredBillingModelContext>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "billing_model_context",
            self.database_pool_summary(),
            async {
                match self.pg().map(aether_db::PostgresBackend::billing) {
                    Some(repository) => {
                        let value = repository
                            .find_model_context_by_model_id(
                                provider_id,
                                provider_api_key_id,
                                model_id,
                            )
                            .await?;
                        self.remember_billing_model_context(
                            key,
                            value.clone(),
                            load_epoch,
                            load_flight,
                        );
                        Ok(value)
                    }
                    None => {
                        self.remember_billing_model_context(key, None, load_epoch, load_flight);
                        Ok(None)
                    }
                }
            },
        )
        .await
    }

    fn register_billing_model_context_inflight(
        &self,
        key: &BillingModelContextCacheKey,
    ) -> BillingModelContextInflightRegistration<'_> {
        let mut inflight = self
            .billing_model_context_cache
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(inflight_state) = inflight.get(key) {
            return BillingModelContextInflightRegistration::Follower(std::sync::Arc::clone(
                inflight_state,
            ));
        }
        if inflight.len() >= Self::BILLING_MODEL_CONTEXT_CACHE_MAX_INFLIGHT {
            return BillingModelContextInflightRegistration::Saturated;
        }
        let Ok(admission) =
            std::sync::Arc::clone(&self.billing_model_context_cache.admission).try_acquire_owned()
        else {
            return BillingModelContextInflightRegistration::Saturated;
        };
        let inflight_state = std::sync::Arc::new(BillingModelContextInflightState {
            epoch: self
                .billing_model_context_cache
                .epoch
                .load(std::sync::atomic::Ordering::Acquire),
            completion: std::sync::OnceLock::new(),
            notify: tokio::sync::Notify::new(),
        });
        inflight.insert(key.clone(), std::sync::Arc::clone(&inflight_state));
        BillingModelContextInflightRegistration::Leader(BillingModelContextInflightGuard::new(
            self,
            key.clone(),
            inflight_state,
            admission,
        ))
    }

    fn finish_billing_model_context_inflight(
        &self,
        key: &BillingModelContextCacheKey,
        inflight_state: &std::sync::Arc<BillingModelContextInflightState>,
        admission: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> Option<std::sync::Arc<BillingModelContextInflightState>> {
        let mut inflight = self
            .billing_model_context_cache
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        drop(admission);
        if inflight
            .get(key)
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, inflight_state))
        {
            inflight.remove(key)
        } else {
            None
        }
    }

    fn expire_billing_model_context_inflight(
        &self,
        key: &BillingModelContextCacheKey,
        inflight_state: &std::sync::Arc<BillingModelContextInflightState>,
    ) {
        let _mutation = self
            .billing_model_context_cache
            .mutation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let removed = {
            let mut inflight = self
                .billing_model_context_cache
                .inflight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inflight
                .get(key)
                .is_some_and(|current| std::sync::Arc::ptr_eq(current, inflight_state))
            {
                inflight.remove(key)
            } else {
                None
            }
        };
        drop(_mutation);
        if let Some(removed) = removed {
            tracing::warn!(
                event_name = "billing_model_context_cache_inflight_expired",
                log_type = "ops",
                cache_key = ?key,
                wait_timeout_ms = Self::BILLING_MODEL_CONTEXT_CACHE_INFLIGHT_WAIT_TIMEOUT.as_millis() as u64,
                "gateway billing model context cache expired stale inflight load"
            );
            removed.complete(Ok(()));
        }
    }

    fn cached_billing_model_context(
        &self,
        key: &BillingModelContextCacheKey,
    ) -> Option<Option<StoredBillingModelContext>> {
        self.billing_model_context_cache
            .entries
            .get_fresh(key, Self::BILLING_MODEL_CONTEXT_CACHE_TTL)
    }

    fn remember_billing_model_context(
        &self,
        key: BillingModelContextCacheKey,
        value: Option<StoredBillingModelContext>,
        load_epoch: u64,
        load_flight: &std::sync::Arc<BillingModelContextInflightState>,
    ) {
        let _mutation = self
            .billing_model_context_cache
            .mutation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if load_epoch
            != self
                .billing_model_context_cache
                .epoch
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let inflight = self
            .billing_model_context_cache
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !inflight
            .get(&key)
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, load_flight))
        {
            return;
        }
        self.billing_model_context_cache.entries.insert(
            key,
            value,
            Self::BILLING_MODEL_CONTEXT_CACHE_TTL,
            Self::BILLING_MODEL_CONTEXT_CACHE_MAX_ENTRIES,
        );
    }

    pub(super) fn clear_billing_model_context_cache(&self) {
        let _mutation = self
            .billing_model_context_cache
            .mutation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.billing_model_context_cache
            .epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.billing_model_context_cache.entries.clear();
        let inflight_states = self
            .billing_model_context_cache
            .inflight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain()
            .map(|(_, state)| state)
            .collect::<Vec<_>>();
        drop(_mutation);
        if !inflight_states.is_empty() {
            tracing::warn!(
                event_name = "billing_model_context_cache_inflight_cleared",
                log_type = "ops",
                "gateway billing model context cache cleared in-flight loads"
            );
            for inflight_state in inflight_states {
                inflight_state.complete(Ok(()));
            }
        }
    }

    pub(crate) async fn read_request_candidate_trace(
        &self,
        request_id: &str,
        attempted_only: bool,
    ) -> Result<Option<RequestCandidateTrace>, DataLayerError> {
        read_request_candidate_trace(self, request_id, attempted_only).await
    }

    pub(crate) async fn read_decision_trace(
        &self,
        request_id: &str,
        attempted_only: bool,
    ) -> Result<Option<DecisionTrace>, DataLayerError> {
        read_decision_trace(self, request_id, attempted_only).await
    }

    pub(crate) async fn read_request_usage_audit(
        &self,
        request_id: &str,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        self.find_request_usage_by_request_id(request_id).await
    }

    pub(crate) async fn read_request_usage_audit_shallow(
        &self,
        request_id: &str,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        self.find_request_usage_by_request_id_shallow(request_id)
            .await
    }

    pub(crate) async fn read_request_audit_bundle(
        &self,
        request_id: &str,
        attempted_only: bool,
        now_unix_secs: u64,
    ) -> Result<Option<RequestAuditBundle>, DataLayerError> {
        aether_db::repository::audit::read_request_audit_bundle(
            self,
            request_id,
            attempted_only,
            now_unix_secs,
        )
        .await
    }

    #[allow(dead_code)]
    pub(crate) async fn read_provider_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<GatewayProviderTransportSnapshot>, DataLayerError> {
        read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id).await
    }
}

use aether_db::lifecycle::backfill::PendingBackfillInfo;
use aether_db::lifecycle::migrate::PendingMigrationInfo;
use sqlx::migrate::MigrateError;

macro_rules! backends_delegate {
    ($(
        $fn_name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> Result<$ret:ty, $err:ty>
            else $fallback:expr ;
    )*) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<$ret, $err> {
                    match self.pg() {
                        Some(postgres) => postgres.$fn_name($($arg),*).await,
                        None => Ok($fallback),
                    }
                }
            )*
        }
    };
}

macro_rules! pg_delegate_some {
    ($(
        $fn_name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> Option<$ret:ty>
            => $repo:ident . $target:ident ( $($pass:expr),* $(,)? ) ;
    )*) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<Option<$ret>, DataLayerError> {
                    match self.pg().map(aether_db::PostgresBackend::$repo) {
                        Some(repo) => repo.$target($($pass),*).await.map(Some),
                        None => Ok(None),
                    }
                }
            )*
        }
    };
}

impl GatewayDataState {
    pub(crate) async fn run_database_maintenance(
        &self,
        table_names: &[&str],
    ) -> Result<DatabaseMaintenanceSummary, DataLayerError> {
        match self.pg() {
            Some(postgres) => postgres.run_table_maintenance(table_names).await,
            None => Ok(DatabaseMaintenanceSummary::default()),
        }
    }

    /// Returns whether a database was migrated.
    pub(crate) async fn run_database_migrations(&self) -> Result<bool, MigrateError> {
        match self.pg() {
            Some(postgres) => postgres.run_database_migrations().await.map(|()| true),
            None => Ok(false),
        }
    }

    /// Returns whether a database was backfilled.
    pub(crate) async fn run_database_backfills(&self) -> Result<bool, MigrateError> {
        match self.pg() {
            Some(postgres) => postgres.run_database_backfills().await.map(|()| true),
            None => Ok(false),
        }
    }

    pub(crate) async fn pending_database_migrations(
        &self,
    ) -> Result<Option<Vec<PendingMigrationInfo>>, MigrateError> {
        match self.pg() {
            Some(postgres) => postgres.pending_database_migrations().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn prepare_database_for_startup(
        &self,
    ) -> Result<Option<Vec<PendingMigrationInfo>>, MigrateError> {
        match self.pg() {
            Some(postgres) => postgres.prepare_database_for_startup().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn warm_database_pool(&self) -> Result<(), DataLayerError> {
        match self.pg() {
            Some(postgres) => postgres.warm_database_pool().await,
            None => Ok(()),
        }
    }

    pub(crate) async fn pending_database_backfills(
        &self,
    ) -> Result<Option<Vec<PendingBackfillInfo>>, MigrateError> {
        match self.pg() {
            Some(postgres) => postgres.pending_database_backfills().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn postgres_observability_snapshot(
        &self,
    ) -> Result<Option<aether_db::DatabasePostgresObservabilitySnapshot>, DataLayerError> {
        match self.pg() {
            Some(postgres) => postgres.postgres_observability_snapshot().await.map(Some),
            None => Ok(None),
        }
    }
}

backends_delegate! {
    postgres_activity_groups(limit: i64) -> Result<Vec<aether_db::DatabasePostgresActivityGroup>, DataLayerError> else Vec::new();
    aggregate_stats_hourly(input: &aether_db::StatsHourlyAggregationInput) -> Result<Option<aether_db::StatsHourlyAggregationSummary>, DataLayerError> else None;
    rebuild_overview_buckets(input: &aether_db::StatsHourlyAggregationInput) -> Result<usize, DataLayerError> else 0;
    drain_overview_dirty_events(now: chrono::DateTime<chrono::Utc>) -> Result<u64, DataLayerError> else 0;
    aggregate_stats_daily(input: &aether_db::StatsDailyAggregationInput) -> Result<Option<aether_db::StatsDailyAggregationSummary>, DataLayerError> else None;
}

pg_delegate_some! {
    create_announcement(record: CreateAnnouncementRecord) -> Option<StoredAnnouncement> => announcements.create_announcement(record);
    upsert_background_task_run(run: UpsertBackgroundTaskRun) -> Option<StoredBackgroundTaskRun> => background_tasks.upsert_run(run);
    upsert_background_task_event(event: UpsertBackgroundTaskEvent) -> Option<StoredBackgroundTaskEvent> => background_tasks.upsert_event(event);
    adjust_admin_user_wallet_balance_batch_user(input: AdjustWalletBalanceInBatchInput) -> Option<AdminUserWalletBalanceBatchUserOutcome> => wallets.adjust_admin_user_wallet_balance_batch_user(input);
    prepare_admin_user_wallet_balance_batch(input: PrepareAdminUserWalletBalanceBatchInput) -> Option<PrepareAdminUserWalletBalanceBatchOutcome> => wallets.prepare_admin_user_wallet_balance_batch(input);
    record_admin_user_wallet_balance_batch_failure(admin_user_id: &str, idempotency_key: &str, user_id: &str, reason: &str) -> Option<AdminUserWalletBalanceBatchUserOutcome> => wallets.record_admin_user_wallet_balance_batch_failure(admin_user_id, idempotency_key, user_id, reason);
}

pg_delegate! {
    find_wallet(key: WalletLookupKey<'_>) -> Option<StoredWalletSnapshot> => wallets.find(key) else Ok(None);
    list_usage_cache_affinity_intervals(query: &aether_db::repository::usage::UsageCacheAffinityIntervalQuery) -> Vec<aether_db::repository::usage::StoredUsageCacheAffinityIntervalRow> => usage.list_usage_cache_affinity_intervals(query) else Ok(Vec::new());
    list_dashboard_daily_breakdown(query: &aether_db::repository::usage::UsageDashboardDailyBreakdownQuery) -> Vec<aether_db::repository::usage::StoredUsageDashboardDailyBreakdownRow> => usage.list_dashboard_daily_breakdown(query) else Ok(Vec::new());
    summarize_usage_performance_percentiles(query: &aether_db::repository::usage::UsagePerformancePercentilesQuery) -> Vec<aether_db::repository::usage::StoredUsagePerformancePercentilesRow> => usage.summarize_usage_performance_percentiles(query) else Ok(Vec::new());
    list_announcements(query: &AnnouncementListQuery) -> StoredAnnouncementPage => announcements.list_announcements(query) else Ok(StoredAnnouncementPage::default());
    list_user_announcements(user_id: &str, query: &aether_db::repository::announcements::UserAnnouncementListQuery) -> aether_db::repository::announcements::StoredUserAnnouncementPage => announcements.list_user_announcements(user_id, query) else Ok(Default::default());
    find_announcement_by_id(announcement_id: &str) -> Option<StoredAnnouncement> => announcements.find_by_id(announcement_id) else Ok(None);
    count_unread_active_announcements(user_id: &str, now_unix_secs: u64) -> u64 => announcements.count_unread_active_announcements(user_id, now_unix_secs) else Ok(0);
    list_required_unread_active_announcements(user_id: &str, now_unix_secs: u64, limit: usize) -> Vec<StoredAnnouncement> => announcements.list_required_unread_active_announcements(user_id, now_unix_secs, limit) else Ok(Vec::new());
    update_announcement(record: UpdateAnnouncementRecord) -> Option<StoredAnnouncement> => announcements.update_announcement(record) else Ok(None);
    delete_announcement(announcement_id: &str) -> bool => announcements.delete_announcement(announcement_id) else Ok(false);
    mark_announcement_as_read(user_id: &str, announcement_id: &str, read_at_unix_secs: u64) -> bool => announcements.mark_announcement_as_read(user_id, announcement_id, read_at_unix_secs) else Ok(false);
    list_wallets_by_api_key_ids(api_key_ids: &[String]) -> Vec<StoredWalletSnapshot> => wallets.list_wallets_by_api_key_ids(api_key_ids) else Ok(Vec::new());
    list_wallets_by_user_ids(user_ids: &[String]) -> Vec<StoredWalletSnapshot> => wallets.list_wallets_by_user_ids(user_ids) else Ok(Vec::new());
    list_admin_wallets(query: &AdminWalletListQuery) -> StoredAdminWalletListPage => wallets.list_admin_wallets(query) else Ok(StoredAdminWalletListPage::default());
    adjust_wallet_balance(input: AdjustWalletBalanceInput) -> Option<StoredWalletSnapshot> => wallets.adjust_wallet_balance(input) else Ok(None);
    settle_usage(input: UsageSettlementInput) -> Option<StoredUsageSettlement> => settlement.settle_usage(input) else Ok(None);
    flush_usage_counter_deltas(batch_size: usize) -> UsageCounterFlushSummary => usage.flush_usage_counter_deltas(batch_size) else Ok(UsageCounterFlushSummary::default());
    cleanup_processed_usage_counter_deltas(cutoff_unix_secs: u64, batch_size: usize) -> usize => usage.cleanup_processed_usage_counter_deltas(cutoff_unix_secs, batch_size) else Ok(0);
    cleanup_stale_pending_requests(cutoff_unix_secs: u64, now_unix_secs: u64, timeout_minutes: u64, batch_size: usize) -> PendingUsageCleanupSummary => usage.cleanup_stale_pending_requests(cutoff_unix_secs, now_unix_secs, timeout_minutes, batch_size) else Ok(PendingUsageCleanupSummary::default());
    cleanup_usage(window: &UsageCleanupWindow, batch_size: usize, auto_delete_expired_keys: bool, targets: UsageCleanupTargets, mode: UsageCleanupExecutionMode) -> UsageCleanupSummary => usage.cleanup_usage(window, batch_size, auto_delete_expired_keys, targets, mode) else Ok(UsageCleanupSummary::default());
    preview_usage_cleanup(window: &UsageCleanupWindow, targets: UsageCleanupTargets, mode: UsageCleanupExecutionMode) -> aether_db::repository::usage::UsageCleanupPreviewCounts => usage.preview_usage_cleanup(window, targets, mode) else Ok(aether_db::repository::usage::UsageCleanupPreviewCounts::default());
    find_request_usage_by_request_id(request_id: &str) -> Option<StoredRequestUsageAudit> => usage.find_by_request_id(request_id) else Ok(None);
    find_request_usage_by_request_id_shallow(request_id: &str) -> Option<StoredRequestUsageAudit> => usage.find_by_request_id_shallow(request_id) else Ok(None);
    find_request_usage_by_id(usage_id: &str) -> Option<StoredRequestUsageAudit> => usage.find_by_id(usage_id) else Ok(None);
    list_request_usage_by_ids(usage_ids: &[String]) -> Vec<StoredRequestUsageAudit> => usage.list_by_ids(usage_ids) else Ok(Vec::new());
    resolve_request_usage_body_ref(body_ref: &str) -> Option<serde_json::Value> => usage.resolve_body_ref(body_ref) else Ok(None);
    read_request_usage_body_payload(body_ref: &str) -> Option<aether_db::repository::usage::StoredUsageBodyPayload> => usage.read_body_payload(body_ref) else Ok(None);
    list_usage_audits(query: &UsageAuditListQuery) -> Vec<StoredRequestUsageAudit> => usage.list_usage_audits(query) else Ok(Vec::new());
    count_usage_audits(query: &UsageAuditListQuery) -> u64 => usage.count_usage_audits(query) else Ok(0);
    list_usage_audits_by_keyword_search(query: &aether_db::repository::usage::UsageAuditKeywordSearchQuery) -> Vec<StoredRequestUsageAudit> => usage.list_usage_audits_by_keyword_search(query) else Ok(Vec::new());
    count_usage_audits_by_keyword_search(query: &aether_db::repository::usage::UsageAuditKeywordSearchQuery) -> u64 => usage.count_usage_audits_by_keyword_search(query) else Ok(0);
    aggregate_usage_audits(query: &aether_db::repository::usage::UsageAuditAggregationQuery) -> Vec<aether_db::repository::usage::StoredUsageAuditAggregation> => usage.aggregate_usage_audits(query) else Ok(Vec::new());
    query_dashboard_summary(query: &aether_db::repository::usage::UsageDashboardAnalyticsQuery) -> aether_db::repository::usage::StoredDashboardSummary => usage.query_dashboard_summary(query) else Err(DataLayerError::InvalidInput( "dashboard summary repository is unavailable".into(), ));
    query_dashboard_analytics(query: &aether_db::repository::usage::UsageDashboardAnalyticsQuery) -> aether_db::repository::usage::StoredUsageDashboardAnalytics => usage.query_dashboard_analytics(query) else Err(DataLayerError::InvalidInput( "usage analytics repository is unavailable".into(), ));
    query_usage_analytics(query: &aether_db::repository::usage::UsageAnalyticsQuery) -> aether_db::repository::usage::StoredUsageAnalytics => usage.query_usage_analytics(query) else Err(DataLayerError::InvalidInput( "usage analytics repository is unavailable".into(), ));
    summarize_health_observations(query: &aether_db::repository::usage::HealthObservationQuery) -> aether_db::repository::usage::HealthObservationSummary => usage.summarize_health_observations(query) else Err(DataLayerError::InvalidInput( "health observations repository is unavailable".into(), ));
    summarize_usage_audits(query: &aether_db::repository::usage::UsageAuditSummaryQuery) -> aether_db::repository::usage::StoredUsageAuditSummary => usage.summarize_usage_audits(query) else Ok(aether_db::repository::usage::StoredUsageAuditSummary::default());
    read_usage_counter_health() -> UsageCounterHealthSnapshot => usage.read_usage_counter_health() else Ok(UsageCounterHealthSnapshot::default());
    read_usage_counter_pending_health() -> UsageCounterPendingHealthSnapshot => usage.read_usage_counter_pending_health() else Ok(UsageCounterPendingHealthSnapshot::default());
    summarize_usage_totals_by_user_ids(user_ids: &[String]) -> Vec<aether_db::repository::usage::StoredUsageUserTotals> => usage.summarize_usage_totals_by_user_ids(user_ids) else Ok(Vec::new());
    list_usage_summary_totals_by_user_ids(user_ids: &[String]) -> Vec<aether_db::repository::usage::StoredUsageUserTotals> => usage.list_usage_summary_totals_by_user_ids(user_ids) else Ok(Vec::new());
    summarize_usage_cache_hit_summary(query: &aether_db::repository::usage::UsageCacheHitSummaryQuery) -> aether_db::repository::usage::StoredUsageCacheHitSummary => usage.summarize_usage_cache_hit_summary(query) else Ok(aether_db::repository::usage::StoredUsageCacheHitSummary::default());
    summarize_usage_settled_cost(query: &aether_db::repository::usage::UsageSettledCostSummaryQuery) -> aether_db::repository::usage::StoredUsageSettledCostSummary => usage.summarize_usage_settled_cost(query) else Ok(aether_db::repository::usage::StoredUsageSettledCostSummary::default());
    summarize_usage_daily_actual_cost_rollups(query: &UsageDailyActualCostRollupQuery) -> Vec<StoredUsageDailyActualCostRollup> => usage.summarize_usage_daily_actual_cost_rollups(query) else Err(DataLayerError::InvalidConfiguration( "daily usage recovery requires a usage reader".to_string(), ));
    summarize_usage_cache_affinity_hit_summary(query: &aether_db::repository::usage::UsageCacheAffinityHitSummaryQuery) -> aether_db::repository::usage::StoredUsageCacheAffinityHitSummary => usage.summarize_usage_cache_affinity_hit_summary(query) else Ok(aether_db::repository::usage::StoredUsageCacheAffinityHitSummary::default());
    summarize_dashboard_usage(query: &aether_db::repository::usage::UsageDashboardSummaryQuery) -> aether_db::repository::usage::StoredUsageDashboardSummary => usage.summarize_dashboard_usage(query) else Ok(aether_db::repository::usage::StoredUsageDashboardSummary::default());
    summarize_dashboard_stats(query: &aether_db::repository::usage::UsageDashboardSummaryQuery) -> aether_db::repository::usage::StoredUsageDashboardStatsSummary => usage.summarize_dashboard_stats(query) else Ok(aether_db::repository::usage::StoredUsageDashboardStatsSummary::default());
    summarize_dashboard_provider_counts(query: &aether_db::repository::usage::UsageDashboardProviderCountsQuery) -> Vec<aether_db::repository::usage::StoredUsageDashboardProviderCount> => usage.summarize_dashboard_provider_counts(query) else Ok(Vec::new());
    summarize_usage_breakdown(query: &aether_db::repository::usage::UsageBreakdownSummaryQuery) -> Vec<aether_db::repository::usage::StoredUsageBreakdownSummaryRow> => usage.summarize_usage_breakdown(query) else Ok(Vec::new());
    count_monitoring_usage_errors(query: &aether_db::repository::usage::UsageMonitoringErrorCountQuery) -> u64 => usage.count_monitoring_usage_errors(query) else Ok(0);
    list_monitoring_usage_errors(query: &aether_db::repository::usage::UsageMonitoringErrorListQuery) -> Vec<StoredRequestUsageAudit> => usage.list_monitoring_usage_errors(query) else Ok(Vec::new());
    summarize_usage_error_distribution(query: &aether_db::repository::usage::UsageErrorDistributionQuery) -> Vec<aether_db::repository::usage::StoredUsageErrorDistributionRow> => usage.summarize_usage_error_distribution(query) else Ok(Vec::new());
    summarize_usage_provider_performance(query: &aether_db::repository::usage::UsageProviderPerformanceQuery) -> aether_db::repository::usage::StoredUsageProviderPerformance => usage.summarize_usage_provider_performance(query) else Ok(aether_db::repository::usage::StoredUsageProviderPerformance::default());
    summarize_usage_cost_savings(query: &aether_db::repository::usage::UsageCostSavingsSummaryQuery) -> aether_db::repository::usage::StoredUsageCostSavingsSummary => usage.summarize_usage_cost_savings(query) else Ok(aether_db::repository::usage::StoredUsageCostSavingsSummary::default());
    summarize_usage_time_series(query: &aether_db::repository::usage::UsageTimeSeriesQuery) -> Vec<aether_db::repository::usage::StoredUsageTimeSeriesBucket> => usage.summarize_usage_time_series(query) else Ok(Vec::new());
    summarize_usage_leaderboard(query: &aether_db::repository::usage::UsageLeaderboardQuery) -> Vec<aether_db::repository::usage::StoredUsageLeaderboardSummary> => usage.summarize_usage_leaderboard(query) else Ok(Vec::new());
    summarize_usage_daily_heatmap(query: &UsageDailyHeatmapQuery) -> Vec<StoredUsageDailySummary> => usage.summarize_usage_daily_heatmap(query) else Ok(Vec::new());
    list_recent_usage_audits(user_id: Option<&str>, limit: usize) -> Vec<StoredRequestUsageAudit> => usage.list_recent_usage_audits(user_id, limit) else Ok(Vec::new());
    list_users_by_ids(user_ids: &[String]) -> Vec<StoredUserSummary> => users.list_users_by_ids(user_ids) else Ok(Vec::new());
    list_users_by_username_search(username_search: &str) -> Vec<StoredUserSummary> => users.list_users_by_username_search(username_search) else Ok(Vec::new());
    count_export_users(query: &aether_db::repository::users::UserExportListQuery) -> u64 => users.count_export_users(query) else Ok(0);
    summarize_export_users() -> aether_db::repository::users::UserExportSummary => users.summarize_export_users() else Ok(aether_db::repository::users::UserExportSummary::default());
    list_user_auth_by_ids(user_ids: &[String]) -> Vec<StoredUserAuthRecord> => users.list_user_auth_by_ids(user_ids) else Ok(Vec::new());
    find_background_task_run(run_id: &str) -> Option<StoredBackgroundTaskRun> => background_tasks.find_run(run_id) else Ok(None);
    list_background_task_runs(query: &BackgroundTaskListQuery) -> StoredBackgroundTaskRunPage => background_tasks.list_runs(query) else Ok(StoredBackgroundTaskRunPage::default());
    list_background_task_events(run_id: &str, offset: usize, limit: usize) -> Vec<StoredBackgroundTaskEvent> => background_tasks.list_events(run_id, offset, limit) else Ok(Vec::new());
    summarize_background_task_runs() -> BackgroundTaskSummary => background_tasks.summarize_runs() else Ok(BackgroundTaskSummary::default());
    request_cancel_background_task_run(run_id: &str, updated_at_unix_secs: u64) -> bool => background_tasks.request_cancel(run_id, updated_at_unix_secs) else Ok(false);
    get_admin_user_wallet_balance_batch(admin_user_id: &str, idempotency_key: &str, request_fingerprint: &str) -> Option<PrepareAdminUserWalletBalanceBatchOutcome> => wallets.get_admin_user_wallet_balance_batch(admin_user_id, idempotency_key, request_fingerprint) else Ok(None);
}
