use crate::cache::OverviewTotalCache;
use aether_common::http::build_http_client;
use aether_runtime_state::RuntimeQueueStore;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use crate::frontdoor::{HttpConnectionBudget, HttpConnectionBudgetSnapshot};
use aether_common::http::{apply_http_client_config, HttpClientConfig};
use aether_common::runtime::{
    service_up_sample, AdmissionPermit, ConcurrencyGate, ConcurrencySnapshot, MetricKind,
    MetricLabel, MetricSample,
};
use aether_db::repository::usage::{UsageCounterHealthSnapshot, UsageCounterPendingHealthSnapshot};
use aether_runtime_state::{
    MemoryRuntimeStateConfig, RedisRuntimeDiagnostics, RuntimeSemaphore, RuntimeSemaphoreError,
    RuntimeSemaphoreSnapshot, RuntimeState,
};
use aether_scheduler_core::PROVIDER_KEY_RPM_WINDOW_SECS;
use dashmap::{mapref::entry::Entry as DashMapEntry, DashMap};
use tokio::sync::{Mutex as TokioMutex, RwLock as TokioRwLock};
use tracing::warn;

use super::app::{FrontdoorLimiters, METRIC_SNAPSHOT_TTL};
use super::{
    AppState, FrontdoorCorsConfig, FrontdoorRuntimeGuardConfig, LocalExecutionRuntimeMissDiagnostic,
};

use super::super::cache::{
    AuthApiKeyLastUsedCache, AuthContextCache, AuthSnapshotCache, DashboardResponseCache,
    JsonValueCache, SchedulerAffinityCache, SchedulerAffinitySnapshotEntry,
    SchedulerAffinityTarget, SystemConfigCache, SystemConfigInflightRegistration, ValueCache,
};
use super::super::data::{GatewayDataConfig, GatewayDataState};
use super::super::fallback_metrics;
use super::super::fallback_metrics::{GatewayFallbackMetricKind, GatewayFallbackReason};
use super::super::model_fetch::spawn_model_fetch_worker;
use super::super::rate_limit::{FrontdoorUserRpmConfig, FrontdoorUserRpmLimiter};
use super::super::request_candidate_queue::{
    RequestCandidateQueueConfig, RequestCandidateQueueRuntime,
};
use super::super::router::RequestAdmissionError;
use super::super::{control::GatewayControlDecision, error::GatewayError};
use super::super::{provider_transport, usage};

use crate::maintenance::spawn_db_maintenance_worker;
use crate::maintenance::spawn_pending_cleanup_worker;
use crate::maintenance::spawn_pool_monitor_worker;
use crate::maintenance::spawn_request_candidate_cleanup_worker;
use crate::maintenance::spawn_stats_aggregation_worker;
use crate::maintenance::spawn_stats_hourly_aggregation_worker;
use crate::maintenance::spawn_usage_cleanup_worker;
use crate::maintenance::spawn_usage_counter_flush_worker;

const SYSTEM_CONFIG_CACHE_TTL: Duration = Duration::from_secs(30);
// Requests may use a stale value after the fresh window until the entry reaches
// five minutes of total age. Direct database edits that bypass AppState
// invalidation can therefore take at most this bounded interval to appear.
const SYSTEM_CONFIG_CACHE_MAX_STALENESS: Duration = Duration::from_secs(5 * 60);
const SCHEDULER_AFFECTING_SYSTEM_CONFIG_KEYS: &[&str] =
    &["provider_priority_mode", "scheduling_mode"];
const AUTH_AFFECTING_SYSTEM_CONFIG_KEYS: &[&str] =
    &[crate::constants::DEFAULT_USER_GROUP_CONFIG_KEY];
const CHAT_PII_REDACTION_SYSTEM_CONFIG_PREFIX: &str = "module.chat_pii_redaction.";
const METRIC_SNAPSHOT_REFRESH_TIMEOUT: Duration = Duration::from_secs(4);
const METRIC_SNAPSHOT_PREWARM_TIMEOUT: Duration = Duration::from_secs(12);
// Dependency collection runs behind the stale-while-revalidate snapshot and on the isolated
// background pool, so this budget does not extend the HTTP scrape latency. Keep enough headroom
// for a short executor or host scheduling pause at the 10k-stream fan-in point while remaining
// below the outer snapshot refresh deadline.
const POSTGRES_OBSERVABILITY_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const POSTGRES_ACTIVITY_GROUP_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const POSTGRES_ACTIVITY_GROUP_METRICS_LIMIT: i64 = 8;
const REDIS_RUNTIME_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const DISTRIBUTED_CONCURRENCY_METRICS_TIMEOUT: Duration = Duration::from_millis(500);
const USAGE_QUEUE_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const USAGE_COUNTER_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(2);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT: Duration = Duration::from_secs(10);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_TTL: Duration = Duration::from_secs(5 * 60);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS: Duration = Duration::from_secs(10 * 60);
const USAGE_COUNTER_EXACT_HEALTH_METRICS_RETRY_BACKOFF: Duration = Duration::from_secs(5);

fn resolve_gateway_instance_id() -> String {
    std::env::var("AETHER_GATEWAY_INSTANCE_ID")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("HOSTNAME")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| format!("gateway-{}", std::process::id()))
}

fn system_config_key_affects_scheduler(key: &str) -> bool {
    let key = key.trim();
    SCHEDULER_AFFECTING_SYSTEM_CONFIG_KEYS.contains(&key)
}

fn system_config_key_affects_auth(key: &str) -> bool {
    let key = key.trim();
    AUTH_AFFECTING_SYSTEM_CONFIG_KEYS.contains(&key)
}

fn system_config_key_affects_chat_pii_redaction(key: &str) -> bool {
    key.trim()
        .starts_with(CHAT_PII_REDACTION_SYSTEM_CONFIG_PREFIX)
}

impl AppState {
    pub async fn prewarm_chat_pii_redaction_runtime_config(&self) -> Result<bool, String> {
        crate::privacy::read_chat_pii_redaction_runtime_config(self)
            .await
            .map(|config| config.enabled)
            .map_err(|err| format!("{err:?}"))
    }

