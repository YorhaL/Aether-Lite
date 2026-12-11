//! The Redis-stream path for usage events.
//!
//! Terminal events are appended to the stream (enriched and settled later by a
//! queue worker). When an append cannot happen — circuit open after a recent
//! failure, too many appends in flight, a payload that only fits without its
//! diagnostics, or an append error — the event falls back, in order, to a
//! bounded direct database write, then to a bounded local retry buffer that
//! keeps re-appending until it succeeds, and is dropped only if both are full.
//! Lifecycle events (on nodes without a database writer) use the same circuit
//! and retry buffer but never write directly.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use aether_db::DataLayerError;
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::persist::enrich_terminal_event;
use super::support::{fnv_hash, now_unix_ms, retry_delay, should_log_counter};
use super::{Inner, UsageRuntimeAccess};
use crate::queue::is_permanent_enqueue_error;
use crate::shutdown::UsageShutdownState;
use crate::{UsageEvent, UsageQueue, UsageRuntimeConfig};

const CIRCUIT_OPEN_MS: u64 = 1_000;
const DEFAULT_DIRECT_FALLBACK_LIMIT: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fallback {
    DirectWrite,
    LocalRetry,
    Drop,
}

/// Append bookkeeping for one event class (terminal or lifecycle).
#[derive(Debug, Default)]
struct AppendState {
    in_flight: AtomicU64,
    circuit_open_until_ms: AtomicU64,
    deferred_total: AtomicU64,
    direct_write_total: AtomicU64,
    dropped_total: AtomicU64,
    retry_total: AtomicU64,
    failed_total: AtomicU64,
}

impl AppendState {
    fn circuit_open(&self) -> bool {
        self.circuit_open_until_ms.load(Ordering::Acquire) > now_unix_ms()
    }

    fn trip(&self) -> u64 {
        self.circuit_open_until_ms
            .fetch_max(now_unix_ms() + CIRCUIT_OPEN_MS, Ordering::AcqRel);
        self.failed_total.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn enter(&self, limit: u64) -> Option<InFlight<'_>> {
        self.in_flight
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < limit).then_some(current + 1)
            })
            .ok()
            .map(|_| InFlight(&self.in_flight))
    }

    fn record_deferred(
        &self,
        class: &'static str,
        reason: &'static str,
        event: EventRef,
        fallback: Fallback,
    ) {
        let deferred = self.deferred_total.fetch_add(1, Ordering::AcqRel) + 1;
        let (counter, label) = match fallback {
            Fallback::DirectWrite => (&self.direct_write_total, "direct_write"),
            Fallback::LocalRetry => (&self.retry_total, "local_enqueue_retry"),
            Fallback::Drop => (&self.dropped_total, "drop"),
        };
        counter.fetch_add(1, Ordering::AcqRel);
        if should_log_counter(deferred) {
            warn!(
                event_name = "usage_event_enqueue_deferred",
                log_type = "event",
                event_class = class,
                usage_event_type = ?event.0,
                request_id = %event.1,
                reason,
                deferred_total = deferred,
                fallback = label,
                "usage runtime deferred a usage event enqueue"
            );
        }
    }

    fn snapshot(&self) -> AppendMetrics {
        let load = |value: &AtomicU64| value.load(Ordering::Acquire);
        AppendMetrics {
            in_flight: load(&self.in_flight),
            deferred_total: load(&self.deferred_total),
            direct_write_total: load(&self.direct_write_total),
            dropped_total: load(&self.dropped_total),
            retry_total: load(&self.retry_total),
            failed_total: load(&self.failed_total),
        }
    }
}

/// Event identity retained for logging after the event itself moved on.
type EventRef = (crate::UsageEventType, String);

fn event_ref(event: &UsageEvent) -> EventRef {
    (event.event_type, event.request_id.clone())
}

