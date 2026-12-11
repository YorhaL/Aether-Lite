use hmac::Mac;
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use aether_common::contracts::{ExecutionPlan, ExecutionResult};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{AppState, FrontdoorRuntimeGuardConfig, GatewayDataState};
use crate::usage;

#[cfg(test)]
impl AppState {
    pub(crate) fn with_data_state_for_tests(mut self, data_state: GatewayDataState) -> Self {
        self.replace_data_state(Arc::new(data_state));
        self.request_candidate_queue = None;
        self
    }

    pub(crate) fn without_request_candidate_queue_for_tests(mut self) -> Self {
        self.request_candidate_queue = None;
        self
    }

    pub(crate) fn with_frontdoor_runtime_guard_config_for_tests(
        mut self,
        config: FrontdoorRuntimeGuardConfig,
    ) -> Self {
        self.frontdoor_runtime_guards = Arc::new(config);
        self
    }

    pub(crate) fn with_usage_runtime_for_tests(
        mut self,
        config: usage::UsageRuntimeConfig,
    ) -> Self {
        self.usage_runtime =
            Arc::new(usage::UsageRuntime::new(config).expect("usage runtime config should build"));
        self
    }

    pub(crate) fn with_execution_runtime_sync_override_for_tests<F>(
        mut self,
        override_fn: F,
    ) -> Self
    where
        F: Fn(&ExecutionPlan) -> Result<ExecutionResult, crate::GatewayError>
            + Send
            + Sync
            + 'static,
    {
        self.execution_runtime_sync_override = Some(super::app::TestExecutionRuntimeSyncOverride(
            Arc::new(override_fn),
        ));
        self
    }

    pub(crate) fn with_admin_security_blacklist_for_tests<I>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let store = self
            .admin_security_blacklist_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        let mut guard = store
            .lock()
            .expect("admin security blacklist store should lock");
        for (ip_address, reason) in entries {
            self.runtime_state.kv_set_local_nowait(
                &format!("ip:blacklist:{ip_address}"),
                reason.clone(),
                None,
            );
            guard.insert(ip_address, reason);
        }
        drop(guard);
        self
    }

    pub(crate) fn with_admin_security_whitelist_for_tests<I>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = String>,
    {
        let store = self
            .admin_security_whitelist_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(std::collections::BTreeSet::new())));
        let mut guard = store
            .lock()
            .expect("admin security whitelist store should lock");
        for ip_address in entries {
            self.runtime_state
                .set_add_local_nowait("ip:whitelist", &ip_address);
            guard.insert(ip_address);
        }
        drop(guard);
        self
    }

    pub(crate) fn with_admin_monitoring_cache_affinity_entry_for_tests(
        mut self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        let store = self
            .admin_monitoring_cache_affinity_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        store
            .lock()
            .expect("admin monitoring cache affinity store should lock")
            .insert(cache_key.to_string(), payload.to_string());
        self
    }

    pub(crate) fn list_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
    ) -> Vec<(String, String)> {
        self.admin_monitoring_cache_affinity_store
            .as_ref()
            .map(|store| {
                store
                    .lock()
                    .expect("admin monitoring cache affinity store should lock")
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn remove_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize {
        let Some(store) = self.admin_monitoring_cache_affinity_store.as_ref() else {
            return 0;
        };
        let mut guard = store
            .lock()
            .expect("admin monitoring cache affinity store should lock");
        raw_keys
            .iter()
            .filter(|raw_key| guard.remove(raw_key.as_str()).is_some())
            .count()
    }

    pub(crate) fn with_admin_monitoring_redis_key_for_tests(
        mut self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        let store = self
            .admin_monitoring_redis_key_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        store
            .lock()
            .expect("admin monitoring redis key store should lock")
            .insert(cache_key.to_string(), payload.to_string());
        self
    }

    pub(crate) fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String> {
        self.admin_monitoring_redis_key_store
            .as_ref()
            .map(|store| {
                store
                    .lock()
                    .expect("admin monitoring redis key store should lock")
                    .keys()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn remove_admin_monitoring_redis_keys_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize {
        let Some(store) = self.admin_monitoring_redis_key_store.as_ref() else {
            return 0;
        };
        let mut guard = store
            .lock()
            .expect("admin monitoring redis key store should lock");
        raw_keys
            .iter()
            .filter(|raw_key| guard.remove(raw_key.as_str()).is_some())
            .count()
    }
}
