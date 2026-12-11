//! Read cache for routing groups on the request path: one load per key in
//! flight (single flight), a bounded TTL, and invalidation that discards
//! results of loads started before it.

use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use aether_common::cache::ExpiringMap;
use aether_db::routing_groups::{
    BindingFilter, Lookup, RoutingGroup, RoutingGroupBinding, RoutingGroupVersion, RoutingGroups,
};
use aether_db::DataLayerError;
use futures_util::future::{BoxFuture, FutureExt, Shared};

/// Writes clear the cache; the TTL bounds staleness after a missed
/// cross-node invalidation.
const TTL: Duration = Duration::from_secs(60);
const MAX_ENTRIES: usize = 4_096;
const MAX_INFLIGHT: usize = 4_096;
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

type Load<V> = Shared<BoxFuture<'static, Result<V, DataLayerError>>>;

/// Single-flight TTL cache for one kind of value.
pub(crate) struct Flight<K, V> {
    entries: ExpiringMap<K, V>,
    /// Loads in flight with the generation they started in.
    inflight: Mutex<HashMap<K, (u64, Load<V>)>>,
    generation: AtomicU64,
}

impl<K: Clone + Eq + Hash, V> Default for Flight<K, V> {
    fn default() -> Self {
        Self {
            entries: ExpiringMap::new(),
            inflight: Mutex::default(),
            generation: AtomicU64::new(0),
        }
    }
}

impl<K, V> Flight<K, V>
where
    K: Clone + Eq + Hash + std::fmt::Debug,
    V: Clone + Send + Sync + 'static,
{
    fn inflight(&self) -> MutexGuard<'_, HashMap<K, (u64, Load<V>)>> {
        self.inflight.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn clear(&self) {
        let mut inflight = self.inflight();
        self.generation.fetch_add(1, Ordering::AcqRel);
        inflight.clear();
        self.entries.clear();
    }

    /// Cached value, or the shared result of the one load in flight for
    /// `key`. A load overtaken by [`clear`](Self::clear) is neither cached
    /// nor returned: callers retry against the new generation.
    pub(crate) async fn get<F, Fut>(&self, key: K, load: F) -> Result<V, DataLayerError>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<V, DataLayerError>> + Send + 'static,
    {
        loop {
            if let Some((value, _)) = self.entries.get_with_age(&key, TTL) {
                return Ok(value);
            }
            let (generation, pending) = {
                let mut inflight = self.inflight();
                match inflight.get(&key) {
                    Some((generation, pending)) => (*generation, pending.clone()),
                    None if inflight.len() >= MAX_INFLIGHT => {
                        return Err(DataLayerError::TimedOut(format!(
                            "routing group cache admission saturated for {key:?}"
                        )));
                    }
                    None => {
                        let generation = self.generation.load(Ordering::Acquire);
                        let pending = timed(load(), format!("{key:?}")).boxed().shared();
                        inflight.insert(key.clone(), (generation, pending.clone()));
                        (generation, pending)
                    }
                }
            };
            let result = pending.await;
            {
                let mut inflight = self.inflight();
                if inflight.get(&key).is_some_and(|(g, _)| *g == generation) {
                    inflight.remove(&key);
                    if let Ok(value) = &result {
                        self.entries
                            .insert(key.clone(), value.clone(), TTL, MAX_ENTRIES);
                    }
                }
                if self.generation.load(Ordering::Acquire) == generation {
                    return result;
                }
            }
        }
    }
}

async fn timed<V>(
    load: impl Future<Output = Result<V, DataLayerError>>,
    key: String,
) -> Result<V, DataLayerError> {
    tokio::time::timeout(LOAD_TIMEOUT, load)
        .await
        .unwrap_or_else(|_| {
            Err(DataLayerError::TimedOut(format!(
                "routing group cache load exceeded {}ms for {key}",
                LOAD_TIMEOUT.as_millis()
            )))
        })
}

/// Cached routing group reads backed by PostgreSQL.
pub(crate) struct RoutingGroupCache {
    store: RoutingGroups,
    groups: Flight<(), Vec<RoutingGroup>>,
    lookups: Flight<Lookup, Option<RoutingGroup>>,
    bindings: Flight<BindingFilter, Vec<RoutingGroupBinding>>,
    has_binding: Flight<(), bool>,
    versions: Flight<String, Vec<RoutingGroupVersion>>,
}

impl RoutingGroupCache {
    pub(crate) fn new(store: RoutingGroups) -> Self {
        Self {
            store,
            groups: Flight::default(),
            lookups: Flight::default(),
            bindings: Flight::default(),
            has_binding: Flight::default(),
            versions: Flight::default(),
        }
    }