    fn spawn_scheduler_affinity_runtime_write(
        &self,
        cache_key: &str,
        target: &SchedulerAffinityTarget,
        ttl: Duration,
        epoch: u64,
    ) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };

        let cache_key = cache_key.to_string();
        let runtime_state = self.runtime_state.clone();
        let scheduler_affinity_epoch = self.scheduler_affinity_epoch.clone();
        let provider_id = target.provider_id.clone();
        let endpoint_id = target.endpoint_id.clone();
        let key_id = target.key_id.clone();
        let ttl_seconds = ttl.as_secs();
        let now_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
        let expire_at = now_unix_secs.saturating_add(ttl_seconds);

        handle.spawn(async move {
            if scheduler_affinity_epoch.load(Ordering::Acquire) != epoch {
                return;
            }
            let existing = runtime_state
                .kv_get(&cache_key)
                .await
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
            let request_count = existing
                .as_ref()
                .and_then(|value| value.get("request_count"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default()
                .saturating_add(1);
            let created_at = existing
                .as_ref()
                .and_then(|value| value.get("created_at"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(now_unix_secs);
            let payload = serde_json::json!({
                "provider_id": provider_id,
                "endpoint_id": endpoint_id,
                "key_id": key_id,
                "created_at": created_at,
                "expire_at": expire_at,
                "request_count": request_count,
                "scheduler_affinity_epoch": epoch,
            });
            if let Ok(serialized) = serde_json::to_string(&payload) {
                if scheduler_affinity_epoch.load(Ordering::Acquire) != epoch {
                    return;
                }
                let _ = runtime_state
                    .kv_set(
                        &cache_key,
                        serialized,
                        Some(Duration::from_secs(ttl_seconds)),
                    )
                    .await;
            }
        });
    }

    pub(crate) fn replace_data_state(&mut self, data: Arc<GatewayDataState>) {
        self.background_data = Arc::new(
            (*data)
                .clone()
                .with_usage_runtime_state(self.runtime_state.clone()),
        );
        self.background_data_isolated = false;
        self.replace_foreground_data_state(data);
    }

    fn replace_data_states(
        &mut self,
        data: Arc<GatewayDataState>,
        background_data: Arc<GatewayDataState>,
        background_data_isolated: bool,
    ) {
        self.background_data = Arc::new(
            (*background_data)
                .clone()
                .with_usage_runtime_state(self.runtime_state.clone()),
        );
        self.background_data_isolated = background_data_isolated;
        self.replace_foreground_data_state(data);
    }

    fn replace_foreground_data_state(&mut self, data: Arc<GatewayDataState>) {
        self.overview_total_cache = Arc::new(OverviewTotalCache::default());
        self.clear_provider_transport_snapshot_cache();
        self.invalidate_scheduler_affinity_cache();
        self.invalidate_auth_context_cache();
        self.system_config_cache.clear();
        let data = Arc::new(
            (*data)
                .clone()
                .with_usage_runtime_state(self.runtime_state.clone()),
        );
        self.data = data;
        self.configure_request_candidate_queue_from_env();
    }

    pub(crate) fn gateway_instance_id(&self) -> &str {
        self.gateway_instance_id.as_ref()
    }

    pub fn new() -> Result<Self, reqwest::Error> {
        Self::build()
    }

    fn build() -> Result<Self, reqwest::Error> {
        let runtime_state = Arc::new(RuntimeState::memory(MemoryRuntimeStateConfig::default()));
        let data =
            Arc::new(GatewayDataState::disabled().with_usage_runtime_state(runtime_state.clone()));
        let client = build_http_client(&HttpClientConfig {
            connect_timeout_ms: Some(10_000),
            request_timeout_ms: Some(300_000),
            http2_adaptive_window: true,
            ..HttpClientConfig::default()
        })?;
        let owner_forward_client = build_http_client(&HttpClientConfig {
            connect_timeout_ms: Some(10_000),
            http2_adaptive_window: true,
            ..HttpClientConfig::default()
        })?;
        let frontdoor_runtime_guards = Arc::new(FrontdoorRuntimeGuardConfig::from_env());
        Ok(Self {
            #[cfg(test)]
            execution_runtime_sync_override: None,
            data: Arc::clone(&data),
            background_data: Arc::clone(&data),
            background_data_isolated: false,
            runtime_state: runtime_state.clone(),
            request_activity: Arc::new(crate::request_activity::RequestActivity::default()),
            execution_activity: Arc::new(crate::execution_activity::ExecutionActivity::default()),
            usage_runtime: Arc::new(usage::UsageRuntime::disabled()),
            frontdoor_runtime_guards: Arc::clone(&frontdoor_runtime_guards),
            request_body_buffer_budget: Arc::new(tokio::sync::Semaphore::new(
                frontdoor_runtime_guards.request_body_buffer_budget_permits,
            )),
            http_connection_budget: None,
            request_gate: None,
            websocket_connection_gate: None,
            auth_snapshot_load_gate: frontdoor_runtime_guards
                .auth_snapshot_load_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_auth_snapshot_load", limit))),
            candidate_planning_gate: frontdoor_runtime_guards
                .candidate_planning_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_candidate_planning", limit))),
            upstream_execution_gate: frontdoor_runtime_guards
                .upstream_execution_gate_limit
                .map(|limit| Arc::new(ConcurrencyGate::new("gateway_upstream_execution", limit))),
            upstream_target_admission: Arc::new(
                crate::upstream_admission::UpstreamTargetAdmission::new(
                    frontdoor_runtime_guards.upstream_target_gate_limit,
                    frontdoor_runtime_guards.internal_gate_queue_budget,
                ),
            ),
            distributed_request_gate: None,
            distributed_websocket_connection_gate: None,
            client,
            owner_forward_client,
            auth_context_cache: Arc::new(AuthContextCache::default()),
            auth_snapshot_cache: Arc::new(AuthSnapshotCache::default()),
            admin_security_blacklist_cache: Arc::new(ValueCache::default()),
            admin_security_whitelist_cache: Arc::new(ValueCache::default()),
            user_model_capability_settings_cache: Arc::new(JsonValueCache::default()),
            user_feature_settings_cache: Arc::new(JsonValueCache::default()),
            auth_api_key_force_capabilities_cache: Arc::new(JsonValueCache::default()),
            auth_api_key_feature_settings_cache: Arc::new(JsonValueCache::default()),
            auth_wallet_snapshot_cache: Arc::new(ValueCache::default()),
            auth_request_cost_upper_bound_cache: Arc::new(ValueCache::default()),
            user_groups_for_user_cache: Arc::new(ValueCache::default()),
            routing_group_selection_cache: Arc::new(ValueCache::default()),
            auth_api_key_last_used_cache: Arc::new(AuthApiKeyLastUsedCache::default()),
            scheduler_affinity_cache: Arc::new(SchedulerAffinityCache::default()),
            scheduler_affinity_epoch: Arc::new(AtomicU64::new(0)),
            dashboard_response_cache: Arc::new(DashboardResponseCache::default()),
            overview_total_cache: Arc::new(OverviewTotalCache::default()),
            system_config_cache: Arc::new(SystemConfigCache::default()),
            endpoint_response_header_rules_cache: Arc::new(JsonValueCache::default()),
            chat_pii_redaction_runtime_config_cache:
                crate::privacy::new_chat_pii_redaction_runtime_config_cache(),
            fallback_metrics: Arc::new(fallback_metrics::GatewayFallbackMetrics::default()),
            usage_counter_flush_metrics: Arc::new(
                crate::maintenance::UsageCounterFlushRuntimeMetrics::default(),
            ),
            task_supervisor_metrics: crate::task_runtime::TaskSupervisorMetrics::default(),
            metric_snapshot: Arc::new(TokioRwLock::new(None)),
            metric_snapshot_refresh: Arc::new(TokioMutex::new(())),
            usage_counter_exact_health_metric_snapshot: Arc::new(TokioRwLock::new(None)),
            usage_counter_exact_health_metric_last_attempt: Arc::new(StdMutex::new(None)),
            usage_counter_exact_health_metric_refresh: Arc::new(TokioMutex::new(())),
            request_candidate_queue: None,
            frontdoor_cors: None,
            frontdoor_limiters: Arc::new(FrontdoorLimiters {
                user_rpm: Arc::new(FrontdoorUserRpmLimiter::new(
                    FrontdoorUserRpmConfig::default(),
                )),
                daily_usage: Arc::new(crate::daily_usage_limit::FrontdoorDailyUsageLimiter::new()),
            }),
            gateway_instance_id: Arc::from(resolve_gateway_instance_id()),
            provider_transport_snapshot_cache: Arc::new(DashMap::new()),
            provider_transport_snapshot_cache_generation: Arc::new(AtomicU64::new(0)),
            provider_transport_snapshot_inflight: Arc::new(DashMap::new()),
            provider_key_rpm_resets: Arc::new(StdMutex::new(HashMap::new())),
            local_execution_runtime_miss_diagnostics: Arc::new(DashMap::new()),
            admin_monitoring_error_stats_reset_at: Arc::new(StdMutex::new(None)),
            provider_delete_tasks: Arc::new(StdMutex::new(HashMap::new())),

            #[cfg(test)]
            auth_session_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_email_verification_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_email_delivery_store: Some(Arc::new(StdMutex::new(Vec::new()))),
            #[cfg(test)]
            auth_user_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_user_model_capability_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            auth_wallet_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_security_blacklist_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_security_whitelist_store: Some(Arc::new(StdMutex::new(
                std::collections::BTreeSet::new(),
            ))),
            #[cfg(test)]
            admin_monitoring_cache_affinity_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
            #[cfg(test)]
            admin_monitoring_redis_key_store: Some(Arc::new(StdMutex::new(HashMap::new()))),
        })
    }

    pub const fn execution_runtime_configured(&self) -> bool {
        true
    }

    pub fn with_data_config(
        self,
        config: GatewayDataConfig,
    ) -> Result<Self, aether_db::DataLayerError> {
        self.with_data_config_and_background_isolation(config, true)
    }

    pub fn with_data_config_and_background_isolation(
        mut self,
        config: GatewayDataConfig,
        isolate_background: bool,
    ) -> Result<Self, aether_db::DataLayerError> {
        let (foreground_config, background_config) = if isolate_background {
            config.split_runtime_pools()
        } else {
            (config, None)
        };
        let auth_load_limit = database_bounded_auth_load_limit(
            self.frontdoor_runtime_guards.auth_snapshot_load_gate_limit,
            foreground_config
                .database()
                .map(|database| database.pool.max_connections),
        );
        self.auth_snapshot_load_gate = auth_load_limit
            .map(|limit| Arc::new(ConcurrencyGate::new("gateway_auth_snapshot_load", limit)));
        let background_data_isolated = background_config.is_some();
        let foreground_data = Arc::new(GatewayDataState::from_config(foreground_config)?);
        let background_data = match background_config {
            Some(config) => Arc::new(GatewayDataState::from_config(config)?),
            None => foreground_data.clone(),
        };
        self.replace_data_states(foreground_data, background_data, background_data_isolated);
        Ok(self)
    }

    pub fn with_gateway_instance_id(mut self, instance_id: impl Into<String>) -> Self {
        let instance_id = instance_id.into();
        self.gateway_instance_id = Arc::from(instance_id.trim().to_string());
        self
    }

    pub fn with_usage_runtime_config(
        mut self,
        config: usage::UsageRuntimeConfig,
    ) -> Result<Self, aether_db::DataLayerError> {
        self.usage_runtime = Arc::new(usage::UsageRuntime::new(config)?);
        Ok(self)
    }

    pub async fn run_database_migrations(&self) -> Result<bool, sqlx::migrate::MigrateError> {
        self.data.run_database_migrations().await
    }

    pub async fn run_database_backfills(&self) -> Result<bool, sqlx::migrate::MigrateError> {
        self.data.run_database_backfills().await
    }

    pub async fn pending_database_migrations(
        &self,
    ) -> Result<
        Option<Vec<aether_db::lifecycle::migrate::PendingMigrationInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.pending_database_migrations().await
    }

    pub async fn prepare_database_for_startup(
        &self,
    ) -> Result<
        Option<Vec<aether_db::lifecycle::migrate::PendingMigrationInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.prepare_database_for_startup().await
    }

    pub async fn warm_database_pools(&self) -> Result<(), aether_db::DataLayerError> {
        self.data.warm_database_pool().await?;
        if self.background_data_isolated {
            self.background_data.warm_database_pool().await?;
        }
        Ok(())
    }

    pub async fn pending_database_backfills(
        &self,
    ) -> Result<
        Option<Vec<aether_db::lifecycle::backfill::PendingBackfillInfo>>,
        sqlx::migrate::MigrateError,
    > {
        self.data.pending_database_backfills().await
    }

    pub fn with_request_concurrency_limit(mut self, limit: usize) -> Self {
        let limit = limit.max(1);
        self.request_gate = Some(Arc::new(ConcurrencyGate::new("gateway_requests", limit)));
        if self.websocket_connection_gate.is_none() {
            self.websocket_connection_gate = Some(Arc::new(ConcurrencyGate::new(
                "gateway_websocket_connections",
                limit,
            )));
        }
        self
    }

    pub fn with_websocket_connection_limit(mut self, limit: usize) -> Self {
        self.websocket_connection_gate = Some(Arc::new(ConcurrencyGate::new(
            "gateway_websocket_connections",
            limit.max(1),
        )));
        self
    }

    pub fn with_runtime_state(mut self, runtime_state: Arc<RuntimeState>) -> Self {
        self.runtime_state = runtime_state;
        self.admin_security_blacklist_cache.clear();
        self.admin_security_whitelist_cache.clear();
        self.data = Arc::new(
            (*self.data)
                .clone()
                .with_usage_runtime_state(self.runtime_state.clone()),
        );
        self.background_data = Arc::new(
            (*self.background_data)
                .clone()
                .with_usage_runtime_state(self.runtime_state.clone()),
        );
        self
    }

    fn configure_request_candidate_queue_from_env(&mut self) {
        let config = RequestCandidateQueueConfig::from_env();
        self.request_candidate_queue = if config.async_enabled() {
            if tokio::runtime::Handle::try_current().is_err() {
                warn!(
                    event_name = "request_candidate_async_queue_unavailable",
                    log_type = "ops",
                    "request candidate async queue requested outside a Tokio runtime; falling back to sync persistence"
                );
                None
            } else {
                self.request_candidate_queue_data_state()
                    .request_candidate_writer()
                    .map(|writer| RequestCandidateQueueRuntime::spawn(writer, config))
            }
        } else {
            None
        };
    }

    fn request_candidate_queue_data_state(&self) -> &Arc<GatewayDataState> {
        if self.background_data_isolated {
            &self.background_data
        } else {
            &self.data
        }
    }

    /// Route lifecycle writes away from foreground traffic when an isolated
    /// background pool is configured. With shared pools this returns the same
    /// state as the foreground path, preserving existing behavior.
    pub(crate) fn usage_lifecycle_data_state(&self) -> &Arc<GatewayDataState> {
        if self.background_data_isolated {
            &self.background_data
        } else {
            &self.data
        }
    }

    pub fn with_distributed_request_concurrency_gate(mut self, gate: RuntimeSemaphore) -> Self {
        self.distributed_request_gate = Some(Arc::new(gate));
        self
    }

    pub fn with_distributed_websocket_connection_gate(mut self, gate: RuntimeSemaphore) -> Self {
        self.distributed_websocket_connection_gate = Some(Arc::new(gate));
        self
    }

    pub fn with_frontdoor_cors_config(mut self, config: FrontdoorCorsConfig) -> Self {
        self.frontdoor_cors = Some(Arc::new(config));
        self
    }

    pub fn with_frontdoor_user_rpm_config(mut self, config: FrontdoorUserRpmConfig) -> Self {
        Arc::make_mut(&mut self.frontdoor_limiters).user_rpm =
            Arc::new(FrontdoorUserRpmLimiter::new(config));
        self
    }

    pub fn has_data_backends(&self) -> bool {
        self.data.has_backends()
    }

    pub(crate) fn frontdoor_cors(&self) -> Option<Arc<FrontdoorCorsConfig>> {
        self.frontdoor_cors.clone()
    }

    pub(crate) fn frontdoor_user_rpm(&self) -> Arc<FrontdoorUserRpmLimiter> {
        Arc::clone(&self.frontdoor_limiters.user_rpm)
    }

    pub(crate) fn frontdoor_daily_usage(
        &self,
    ) -> Arc<crate::daily_usage_limit::FrontdoorDailyUsageLimiter> {
        Arc::clone(&self.frontdoor_limiters.daily_usage)
    }

    pub(crate) fn mark_provider_key_rpm_reset(&self, key_id: &str, now_unix_secs: u64) {
        let mut resets = self
            .provider_key_rpm_resets
            .lock()
            .expect("provider key rpm reset cache should lock");
        let min_kept = now_unix_secs.saturating_sub(PROVIDER_KEY_RPM_WINDOW_SECS);
        resets.retain(|_, reset_at| *reset_at >= min_kept);
        resets.insert(key_id.to_string(), now_unix_secs);
    }

    pub(crate) fn provider_key_rpm_reset_at(
        &self,
        key_id: &str,
        now_unix_secs: u64,
    ) -> Option<u64> {
        let mut resets = self
            .provider_key_rpm_resets
            .lock()
            .expect("provider key rpm reset cache should lock");
        let min_kept = now_unix_secs.saturating_sub(PROVIDER_KEY_RPM_WINDOW_SECS);
        resets.retain(|_, reset_at| *reset_at >= min_kept);
        resets.get(key_id).copied()
    }

    pub(crate) fn admin_monitoring_error_stats_reset_at(&self) -> Option<u64> {
        *self
            .admin_monitoring_error_stats_reset_at
            .lock()
            .expect("admin monitoring error stats reset cache should lock")
    }

    pub(crate) fn mark_admin_monitoring_error_stats_reset(&self, now_unix_secs: u64) {
        let mut reset_at = self
            .admin_monitoring_error_stats_reset_at
            .lock()
            .expect("admin monitoring error stats reset cache should lock");
        *reset_at = Some(now_unix_secs);
    }

    pub(crate) async fn read_system_config_json_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let value = self
            .read_system_config_json_value_with_cache_windows(
                key,
                SYSTEM_CONFIG_CACHE_TTL,
                SYSTEM_CONFIG_CACHE_MAX_STALENESS,
            )
            .await?;
        Ok(value)
    }

    pub(crate) async fn read_system_config_json_value_strong(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let value = self
            .data
            .find_system_config_value_strong(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        Ok(value)
    }

    pub(crate) async fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, GatewayError> {
        let result = self
            .data
            .compare_and_set_system_config_string_value(key, expected, replacement)
            .await;
        self.system_config_cache.invalidate(key);
        result.map_err(|err| GatewayError::Internal(err.to_string()))
    }

    async fn read_system_config_json_value_with_cache_windows(
        &self,
        key: &str,
        fresh_ttl: Duration,
        max_staleness: Duration,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        let max_staleness = max_staleness.max(fresh_ttl);
        if let Some((value, age)) = self.system_config_cache.get_with_age(key, max_staleness) {
            if age > fresh_ttl {
                self.spawn_system_config_refresh(key, max_staleness);
            }
            return Ok(value);
        }

        loop {
            match self.system_config_cache.register_load(key) {
                SystemConfigInflightRegistration::Bypass => {
                    return self
                        .data
                        .find_system_config_value(key)
                        .await
                        .map_err(|err| GatewayError::Internal(err.to_string()));
                }
                SystemConfigInflightRegistration::Follower(waiter) => {
                    waiter.wait().await?;
                    if let Some((value, _age)) =
                        self.system_config_cache.get_with_age(key, max_staleness)
                    {
                        return Ok(value);
                    }
                }
                SystemConfigInflightRegistration::Leader(guard) => {
                    let value = match self.data.find_system_config_value(key).await {
                        Ok(value) => value,
                        Err(error) => {
                            let error = GatewayError::Internal(error.to_string());
                            guard.fail(error.clone());
                            return Err(error);
                        }
                    };
                    self.system_config_cache.insert_if_generation(
                        key.to_string(),
                        value.clone(),
                        max_staleness,
                        guard.generation(),
                    );
                    return Ok(value);
                }
            }
        }
    }

    fn spawn_system_config_refresh(&self, key: &str, max_staleness: Duration) {
        let Some(guard) = self.system_config_cache.try_register_owned_leader(key) else {
            return;
        };
        let key = key.to_string();
        let cache = Arc::clone(&self.system_config_cache);
        let data = Arc::clone(&self.data);
        let generation = guard.generation();
        tokio::spawn(async move {
            match data.find_system_config_value(&key).await {
                Ok(value) => {
                    cache.insert_if_generation(key, value, max_staleness, generation);
                }
                Err(error) => {
                    guard.fail(GatewayError::Internal(error.to_string()));
                    warn!(error = %crate::error::redact_error_detail(&error), "background system config refresh failed");
                }
            }
            drop(guard);
        });
    }

    pub(crate) async fn upsert_system_config_json_value(
        &self,
        key: &str,
        value: &serde_json::Value,
        description: Option<&str>,
    ) -> Result<serde_json::Value, GatewayError> {
        let value = self
            .data
            .upsert_system_config_value(key, value, description)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.remember_system_config_write(key, Some(value.clone()));
        Ok(value)
    }

    pub(crate) async fn upsert_system_config_entry(
        &self,
        key: &str,
        value: &serde_json::Value,
        description: Option<&str>,
    ) -> Result<crate::data::state::StoredSystemConfigEntry, GatewayError> {
        let entry = self
            .data
            .upsert_system_config_entry(key, value, description)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.remember_system_config_write(entry.key.as_str(), Some(entry.value.clone()));
        Ok(entry)
    }

    pub(crate) async fn delete_system_config_value(&self, key: &str) -> Result<bool, GatewayError> {
        let deleted = self
            .data
            .delete_system_config_value(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        self.system_config_cache
            .insert(key.to_string(), None, SYSTEM_CONFIG_CACHE_MAX_STALENESS);
        if deleted && system_config_key_affects_scheduler(key) {
            self.invalidate_scheduler_affinity_cache();
        }
        if deleted && system_config_key_affects_auth(key) {
            self.invalidate_auth_context_cache();
        }
        if deleted && system_config_key_affects_chat_pii_redaction(key) {
            crate::privacy::clear_chat_pii_redaction_runtime_config_cache(
                &self.chat_pii_redaction_runtime_config_cache,
            );
        }
        Ok(deleted)
    }

    pub(crate) fn invalidate_provider_routing_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_routing_group_cache();
        self.data.clear_provider_catalog_cache();
        self.endpoint_response_header_rules_cache.clear();
        self.auth_request_cost_upper_bound_cache.clear();
        self.routing_group_selection_cache.clear();
        self.clear_provider_transport_snapshot_cache();
        self.invalidate_scheduler_affinity_cache();
    }

    pub(crate) fn invalidate_provider_health_routing_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_provider_catalog_cache();
        // Transport snapshots contain static provider/endpoint/key configuration,
        // including `is_active`, but not runtime health, circuit-breaker, or
        // adaptive projections. Keeping them avoids a global three-query transport
        // reload after every runtime health feedback write.
    }

    pub(crate) fn invalidate_provider_runtime_state_caches(&self) {
        self.data.clear_minimal_candidate_selection_cache();
        self.data.clear_provider_catalog_cache();
    }

    pub(crate) fn invalidate_auth_context_cache(&self) {
        // The data-layer reader has its own 30s read-through snapshot cache;
        // clear it together with the request-level auth caches so a key or
        // wallet mutation is visible immediately when refresh-on-hit is off.
        self.data.clear_auth_api_key_read_cache();
        self.background_data.clear_auth_api_key_read_cache();
        self.auth_context_cache.clear();
        self.auth_snapshot_cache.clear();
        self.user_model_capability_settings_cache.clear();
        self.user_feature_settings_cache.clear();
        self.auth_api_key_force_capabilities_cache.clear();
        self.auth_api_key_feature_settings_cache.clear();
        self.auth_wallet_snapshot_cache.clear();
        self.auth_request_cost_upper_bound_cache.clear();
        self.user_groups_for_user_cache.clear();
        self.routing_group_selection_cache.clear();
    }

    pub(super) fn remember_system_config_write(&self, key: &str, value: Option<serde_json::Value>) {
        self.system_config_cache
            .insert(key.to_string(), value, SYSTEM_CONFIG_CACHE_MAX_STALENESS);
        if system_config_key_affects_scheduler(key) {
            self.invalidate_scheduler_affinity_cache();
        }
        if system_config_key_affects_auth(key) {
            self.invalidate_auth_context_cache();
        }
        if system_config_key_affects_chat_pii_redaction(key) {
            crate::privacy::clear_chat_pii_redaction_runtime_config_cache(
                &self.chat_pii_redaction_runtime_config_cache,
            );
        }
    }

    pub(crate) async fn purge_admin_system_data(
        &self,
        target: aether_db::repository::system::AdminSystemPurgeTarget,
    ) -> Result<aether_db::repository::system::AdminSystemPurgeSummary, GatewayError> {
        let summary = self
            .data
            .purge_admin_system_data(target)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        if matches!(
            target,
            aether_db::repository::system::AdminSystemPurgeTarget::Config
                | aether_db::repository::system::AdminSystemPurgeTarget::Users
                | aether_db::repository::system::AdminSystemPurgeTarget::Usage
                | aether_db::repository::system::AdminSystemPurgeTarget::Stats
        ) {
            self.system_config_cache.clear();
            self.invalidate_provider_routing_caches();
        }
        if matches!(
            target,
            aether_db::repository::system::AdminSystemPurgeTarget::Config
                | aether_db::repository::system::AdminSystemPurgeTarget::Users
        ) {
            self.invalidate_auth_context_cache();
        }
        Ok(summary)
    }

    pub(crate) async fn import_admin_system_usage_aggregates(
        &self,
        snapshot: &aether_db::repository::system::AdminSystemUsageAggregateSnapshot,
        user_id_map: &std::collections::BTreeMap<String, String>,
        api_key_id_map: &std::collections::BTreeMap<String, String>,
        mode: aether_db::repository::system::AdminSystemUsageAggregateImportMode,
    ) -> Result<aether_db::repository::system::AdminSystemUsageAggregateImportSummary, GatewayError>
    {
        self.data
            .import_admin_system_usage_aggregates(snapshot, user_id_map, api_key_id_map, mode)
            .await
            .map_err(|err| match err {
                aether_db::DataLayerError::InvalidInput(detail) => {
                    admin_usage_aggregate_import_error(detail)
                }
                other => GatewayError::Internal(other.to_string()),
            })
    }

    pub(crate) async fn run_admin_system_cleanup_once(
        &self,
    ) -> Result<crate::maintenance::AdminSystemCleanupSummary, GatewayError> {
        crate::maintenance::run_admin_system_cleanup_once(&self.data)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn rebuild_admin_stats_once(
        &self,
    ) -> Result<crate::maintenance::AdminStatsRebuildSummary, GatewayError> {
        crate::maintenance::rebuild_admin_stats_once(&self.data)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) fn request_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.request_gate.as_ref().map(|gate| gate.snapshot())
    }

    pub(crate) fn websocket_connection_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.websocket_connection_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn auth_snapshot_load_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.auth_snapshot_load_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn candidate_planning_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.candidate_planning_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) fn upstream_execution_concurrency_snapshot(&self) -> Option<ConcurrencySnapshot> {
        self.upstream_execution_gate
            .as_ref()
            .map(|gate| gate.snapshot())
    }

    pub(crate) async fn distributed_request_concurrency_snapshot(
        &self,
    ) -> Result<Option<RuntimeSemaphoreSnapshot>, RuntimeSemaphoreError> {
        match self.distributed_request_gate.as_ref() {
            Some(gate) => gate.snapshot().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn metric_samples(&self) -> Vec<MetricSample> {
        let now = std::time::Instant::now();
        let snapshot = self.metric_snapshot.read().await.clone();
        let needs_refresh = snapshot.as_ref().is_none_or(|(created_at, _)| {
            now.saturating_duration_since(*created_at) >= METRIC_SNAPSHOT_TTL
        });
        if needs_refresh {
            self.spawn_metric_snapshot_refresh();
        }
        snapshot
            .map(|(_, samples)| samples)
            .unwrap_or_else(|| vec![service_up_sample("aether-gateway")])
    }

    pub async fn prewarm_metric_snapshot(&self) -> bool {
        self.prewarm_metric_snapshot_with_exact_refresh(
            self.refresh_usage_counter_exact_health_metric_snapshot(),
        )
        .await
    }

    async fn prewarm_metric_snapshot_with_exact_refresh<F>(&self, exact_refresh: F) -> bool
    where
        F: std::future::Future<Output = Result<(), aether_db::DataLayerError>>,
    {
        match tokio::time::timeout(METRIC_SNAPSHOT_PREWARM_TIMEOUT, async {
            let _refresh_guard = self.metric_snapshot_refresh.lock().await;
            let _exact_health_guard = self.usage_counter_exact_health_metric_refresh.lock().await;
            let exact_refresh_result = exact_refresh.await;
            self.collect_and_store_metric_snapshot().await;
            exact_refresh_result
        })
        .await
        {
            Ok(Ok(())) => true,
            Ok(Err(_)) => false,
            Err(_) => {
                warn!(
                    timeout_ms = METRIC_SNAPSHOT_PREWARM_TIMEOUT.as_millis() as u64,
                    "gateway metric snapshot prewarm timed out; startup will continue"
                );
                false
            }
        }
    }

    fn spawn_metric_snapshot_refresh(&self) {
        let Ok(refresh_guard) = Arc::clone(&self.metric_snapshot_refresh).try_lock_owned() else {
            return;
        };
        let state = self.clone();
        tokio::spawn(async move {
            let _refresh_guard = refresh_guard;
            let now = std::time::Instant::now();
            if state
                .metric_snapshot
                .read()
                .await
                .as_ref()
                .is_some_and(|(created_at, _)| {
                    now.saturating_duration_since(*created_at) < METRIC_SNAPSHOT_TTL
                })
            {
                return;
            }
            if tokio::time::timeout(
                METRIC_SNAPSHOT_REFRESH_TIMEOUT,
                state.collect_and_store_metric_snapshot(),
            )
            .await
            .is_err()
            {
                warn!(
                    timeout_ms = METRIC_SNAPSHOT_REFRESH_TIMEOUT.as_millis() as u64,
                    "gateway metric snapshot background refresh timed out; retaining stale snapshot"
                );
            }
        });
    }

    async fn collect_and_store_metric_snapshot(&self) {
        let samples = self.collect_metric_samples().await;
        *self.metric_snapshot.write().await = Some((std::time::Instant::now(), samples));
    }

    fn mark_usage_counter_exact_health_metric_attempt(&self) {
        *self
            .usage_counter_exact_health_metric_last_attempt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(std::time::Instant::now());
    }

    fn usage_counter_exact_health_metric_refresh_is_due(
        &self,
        snapshot_created_at: Option<std::time::Instant>,
    ) -> bool {
        let now = std::time::Instant::now();
        if snapshot_created_at.is_some_and(|created_at| {
            now.saturating_duration_since(created_at) < USAGE_COUNTER_EXACT_HEALTH_METRICS_TTL
        }) {
            return false;
        }
        let last_attempt = *self
            .usage_counter_exact_health_metric_last_attempt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        last_attempt.is_none_or(|last_attempt| {
            now.saturating_duration_since(last_attempt)
                >= USAGE_COUNTER_EXACT_HEALTH_METRICS_RETRY_BACKOFF
        })
    }

    fn spawn_usage_counter_exact_health_metric_refresh(
        &self,
        snapshot_created_at: Option<std::time::Instant>,
    ) {
        if !self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
            return;
        }
        let Ok(refresh_guard) =
            Arc::clone(&self.usage_counter_exact_health_metric_refresh).try_lock_owned()
        else {
            return;
        };
        self.mark_usage_counter_exact_health_metric_attempt();
        let state = self.clone();
        tokio::spawn(async move {
            let _refresh_guard = refresh_guard;
            let _ = state
                .refresh_usage_counter_exact_health_metric_snapshot()
                .await;
        });
    }

    async fn refresh_usage_counter_exact_health_metric_snapshot(
        &self,
    ) -> Result<(), aether_db::DataLayerError> {
        match tokio::time::timeout(
            USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT,
            self.background_data.read_usage_counter_health(),
        )
        .await
        {
            Ok(Ok(snapshot)) => {
                *self
                    .usage_counter_exact_health_metric_snapshot
                    .write()
                    .await = Some((std::time::Instant::now(), snapshot));
                Ok(())
            }
            Ok(Err(err)) => {
                warn!(
                    error = %err,
                    "usage counter exact health metric refresh failed; retaining cached exact metrics"
                );
                Err(err)
            }
            Err(_) => {
                warn!(
                    timeout_ms = USAGE_COUNTER_EXACT_HEALTH_METRICS_TIMEOUT.as_millis() as u64,
                    "usage counter exact health metric refresh timed out; retaining cached exact metrics"
                );
                Err(aether_db::DataLayerError::TimedOut(
                    "usage counter exact health snapshot refresh".to_string(),
                ))
            }
        }
    }

    pub(crate) async fn read_cached_usage_counter_health(
        &self,
    ) -> Result<UsageCounterHealthSnapshot, aether_db::DataLayerError> {
        let mut cached = self
            .usage_counter_exact_health_metric_snapshot
            .read()
            .await
            .clone();
        let now = std::time::Instant::now();
        let mut exact = cached.as_ref().and_then(|(created_at, snapshot)| {
            (now.saturating_duration_since(*created_at)
                <= USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS)
                .then(|| snapshot.clone())
        });
        if exact.is_some() {
            let snapshot_created_at = cached.as_ref().map(|(created_at, _)| *created_at);
            if self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
                self.spawn_usage_counter_exact_health_metric_refresh(snapshot_created_at);
            }
        } else {
            let _refresh_guard = self.usage_counter_exact_health_metric_refresh.lock().await;
            cached = self
                .usage_counter_exact_health_metric_snapshot
                .read()
                .await
                .clone();
            let now = std::time::Instant::now();
            exact = cached.as_ref().and_then(|(created_at, snapshot)| {
                (now.saturating_duration_since(*created_at)
                    <= USAGE_COUNTER_EXACT_HEALTH_METRICS_MAX_STALENESS)
                    .then(|| snapshot.clone())
            });
            if exact.is_none() {
                let snapshot_created_at = cached.as_ref().map(|(created_at, _)| *created_at);
                if !self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
                    return Err(aether_db::DataLayerError::TimedOut(
                        "usage counter exact health snapshot is unavailable or too stale after a recent refresh attempt"
                            .to_string(),
                    ));
                }
                self.mark_usage_counter_exact_health_metric_attempt();
                self.refresh_usage_counter_exact_health_metric_snapshot()
                    .await?;
                exact = self
                    .usage_counter_exact_health_metric_snapshot
                    .read()
                    .await
                    .as_ref()
                    .map(|(_, snapshot)| snapshot.clone());
            }
        }

        let exact = exact.ok_or_else(|| {
            aether_db::DataLayerError::UnexpectedValue(
                "usage counter exact health refresh completed without a snapshot".to_string(),
            )
        })?;
        let pending = tokio::time::timeout(
            USAGE_COUNTER_HEALTH_METRICS_TIMEOUT,
            self.background_data.read_usage_counter_pending_health(),
        )
        .await
        .map_err(|_| {
            aether_db::DataLayerError::TimedOut(
                "usage counter pending health snapshot refresh".to_string(),
            )
        })??;
        Ok(merge_usage_counter_health_snapshots(pending, exact))
    }

    async fn usage_counter_exact_health_metric_samples(&self) -> Vec<MetricSample> {
        let snapshot = self
            .usage_counter_exact_health_metric_snapshot
            .read()
            .await
            .clone();
        let snapshot_created_at = snapshot.as_ref().map(|(created_at, _)| *created_at);
        if self.usage_counter_exact_health_metric_refresh_is_due(snapshot_created_at) {
            self.spawn_usage_counter_exact_health_metric_refresh(snapshot_created_at);
        }
        snapshot
            .as_ref()
            .map(|(created_at, snapshot)| {
                usage_counter_exact_health_metric_samples(
                    snapshot,
                    std::time::Instant::now()
                        .saturating_duration_since(*created_at)
                        .as_secs(),
                )
            })
            .unwrap_or_else(|| {
                vec![MetricSample::new(
                    "usage_counter_exact_health_unavailable",
                    "Whether the low-frequency exact usage counter health snapshot is unavailable.",
                    MetricKind::Gauge,
                    1,
                )]
            })
    }

    async fn collect_metric_samples(&self) -> Vec<MetricSample> {
        let mut samples = vec![service_up_sample("aether-gateway")];
        let request_body_buffer_budget_bytes = self
            .frontdoor_runtime_guards
            .request_body_buffer_budget_bytes;
        let request_body_buffer_available_bytes = self
            .request_body_buffer_budget
            .available_permits()
            .saturating_mul(super::REQUEST_BODY_BUFFER_PERMIT_BYTES)
            .min(request_body_buffer_budget_bytes);
        samples.extend([
            MetricSample::new(
                "request_body_buffer_budget_bytes",
                "Configured weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(request_body_buffer_budget_bytes).unwrap_or(u64::MAX),
            ),
            MetricSample::new(
                "request_body_buffer_available_bytes",
                "Currently available weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(request_body_buffer_available_bytes).unwrap_or(u64::MAX),
            ),
            MetricSample::new(
                "request_body_buffer_in_use_bytes",
                "Currently reserved weighted request body buffering budget in bytes.",
                MetricKind::Gauge,
                u64::try_from(
                    request_body_buffer_budget_bytes
                        .saturating_sub(request_body_buffer_available_bytes),
                )
                .unwrap_or(u64::MAX),
            ),
        ]);
        if let Some(budget) = &self.http_connection_budget {
            samples.extend(http_connection_metric_samples(&budget.snapshot()));
        }
        if let Some(snapshot) = self.request_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_requests"));
        }
        if let Some(snapshot) = self.websocket_connection_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_websocket_connections"));
        }
        if let Some(snapshot) = self.auth_snapshot_load_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_auth_snapshot_load"));
        }
        if let Some(snapshot) = self.candidate_planning_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_candidate_planning"));
        }
        if let Some(snapshot) = self.upstream_execution_concurrency_snapshot() {
            samples.extend(snapshot.to_metric_samples("gateway_upstream_execution"));
        }
        if let Some(summary) = self.data.database_pool_summary() {
            samples.extend(database_pool_metric_samples(&summary));
        }
        samples.push(MetricSample::new(
            "background_database_pool_isolated",
            "Whether background workers use a database pool isolated from foreground traffic.",
            MetricKind::Gauge,
            u64::from(self.background_data_isolated),
        ));
        samples.push(MetricSample::new(
            "frontdoor_daily_usage_runtime_failures_total",
            "Total daily usage limit checks that failed open because runtime state was unavailable.",
            MetricKind::Counter,
            self.frontdoor_limiters.daily_usage.runtime_failure_count(),
        ));
        if self.background_data_isolated {
            if let Some(summary) = self.background_data.database_pool_summary() {
                samples.extend(background_database_pool_metric_samples(&summary));
            }
        }
        let distributed_request_metrics = async {
            let Some(gate) = self.distributed_request_gate.as_ref() else {
                return Vec::new();
            };
            match tokio::time::timeout(DISTRIBUTED_CONCURRENCY_METRICS_TIMEOUT, gate.snapshot())
                .await
            {
                Ok(Ok(snapshot)) => snapshot.to_metric_samples("gateway_requests_distributed"),
                Ok(Err(_)) | Err(_) => vec![MetricSample::new(
                    "concurrency_unavailable",
                    "Whether the distributed concurrency gate is currently unavailable.",
                    MetricKind::Gauge,
                    1,
                )
                .with_labels(vec![MetricLabel::new(
                    "gate",
                    "gateway_requests_distributed",
                )])],
            }
        };
        let distributed_websocket_connection_metrics = async {
            let Some(gate) = self.distributed_websocket_connection_gate.as_ref() else {
                return Vec::new();
            };
            match tokio::time::timeout(DISTRIBUTED_CONCURRENCY_METRICS_TIMEOUT, gate.snapshot())
                .await
            {
                Ok(Ok(snapshot)) => {
                    snapshot.to_metric_samples("gateway_websocket_connections_distributed")
                }
                Ok(Err(_)) | Err(_) => vec![MetricSample::new(
                    "concurrency_unavailable",
                    "Whether the distributed concurrency gate is currently unavailable.",
                    MetricKind::Gauge,
                    1,
                )
                .with_labels(vec![MetricLabel::new(
                    "gate",
                    "gateway_websocket_connections_distributed",
                )])],
            }
        };
        let postgres_observability_metrics = async {
            match tokio::time::timeout(
                POSTGRES_OBSERVABILITY_METRICS_TIMEOUT,
                self.background_data.postgres_observability_snapshot(),
            )
            .await
            {
                Ok(Ok(snapshot)) => postgres_observability_metric_samples(snapshot.as_ref()),
                Ok(Err(_)) | Err(_) => postgres_observability_unavailable_metric_samples(),
            }
        };
        let postgres_activity_group_metrics = async {
            match tokio::time::timeout(
                POSTGRES_ACTIVITY_GROUP_METRICS_TIMEOUT,
                self.background_data
                    .postgres_activity_groups(POSTGRES_ACTIVITY_GROUP_METRICS_LIMIT),
            )
            .await
            {
                Ok(Ok(groups)) => postgres_activity_group_metric_samples(&groups),
                Ok(Err(_)) | Err(_) => postgres_activity_group_unavailable_metric_samples(),
            }
        };
        let redis_runtime_metrics = async {
            match tokio::time::timeout(
                REDIS_RUNTIME_METRICS_TIMEOUT,
                self.runtime_state.redis_diagnostics(),
            )
            .await
            {
                Ok(Ok(snapshot)) => redis_runtime_metric_samples(snapshot.as_ref(), false),
                Ok(Err(_)) | Err(_) => {
                    redis_runtime_metric_samples(None, self.runtime_state.is_redis())
                }
            }
        };
        let usage_queue_health_metrics = usage_queue_health_metric_samples_with_timeout(
            USAGE_QUEUE_HEALTH_METRICS_TIMEOUT,
            self.usage_runtime
                .queue_health_snapshot(self.background_data.as_ref()),
        );
        let usage_counter_pending_health_metrics =
            usage_counter_pending_health_metric_samples_with_timeout(
                USAGE_COUNTER_HEALTH_METRICS_TIMEOUT,
                self.background_data.read_usage_counter_pending_health(),
                crate::clock::current_unix_secs(),
            );
        let (
            distributed_request_metrics,
            distributed_websocket_connection_metrics,
            postgres_observability_metrics,
            postgres_activity_group_metrics,
            redis_runtime_metrics,
            usage_queue_health_metrics,
            usage_counter_pending_health_metrics,
        ) = tokio::join!(
            distributed_request_metrics,
            distributed_websocket_connection_metrics,
            postgres_observability_metrics,
            postgres_activity_group_metrics,
            redis_runtime_metrics,
            usage_queue_health_metrics,
            usage_counter_pending_health_metrics,
        );
        samples.extend(distributed_request_metrics);
        samples.extend(distributed_websocket_connection_metrics);
        samples.extend(postgres_observability_metrics);
        samples.extend(postgres_activity_group_metrics);
        samples.extend(redis_runtime_metrics);
        samples.extend(usage_queue_health_metrics);
        samples.extend(usage_counter_pending_health_metrics);
        if let Some(queue) = self.request_candidate_queue.as_ref() {
            samples.extend(queue.metric_samples());
        }
        samples.extend(usage_runtime_metric_samples(
            &self.usage_runtime.metrics_snapshot(),
        ));
        samples.extend(self.usage_counter_exact_health_metric_samples().await);
        samples.extend(self.usage_counter_flush_metrics.metric_samples());
        samples.extend(task_supervisor_metric_samples(
            &self.task_supervisor_metrics.snapshot(),
        ));
        samples.extend(crate::tokio_metrics::gateway_tokio_runtime_metric_samples());
        samples.extend(aether_common::runtime::logging_metric_samples());
        samples.extend(
            crate::execution_runtime::transport::direct_reqwest_client_cache_metric_samples(),
        );
        samples.extend(self.upstream_target_admission.metric_samples());

        samples.extend(crate::stage_metrics::gateway_stage_metric_samples());
        samples.extend(self.fallback_metrics.metric_samples());
        samples.extend(crate::allocator_metrics::gateway_allocator_metric_samples());
        samples
    }

    pub(crate) fn record_fallback_metric(
        &self,
        kind: GatewayFallbackMetricKind,
        decision: Option<&GatewayControlDecision>,
        plan_kind: Option<&str>,
        execution_path: Option<&str>,
        reason: GatewayFallbackReason,
    ) {
        self.fallback_metrics
            .record(kind, decision, plan_kind, execution_path, reason);
    }

    pub(crate) fn clear_local_execution_runtime_miss_diagnostic(&self, trace_id: &str) {
        self.local_execution_runtime_miss_diagnostics
            .remove(trace_id);
    }

    pub(crate) fn set_local_execution_runtime_miss_diagnostic(
        &self,
        trace_id: &str,
        mut diagnostic: LocalExecutionRuntimeMissDiagnostic,
    ) {
        match self
            .local_execution_runtime_miss_diagnostics
            .entry(trace_id.to_string())
        {
            DashMapEntry::Occupied(mut entry) => {
                if should_preserve_runtime_miss_diagnostic(entry.get(), &diagnostic) {
                    if entry.get().routing_group_id.is_none() {
                        entry.get_mut().routing_group_id = diagnostic.routing_group_id;
                    }
                    if entry.get().routing_group_name.is_none() {
                        entry.get_mut().routing_group_name = diagnostic.routing_group_name;
                    }
                    return;
                }
                if diagnostic.routing_group_id.is_none() {
                    diagnostic.routing_group_id = entry.get().routing_group_id.clone();
                }
                if diagnostic.routing_group_name.is_none() {
                    diagnostic.routing_group_name = entry.get().routing_group_name.clone();
                }
                entry.insert(diagnostic);
            }
            DashMapEntry::Vacant(entry) => {
                entry.insert(diagnostic);
            }
        }
    }

    pub(crate) fn mutate_local_execution_runtime_miss_diagnostic<F>(
        &self,
        trace_id: &str,
        mutate: F,
    ) where
        F: FnOnce(&mut LocalExecutionRuntimeMissDiagnostic),
    {
        if let Some(mut diagnostic) = self
            .local_execution_runtime_miss_diagnostics
            .get_mut(trace_id)
        {
            mutate(&mut diagnostic);
        }
    }

    pub(crate) fn local_execution_runtime_miss_diagnostic_has_candidate_signal(
        &self,
        trace_id: &str,
    ) -> bool {
        self.local_execution_runtime_miss_diagnostics
            .get(trace_id)
            .is_some_and(|diagnostic| {
                runtime_miss_diagnostic_has_candidate_signal(diagnostic.value())
            })
    }

    pub(crate) fn take_local_execution_runtime_miss_diagnostic(
        &self,
        trace_id: &str,
    ) -> Option<LocalExecutionRuntimeMissDiagnostic> {
        self.local_execution_runtime_miss_diagnostics
            .remove(trace_id)
            .map(|(_, diagnostic)| diagnostic)
    }

    pub(crate) async fn try_acquire_request_permit(
        &self,
    ) -> Result<Option<AdmissionPermit>, RequestAdmissionError> {
        let local = self
            .request_gate
            .as_ref()
            .map(|gate| gate.try_acquire())
            .transpose()
            .map_err(RequestAdmissionError::Local)?;
        let distributed = match self.distributed_request_gate.as_ref() {
            Some(gate) => Some(
                gate.try_acquire()
                    .await
                    .map_err(RequestAdmissionError::Distributed)?,
            ),
            None => None,
        };
        Ok(AdmissionPermit::from_parts(local, distributed))
    }

    pub(crate) async fn try_acquire_websocket_connection_permit(
        &self,
    ) -> Result<Option<AdmissionPermit>, RequestAdmissionError> {
        let local = self
            .websocket_connection_gate
            .as_ref()
            .map(|gate| gate.try_acquire())
            .transpose()
            .map_err(RequestAdmissionError::Local)?;
        let distributed = match self.distributed_websocket_connection_gate.as_ref() {
            Some(gate) => Some(
                gate.try_acquire()
                    .await
                    .map_err(RequestAdmissionError::Distributed)?,
            ),
            None => None,
        };
        Ok(AdmissionPermit::from_parts(local, distributed))
    }

    pub fn has_auth_api_key_data_reader(&self) -> bool {
        self.data.has_auth_api_key_reader()
    }

    pub fn has_redis_data_backend(&self) -> bool {
        self.runtime_state.is_redis()
    }

    pub fn runtime_state(&self) -> &RuntimeState {
        self.runtime_state.as_ref()
    }

    pub(crate) async fn runtime_kv_setex(
        &self,
        key: &str,
        value: &str,
        ttl_seconds: u64,
    ) -> Result<(), GatewayError> {
        self.runtime_state
            .kv_set(
                key,
                value.to_string(),
                Some(Duration::from_secs(ttl_seconds)),
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_get(&self, key: &str) -> Result<Option<String>, GatewayError> {
        self.runtime_state
            .kv_get(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_getdel(
        &self,
        key: &str,
    ) -> Result<Option<String>, GatewayError> {
        self.runtime_state
            .kv_take(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_del(&self, key: &str) -> Result<bool, GatewayError> {
        self.runtime_state
            .kv_delete(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn runtime_kv_exists(&self, key: &str) -> Result<bool, GatewayError> {
        self.runtime_state
            .kv_exists(key)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool {
        self.scheduler_affinity_cache.remove(cache_key).is_some()
    }

    pub(crate) fn scheduler_affinity_epoch(&self) -> u64 {
        self.scheduler_affinity_epoch.load(Ordering::Acquire)
    }

    pub(crate) fn invalidate_scheduler_affinity_cache(&self) -> u64 {
        let next_epoch = self
            .scheduler_affinity_epoch
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        self.scheduler_affinity_cache.clear();
        next_epoch
    }

    pub(crate) fn read_scheduler_affinity_target(
        &self,
        cache_key: &str,
        ttl: Duration,
    ) -> Option<SchedulerAffinityTarget> {
        self.scheduler_affinity_cache.get_fresh_for_epoch(
            cache_key,
            ttl,
            self.scheduler_affinity_epoch(),
        )
    }

    pub(crate) fn remember_scheduler_affinity_target(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
        max_entries: usize,
    ) {
        let epoch = self.scheduler_affinity_epoch();
        self.remember_scheduler_affinity_target_for_epoch(
            cache_key,
            target,
            ttl,
            max_entries,
            Some(epoch),
        );
    }

    pub(crate) fn remember_scheduler_affinity_target_for_epoch(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
        max_entries: usize,
        expected_epoch: Option<u64>,
    ) -> bool {
        let epoch = expected_epoch.unwrap_or_else(|| self.scheduler_affinity_epoch());
        if self.scheduler_affinity_epoch() != epoch {
            return false;
        }
        self.spawn_scheduler_affinity_runtime_write(cache_key, &target, ttl, epoch);
        self.scheduler_affinity_cache.insert_for_epoch(
            cache_key.to_string(),
            target,
            ttl,
            max_entries,
            epoch,
        );
        true
    }

    pub(crate) fn list_scheduler_affinity_entries(
        &self,
        ttl: Duration,
    ) -> Vec<SchedulerAffinitySnapshotEntry> {
        self.scheduler_affinity_cache
            .fresh_entries_for_epoch(ttl, self.scheduler_affinity_epoch())
    }

    fn background_worker_state(&self) -> Self {
        let mut state = self.clone();
        state.data = self.background_data.clone();
        state
    }

    pub async fn shutdown_usage_runtime(
        &self,
        timeout: Duration,
    ) -> Result<(), aether_db::DataLayerError> {
        tokio::time::timeout(timeout, async {
            let local_queue = self.runtime_state.is_memory().then(|| {
                let queue: Arc<dyn RuntimeQueueStore> = self.runtime_state.clone();
                queue
            });
            self.usage_runtime
                .shutdown_with_local_queue(timeout, local_queue)
                .await?;
            while self
                .request_candidate_queue
                .as_ref()
                .is_some_and(|queue| queue.pending_writes() != 0)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok(())
        })
        .await
        .map_err(|_| {
            aether_db::DataLayerError::TimedOut(
                "gateway usage or candidate persistence did not drain before shutdown deadline"
                    .to_string(),
            )
        })?
    }

    pub fn spawn_background_tasks(&self) -> crate::task_runtime::TaskSupervisor {
        let background_state = self.background_worker_state();
        let mut supervisor =
            crate::task_runtime::TaskSupervisor::with_metrics(self.task_supervisor_metrics.clone());
        let record_boot = |task_key: &'static str| {
            if !background_state.has_background_task_data_writer() {
                return;
            }
            let Some(definition) = crate::task_runtime::task_definition(task_key) else {
                return;
            };
            std::mem::drop(crate::task_runtime::spawn_record_worker_boot(
                background_state.clone(),
                task_key,
                crate::task_runtime::background_task_kind(definition.kind),
                definition.trigger,
            ));
        };

        if let Some(handle) = self
            .usage_runtime
            .spawn_worker_supervisor(background_state.data.clone())
        {
            supervisor.supervise_handle(crate::task_runtime::TASK_KEY_USAGE_QUEUE_WORKER, handle);
            record_boot(crate::task_runtime::TASK_KEY_USAGE_QUEUE_WORKER);
        }

        let mut supervise_worker =
            |task_key: &'static str, handle: Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = handle {
                    supervisor.supervise_handle(task_key, handle);
                    record_boot(task_key);
                }
            };

        supervise_worker(
            crate::task_runtime::TASK_KEY_USAGE_COUNTER_FLUSH,
            spawn_usage_counter_flush_worker(
                background_state.clone(),
                self.usage_counter_flush_metrics.clone(),
            ),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_DB_MAINTENANCE,
            spawn_db_maintenance_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_STATS_DAILY_AGG,
            spawn_stats_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_USAGE_CLEANUP,
            spawn_usage_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_POOL_MONITOR,
            spawn_pool_monitor_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_STATS_HOURLY_AGG,
            spawn_stats_hourly_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_PENDING_CLEANUP,
            spawn_pending_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_REQUEST_CANDIDATE_CLEANUP,
            spawn_request_candidate_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            crate::task_runtime::TASK_KEY_MODEL_FETCH_WORKER,
            spawn_model_fetch_worker(background_state.clone()),
        );

        supervisor
    }
}

fn database_bounded_auth_load_limit(
    configured_limit: Option<usize>,
    database_max_connections: Option<u32>,
) -> Option<usize> {
    configured_limit.map(|configured_limit| {
        let Some(database_max_connections) = database_max_connections else {
            return configured_limit.max(1);
        };
        let database_limit = (database_max_connections as usize / 2).max(1);
        configured_limit.max(1).min(database_limit)
    })
}

fn http_connection_metric_samples(snapshot: &HttpConnectionBudgetSnapshot) -> Vec<MetricSample> {
    aether_common::metric_samples! {
        Gauge "gateway_http_connections_limit" => u64::try_from(snapshot.limit).unwrap_or(u64::MAX), "Maximum admitted inbound TCP connections across gateway listeners.";
        Gauge "gateway_http_connections_in_flight" => u64::try_from(snapshot.in_flight).unwrap_or(u64::MAX), "Currently admitted inbound TCP connections, including upgraded connections.";
        Gauge "gateway_http_connections_high_watermark" => u64::try_from(snapshot.high_watermark).unwrap_or(u64::MAX), "Highest simultaneous admitted inbound TCP connection count.";
        Counter "gateway_http_connections_rejected_total" => snapshot.rejected_total, "Inbound TCP connections closed because the connection budget was full.";
        Counter "gateway_http_connections_accept_errors_total" => snapshot.accept_errors_total, "Listener accept errors retried with bounded backoff.";
    }
}

fn task_supervisor_metric_samples(
    snapshot: &crate::task_engine::TaskSupervisorMetricsSnapshot,
) -> Vec<MetricSample> {
    let unexpected_exits_total = snapshot
        .completed_total
        .saturating_add(snapshot.panicked_total)
        .saturating_add(snapshot.aborted_total);
    let mut samples = aether_common::metric_samples! {
        Gauge "gateway_background_tasks_active" => snapshot.active_tasks, "Current active background tasks supervised by the gateway task supervisor.";
        Counter "gateway_background_tasks_supervised_total" => snapshot.supervised_total, "Total background tasks registered with the gateway task supervisor.";
        Counter "gateway_background_tasks_completed_total" => snapshot.completed_total, "Total supervised gateway background tasks that returned without supervisor cancellation.";
        Counter "gateway_background_tasks_panicked_total" => snapshot.panicked_total, "Total supervised gateway background tasks that ended with a panic.";
        Counter "gateway_background_tasks_aborted_total" => snapshot.aborted_total, "Total supervised gateway background tasks that were externally aborted.";
        Counter "gateway_background_tasks_cancelled_total" => snapshot.cancelled_total, "Total supervised gateway background tasks cancelled by supervisor shutdown.";
        Counter "gateway_background_tasks_unexpected_exits_total" => unexpected_exits_total, "Total supervised gateway background tasks that exited without supervisor shutdown.";
    };

    for task in &snapshot.tasks {
        let labels = [MetricLabel::new("task_key", task.task_name)];
        let task_unexpected_exits_total = task
            .completed_total
            .saturating_add(task.panicked_total)
            .saturating_add(task.aborted_total);
        aether_common::push_metric_samples! {
            samples, labels = &labels;
            Gauge "gateway_background_task_active" => task.active_tasks, "Current active supervised gateway background tasks by task key.";
            Counter "gateway_background_task_supervised_total" => task.supervised_total, "Total supervised gateway background tasks registered by task key.";
            Counter "gateway_background_task_completed_total" => task.completed_total, "Total supervised gateway background tasks that returned by task key.";
            Counter "gateway_background_task_panicked_total" => task.panicked_total, "Total supervised gateway background tasks that panicked by task key.";
            Counter "gateway_background_task_aborted_total" => task.aborted_total, "Total supervised gateway background tasks externally aborted by task key.";
            Counter "gateway_background_task_cancelled_total" => task.cancelled_total, "Total supervised gateway background tasks cancelled by supervisor shutdown by task key.";
            Counter "gateway_background_task_unexpected_exits_total" => task_unexpected_exits_total, "Total supervised gateway background tasks that exited without supervisor shutdown by task key.";
            Counter "gateway_background_task_singleton_lease_contention_total" => task.singleton_lease_contention_total, "Total singleton lease acquisition attempts blocked by another owner by task key.";
            Counter "gateway_background_task_singleton_lease_lost_total" => task.singleton_lease_lost_total, "Total singleton leases lost while a gateway background task was running by task key.";
            Counter "gateway_background_task_singleton_lease_error_total" => task.singleton_lease_error_total, "Total singleton lease backend errors observed by gateway background task key.";
        };
    }

    samples
}

fn database_pool_metric_samples(summary: &aether_db::DatabasePoolSummary) -> Vec<MetricSample> {
    let labels = [MetricLabel::new("driver", summary.driver.to_string())];
    let usage_basis_points = if summary.usage_rate.is_finite() && summary.usage_rate > 0.0 {
        (summary.usage_rate * 100.0).round() as u64
    } else {
        0
    };
    let under_maintenance_pressure =
        GatewayDataState::database_pool_summary_under_maintenance_pressure(summary);

    let mut samples = aether_common::metric_samples! {
        Gauge "usage_counter_exact_health_unavailable" => 0, "Whether the low-frequency exact usage counter health snapshot is unavailable.";
    };
    aether_common::push_metric_samples! {
        samples, labels = &labels;
        Gauge "database_pool_checked_out_connections" => summary.checked_out as u64, "Number of database connections currently checked out from the gateway pool.";
        Gauge "database_pool_idle_connections" => summary.idle as u64, "Number of idle database connections currently available in the gateway pool.";
        Gauge "database_pool_size_connections" => summary.pool_size as u64, "Current number of database connections opened by the gateway pool.";
        Gauge "database_pool_max_connections" => summary.max_connections as u64, "Configured maximum number of database connections for the gateway pool.";
        Gauge "database_pool_usage_basis_points" => usage_basis_points, "Database pool usage rate in basis points, where 10000 means 100 percent.";
        Gauge "database_pool_idle_reserve_connections" => GatewayDataState::maintenance_pool_idle_reserve(summary) as u64, "Idle database connections reserved for foreground traffic before maintenance defers.";
        Gauge "database_pool_under_maintenance_pressure" => u64::from(under_maintenance_pressure), "Whether maintenance workers should currently defer for foreground database pool capacity.";
    };
    samples
}

fn background_database_pool_metric_samples(
    summary: &aether_db::DatabasePoolSummary,
) -> Vec<MetricSample> {
    let labels = [MetricLabel::new("driver", summary.driver.to_string())];
    let usage_basis_points = if summary.usage_rate.is_finite() && summary.usage_rate > 0.0 {
        (summary.usage_rate * 100.0).round() as u64
    } else {
        0
    };

    aether_common::metric_samples! {
        labels = &labels;
        Gauge "background_database_pool_checked_out_connections" => summary.checked_out as u64, "Number of database connections checked out from the isolated background pool.";
        Gauge "background_database_pool_idle_connections" => summary.idle as u64, "Number of idle database connections in the isolated background pool.";
        Gauge "background_database_pool_max_connections" => summary.max_connections as u64, "Configured maximum connections for the isolated background database pool.";
        Gauge "background_database_pool_usage_basis_points" => usage_basis_points, "Background database pool usage rate in basis points, where 10000 means 100 percent.";
    }
}

fn postgres_observability_metric_samples(
    snapshot: Option<&aether_db::DatabasePostgresObservabilitySnapshot>,
) -> Vec<MetricSample> {
    let labels = [MetricLabel::new("driver", "postgres")];
    let available = u64::from(snapshot.is_some());
    let snapshot = snapshot.copied().unwrap_or_default();

    aether_common::metric_samples! {
        labels = &labels;
        Gauge "postgres_observability_available" => available, "Whether Postgres system catalog observability is configured and available.";
        Gauge "postgres_observability_unavailable" => 0, "Whether Postgres system catalog observability could not be read for this scrape.";
        Gauge "postgres_active_connections" => snapshot.active_connections, "Number of active connections reported by pg_stat_activity for the current database.";
        Gauge "postgres_idle_connections" => snapshot.idle_connections, "Number of idle connections reported by pg_stat_activity for the current database.";
        Gauge "postgres_idle_in_transaction_connections" => snapshot.idle_in_transaction_connections, "Number of idle-in-transaction connections reported by pg_stat_activity for the current database.";
        Gauge "postgres_waiting_connections" => snapshot.waiting_connections, "Number of connections currently waiting on an event in pg_stat_activity for the current database.";
        Gauge "postgres_lock_waiting_connections" => snapshot.lock_waiting_connections, "Number of connections currently waiting on locks in pg_stat_activity for the current database.";
        Gauge "postgres_oldest_active_query_age_ms" => snapshot.oldest_active_query_age_ms, "Age in milliseconds of the oldest active Postgres query for the current database.";
        Gauge "postgres_oldest_transaction_age_ms" => snapshot.oldest_transaction_age_ms, "Age in milliseconds of the oldest Postgres transaction for the current database.";
        Counter "postgres_deadlocks_total" => snapshot.deadlocks_total, "Total Postgres deadlocks reported by pg_stat_database for the current database.";
        Counter "postgres_block_read_total" => snapshot.block_read_total, "Total Postgres heap/index blocks read from storage for the current database.";
        Counter "postgres_block_hit_total" => snapshot.block_hit_total, "Total Postgres heap/index block cache hits for the current database.";
        Gauge "postgres_block_cache_hit_rate_basis_points" => snapshot.block_cache_hit_rate_basis_points, "Postgres block cache hit rate for the current database in basis points.";
        Counter "postgres_temp_files_total" => snapshot.temp_files_total, "Total temporary files created by Postgres for the current database.";
        Counter "postgres_temp_bytes_total" => snapshot.temp_bytes_total, "Total temporary bytes written by Postgres for the current database.";
        Counter "postgres_xact_commit_total" => snapshot.xact_commit_total, "Total committed Postgres transactions for the current database.";
        Counter "postgres_xact_rollback_total" => snapshot.xact_rollback_total, "Total rolled back Postgres transactions for the current database.";
        Gauge "postgres_wal_observability_available" => snapshot.wal_observability_available, "Whether Postgres WAL statistics are available for this scrape.";
        Gauge "postgres_wal_observability_unavailable" => snapshot.wal_observability_unavailable, "Whether Postgres WAL statistics could not be read for this scrape.";
        Counter "postgres_wal_records_total" => snapshot.wal_records_total, "Total WAL records reported by Postgres.";
        Counter "postgres_wal_fpi_total" => snapshot.wal_fpi_total, "Total WAL full-page images reported by Postgres.";
        Counter "postgres_wal_bytes_total" => snapshot.wal_bytes_total, "Total WAL bytes reported by Postgres.";
        Counter "postgres_wal_buffers_full_total" => snapshot.wal_buffers_full_total, "Total times WAL buffers were full in Postgres.";
        Counter "postgres_wal_write_total" => snapshot.wal_write_total, "Total WAL write operations reported by Postgres.";
        Counter "postgres_wal_sync_total" => snapshot.wal_sync_total, "Total WAL sync operations reported by Postgres.";
        Counter "postgres_wal_write_time_ms_total" => snapshot.wal_write_time_ms_total, "Total Postgres WAL write time in milliseconds.";
        Counter "postgres_wal_sync_time_ms_total" => snapshot.wal_sync_time_ms_total, "Total Postgres WAL sync time in milliseconds.";
        Gauge "postgres_checkpoint_observability_available" => snapshot.checkpoint_observability_available, "Whether Postgres checkpoint statistics are available for this scrape.";
        Gauge "postgres_checkpoint_observability_unavailable" => snapshot.checkpoint_observability_unavailable, "Whether Postgres checkpoint statistics could not be read for this scrape.";
        Counter "postgres_checkpoints_timed_total" => snapshot.checkpoints_timed_total, "Total timed Postgres checkpoints reported by the checkpointer.";
        Counter "postgres_checkpoints_requested_total" => snapshot.checkpoints_requested_total, "Total requested Postgres checkpoints reported by the checkpointer.";
        Counter "postgres_checkpoint_write_time_ms_total" => snapshot.checkpoint_write_time_ms_total, "Total Postgres checkpoint write time in milliseconds.";
        Counter "postgres_checkpoint_sync_time_ms_total" => snapshot.checkpoint_sync_time_ms_total, "Total Postgres checkpoint sync time in milliseconds.";
        Counter "postgres_buffers_checkpoint_total" => snapshot.buffers_checkpoint_total, "Total buffers written during Postgres checkpoints.";
        Counter "postgres_buffers_backend_total" => snapshot.buffers_backend_total, "Total Postgres buffers written by backend processes.";
        Gauge "postgres_statement_observability_available" => snapshot.statement_observability_available, "Whether pg_stat_statements aggregate statistics are available for this scrape.";
        Gauge "postgres_statement_observability_unavailable" => snapshot.statement_observability_unavailable, "Whether pg_stat_statements aggregate statistics could not be read for this scrape.";
        Counter "postgres_statement_top_calls_total" => snapshot.statement_top_calls_total, "Total calls across the top Postgres statements by execution time.";
        Counter "postgres_statement_top_exec_time_ms_total" => snapshot.statement_top_exec_time_ms_total, "Total execution time across the top Postgres statements by execution time.";
        Gauge "postgres_statement_top_max_mean_exec_time_ms" => snapshot.statement_top_max_mean_exec_time_ms, "Maximum mean execution time among the top Postgres statements.";
        Gauge "postgres_statement_top_max_exec_time_ms" => snapshot.statement_top_max_exec_time_ms, "Maximum execution time among the top Postgres statements.";
        Counter "postgres_statement_top_shared_blks_read_total" => snapshot.statement_top_shared_blks_read_total, "Total shared blocks read across the top Postgres statements.";
        Counter "postgres_statement_top_shared_blks_hit_total" => snapshot.statement_top_shared_blks_hit_total, "Total shared block hits across the top Postgres statements.";
        Counter "postgres_statement_top_temp_blks_total" => snapshot.statement_top_temp_blks_total, "Total temporary blocks across the top Postgres statements.";
    }
}

fn postgres_observability_unavailable_metric_samples() -> Vec<MetricSample> {
    let labels = [MetricLabel::new("driver", "postgres")];
    aether_common::metric_samples! {
        labels = &labels;
        Gauge "postgres_observability_available" => 0, "Whether Postgres system catalog observability is configured and available.";
        Gauge "postgres_observability_unavailable" => 1, "Whether Postgres system catalog observability could not be read for this scrape.";
    }
}

fn postgres_activity_group_metric_samples(
    groups: &[aether_db::DatabasePostgresActivityGroup],
) -> Vec<MetricSample> {
    let driver_labels = [MetricLabel::new("driver", "postgres")];
    let mut samples = aether_common::metric_samples! {
        labels = &driver_labels;
        Gauge "postgres_activity_groups_available" => 1, "Whether grouped pg_stat_activity diagnostics are available for this scrape.";
    };

    for (index, group) in groups.iter().enumerate() {
        let labels = [
            MetricLabel::new("driver", "postgres"),
            MetricLabel::new("rank", (index + 1).to_string()),
            MetricLabel::new("state", group.state.clone()),
            MetricLabel::new("wait_event_type", group.wait_event_type.clone()),
            MetricLabel::new("wait_event", group.wait_event.clone()),
            MetricLabel::new("query_prefix", group.query_prefix.clone()),
        ];
        aether_common::push_metric_samples! {
            samples, labels = &labels;
            Gauge "postgres_activity_group_connections" => group.connections, "Connections in a grouped pg_stat_activity bucket ranked by connection count.";
            Gauge "postgres_activity_group_max_query_age_ms" => group.max_query_age_ms, "Maximum query age in milliseconds for a grouped pg_stat_activity bucket.";
            Gauge "postgres_activity_group_max_transaction_age_ms" => group.max_transaction_age_ms, "Maximum transaction age in milliseconds for a grouped pg_stat_activity bucket.";
        };
    }

    samples
}

fn postgres_activity_group_unavailable_metric_samples() -> Vec<MetricSample> {
    let labels = [MetricLabel::new("driver", "postgres")];
    aether_common::metric_samples! {
        labels = &labels;
        Gauge "postgres_activity_groups_available" => 0, "Whether grouped pg_stat_activity diagnostics are available for this scrape.";
    }
}

fn redis_runtime_metric_samples(
    snapshot: Option<&RedisRuntimeDiagnostics>,
    unavailable: bool,
) -> Vec<MetricSample> {
    let labels = [MetricLabel::new("backend", "redis")];
    let enabled = u64::from(snapshot.is_some() || unavailable);
    let mut samples = aether_common::metric_samples! {
        labels = &labels;
        Gauge "redis_runtime_enabled" => enabled, "Whether the gateway runtime state backend is Redis.";
        Gauge "redis_runtime_health_unavailable" => u64::from(unavailable), "Whether Redis runtime diagnostics could not be read for this scrape.";
    };

    let Some(snapshot) = snapshot else {
        samples.extend(redis_runtime_zero_metric_samples(&labels));
        return samples;
    };

    let keyspace_total = snapshot
        .keyspace_hits
        .unwrap_or_default()
        .saturating_add(snapshot.keyspace_misses.unwrap_or_default());
    let hit_rate_basis_points = snapshot
        .keyspace_hits
        .unwrap_or_default()
        .saturating_mul(10_000)
        .checked_div(keyspace_total)
        .unwrap_or_default();
    let memory_usage_basis_points = snapshot
        .maxmemory_bytes
        .filter(|maxmemory| *maxmemory > 0)
        .map(|maxmemory| {
            snapshot
                .used_memory_bytes
                .unwrap_or_default()
                .saturating_mul(10_000)
                / maxmemory
        })
        .unwrap_or_default();

    aether_common::push_metric_samples! {
        samples, labels = &labels;
        Gauge "redis_runtime_connected_clients" => snapshot.connected_clients.unwrap_or_default(), "Number of clients currently connected to Redis.";
        Gauge "redis_runtime_blocked_clients" => snapshot.blocked_clients.unwrap_or_default(), "Number of Redis clients currently blocked by blocking commands.";
        Counter "redis_runtime_total_connections_received" => snapshot.total_connections_received.unwrap_or_default(), "Total number of Redis connections received by the server.";
        Counter "redis_runtime_rejected_connections_total" => snapshot.rejected_connections.unwrap_or_default(), "Total number of Redis connections rejected by maxclients.";
        Counter "redis_runtime_total_commands_processed" => snapshot.total_commands_processed.unwrap_or_default(), "Total Redis commands processed by the server.";
        Gauge "redis_runtime_instantaneous_ops_per_sec" => snapshot.instantaneous_ops_per_sec.unwrap_or_default(), "Redis instantaneous operations per second.";
        Counter "redis_runtime_total_error_replies" => snapshot.total_error_replies.unwrap_or_default(), "Total Redis error replies returned by the server.";
        Counter "redis_runtime_expired_keys_total" => snapshot.expired_keys.unwrap_or_default(), "Total number of Redis keys expired by the server.";
        Counter "redis_runtime_evicted_keys_total" => snapshot.evicted_keys.unwrap_or_default(), "Total number of Redis keys evicted by maxmemory policy.";
        Counter "redis_runtime_keyspace_hits_total" => snapshot.keyspace_hits.unwrap_or_default(), "Total number of Redis keyspace hits.";
        Counter "redis_runtime_keyspace_misses_total" => snapshot.keyspace_misses.unwrap_or_default(), "Total number of Redis keyspace misses.";
        Gauge "redis_runtime_keyspace_hit_rate_basis_points" => hit_rate_basis_points, "Redis keyspace hit rate in basis points, where 10000 means 100 percent.";
        Gauge "redis_runtime_used_memory_bytes" => snapshot.used_memory_bytes.unwrap_or_default(), "Redis used memory in bytes.";
        Gauge "redis_runtime_maxmemory_bytes" => snapshot.maxmemory_bytes.unwrap_or_default(), "Redis configured maxmemory in bytes, or 0 when unlimited.";
        Gauge "redis_runtime_memory_usage_basis_points" => memory_usage_basis_points, "Redis memory usage relative to maxmemory in basis points, where 10000 means 100 percent; 0 when maxmemory is unlimited.";
        Gauge "redis_runtime_memory_fragmentation_ratio_basis_points" => snapshot.memory_fragmentation_ratio_basis_points.unwrap_or_default(), "Redis memory fragmentation ratio scaled by 10000.";
    };

    for lane in &snapshot.lanes {
        let lane_labels = [
            MetricLabel::new("backend", "redis"),
            MetricLabel::new("lane", lane.lane),
        ];
        aether_common::push_metric_samples! {
            samples, labels = &lane_labels;
            Counter "redis_runtime_lane_command_errors_total" => lane.command_errors, "Total Redis runtime command errors by connection lane.";
            Counter "redis_runtime_lane_command_count_total" => lane.command_count, "Total Redis runtime commands observed by connection lane.";
            Counter "redis_runtime_lane_command_latency_ms_sum" => lane.command_latency_total_ms, "Cumulative Redis runtime command latency in milliseconds by connection lane.";
            Counter "redis_runtime_lane_command_latency_ms_count" => lane.command_count, "Total Redis runtime command latency observations by connection lane.";
            Gauge "redis_runtime_lane_command_latency_ms_max" => lane.command_latency_max_ms, "Maximum Redis runtime command latency in milliseconds by connection lane since process start.";
        };
        for bucket in &lane.command_latency_buckets {
            let mut bucket_labels = lane_labels.to_vec();
            bucket_labels.push(MetricLabel::new(
                "le",
                bucket
                    .le_ms
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "+Inf".to_string()),
            ));
            samples.push(
                MetricSample::new(
                    "redis_runtime_lane_command_latency_ms_bucket",
                    "Cumulative Redis runtime command latency histogram bucket by connection lane.",
                    MetricKind::Counter,
                    bucket.count,
                )
                .with_labels(bucket_labels),
            );
        }
        aether_common::push_metric_samples! {
            samples, labels = &lane_labels;
            Counter "redis_runtime_lane_command_timeouts_total" => lane.command_timeouts, "Total Redis runtime command timeouts by connection lane.";
        };
    }

    samples
}

fn redis_runtime_zero_metric_samples(labels: &[MetricLabel]) -> Vec<MetricSample> {
    aether_common::metric_samples! {
        labels = labels;
        Gauge "redis_runtime_connected_clients" => 0, "Number of clients currently connected to Redis.";
        Gauge "redis_runtime_blocked_clients" => 0, "Number of Redis clients currently blocked by blocking commands.";
        Gauge "redis_runtime_used_memory_bytes" => 0, "Redis used memory in bytes.";
        Gauge "redis_runtime_memory_usage_basis_points" => 0, "Redis memory usage relative to maxmemory in basis points, where 10000 means 100 percent; 0 when maxmemory is unlimited.";
    }
}

fn usage_runtime_metric_samples(
    snapshot: &usage::UsageRuntimeMetricsSnapshot,
) -> Vec<MetricSample> {
    aether_common::metric_samples! {
        Gauge "usage_runtime_shutdown_started" => u64::from(snapshot.shutdown_started), "Whether local usage admission is closed for shutdown.";
        Gauge "usage_runtime_producers_in_flight" => snapshot.producers_in_flight as u64, "Tracked requests and finalizers that can still submit usage events.";
        Gauge "usage_runtime_delayed_lifecycle_pending" => snapshot.delayed_lifecycle_pending as u64, "Delayed lifecycle events still held in this process.";
        Gauge "usage_runtime_enabled" => u64::from(snapshot.enabled), "Whether the gateway usage runtime is enabled.";
        Gauge "usage_runtime_queue_terminal_events_enabled" => u64::from(snapshot.queue_terminal_events), "Whether terminal usage events are queued before settlement.";
        Gauge "usage_runtime_queue_lifecycle_events_enabled" => u64::from(snapshot.queue_lifecycle_events), "Whether lifecycle usage events are queued.";
        Gauge "usage_runtime_queue_worker_count" => snapshot.worker_count as u64, "Minimum configured number of usage queue worker consumers.";
        Gauge "usage_runtime_queue_worker_autoscale_enabled" => u64::from(snapshot.worker_autoscale_enabled), "Whether usage queue worker autoscaling is enabled.";
        Gauge "usage_runtime_queue_worker_max_count" => snapshot.worker_max_count as u64, "Maximum configured number of elastic usage queue worker consumers.";
        Gauge "usage_runtime_queue_worker_record_concurrency_limit" => snapshot.worker_record_concurrency_limit.unwrap_or_default() as u64, "Maximum concurrent usage queue worker record writes; zero means unlimited.";
        Gauge "usage_runtime_queue_worker_record_concurrency_in_flight" => snapshot.worker_record_concurrency_in_flight as u64, "Current usage queue worker record writes in flight.";
        Gauge "usage_runtime_queue_worker_record_concurrency_max_in_flight" => snapshot.worker_record_concurrency_max_in_flight as u64, "Maximum observed usage queue worker record writes in flight.";
        Counter "usage_runtime_queue_worker_record_concurrency_wait_total" => snapshot.worker_record_concurrency_wait_total, "Total usage queue worker record writes that had to wait for the record concurrency gate.";
        Counter "usage_runtime_queue_worker_record_deferred_total" => snapshot.worker_record_deferred_total, "Total usage queue worker record writes deferred briefly because the database pool was under foreground pressure.";
        Gauge "usage_runtime_queue_worker_active_count" => snapshot.worker_active_count as u64, "Current active usage queue worker consumers managed by the supervisor.";
        Gauge "usage_runtime_queue_worker_desired_count" => snapshot.worker_desired_count as u64, "Current desired usage queue worker consumers selected by autoscaling.";
        Counter "usage_runtime_queue_worker_read_batches_total" => snapshot.worker_read_batches_total, "Total successful usage queue read batches observed by supervised workers.";
        Counter "usage_runtime_queue_worker_read_entries_total" => snapshot.worker_read_entries_total, "Total usage queue entries read by supervised workers.";
        Counter "usage_runtime_queue_worker_reclaimed_entries_total" => snapshot.worker_reclaimed_entries_total, "Total stale usage queue entries reclaimed by supervised workers.";
        Counter "usage_runtime_queue_worker_acked_entries_total" => snapshot.worker_acked_entries_total, "Total usage queue entries acknowledged and deleted by supervised workers.";
        Counter "usage_runtime_queue_worker_dead_lettered_entries_total" => snapshot.worker_dead_lettered_entries_total, "Total usage queue entries moved to dead letter by supervised workers.";
        Counter "usage_runtime_queue_worker_process_failures_total" => snapshot.worker_process_failures_total, "Total usage queue processing failures observed by supervised workers.";
        Counter "usage_runtime_queue_worker_read_failures_total" => snapshot.worker_read_failures_total, "Total usage queue read failures observed by supervised workers.";
        Counter "usage_runtime_queue_worker_reclaim_failures_total" => snapshot.worker_reclaim_failures_total, "Total usage queue reclaim failures observed by supervised workers.";
        Gauge "usage_runtime_retry_deferred_lifecycle_events_enabled" => u64::from(snapshot.retry_deferred_lifecycle_events), "Whether deferred lifecycle usage events are scheduled for local enqueue retry.";
        Gauge "usage_runtime_queue_payload_max_bytes" => snapshot.queue_payload_max_bytes as u64, "Maximum serialized JSON payload bytes for a new usage queue message.";
        Counter "usage_runtime_queue_payload_downgraded_total" => snapshot.queue_payload_downgraded_total, "Process-wide enqueue and retry validation encoding attempts that omitted diagnostic data after exceeding the payload limit; not unique events.";
        Counter "usage_runtime_queue_payload_rejected_total" => snapshot.queue_payload_rejected_total, "Process-wide enqueue and retry validation encoding attempts rejected because the payload exceeded its limit or billing facts could not be preserved; not unique events.";
        Gauge "usage_runtime_queue_read_payload_budget_bytes" => snapshot.queue_read_payload_budget_bytes as u64, "Process-wide payload reservation limit for usage worker reads and reclaims; not a wire or heap limit.";
        Gauge "usage_runtime_queue_read_batch_payload_bytes" => snapshot.queue_read_batch_payload_bytes as u64, "Target payload reservation per usage worker batch, allowing at least one configured maximum payload.";
        Gauge "usage_runtime_queue_read_payload_reserved_bytes" => snapshot.queue_read_payload_reserved_bytes as u64, "Process-wide logical payload bytes reserved by usage worker reads, reclaims and unprocessed batches.";
        Gauge "usage_runtime_queue_read_payload_waiters" => snapshot.queue_read_payload_waiters as u64, "Usage workers currently waiting for shared payload reservation capacity.";
        Counter "usage_runtime_queue_read_payload_wait_total" => snapshot.queue_read_payload_wait_total, "Process-wide usage worker batch reservation attempts that had to wait for capacity.";
        Counter "usage_runtime_queue_read_actual_field_bytes_total" => snapshot.queue_read_actual_field_bytes_total, "Cumulative key and value bytes observed in reserved usage worker batches, including repeated reclaims; excludes Redis framing and allocations.";
        Counter "usage_runtime_queue_read_oversized_entries_total" => snapshot.queue_read_oversized_entries_total, "Observed usage entries whose combined field value bytes exceed the consumer payload estimate, including repeated reclaims.";
        Counter "usage_runtime_queue_read_oversized_batches_total" => snapshot.queue_read_oversized_batches_total, "Observed usage batches whose combined field value bytes exceed their initial reservation; entries remain eligible for processing.";
        Gauge "usage_runtime_event_capture_memory_budget_bytes" => snapshot.event_capture_memory_budget_bytes as u64, "Process-wide diagnostic JSON heap estimate budget for retained usage events.";
        Gauge "usage_runtime_dlq_encoding_budget_bytes" => snapshot.dlq_encoding_budget_bytes as u64, "Process-wide logical raw string and JSON reservation limit for dead letter encoding; excludes Redis buffers.";
        Gauge "usage_runtime_dlq_encoding_max_jobs" => snapshot.dlq_encoding_max_jobs as u64, "Maximum admitted dead letter encoding and write jobs per process.";
        Gauge "usage_runtime_dlq_encoding_reserved_bytes" => snapshot.dlq_encoding_reserved_bytes as u64, "Logical raw string and JSON bytes reserved by admitted dead letter jobs.";
        Gauge "usage_runtime_dlq_encoding_active_jobs" => snapshot.dlq_encoding_active_jobs as u64, "Admitted dead letter jobs awaiting or performing encoding or queue writes.";
        Counter "usage_runtime_dlq_encoding_capacity_rejected_total" => snapshot.dlq_encoding_capacity_rejected_total, "Dead letter attempts rejected because encoding byte or job capacity was occupied; source remains pending.";
        Counter "usage_runtime_dlq_encoding_oversized_rejected_total" => snapshot.dlq_encoding_oversized_rejected_total, "Dead letter attempts rejected because the conservative encoding reservation exceeded the total budget or overflowed.";
        Counter "usage_runtime_dlq_encoding_encoded_total" => snapshot.dlq_encoding_encoded_total, "Completed dead letter JSON encodings, including repeated attempts; not successful archives.";
        Gauge "usage_runtime_event_capture_memory_retained_bytes" => snapshot.event_capture_memory_retained_bytes as u64, "Estimated diagnostic JSON heap retained by budgeted usage events and their clones.";
        Counter "usage_runtime_event_capture_memory_downgraded_total" => snapshot.event_capture_memory_downgraded_total, "Usage event diagnostic captures omitted after memory budget exhaustion.";
        Gauge "usage_runtime_terminal_submission_limit" => snapshot.terminal_submission_limit as u64, "Maximum concurrent end-to-end terminal usage submissions.";
        Gauge "usage_runtime_terminal_submission_pending" => snapshot.terminal_submission_pending as u64, "Terminal usage submissions waiting for or using end-to-end admission.";
        Gauge "usage_runtime_terminal_submission_max_pending" => snapshot.terminal_submission_max_pending as u64, "Maximum observed terminal usage submissions waiting for or using admission.";
        Gauge "usage_runtime_terminal_submission_in_flight" => snapshot.terminal_submission_in_flight as u64, "Current end-to-end terminal usage submissions in flight.";
        Gauge "usage_runtime_terminal_submission_max_in_flight" => snapshot.terminal_submission_max_in_flight as u64, "Maximum observed concurrent end-to-end terminal usage submissions.";
        Counter "usage_runtime_terminal_submission_rejected_total" => snapshot.terminal_submission_rejected_total, "Total terminal usage submissions rejected by bounded ingress admission.";
        Gauge "usage_runtime_terminal_enqueue_in_flight" => snapshot.terminal_enqueue_in_flight, "Current terminal usage enqueue operations in flight.";
        Counter "usage_runtime_terminal_enqueue_deferred_total" => snapshot.terminal_enqueue_deferred_total, "Total terminal usage enqueue operations deferred after Redis failure, circuit open, or in-flight saturation.";
        Counter "usage_runtime_terminal_enqueue_deferred_direct_write_total" => snapshot.terminal_enqueue_deferred_direct_write_total, "Total deferred terminal usage events persisted through bounded direct database fallback.";
        Counter "usage_runtime_terminal_enqueue_deferred_dropped_total" => snapshot.terminal_enqueue_deferred_dropped_total, "Total deferred terminal usage events dropped after all bounded fallback capacity was exhausted.";
        Counter "usage_runtime_terminal_enqueue_deferred_retry_total" => snapshot.terminal_enqueue_deferred_retry_total, "Total deferred terminal usage events scheduled for local retry.";
        Counter "usage_runtime_terminal_enqueue_failed_total" => snapshot.terminal_enqueue_failed_total, "Total terminal usage enqueue failures that opened the terminal enqueue circuit.";
        Gauge "usage_runtime_terminal_direct_fallback_limit" => snapshot.terminal_direct_fallback_limit as u64, "Maximum concurrent terminal direct database fallback operations.";
        Gauge "usage_runtime_terminal_direct_fallback_in_flight" => snapshot.terminal_direct_fallback_in_flight as u64, "Current terminal direct database fallback operations in flight.";
        Gauge "usage_runtime_terminal_direct_fallback_max_in_flight" => snapshot.terminal_direct_fallback_max_in_flight as u64, "Maximum observed concurrent terminal direct database fallback operations.";
        Counter "usage_runtime_terminal_direct_fallback_succeeded_total" => snapshot.terminal_direct_fallback_succeeded_total, "Total terminal events persisted through direct database fallback.";
        Counter "usage_runtime_terminal_direct_fallback_failed_total" => snapshot.terminal_direct_fallback_failed_total, "Total terminal direct database fallback operations that failed.";
        Counter "usage_runtime_terminal_direct_fallback_rejected_total" => snapshot.terminal_direct_fallback_rejected_total, "Total terminal direct database fallback operations rejected because the writer was unavailable, pressured, or saturated.";
        Gauge "usage_runtime_lifecycle_enqueue_in_flight" => snapshot.lifecycle_enqueue_in_flight, "Current lifecycle usage enqueue operations in flight.";
        Counter "usage_runtime_lifecycle_enqueue_deferred_total" => snapshot.lifecycle_enqueue_deferred_total, "Total lifecycle usage enqueue operations deferred by circuit or in-flight limits.";
        Counter "usage_runtime_lifecycle_enqueue_deferred_dropped_total" => snapshot.lifecycle_enqueue_deferred_dropped_total, "Total deferred lifecycle usage events dropped instead of retrying.";
        Counter "usage_runtime_lifecycle_enqueue_deferred_retry_total" => snapshot.lifecycle_enqueue_deferred_retry_total, "Total deferred lifecycle usage events scheduled for local retry.";
        Counter "usage_runtime_lifecycle_enqueue_failed_total" => snapshot.lifecycle_enqueue_failed_total, "Total lifecycle usage enqueue failures that opened the lifecycle enqueue circuit.";
        Gauge "usage_runtime_lifecycle_submission_capacity" => snapshot.lifecycle_submission_capacity as u64, "Soft capacity of the keyed lifecycle submission dispatcher.";
        Gauge "usage_runtime_lifecycle_submission_workers" => snapshot.lifecycle_submission_workers as u64, "Number of keyed lifecycle submission workers.";
        Gauge "usage_runtime_lifecycle_submission_pending" => snapshot.lifecycle_submission_pending as u64, "Lifecycle submission slots queued or executing, including their database writes.";
        Gauge "usage_runtime_lifecycle_submission_max_pending" => snapshot.lifecycle_submission_max_pending as u64, "Maximum observed lifecycle submission slots queued or executing.";
        Counter "usage_runtime_lifecycle_submission_enqueued_total" => snapshot.lifecycle_submission_enqueued_total, "Total lifecycle submission slots admitted to keyed workers.";
        Counter "usage_runtime_lifecycle_submission_coalesced_total" => snapshot.lifecycle_submission_coalesced_total, "Total lifecycle submissions coalesced into an existing request slot.";
        Counter "usage_runtime_lifecycle_submission_overflow_total" => snapshot.lifecycle_submission_overflow_total, "Total lifecycle submissions that used an overflow or worker-unavailable path.";
        Counter "usage_runtime_lifecycle_submission_processed_total" => snapshot.lifecycle_submission_processed_total, "Total keyed lifecycle submission slots fully executed.";
        Gauge "usage_runtime_ordered_lifecycle_pending" => snapshot.ordered_lifecycle_pending as u64, "Current lifecycle phases waiting for an earlier phase of the same request.";
        Gauge "usage_runtime_ordered_lifecycle_max_pending" => snapshot.ordered_lifecycle_max_pending as u64, "Maximum observed lifecycle phases waiting in the per-request ordered dispatcher.";
        Gauge "usage_runtime_pending_persistence_capacity" => snapshot.pending_persistence_capacity as u64, "Hard queued-record capacity of the pending lifecycle persistence dispatcher.";
        Gauge "usage_runtime_pending_persistence_pending" => snapshot.pending_persistence_pending as u64, "Current pending lifecycle records queued, writing, or retrying persistence.";
        Gauge "usage_runtime_pending_persistence_max_pending" => snapshot.pending_persistence_max_pending as u64, "Maximum observed pending lifecycle records queued, writing, or retrying persistence.";
        Counter "usage_runtime_pending_persistence_batch_flush_total" => snapshot.pending_persistence_batch_flush_total, "Total pending lifecycle persistence batches submitted to repository writers.";
        Counter "usage_runtime_pending_persistence_batch_records_total" => snapshot.pending_persistence_batch_records_total, "Total pending lifecycle records included in persistence batches.";
        Gauge "usage_runtime_pending_persistence_max_batch_size" => snapshot.pending_persistence_max_batch_size as u64, "Maximum observed pending lifecycle persistence dispatcher batch size.";
        Counter "usage_runtime_pending_persistence_batch_failed_total" => snapshot.pending_persistence_batch_failed_total, "Total failed pending lifecycle persistence batch or isolated retry attempts.";
        Counter "usage_runtime_pending_persistence_retried_total" => snapshot.pending_persistence_retried_total, "Total pending lifecycle records retained for a batch or isolated persistence retry.";
        Counter "usage_runtime_pending_persistence_overflow_total" => snapshot.pending_persistence_overflow_total, "Total pending-only lifecycle records skipped at capacity so later phases can create the usage row.";
        Gauge "usage_runtime_lifecycle_coalescer_entries" => snapshot.lifecycle_coalescer_entries as u64, "Current request lifecycle markers retained by the coalescer.";
        Counter "usage_runtime_lifecycle_coalescer_compact_total" => snapshot.lifecycle_coalescer_compact_total, "Total lifecycle coalescer expiry compactions.";
        Counter "usage_runtime_lifecycle_coalescer_compact_entries_scanned_total" => snapshot.lifecycle_coalescer_compact_entries_scanned_total, "Total lifecycle marker entries examined by expiry compactions.";
        Gauge "usage_runtime_first_byte_persistence_capacity" => snapshot.first_byte_persistence_capacity as u64, "Maximum number of first-byte transitions buffered for direct persistence.";
        Gauge "usage_runtime_first_byte_persistence_pending" => snapshot.first_byte_persistence_pending as u64, "Current first-byte transitions queued or active in the direct persistence dispatcher.";
        Gauge "usage_runtime_first_byte_persistence_max_pending" => snapshot.first_byte_persistence_max_pending as u64, "Maximum observed first-byte transitions queued or active in the direct persistence dispatcher.";
        Counter "usage_runtime_first_byte_persistence_batch_flush_total" => snapshot.first_byte_persistence_batch_flush_total, "Total first-byte persistence dispatcher batches submitted to a repository writer.";
        Counter "usage_runtime_first_byte_persistence_batch_records_total" => snapshot.first_byte_persistence_batch_records_total, "Total first-byte transitions included in dispatcher batches before repository deduplication.";
        Gauge "usage_runtime_first_byte_persistence_max_batch_size" => snapshot.first_byte_persistence_max_batch_size as u64, "Maximum first-byte transitions collected in one dispatcher batch.";
        Counter "usage_runtime_first_byte_persistence_batch_failed_total" => snapshot.first_byte_persistence_batch_failed_total, "Total first-byte persistence dispatcher batches that failed before queue fallback.";
        Counter "usage_runtime_first_byte_persistence_dispatched_total" => snapshot.first_byte_persistence_dispatched_total, "Total first-byte transitions admitted to the direct persistence dispatcher.";
        Counter "usage_runtime_first_byte_persistence_overflow_total" => snapshot.first_byte_persistence_overflow_total, "Total first-byte transitions redirected to the lifecycle queue because the direct dispatcher was full or closed.";
        Counter "usage_runtime_first_byte_persistence_cancelled_total" => snapshot.first_byte_persistence_cancelled_total, "Total buffered first-byte transitions cancelled after a terminal event became durable.";
        Counter "usage_runtime_first_byte_persistence_direct_succeeded_total" => snapshot.first_byte_persistence_direct_succeeded_total, "Total first-byte transitions persisted through the direct repository path.";
        Counter "usage_runtime_first_byte_persistence_direct_failed_total" => snapshot.first_byte_persistence_direct_failed_total, "Total direct first-byte persistence attempts that failed before queue fallback.";
        Counter "usage_runtime_first_byte_persistence_fallback_accepted_total" => snapshot.first_byte_persistence_fallback_accepted_total, "Total first-byte transitions accepted by Redis or the bounded local enqueue retry path after direct persistence was unavailable or failed.";
        Counter "usage_runtime_first_byte_persistence_fallback_failed_total" => snapshot.first_byte_persistence_fallback_failed_total, "Total first-byte transitions rejected by both direct persistence and queue fallback.";
        Counter "usage_runtime_enqueue_retry_scheduled_total" => snapshot.enqueue_retry_scheduled_total, "Total usage events scheduled into the local enqueue dispatcher, including primary terminal events and retries.";
        Counter "usage_runtime_enqueue_retry_recovered_total" => snapshot.enqueue_retry_recovered_total, "Total usage events successfully appended by the local enqueue dispatcher.";
        Gauge "usage_runtime_enqueue_retry_pending" => snapshot.enqueue_retry_pending, "Current usage events waiting or retrying in the local enqueue dispatcher.";
        Counter "usage_runtime_enqueue_retry_failed_total" => snapshot.enqueue_retry_failed_total, "Total Redis queue append attempts failed inside the local enqueue dispatcher.";
        Counter "usage_runtime_enqueue_retry_permanent_failure_total" => snapshot.enqueue_retry_permanent_failure_total, "Usage enqueue retry submissions rejected or queued events terminated because of permanent input errors.";
        Counter "usage_runtime_enqueue_retry_closed_or_unavailable_total" => snapshot.enqueue_retry_closed_or_unavailable_total, "Total usage events rejected because the local enqueue dispatcher was full, closed, or unavailable.";
    }
}

fn usage_queue_health_metric_samples(
    snapshot: &usage::UsageQueueHealthSnapshot,
) -> Vec<MetricSample> {
    let labels = [
        MetricLabel::new("stream", snapshot.stream_key.clone()),
        MetricLabel::new("group", snapshot.consumer_group.clone()),
    ];
    let dlq_labels = [MetricLabel::new("stream", snapshot.dlq_stream_key.clone())];
    let mut samples = aether_common::metric_samples! {
        Gauge "usage_queue_health_unavailable" => 0, "Whether usage runtime queue health could not be read for this scrape.";
    };
    aether_common::push_metric_samples! {
        samples, labels = &labels;
        Gauge "usage_queue_enabled" => u64::from(snapshot.enabled), "Whether the usage runtime queue is enabled.";
        Gauge "usage_queue_configured" => u64::from(snapshot.configured), "Whether a runtime queue backend is configured for usage workers.";
        Gauge "usage_queue_stream_length" => snapshot.stream_length, "Current number of entries retained in the usage runtime stream.";
        Gauge "usage_queue_group_pending" => snapshot.group_pending, "Current number of usage runtime stream entries pending acknowledgement.";
        Gauge "usage_queue_group_lag" => snapshot.group_lag.unwrap_or_default(), "Current number of usage runtime stream entries not yet delivered to the consumer group.";
        Gauge "usage_queue_oldest_pending_idle_ms" => snapshot.oldest_pending_idle_ms.unwrap_or_default(), "Idle milliseconds for the oldest pending usage runtime stream entry.";
    };
    aether_common::push_metric_samples! {
        samples, labels = &dlq_labels;
        Gauge "usage_queue_dlq_length" => snapshot.dlq_length, "Current number of retained usage runtime dead-letter stream entries.";
    };
    samples
}

async fn usage_queue_health_metric_samples_with_timeout<F, E>(
    timeout: Duration,
    future: F,
) -> Vec<MetricSample>
where
    F: std::future::Future<Output = Result<usage::UsageQueueHealthSnapshot, E>>,
{
    match tokio::time::timeout(timeout, future).await {
        Ok(Ok(snapshot)) => usage_queue_health_metric_samples(&snapshot),
        Ok(Err(_)) | Err(_) => aether_common::metric_samples! {
            Gauge "usage_queue_health_unavailable" => 1, "Whether usage runtime queue health could not be read for this scrape.";
        },
    }
}

fn usage_counter_pending_health_metric_samples(
    snapshot: &UsageCounterPendingHealthSnapshot,
    now_unix_secs: u64,
) -> Vec<MetricSample> {
    let oldest_pending_age_secs = snapshot
        .oldest_pending_created_at_unix_secs
        .filter(|_| snapshot.pending_rows > 0)
        .map(|created_at| now_unix_secs.saturating_sub(created_at))
        .unwrap_or_default();
    let mut samples = aether_common::metric_samples! {
        Gauge "usage_counter_health_unavailable" => 0, "Whether usage counter outbox health could not be read for this scrape.";
        Gauge "usage_counter_outbox_pending_rows" => snapshot.pending_rows, "Number of usage counter outbox rows waiting to be flushed.";
        Gauge "usage_counter_outbox_oldest_pending_age_seconds" => oldest_pending_age_secs, "Age of the oldest pending usage counter outbox row in seconds.";
        Gauge "usage_counter_outbox_oldest_pending_created_at_unix_secs" => snapshot.oldest_pending_created_at_unix_secs.filter(|_| snapshot.pending_rows > 0).unwrap_or_default(), "Unix timestamp of the oldest pending usage counter outbox row.";
    };
    for (kind, pending_rows) in &snapshot.pending_by_kind {
        let kind_labels = [MetricLabel::new("kind", kind.clone())];
        aether_common::push_metric_samples! {
            samples, labels = &kind_labels;
            Gauge "usage_counter_outbox_pending_rows_by_kind" => *pending_rows, "Number of pending usage counter outbox rows by counter kind.";
        };
    }
    samples
}

fn usage_counter_exact_health_metric_samples(
    snapshot: &UsageCounterHealthSnapshot,
    snapshot_age_secs: u64,
) -> Vec<MetricSample> {
    aether_common::metric_samples! {
        Gauge "usage_counter_outbox_processed_rows" => snapshot.processed_rows, "Number of usage counter outbox rows already processed, refreshed at low frequency.";
        Gauge "usage_counter_outbox_latest_processed_at_unix_secs" => snapshot.latest_processed_at_unix_secs.unwrap_or_default(), "Unix timestamp of the latest processed usage counter outbox row, refreshed at low frequency.";
        Gauge "usage_counter_exact_health_snapshot_age_seconds" => snapshot_age_secs, "Age in seconds of the low-frequency exact usage counter health snapshot.";
    }
}

fn merge_usage_counter_health_snapshots(
    pending: UsageCounterPendingHealthSnapshot,
    exact: UsageCounterHealthSnapshot,
) -> UsageCounterHealthSnapshot {
    UsageCounterHealthSnapshot {
        pending_rows: pending.pending_rows,
        processed_rows: exact.processed_rows,
        oldest_pending_created_at_unix_secs: pending.oldest_pending_created_at_unix_secs,
        latest_processed_at_unix_secs: exact.latest_processed_at_unix_secs,
        pending_by_kind: pending.pending_by_kind,
    }
}

async fn usage_counter_pending_health_metric_samples_with_timeout<F, E>(
    timeout: Duration,
    future: F,
    now_unix_secs: u64,
) -> Vec<MetricSample>
where
    F: std::future::Future<Output = Result<UsageCounterPendingHealthSnapshot, E>>,
{
    match tokio::time::timeout(timeout, future).await {
        Ok(Ok(snapshot)) => usage_counter_pending_health_metric_samples(&snapshot, now_unix_secs),
        Ok(Err(_)) | Err(_) => vec![MetricSample::new(
            "usage_counter_health_unavailable",
            "Whether usage counter outbox health could not be read for this scrape.",
            MetricKind::Gauge,
            1,
        )],
    }
}

fn should_preserve_runtime_miss_diagnostic(
    existing: &LocalExecutionRuntimeMissDiagnostic,
    next: &LocalExecutionRuntimeMissDiagnostic,
) -> bool {
    runtime_miss_diagnostic_has_candidate_signal(existing)
        && !runtime_miss_diagnostic_has_candidate_signal(next)
}

fn runtime_miss_diagnostic_has_candidate_signal(
    diagnostic: &LocalExecutionRuntimeMissDiagnostic,
) -> bool {
    diagnostic.candidate_count.unwrap_or(0) > 0
        || diagnostic.skipped_candidate_count.unwrap_or(0) > 0
        || !diagnostic.skip_reasons.is_empty()
}

fn admin_usage_aggregate_import_error(detail: String) -> GatewayError {
    // Import validation errors can include source row IDs, table names, and
    // adapter-specific details. Keep those details in process memory only;
    // the public/admin response receives a stable client-safe message.
    warn!(
        event_name = "admin_usage_aggregate_import_rejected",
        error_length = detail.len(),
        "usage aggregate import input was rejected"
    );
    GatewayError::Client {
        status: http::StatusCode::BAD_REQUEST,
        message: ADMIN_USAGE_AGGREGATE_INVALID_INPUT_DETAIL.to_string(),
    }
}

const ADMIN_USAGE_AGGREGATE_INVALID_INPUT_DETAIL: &str =
    "usage aggregate import payload is invalid";

impl AppState {
    pub fn with_http_connection_budget(mut self, budget: Arc<HttpConnectionBudget>) -> Self {
        self.http_connection_budget = Some(budget);
        self
    }
}

#[cfg(test)]
mod websocket_admission_tests {
    use super::*;

    #[tokio::test]
    async fn websocket_connections_use_independent_admission() {
        let state = AppState::new()
            .expect("gateway state should build")
            .with_request_concurrency_limit(1)
            .with_websocket_connection_limit(1);

        let request_permit = state
            .try_acquire_request_permit()
            .await
            .expect("request admission should succeed")
            .expect("request gate should return a permit");
        let websocket_permit = state
            .try_acquire_websocket_connection_permit()
            .await
            .expect("WebSocket admission should be independent")
            .expect("WebSocket gate should return a permit");

        assert_eq!(
            state
                .request_concurrency_snapshot()
                .expect("request gate should be configured")
                .in_flight,
            1
        );
        assert_eq!(
            state
                .websocket_connection_concurrency_snapshot()
                .expect("WebSocket gate should be configured")
                .in_flight,
            1
        );
        assert!(matches!(
            state.try_acquire_websocket_connection_permit().await,
            Err(RequestAdmissionError::Local(
                aether_common::runtime::ConcurrencyError::Saturated {
                    gate: "gateway_websocket_connections",
                    limit: 1,
                }
            ))
        ));

        drop(request_permit);
        state
            .try_acquire_request_permit()
            .await
            .expect("request admission should recover independently")
            .expect("request permit should be returned");
        drop(websocket_permit);
        state
            .try_acquire_websocket_connection_permit()
            .await
            .expect("WebSocket admission should recover after release")
            .expect("WebSocket permit should be returned");
    }

    #[tokio::test]
    async fn websocket_connection_metrics_cover_local_and_distributed_gates() {
        let runtime = RuntimeState::memory(MemoryRuntimeStateConfig::default());
        let distributed = runtime
            .semaphore(
                "gateway_websocket_connections_distributed",
                9,
                aether_runtime_state::RuntimeSemaphoreConfig::default(),
            )
            .expect("distributed semaphore should build");
        let state = AppState::new()
            .expect("gateway state should build")
            .with_websocket_connection_limit(7)
            .with_distributed_websocket_connection_gate(distributed);

        let samples = state.collect_metric_samples().await;
        assert!(samples.iter().any(|sample| {
            sample.name == "concurrency_available_permits"
                && sample.value == 7
                && sample.labels.iter().any(|label| {
                    label.key == "gate" && label.value == "gateway_websocket_connections"
                })
        }));
        assert!(samples.iter().any(|sample| {
            sample.name == "concurrency_available_permits"
                && sample.value == 9
                && sample.labels.iter().any(|label| {
                    label.key == "gate"
                        && label.value == "gateway_websocket_connections_distributed"
                })
        }));
    }
}
