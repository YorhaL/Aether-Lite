//! `system_configs` access with a read cache: one in-flight load per key
//! (single flight), stale-while-revalidate inside a bounded window, and
//! invalidation on every write through this type.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use aether_common::cache::ExpiringMap;
use aether_db::repository::admission::{AdmissionPolicyScope, AdmissionScopeKind};
use aether_db::system::{PurgeSummary, PurgeTarget, SystemConfigEntry};
use aether_db::DataLayerError;
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde_json::Value;

use super::GatewayDataState;

const FRESH: Duration = Duration::from_secs(30);
const MAX_STALENESS: Duration = Duration::from_secs(5 * 60);
const MAX_ENTRIES: usize = 512;
const MAX_INFLIGHT: usize = 512;

type Loaded = Result<Option<Value>, DataLayerError>;
type Load = Shared<BoxFuture<'static, Loaded>>;

#[derive(Default)]
pub(crate) struct SystemConfigCache {
    entries: ExpiringMap<String, Option<Value>>,
    /// Loads in flight, tagged so a load overtaken by a write never publishes.
    inflight: Mutex<HashMap<String, (u64, Load)>>,
    next_load: AtomicU64,
}

struct Joined {
    id: u64,
    load: Load,
    started: bool,
}

impl SystemConfigCache {
    fn inflight(&self) -> MutexGuard<'_, HashMap<String, (u64, Load)>> {
        self.inflight.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cached(&self, key: &str) -> Option<(Option<Value>, Duration)> {
        self.entries.get_with_age(key, MAX_STALENESS)
    }

    /// Joins the load in flight for `key`, or starts one; `None` when too many keys are loading.
    fn join(
        &self,
        key: &str,
        start: impl FnOnce() -> BoxFuture<'static, Loaded>,
    ) -> Option<Joined> {
        let mut inflight = self.inflight();
        if let Some((id, load)) = inflight.get(key) {
            let (id, load) = (*id, load.clone());
            return Some(Joined {
                id,
                load,
                started: false,
            });
        }
        if inflight.len() >= MAX_INFLIGHT {
            return None;
        }
        let id = self.next_load.fetch_add(1, Ordering::Relaxed);
        let load = start().shared();
        inflight.insert(key.to_owned(), (id, load.clone()));
        Some(Joined {
            id,
            load,
            started: true,
        })
    }

    /// Publishes a finished load unless a write or clear superseded it.
    fn finish(&self, key: &str, id: u64, loaded: &Loaded) {
        let mut inflight = self.inflight();
        if inflight.get(key).is_some_and(|(current, _)| *current == id) {
            inflight.remove(key);
            if let Ok(value) = loaded {
                let value = value.clone();
                self.entries
                    .insert(key.to_owned(), value, MAX_STALENESS, MAX_ENTRIES);
            }
        }
    }

    pub(crate) fn invalidate(&self, key: &str) {
        let mut inflight = self.inflight();
        inflight.remove(key);
        self.entries.remove(key);
    }

    pub(crate) fn clear(&self) {
        let mut inflight = self.inflight();
        inflight.clear();
        self.entries.clear();
    }
}

fn now() -> Option<chrono::DateTime<chrono::Utc>> {
    Some(chrono::Utc::now())
}