    pub(crate) fn clear(&self) {
        self.groups.clear();
        self.lookups.clear();
        self.bindings.clear();
        self.has_binding.clear();
        self.versions.clear();
    }

    pub(crate) async fn list_groups(&self) -> Result<Vec<RoutingGroup>, DataLayerError> {
        self.groups
            .get((), || {
                let store = self.store.clone();
                async move { store.list_groups().await }
            })
            .await
    }

    pub(crate) async fn find_group(
        &self,
        lookup: Lookup,
    ) -> Result<Option<RoutingGroup>, DataLayerError> {
        self.lookups
            .get(lookup.clone(), || {
                let (store, lookup) = (self.store.clone(), lookup.clone());
                async move { store.find_group(&lookup).await }
            })
            .await
    }

    pub(crate) async fn list_bindings(
        &self,
        filter: BindingFilter,
    ) -> Result<Vec<RoutingGroupBinding>, DataLayerError> {
        self.bindings
            .get(filter.clone(), || {
                let (store, filter) = (self.store.clone(), filter.clone());
                async move { store.list_bindings(&filter).await }
            })
            .await
    }

    pub(crate) async fn has_any_binding(&self) -> Result<bool, DataLayerError> {
        self.has_binding
            .get((), || {
                let store = self.store.clone();
                async move { store.has_any_binding().await }
            })
            .await
    }

    pub(crate) async fn list_versions(
        &self,
        group_id: &str,
    ) -> Result<Vec<RoutingGroupVersion>, DataLayerError> {
        self.versions
            .get(group_id.to_owned(), || {
                let (store, group_id) = (self.store.clone(), group_id.to_owned());
                async move { store.list_versions(&group_id).await }
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    use tokio::sync::Semaphore;

    use super::*;

    /// A loader counting calls whose results are released by the test.
    struct Gate {
        calls: AtomicUsize,
        release: Semaphore,
    }

    impl Default for Gate {
        fn default() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                release: Semaphore::new(0),
            }
        }
    }

    impl Gate {
        fn load(
            self: &Arc<Self>,
            value: Result<u32, ()>,
        ) -> BoxFuture<'static, Result<u32, DataLayerError>> {
            let gate = Arc::clone(self);
            async move {
                let call = gate.calls.fetch_add(1, Ordering::AcqRel) as u32;
                gate.release
                    .acquire()
                    .await
                    .map_err(|_| DataLayerError::TimedOut("closed".into()))?
                    .forget();
                value
                    .map(|value| value + call)
                    .map_err(|()| DataLayerError::TimedOut("load failed".into()))
            }
            .boxed()
        }
    }

    async fn join_all(
        flight: &Arc<Flight<&'static str, u32>>,
        gate: &Arc<Gate>,
        value: Result<u32, ()>,
        callers: usize,
    ) -> Vec<tokio::task::JoinHandle<Result<u32, DataLayerError>>> {
        let tasks = (0..callers)
            .map(|_| {
                let (flight, gate) = (Arc::clone(flight), Arc::clone(gate));
                tokio::spawn(async move { flight.get("k", || gate.load(value)).await })
            })
            .collect();
        while flight.inflight().is_empty() || gate.calls.load(Ordering::Acquire) == 0 {
            tokio::task::yield_now().await;
        }
        tasks
    }

    #[tokio::test]
    async fn concurrent_reads_share_one_load_and_its_outcome() {
        for (value, want) in [(Ok(7), Some(7)), (Err(()), None)] {
            let (flight, gate) = (Arc::new(Flight::default()), Arc::new(Gate::default()));
            let tasks = join_all(&flight, &gate, value, 16).await;
            tokio::task::yield_now().await;
            gate.release.add_permits(1);
            for task in tasks {
                assert_eq!(task.await.unwrap().ok(), want);
            }
            assert_eq!(gate.calls.load(Ordering::Acquire), 1);
            // Successes are cached; failures are not.
            gate.release.add_permits(1);
            let again = flight.get("k", || gate.load(Ok(7))).await.unwrap();
            assert_eq!(again, if want.is_some() { 7 } else { 8 });
        }
    }

    #[tokio::test]
    async fn clear_discards_loads_started_before_it() {
        let (flight, gate) = (Arc::new(Flight::default()), Arc::new(Gate::default()));
        let tasks = join_all(&flight, &gate, Ok(10), 4).await;
        flight.clear();
        gate.release.add_permits(2);
        // Every caller retries and observes the post-invalidation load.
        for task in tasks {
            assert_eq!(task.await.unwrap().unwrap(), 11);
        }
        assert_eq!(gate.calls.load(Ordering::Acquire), 2);
        assert_eq!(flight.get("k", || gate.load(Ok(0))).await.unwrap(), 11);
    }
}