struct InFlight<'a>(&'a AtomicU64);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Bounds terminal writes that bypass the queue.
#[derive(Debug)]
struct DirectFallback {
    semaphore: tokio::sync::Semaphore,
    limit: usize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    succeeded_total: AtomicU64,
    failed_total: AtomicU64,
    rejected_total: AtomicU64,
}

impl DirectFallback {
    fn new(limit: usize) -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(limit.max(1)),
            limit: limit.max(1),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            succeeded_total: AtomicU64::new(0),
            failed_total: AtomicU64::new(0),
            rejected_total: AtomicU64::new(0),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct AppendMetrics {
    pub(super) in_flight: u64,
    pub(super) deferred_total: u64,
    pub(super) direct_write_total: u64,
    pub(super) dropped_total: u64,
    pub(super) retry_total: u64,
    pub(super) failed_total: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SinkMetrics {
    pub(super) terminal: AppendMetrics,
    pub(super) lifecycle: AppendMetrics,
    pub(super) fallback_limit: usize,
    pub(super) fallback_in_flight: usize,
    pub(super) fallback_max_in_flight: usize,
    pub(super) fallback_succeeded_total: u64,
    pub(super) fallback_failed_total: u64,
    pub(super) fallback_rejected_total: u64,
    pub(super) retry_scheduled_total: u64,
    pub(super) retry_recovered_total: u64,
    pub(super) retry_pending: u64,
    pub(super) retry_failed_total: u64,
    pub(super) retry_closed_or_unavailable_total: u64,
    pub(super) retry_permanent_failure_total: u64,
}

#[derive(Debug)]
pub(super) struct QueueSink {
    terminal: AppendState,
    lifecycle: AppendState,
    fallback: DirectFallback,
    retry: RetryBuffer,
}

impl QueueSink {
    pub(super) fn disabled(config: &UsageRuntimeConfig) -> Self {
        Self {
            terminal: AppendState::default(),
            lifecycle: AppendState::default(),
            fallback: DirectFallback::new(direct_fallback_limit(config)),
            retry: RetryBuffer::disabled(),
        }
    }

    pub(super) fn spawn(config: &UsageRuntimeConfig, shutdown: &UsageShutdownState) -> Self {
        Self {
            retry: RetryBuffer::spawn(config, shutdown),
            ..Self::disabled(config)
        }
    }

    pub(super) fn in_flight(&self) -> u64 {
        self.terminal.in_flight.load(Ordering::Acquire)
            + self.lifecycle.in_flight.load(Ordering::Acquire)
            + self.fallback.in_flight.load(Ordering::Acquire) as u64
    }

    pub(super) fn retry_pending(&self) -> u64 {
        self.retry.metrics.pending.load(Ordering::Acquire)
    }

    pub(super) fn metrics(&self) -> SinkMetrics {
        let load = |value: &AtomicU64| value.load(Ordering::Acquire);
        let retry = &self.retry.metrics;
        SinkMetrics {
            terminal: self.terminal.snapshot(),
            lifecycle: self.lifecycle.snapshot(),
            fallback_limit: self.fallback.limit,
            fallback_in_flight: self.fallback.in_flight.load(Ordering::Acquire),
            fallback_max_in_flight: self.fallback.max_in_flight.load(Ordering::Acquire),
            fallback_succeeded_total: load(&self.fallback.succeeded_total),
            fallback_failed_total: load(&self.fallback.failed_total),
            fallback_rejected_total: load(&self.fallback.rejected_total),
            retry_scheduled_total: load(&retry.scheduled_total),
            retry_recovered_total: load(&retry.recovered_total),
            retry_pending: load(&retry.pending),
            retry_failed_total: load(&retry.failed_total),
            retry_closed_or_unavailable_total: load(&retry.closed_or_unavailable_total),
            retry_permanent_failure_total: load(&retry.permanent_failure_total),
        }
    }
}

fn direct_fallback_limit(config: &UsageRuntimeConfig) -> usize {
    config
        .worker_record_concurrency_limit
        .unwrap_or(DEFAULT_DIRECT_FALLBACK_LIMIT)
}

impl Inner {
    fn usage_queue<T>(&self, data: &T, event: &UsageEvent) -> Option<UsageQueue>
    where
        T: UsageRuntimeAccess,
    {
        let runner = data.usage_worker_queue()?;
        UsageQueue::new(runner, self.config.clone())
            .inspect_err(|err| {
                warn!(
                    event_name = "usage_event_queue_init_failed",
                    log_type = "event",
                    usage_event_type = ?event.event_type,
                    request_id = %event.request_id,
                    error = %err,
                    "usage runtime failed to build the usage queue"
                );
            })
            .ok()
    }

    /// Persists a terminal event through the queue when enabled, otherwise
    /// enriches, writes and settles it directly. Returns whether it was accepted.
    pub(super) async fn persist_terminal<T>(&self, data: &T, mut event: UsageEvent) -> bool
    where
        T: UsageRuntimeAccess,
    {
        if !self.config.queue_terminal_events {
            return self.persist_terminal_direct(data, event).await;
        }
        let Some(queue) = self.usage_queue(data, &event) else {
            let written = self
                .direct_fallback(data, &mut event, "queue_unavailable")
                .await;
            let fallback = if written {
                Fallback::DirectWrite
            } else {
                Fallback::Drop
            };
            self.sink.terminal.record_deferred(
                "terminal",
                "queue_unavailable",
                event_ref(&event),
                fallback,
            );
            return written;
        };
        let state = &self.sink.terminal;
        if state.circuit_open() {
            let cause = DataLayerError::TimedOut("terminal enqueue circuit is open".into());
            return self
                .defer_terminal(data, queue, event, "circuit_open", cause)
                .await;
        }
        let Some(in_flight) = state.enter(self.config.terminal_enqueue_max_in_flight) else {
            let cause = DataLayerError::TimedOut("terminal enqueue in-flight limit".into());
            return self
                .defer_terminal(data, queue, event, "in_flight_limit", cause)
                .await;
        };
        let appended = match queue.encode_event(&event) {
            Ok(encoded) => {
                // Diagnostics did not fit the queue payload; prefer persisting the
                // complete event directly when the database has room.
                if encoded.diagnostics_omitted
                    && self
                        .direct_fallback(data, &mut event, "queue_wire_limit")
                        .await
                {
                    return true;
                }
                queue.enqueue_encoded(encoded).await
            }
            Err(err) => Err(err),
        };
        drop(in_flight);
        let Err(err) = appended else {
            return true;
        };
        if is_permanent_enqueue_error(&err) {
            return self
                .defer_terminal(data, queue, event, "invalid_input", err)
                .await;
        }
        let failures = state.trip();
        if should_log_counter(failures) {
            warn!(
                event_name = "usage_terminal_event_enqueue_failed",
                log_type = "event",
                usage_event_type = ?event.event_type,
                request_id = %event.request_id,
                failure_total = failures,
                circuit_open_ms = CIRCUIT_OPEN_MS,
                error = %err,
                "usage runtime failed to enqueue a terminal event; circuit opened"
            );
        }
        self.defer_terminal(data, queue, event, "primary_enqueue_failed", err)
            .await
    }

    async fn defer_terminal<T>(
        &self,
        data: &T,
        queue: UsageQueue,
        mut event: UsageEvent,
        reason: &'static str,
        cause: DataLayerError,
    ) -> bool
    where
        T: UsageRuntimeAccess,
    {
        let label = if is_permanent_enqueue_error(&cause) {
            "report_failure"
        } else {
            "bounded_local_enqueue_retry"
        };
        let identity = event_ref(&event);
        let (fallback, accepted) = if self.direct_fallback(data, &mut event, label).await {
            (Fallback::DirectWrite, true)
        } else if self.sink.retry.schedule(queue, event, "terminal", cause) {
            (Fallback::LocalRetry, true)
        } else {
            (Fallback::Drop, false)
        };
        self.sink
            .terminal
            .record_deferred("terminal", reason, identity, fallback);
        accepted
    }

    /// A terminal write that bypasses the queue, bounded by both the shared
    /// record gate and the fallback limit so it cannot overload the database.
    async fn direct_fallback<T>(
        &self,
        data: &T,
        event: &mut UsageEvent,
        reason: &'static str,
    ) -> bool
    where
        T: UsageRuntimeAccess,
    {
        let fallback = &self.sink.fallback;
        let reject = |why: &'static str| {
            let rejected = fallback.rejected_total.fetch_add(1, Ordering::AcqRel) + 1;
            if should_log_counter(rejected) {
                warn!(
                    event_name = "usage_terminal_direct_fallback_rejected",
                    log_type = "event",
                    request_id = %event.request_id,
                    rejected_total = rejected,
                    reason,
                    why,
                    "usage runtime skipped the bounded terminal direct write"
                );
            }
            false
        };
        if !data.has_usage_writer() || data.usage_worker_should_defer_for_database_pressure() {
            return reject("writer_unavailable_or_under_pressure");
        }
        let _record_permit = match &self.record_gate {
            Some(gate) => match gate.try_acquire() {
                Some(permit) => Some(permit),
                None => {
                    gate.record_deferred();
                    return reject("record_gate_saturated");
                }
            },
            None => None,
        };
        let Ok(_permit) = fallback.semaphore.try_acquire() else {
            return reject("fallback_saturated");
        };
        let active = fallback.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        fallback.max_in_flight.fetch_max(active, Ordering::AcqRel);
        let written = enrich_terminal_event(data, event).await.is_ok()
            && self.write_event_direct(data, event).await;
        fallback.in_flight.fetch_sub(1, Ordering::AcqRel);
        let counter = if written {
            &fallback.succeeded_total
        } else {
            &fallback.failed_total
        };
        let total = counter.fetch_add(1, Ordering::AcqRel) + 1;
        if should_log_counter(total) {
            info!(
                event_name = "usage_terminal_direct_fallback",
                log_type = "event",
                request_id = %event.request_id,
                written,
                reason,
                total,
                "usage runtime wrote a terminal event directly instead of queueing it"
            );
        }
        written
    }

    /// Appends a lifecycle event to the stream (nodes without a database
    /// writer). Returns whether it was appended or buffered for retry.
    pub(super) async fn enqueue_lifecycle<T>(&self, data: &T, event: UsageEvent) -> bool
    where
        T: UsageRuntimeAccess,
    {
        let state = &self.sink.lifecycle;
        let retry_enabled = self.config.retry_deferred_lifecycle_events;
        if !self.config.queue_lifecycle_events {
            return false;
        }
        let Some(queue) = self.usage_queue(data, &event) else {
            return false;
        };
        let defer =
            |queue: UsageQueue, event: UsageEvent, reason: &'static str, cause: DataLayerError| {
                let identity = event_ref(&event);
                let accepted =
                    retry_enabled && self.sink.retry.schedule(queue, event, "lifecycle", cause);
                let fallback = if accepted {
                    Fallback::LocalRetry
                } else {
                    Fallback::Drop
                };
                state.record_deferred("lifecycle", reason, identity, fallback);
                accepted
            };
        if state.circuit_open() {
            let cause = DataLayerError::TimedOut("lifecycle enqueue circuit is open".into());
            return defer(queue, event, "circuit_open", cause);
        }
        let Some(_in_flight) = state.enter(self.config.lifecycle_enqueue_max_in_flight) else {
            let cause = DataLayerError::TimedOut("lifecycle enqueue in-flight limit".into());
            return defer(queue, event, "in_flight_limit", cause);
        };
        let Err(err) = queue.enqueue(&event).await else {
            return true;
        };
        if is_permanent_enqueue_error(&err) {
            state.record_deferred(
                "lifecycle",
                "invalid_input",
                event_ref(&event),
                Fallback::Drop,
            );
            return self.sink.retry.schedule(queue, event, "lifecycle", err);
        }
        let failures = state.trip();
        if should_log_counter(failures) {
            warn!(
                event_name = "usage_lifecycle_event_enqueue_failed",
                log_type = "event",
                usage_event_type = ?event.event_type,
                request_id = %event.request_id,
                failure_total = failures,
                circuit_open_ms = CIRCUIT_OPEN_MS,
                error = %err,
                "usage runtime failed to enqueue a lifecycle event; circuit opened"
            );
        }
        defer(queue, event, "primary_enqueue_failed", err)
    }
}

