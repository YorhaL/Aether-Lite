//! Redis-stream consumers: a fixed pool of `worker_count` workers that is kept
//! at size (unexpected exits are replaced) until shutdown, sharing one record
//! concurrency gate for database backpressure.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aether_runtime_state::RuntimeQueueStore;
use tokio::sync::mpsc;
use tracing::warn;

use crate::worker::{
    build_usage_queue_worker_with_record_gate, UsageWorkerControl, UsageWorkerObservation,
};
use crate::UsageRuntimeConfig;

use super::UsageRuntimeAccess;

/// Bounds concurrent usage record writes across queue workers and the runtime.
#[derive(Debug)]
pub(crate) struct UsageWorkerRecordConcurrencyGate {
    semaphore: tokio::sync::Semaphore,
    limit: usize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    wait_total: AtomicU64,
    deferred_total: AtomicU64,
}

impl UsageWorkerRecordConcurrencyGate {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(limit.max(1)),
            limit: limit.max(1),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            wait_total: AtomicU64::new(0),
            deferred_total: AtomicU64::new(0),
        }
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::Acquire)
    }

    pub(crate) fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::Acquire)
    }

    pub(crate) fn wait_total(&self) -> u64 {
        self.wait_total.load(Ordering::Acquire)
    }

    pub(crate) fn deferred_total(&self) -> u64 {
        self.deferred_total.load(Ordering::Acquire)
    }

    pub(crate) fn record_deferred(&self) {
        self.deferred_total.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) async fn acquire(&self) -> UsageWorkerRecordConcurrencyPermit<'_> {
        if self.semaphore.available_permits() == 0 {
            self.wait_total.fetch_add(1, Ordering::AcqRel);
        }
        // The gate's semaphore is never closed, so acquisition cannot fail.
        let permit = self
            .semaphore
            .acquire()
            .await
            .expect("usage worker record gate semaphore should not be closed");
        self.track(permit)
    }

    pub(crate) fn try_acquire(&self) -> Option<UsageWorkerRecordConcurrencyPermit<'_>> {
        self.semaphore
            .try_acquire()
            .ok()
            .map(|permit| self.track(permit))
    }

    fn track<'a>(
        &'a self,
        permit: tokio::sync::SemaphorePermit<'a>,
    ) -> UsageWorkerRecordConcurrencyPermit<'a> {
        let active = self.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        self.max_in_flight.fetch_max(active, Ordering::AcqRel);
        UsageWorkerRecordConcurrencyPermit {
            gate: self,
            _permit: permit,
        }
    }
}

pub(crate) struct UsageWorkerRecordConcurrencyPermit<'a> {
    gate: &'a UsageWorkerRecordConcurrencyGate,
    _permit: tokio::sync::SemaphorePermit<'a>,
}

impl Drop for UsageWorkerRecordConcurrencyPermit<'_> {
    fn drop(&mut self) {
        self.gate.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Counters aggregated from worker read/ack observations.
#[derive(Debug, Default)]
pub(super) struct WorkerStats {
    pub(super) active_count: AtomicUsize,
    pub(super) desired_count: AtomicUsize,
    pub(super) read_batches_total: AtomicU64,
    pub(super) read_entries_total: AtomicU64,
    pub(super) reclaimed_entries_total: AtomicU64,
    pub(super) acked_entries_total: AtomicU64,
    pub(super) dead_lettered_entries_total: AtomicU64,
    pub(super) process_failures_total: AtomicU64,
    pub(super) read_failures_total: AtomicU64,
    pub(super) reclaim_failures_total: AtomicU64,
}

impl WorkerStats {
    fn record(&self, observation: UsageWorkerObservation) {
        let add = |counter: &AtomicU64, value: usize| {
            counter.fetch_add(value as u64, Ordering::AcqRel);
        };
        if observation.entries_read > 0 || observation.batch_size > 0 {
            self.read_batches_total.fetch_add(1, Ordering::AcqRel);
            add(&self.read_entries_total, observation.entries_read);
        }
        add(&self.reclaimed_entries_total, observation.reclaimed_entries);
        add(&self.acked_entries_total, observation.acked_entries);
        add(
            &self.dead_lettered_entries_total,
            observation.dead_lettered_entries,
        );
        add(&self.process_failures_total, observation.process_failures);
        add(&self.read_failures_total, observation.read_failures);
        add(&self.reclaim_failures_total, observation.reclaim_failures);
    }
}

/// Delay before replacing a worker that exited on its own, so a persistently
/// failing worker cannot spin.
const RESPAWN_BACKOFF: Duration = Duration::from_millis(500);

pub(super) async fn run_worker_pool<T>(
    runner: Arc<dyn RuntimeQueueStore>,
    data: Arc<T>,
    config: UsageRuntimeConfig,
    gate: Option<Arc<UsageWorkerRecordConcurrencyGate>>,
    stats: Arc<WorkerStats>,
    shutdown: UsageWorkerControl,
) where
    T: UsageRuntimeAccess + 'static,
{
    let size = config.worker_count.max(1);
    stats.desired_count.store(size, Ordering::Release);
    let (telemetry_tx, mut telemetry_rx) =
        mpsc::channel::<UsageWorkerObservation>(size.saturating_mul(4).clamp(16, 1_024));
    let mut workers = tokio::task::JoinSet::new();
    let mut controls = HashMap::new();
    let mut indices = HashMap::new();
    let mut next_index = 0usize;
    let spawn = |workers: &mut tokio::task::JoinSet<()>,
                 controls: &mut HashMap<usize, UsageWorkerControl>,
                 indices: &mut HashMap<tokio::task::Id, usize>,
                 next_index: &mut usize| {
        let index = *next_index;
        *next_index += 1;
        let worker = match build_usage_queue_worker_with_record_gate(
            Arc::clone(&runner),
            Arc::clone(&data),
            config.clone(),
            gate.clone(),
            Some(index),
        ) {
            Ok(worker) => worker,
            Err(err) => {
                warn!(
                    event_name = "usage_worker_build_failed",
                    log_type = "ops",
                    worker_index = index,
                    error = %err,
                    "usage runtime failed to build a usage queue worker"
                );
                return;
            }
        };
        let control = UsageWorkerControl::default();
        let worker = worker.with_supervisor(control.clone(), telemetry_tx.clone());
        controls.insert(index, control);
        let task = workers.spawn(worker.run());
        indices.insert(task.id(), index);
    };
    for _ in 0..size {
        spawn(&mut workers, &mut controls, &mut indices, &mut next_index);
    }
    stats.active_count.store(workers.len(), Ordering::Release);

    loop {
        tokio::select! {
            biased;
            _ = shutdown.wait_for_shutdown() => break,
            Some(observation) = telemetry_rx.recv() => stats.record(observation),
            Some(exited) = workers.join_next_with_id() => {
                let id = match &exited {
                    Ok((id, ())) => *id,
                    Err(err) => err.id(),
                };
                if let Some(index) = indices.remove(&id) {
                    controls.remove(&index);
                }
                warn!(
                    event_name = "usage_worker_unexpected_exit",
                    log_type = "ops",
                    "usage worker exited before shutdown; replacing it"
                );
                tokio::time::sleep(RESPAWN_BACKOFF).await;
                spawn(&mut workers, &mut controls, &mut indices, &mut next_index);
                stats.active_count.store(workers.len(), Ordering::Release);
            }
        }
    }

    stats.desired_count.store(0, Ordering::Release);
    for control in controls.values() {
        control.request_shutdown();
    }
    while workers.join_next().await.is_some() {}
    stats.active_count.store(0, Ordering::Release);
}