impl GatewayDataState {
    fn config_loader(&self, key: &str) -> Option<impl FnOnce() -> BoxFuture<'static, Loaded>> {
        let postgres = self.pg()?.clone();
        let pool_summary = self.database_pool_summary();
        let key = key.to_owned();
        Some(move || {
            async move {
                let store = postgres.system();
                let load = store.find_value(&key);
                crate::request_diagnostics::observe_db_operation(
                    "system_config_value",
                    pool_summary,
                    load,
                )
                .await
            }
            .boxed()
        })
    }

    /// Cached read: values up to 30s old are fresh; older ones (up to 5 min)
    /// are served while a single background load refreshes them.
    pub(crate) async fn find_system_config_value(&self, key: &str) -> Loaded {
        if let Some(store) = &self.system_config_values {
            let store = store.read().unwrap_or_else(PoisonError::into_inner);
            return Ok(store.get(key).map(|entry| entry.value.clone()));
        }
        let Some(start) = self.config_loader(key) else {
            return Ok(None);
        };
        let cache = Arc::clone(&self.system_config_cache);
        if let Some((value, age)) = cache.cached(key) {
            if age > FRESH {
                if let Some(joined) = cache.join(key, start).filter(|joined| joined.started) {
                    let key = key.to_owned();
                    tokio::spawn(async move {
                        let loaded = joined.load.await;
                        cache.finish(&key, joined.id, &loaded);
                        if let Err(error) = loaded {
                            tracing::warn!(error = %crate::error::redact_error_detail(&error), "background system config refresh failed");
                        }
                    });
                }
            }
            return Ok(value);
        }
        match cache.join(key, start) {
            Some(joined) => {
                let loaded = joined.load.await;
                cache.finish(key, joined.id, &loaded);
                loaded
            }
            None => self.find_system_config_value_strong(key).await,
        }
    }

    /// Uncached read, for compare-and-set loops.
    pub(crate) async fn find_system_config_value_strong(&self, key: &str) -> Loaded {
        if let Some(store) = &self.system_config_values {
            let store = store.read().unwrap_or_else(PoisonError::into_inner);
            return Ok(store.get(key).map(|entry| entry.value.clone()));
        }
        match self.config_loader(key) {
            Some(start) => start().await,
            None => Ok(None),
        }
    }

    pub(crate) async fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> Result<bool, DataLayerError> {
        let result = match (&self.system_config_values, self.pg()) {
            (Some(store), _) => {
                let mut store = store.write().unwrap_or_else(PoisonError::into_inner);
                Ok(match store.get_mut(key) {
                    Some(entry) if entry.value.as_str() == Some(expected) => {
                        entry.value = Value::String(replacement.to_owned());
                        entry.updated_at = now();
                        true
                    }
                    _ => false,
                })
            }
            (None, Some(postgres)) => {
                let update = postgres.system();
                let update = update.compare_and_set_string(key, expected, replacement);
                crate::request_diagnostics::observe_db_operation(
                    "system_config_compare_and_set",
                    self.database_pool_summary(),
                    update,
                )
                .await
            }
            (None, None) => Ok(false),
        };
        self.system_config_cache.invalidate(key);
        result
    }

    pub(crate) async fn list_system_config_entries(
        &self,
    ) -> Result<Vec<SystemConfigEntry>, DataLayerError> {
        match (&self.system_config_values, self.pg()) {
            (Some(store), _) => {
                let store = store.read().unwrap_or_else(PoisonError::into_inner);
                Ok(store.values().cloned().collect())
            }
            (None, Some(postgres)) => postgres.system().list_entries().await,
            (None, None) => Ok(Vec::new()),
        }
    }

    /// Writes a value; a `None` description keeps the stored one.
    pub(crate) async fn upsert_system_config_entry(
        &self,
        key: &str,
        value: &Value,
        description: Option<&str>,
    ) -> Result<SystemConfigEntry, DataLayerError> {
        let entry = match (&self.system_config_values, self.pg()) {
            (None, Some(postgres)) => {
                postgres
                    .system()
                    .upsert_entry(key, value, description)
                    .await?
            }
            (store, _) => {
                let mut entry = SystemConfigEntry {
                    key: key.to_owned(),
                    value: value.clone(),
                    description: description.map(ToOwned::to_owned),
                    updated_at: now(),
                };
                if let Some(store) = store {
                    let mut store = store.write().unwrap_or_else(PoisonError::into_inner);
                    if entry.description.is_none() {
                        entry.description = store.get(key).and_then(|e| e.description.clone());
                    }
                    store.insert(key.to_owned(), entry.clone());
                }
                entry
            }
        };
        self.system_config_cache.invalidate(key);
        Ok(entry)
    }

    pub(crate) async fn delete_system_config_value(
        &self,
        key: &str,
    ) -> Result<bool, DataLayerError> {
        let deleted = match (&self.system_config_values, self.pg()) {
            (Some(store), _) => store
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(key)
                .is_some(),
            (None, Some(postgres)) => postgres.system().delete(key).await?,
            (None, None) => false,
        };
        self.system_config_cache.invalidate(key);
        Ok(deleted)
    }

    /// Runs an admin purge, including the admission policies of what it removes.
    pub(crate) async fn purge_admin_system_data(
        &self,
        target: PurgeTarget,
    ) -> Result<PurgeSummary, DataLayerError> {
        let admission_scopes = match target {
            PurgeTarget::Config => vec![AdmissionPolicyScope::system()],
            PurgeTarget::Users => {
                let users = self.list_non_admin_export_users().await?;
                let user_ids = users.iter().map(|user| user.id.clone()).collect::<Vec<_>>();
                let api_keys = self
                    .list_auth_api_key_export_records_by_user_ids(&user_ids)
                    .await?;
                let users = users.into_iter().map(|user| AdmissionPolicyScope {
                    kind: AdmissionScopeKind::User,
                    subject_id: user.id,
                });
                let api_keys = api_keys.into_iter().map(|api_key| AdmissionPolicyScope {
                    kind: AdmissionScopeKind::ApiKey,
                    subject_id: api_key.into_stored().api_key_id,
                });
                users.chain(api_keys).collect()
            }
            _ => Vec::new(),
        };
        let mut summary = match (&self.system_config_values, self.pg()) {
            (Some(store), _) if target == PurgeTarget::Config => {
                let mut store = store.write().unwrap_or_else(PoisonError::into_inner);
                let mut summary = PurgeSummary::default();
                summary.add("system_configs", store.len() as u64);
                store.clear();
                summary
            }
            (_, Some(postgres)) => postgres.system().purge(target).await?,
            _ => PurgeSummary::default(),
        };
        let policies = self.delete_admission_policies(&admission_scopes).await?;
        summary.add("admission_policies", policies);
        if target == PurgeTarget::Config {
            self.system_config_cache.clear();
        }
        Ok(summary)
    }

    pub(crate) async fn purge_admin_request_bodies_batch(
        &self,
        batch_size: usize,
    ) -> Result<PurgeSummary, DataLayerError> {
        match self.pg() {
            Some(postgres) => {
                postgres
                    .system()
                    .purge_request_bodies_batch(batch_size)
                    .await
            }
            None => Ok(PurgeSummary::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader(value: i64) -> impl FnOnce() -> BoxFuture<'static, Loaded> {
        move || async move { Ok(Some(Value::from(value))) }.boxed()
    }

    #[tokio::test]
    async fn concurrent_reads_share_one_load_and_publish_it() {
        let cache = SystemConfigCache::default();
        let leader = cache.join("k", loader(1)).expect("room for a load");
        let follower = cache.join("k", loader(2)).expect("joins the load");
        assert!(leader.started && !follower.started);
        assert_eq!(leader.id, follower.id);
        let loaded = follower.load.await;
        cache.finish("k", follower.id, &loaded);
        assert_eq!(loaded.ok().flatten(), Some(Value::from(1)));
        assert_eq!(
            cache.cached("k").map(|(value, _)| value),
            Some(Some(1.into()))
        );
    }

    #[tokio::test]
    async fn a_write_during_a_load_keeps_the_stale_result_out() {
        let cache = SystemConfigCache::default();
        let stale = cache.join("k", loader(1)).expect("room for a load");
        cache.invalidate("k");
        let fresh = cache
            .join("k", loader(2))
            .expect("new load after invalidation");
        assert!(fresh.started && fresh.id != stale.id);
        cache.finish("k", stale.id, &stale.load.await);
        assert!(cache.cached("k").is_none());
        cache.finish("k", fresh.id, &fresh.load.await);
        assert_eq!(
            cache.cached("k").map(|(value, _)| value),
            Some(Some(2.into()))
        );
    }

    #[tokio::test]
    async fn failures_are_shared_but_never_cached() {
        let cache = SystemConfigCache::default();
        let failing = || async { Err(DataLayerError::Sql("boom".into())) }.boxed();
        let joined = cache.join("k", failing).expect("room for a load");
        let loaded = joined.load.await;
        cache.finish("k", joined.id, &loaded);
        assert!(loaded.is_err());
        assert!(cache.cached("k").is_none());
        assert!(cache
            .join("k", loader(3))
            .is_some_and(|joined| joined.started));
    }

    #[test]
    fn inflight_loads_are_bounded() {
        let cache = SystemConfigCache::default();
        let held = (0..MAX_INFLIGHT)
            .map(|index| cache.join(&format!("k{index}"), loader(0)))
            .collect::<Vec<_>>();
        assert!(held.iter().all(Option::is_some));
        assert!(cache.join("over", loader(0)).is_none());
        cache.clear();
        assert!(cache.join("over", loader(0)).is_some());
    }
}