// ---- local retry buffer ----------------------------------------------------------------------

#[derive(Debug, Default)]
struct RetryMetrics {
    scheduled_total: AtomicU64,
    permanent_failure_total: AtomicU64,
    recovered_total: AtomicU64,
    pending: AtomicU64,
    failed_total: AtomicU64,
    closed_or_unavailable_total: AtomicU64,
}

struct RetryItem {
    queue: UsageQueue,
    event: UsageEvent,
    class: &'static str,
}

/// Re-appends events whose primary append failed, with exponential backoff,
/// sharded by request id so one request's events keep their order. Shutdown
/// shortens the backoff so buffered events drain promptly.
#[derive(Debug)]
struct RetryBuffer {
    shards: Vec<mpsc::Sender<RetryItem>>,
    metrics: Arc<RetryMetrics>,
}

impl RetryBuffer {
    fn disabled() -> Self {
        Self {
            shards: Vec::new(),
            metrics: Arc::new(RetryMetrics::default()),
        }
    }

    fn spawn(config: &UsageRuntimeConfig, shutdown: &UsageShutdownState) -> Self {
        let lifecycle_retry =
            config.queue_lifecycle_events && config.retry_deferred_lifecycle_events;
        if !(config.queue_terminal_events || lifecycle_retry) {
            return Self::disabled();
        }
        let capacity = config.enqueue_retry_buffer_capacity.max(1);
        let shard_count = config.enqueue_retry_workers.clamp(1, capacity);
        let metrics = Arc::new(RetryMetrics::default());
        let shards = (0..shard_count)
            .map(|index| {
                let shard_capacity =
                    (capacity / shard_count + usize::from(index < capacity % shard_count)).max(1);
                let (sender, receiver) = mpsc::channel(shard_capacity);
                shutdown.tasks.spawn(run_retry_shard(
                    index,
                    config.clone(),
                    receiver,
                    Arc::clone(&metrics),
                    shutdown.drain.subscribe(),
                ));
                sender
            })
            .collect();
        Self { shards, metrics }
    }

    /// Accepts `event` for retry unless the cause (or the event itself) is a
    /// permanent error, or the shard is full.
    fn schedule(
        &self,
        queue: UsageQueue,
        event: UsageEvent,
        class: &'static str,
        mut cause: DataLayerError,
    ) -> bool {
        if !is_permanent_enqueue_error(&cause) {
            if let Err(invalid) = queue.validate_event(&event) {
                if is_permanent_enqueue_error(&invalid) {
                    cause = invalid;
                }
            }
        }
        if is_permanent_enqueue_error(&cause) {
            let rejected = self
                .metrics
                .permanent_failure_total
                .fetch_add(1, Ordering::AcqRel)
                + 1;
            if should_log_counter(rejected) {
                warn!(
                    event_name = "usage_event_enqueue_invalid_input",
                    log_type = "ops",
                    event_class = class,
                    request_id = %event.request_id,
                    rejected_total = rejected,
                    error = %cause,
                    "usage event cannot be queued; invalid input is not retried"
                );
            }
            return false;
        }
        let shard = match self.shards.len() {
            0 => None,
            count => self
                .shards
                .get((fnv_hash(event.request_id.as_bytes()) % count as u64) as usize),
        };
        let request_id = event.request_id.clone();
        let reserved = shard.map(|sender| sender.try_reserve());
        match reserved {
            Some(Ok(permit)) => {
                self.metrics.pending.fetch_add(1, Ordering::AcqRel);
                let scheduled = self.metrics.scheduled_total.fetch_add(1, Ordering::AcqRel) + 1;
                permit.send(RetryItem {
                    queue,
                    event,
                    class,
                });
                if should_log_counter(scheduled) {
                    warn!(
                        event_name = "usage_event_enqueue_retry_scheduled",
                        log_type = "event",
                        event_class = class,
                        request_id,
                        retry_scheduled_total = scheduled,
                        error = %cause,
                        "usage runtime scheduled a local enqueue retry"
                    );
                }
                true
            }
            _ => {
                let dropped = self
                    .metrics
                    .closed_or_unavailable_total
                    .fetch_add(1, Ordering::AcqRel)
                    + 1;
                if should_log_counter(dropped) {
                    warn!(
                        event_name = "usage_event_enqueue_retry_unavailable",
                        log_type = "event",
                        event_class = class,
                        request_id,
                        retry_dropped_total = dropped,
                        fallback = "drop",
                        "usage runtime local enqueue retry buffer is full or closed"
                    );
                }
                false
            }
        }
    }
}

async fn run_retry_shard(
    shard: usize,
    config: UsageRuntimeConfig,
    mut receiver: mpsc::Receiver<RetryItem>,
    metrics: Arc<RetryMetrics>,
    mut drain: tokio::sync::watch::Receiver<bool>,
) {
    // Consecutive failed appends seen by this shard. An item arriving at an idle
    // shard follows a failed primary append, so it starts with one; once an append
    // succeeds the remaining backlog is sent back-to-back.
    let mut failures: u64 = 0;
    let mut idle = true;
    while let Some(item) = receiver.recv().await {
        if idle {
            failures = failures.max(1);
        }
        let mut attempts = 0;
        loop {
            if failures > 0 {
                crate::shutdown::retry_delay(retry_delay(&config, failures), &mut drain).await;
            }
            attempts += 1;
            match item.queue.enqueue(&item.event).await {
                Ok(_) => {
                    failures = 0;
                    let recovered = metrics.recovered_total.fetch_add(1, Ordering::AcqRel) + 1;
                    if should_log_counter(recovered) {
                        info!(
                            event_name = "usage_event_enqueue_retry_recovered",
                            log_type = "event",
                            event_class = item.class,
                            request_id = %item.event.request_id,
                            shard,
                            retry_attempts = attempts,
                            retry_recovered_total = recovered,
                            "usage runtime local enqueue retry recovered"
                        );
                    }
                    break;
                }
                Err(err) if is_permanent_enqueue_error(&err) => {
                    metrics
                        .permanent_failure_total
                        .fetch_add(1, Ordering::AcqRel);
                    warn!(
                        event_name = "usage_event_enqueue_retry_invalid_input",
                        log_type = "ops",
                        event_class = item.class,
                        request_id = %item.event.request_id,
                        shard,
                        error = %err,
                        "usage enqueue retry ended for invalid input"
                    );
                    break;
                }
                Err(err) => {
                    failures += 1;
                    let failed = metrics.failed_total.fetch_add(1, Ordering::AcqRel) + 1;
                    if should_log_counter(failed) {
                        warn!(
                            event_name = "usage_event_enqueue_retry_failed",
                            log_type = "event",
                            event_class = item.class,
                            request_id = %item.event.request_id,
                            shard,
                            retry_attempt = attempts,
                            error = %err,
                            "usage runtime local enqueue retry failed; will retry"
                        );
                    }
                }
            }
        }
        metrics.pending.fetch_sub(1, Ordering::AcqRel);
        idle = receiver.is_empty();
    }
}
