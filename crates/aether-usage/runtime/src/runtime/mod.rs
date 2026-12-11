//! The usage runtime: turns request lifecycle notifications into persisted
//! usage rows without putting database or Redis I/O on the response path.
//!
//! Design, in one paragraph: every notification becomes an operation on its
//! request's [`lanes::RequestLanes`] lane, so a request's phases are persisted
//! strictly in order (pending → streaming → terminal) while unrelated requests
//! proceed independently. Pending and first-byte rows are coalesced into
//! [`batch::BatchWriter`] statements; streaming updates are written directly;
//! terminal events go to the Redis stream when queueing is enabled (falling back
//! to a bounded direct write or a local retry buffer, see `sink`) and are
//! otherwise enriched, written and settled directly. Queue consumers run as a
//! fixed worker pool (`workers`).

mod batch;
mod capture;
mod lanes;
mod persist;
mod seed;
mod sink;
mod support;
mod workers;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_common::contracts::ExecutionTelemetry;
use aether_db::DataLayerError;
use aether_runtime_state::{RuntimeQueueStats, RuntimeQueueStore};
use async_trait::async_trait;
use tracing::warn;

pub(crate) use self::capture::{
    prepare_decoded_event_capture_memory, prepare_event_capture_memory,
};
pub(crate) use self::workers::UsageWorkerRecordConcurrencyGate;

use self::batch::BatchWriter;
use self::lanes::{Op, OpKind, RequestLanes};
use self::seed::TerminalSeed;
use self::sink::QueueSink;
use self::support::{now_unix_ms, now_unix_secs};
use self::workers::WorkerStats;
use crate::event_capture_budget::shared_capture_memory_budget;
use crate::shutdown::UsageShutdownState;
use crate::{
    apply_usage_body_capture_policy_to_event, LifecycleUsageSeed, StreamTerminalUsagePayloadSeed,
    SyncTerminalUsagePayloadSeed, TerminalUsageContextSeed, UsageEvent, UsageRecordWriter,
    UsageRuntimeConfig, UsageSettlementWriter,
};

#[async_trait]
pub trait UsageBillingEventEnricher: Send + Sync {
    async fn enrich_usage_event(&self, event: &mut UsageEvent) -> Result<(), DataLayerError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsageRequestRecordLevel {
    #[default]
    Basic,
    Full,
}

pub const DEFAULT_USAGE_REQUEST_BODY_CAPTURE_LIMIT_BYTES: usize = usize::MAX;
pub const DEFAULT_USAGE_RESPONSE_BODY_CAPTURE_LIMIT_BYTES: usize = usize::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageBodyCapturePolicy {
    pub record_level: UsageRequestRecordLevel,
    pub compact_base64_images: bool,
    pub max_body_bytes: Option<usize>,
}

impl Default for UsageBodyCapturePolicy {
    fn default() -> Self {
        Self {
            record_level: UsageRequestRecordLevel::Basic,
            compact_base64_images: false,
            max_body_bytes: None,
        }
    }
}

/// The store the runtime persists into.
#[async_trait]
pub trait UsageRuntimeAccess:
    UsageRecordWriter + UsageSettlementWriter + UsageBillingEventEnricher + Send + Sync
{
    fn has_usage_writer(&self) -> bool;
    fn has_usage_worker_queue(&self) -> bool;
    fn usage_worker_queue(&self) -> Option<Arc<dyn RuntimeQueueStore>>;
    fn supports_first_byte_usage_fast_path(&self) -> bool {
        false
    }
    fn usage_worker_should_defer_for_database_pressure(&self) -> bool {
        false
    }

    async fn body_capture_policy(&self) -> Result<UsageBodyCapturePolicy, DataLayerError> {
        Ok(UsageBodyCapturePolicy::default())
    }

    async fn request_record_level(&self) -> Result<UsageRequestRecordLevel, DataLayerError> {
        Ok(self.body_capture_policy().await?.record_level)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UsageRuntimeMetricsSnapshot {
    pub enabled: bool,
    pub shutdown_started: bool,
    pub producers_in_flight: usize,
    pub delayed_lifecycle_pending: usize,
    pub queue_payload_max_bytes: usize,
    pub queue_payload_downgraded_total: u64,
    pub queue_payload_rejected_total: u64,
    pub queue_read_payload_budget_bytes: usize,
    pub queue_read_batch_payload_bytes: usize,
    pub queue_read_payload_reserved_bytes: usize,
    pub queue_read_payload_waiters: usize,
    pub queue_read_payload_wait_total: u64,
    pub queue_read_actual_field_bytes_total: u64,
    pub queue_read_oversized_entries_total: u64,
    pub queue_read_oversized_batches_total: u64,
    pub dlq_encoding_budget_bytes: usize,
    pub dlq_encoding_max_jobs: usize,
    pub dlq_encoding_reserved_bytes: usize,
    pub dlq_encoding_active_jobs: usize,
    pub dlq_encoding_capacity_rejected_total: u64,
    pub dlq_encoding_oversized_rejected_total: u64,
    pub dlq_encoding_encoded_total: u64,
    pub enqueue_retry_permanent_failure_total: u64,
    pub queue_terminal_events: bool,
    pub queue_lifecycle_events: bool,
    pub worker_count: usize,
    pub worker_autoscale_enabled: bool,
    pub worker_max_count: usize,
    pub worker_record_concurrency_limit: Option<usize>,
    pub worker_record_concurrency_in_flight: usize,
    pub worker_record_concurrency_max_in_flight: usize,
    pub worker_record_concurrency_wait_total: u64,
    pub worker_record_deferred_total: u64,
    pub worker_active_count: usize,
    pub worker_desired_count: usize,
    pub worker_read_batches_total: u64,
    pub worker_read_entries_total: u64,
    pub worker_reclaimed_entries_total: u64,
    pub worker_acked_entries_total: u64,
    pub worker_dead_lettered_entries_total: u64,
    pub worker_process_failures_total: u64,
    pub worker_read_failures_total: u64,
    pub worker_reclaim_failures_total: u64,
    pub retry_deferred_lifecycle_events: bool,
    pub terminal_submission_limit: usize,
    pub terminal_submission_pending: usize,
    pub terminal_submission_max_pending: usize,
    pub terminal_submission_in_flight: usize,
    pub terminal_submission_max_in_flight: usize,
    pub terminal_submission_rejected_total: u64,
    pub terminal_enqueue_in_flight: u64,
    pub terminal_enqueue_deferred_total: u64,
    pub terminal_enqueue_deferred_direct_write_total: u64,
    pub terminal_enqueue_deferred_dropped_total: u64,
    pub terminal_enqueue_deferred_retry_total: u64,
    pub terminal_enqueue_failed_total: u64,
    pub terminal_direct_fallback_limit: usize,
    pub terminal_direct_fallback_in_flight: usize,
    pub terminal_direct_fallback_max_in_flight: usize,
    pub terminal_direct_fallback_succeeded_total: u64,
    pub terminal_direct_fallback_failed_total: u64,
    pub terminal_direct_fallback_rejected_total: u64,
    pub lifecycle_enqueue_in_flight: u64,
    pub lifecycle_enqueue_deferred_total: u64,
    pub lifecycle_enqueue_deferred_dropped_total: u64,
    pub lifecycle_enqueue_deferred_retry_total: u64,
    pub lifecycle_enqueue_failed_total: u64,
    pub lifecycle_submission_capacity: usize,
    pub lifecycle_submission_workers: usize,
    pub lifecycle_submission_pending: usize,
    pub lifecycle_submission_max_pending: usize,
    pub lifecycle_submission_enqueued_total: u64,
    pub lifecycle_submission_coalesced_total: u64,
    pub lifecycle_submission_overflow_total: u64,
    pub lifecycle_submission_processed_total: u64,
    pub ordered_lifecycle_pending: usize,
    pub ordered_lifecycle_max_pending: usize,
    pub pending_persistence_capacity: usize,
    pub pending_persistence_pending: usize,
    pub pending_persistence_max_pending: usize,
    pub pending_persistence_batch_flush_total: u64,
    pub pending_persistence_batch_records_total: u64,
    pub pending_persistence_max_batch_size: usize,
    pub pending_persistence_batch_failed_total: u64,
    pub pending_persistence_retried_total: u64,
    pub pending_persistence_overflow_total: u64,
    pub lifecycle_coalescer_entries: usize,
    pub lifecycle_coalescer_compact_total: u64,
    pub lifecycle_coalescer_compact_entries_scanned_total: u64,
    pub first_byte_persistence_capacity: usize,
    pub first_byte_persistence_pending: usize,
    pub first_byte_persistence_max_pending: usize,
    pub first_byte_persistence_dispatched_total: u64,
    pub first_byte_persistence_overflow_total: u64,
    pub first_byte_persistence_cancelled_total: u64,
    pub first_byte_persistence_direct_succeeded_total: u64,
    pub first_byte_persistence_direct_failed_total: u64,
    pub first_byte_persistence_batch_flush_total: u64,
    pub first_byte_persistence_batch_records_total: u64,
    pub first_byte_persistence_max_batch_size: usize,
    pub first_byte_persistence_batch_failed_total: u64,
    pub first_byte_persistence_fallback_accepted_total: u64,
    pub first_byte_persistence_fallback_failed_total: u64,
    pub enqueue_retry_scheduled_total: u64,
    pub enqueue_retry_recovered_total: u64,
    pub enqueue_retry_pending: u64,
    pub enqueue_retry_failed_total: u64,
    pub enqueue_retry_closed_or_unavailable_total: u64,
    pub event_capture_memory_budget_bytes: usize,
    pub event_capture_memory_retained_bytes: usize,
    pub event_capture_memory_downgraded_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageQueueHealthSnapshot {
    pub enabled: bool,
    pub configured: bool,
    pub stream_key: String,
    pub consumer_group: String,
    pub dlq_stream_key: String,
    pub stream_length: u64,
    pub group_pending: u64,
    pub group_lag: Option<u64>,
    pub oldest_pending_idle_ms: Option<u64>,
    pub dlq_length: u64,
}

impl UsageQueueHealthSnapshot {
    fn apply_stream_stats(&mut self, stats: RuntimeQueueStats) {
        self.stream_length = stats.stream_length;
        self.group_pending = stats.group_pending;
        self.group_lag = stats.group_lag;
        self.oldest_pending_idle_ms = stats.oldest_pending_idle_ms;
    }
}

const PENDING_WRITER_MAX_CAPACITY: usize = 65_536;
const FIRST_BYTE_WRITER_MAX_CAPACITY: usize = 32_768;
const TERMINAL_MAX_IN_FLIGHT: usize = 1_048_576;
const BODY_POLICY_TTL: Duration = Duration::from_secs(30);
const BODY_POLICY_ERROR_TTL: Duration = Duration::from_secs(1);

/// Bounds concurrently executing terminal persistence.
#[derive(Debug)]
struct TerminalGate {
    semaphore: tokio::sync::Semaphore,
    limit: usize,
    waiting: AtomicUsize,
    max_waiting: AtomicUsize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    rejected_total: AtomicU64,
}

impl TerminalGate {
    fn new(limit: u64) -> Self {
        let limit = usize::try_from(limit)
            .unwrap_or(TERMINAL_MAX_IN_FLIGHT)
            .clamp(1, TERMINAL_MAX_IN_FLIGHT);
        Self {
            semaphore: tokio::sync::Semaphore::new(limit),
            limit,
            waiting: AtomicUsize::new(0),
            max_waiting: AtomicUsize::new(0),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            rejected_total: AtomicU64::new(0),
        }
    }

    /// `None` once shutdown closed terminal admission.
    async fn enter(&self, request_id: &str) -> Option<TerminalPermit<'_>> {
        let waiting = self.waiting.fetch_add(1, Ordering::AcqRel) + 1;
        self.max_waiting.fetch_max(waiting, Ordering::AcqRel);
        let permit = self.semaphore.acquire().await;
        self.waiting.fetch_sub(1, Ordering::AcqRel);
        let Ok(permit) = permit else {
            let rejected = self.rejected_total.fetch_add(1, Ordering::AcqRel) + 1;
            if support::should_log_counter(rejected) {
                warn!(
                    event_name = "usage_terminal_submission_rejected",
                    log_type = "event",
                    request_id,
                    rejected_total = rejected,
                    fallback = "drop",
                    "usage runtime terminal admission is closed"
                );
            }
            return None;
        };
        let active = self.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        self.max_in_flight.fetch_max(active, Ordering::AcqRel);
        Some(TerminalPermit {
            gate: self,
            _permit: permit,
        })
    }
}

struct TerminalPermit<'a> {
    gate: &'a TerminalGate,
    _permit: tokio::sync::SemaphorePermit<'a>,
}

impl Drop for TerminalPermit<'_> {
    fn drop(&mut self) {
        self.gate.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug, Clone, Copy)]
struct CachedBodyPolicy {
    loaded_at: Instant,
    ttl: Duration,
    /// `None` records a failed load: Basic is used until the short TTL expires.
    policy: Option<UsageBodyCapturePolicy>,
}

#[derive(Debug)]
struct Inner {
    config: UsageRuntimeConfig,
    shutdown: UsageShutdownState,
    body_policy: tokio::sync::Mutex<Option<CachedBodyPolicy>>,
    lanes: Arc<RequestLanes>,
    pending_writer: BatchWriter,
    first_byte_writer: BatchWriter,
    terminal_gate: TerminalGate,
    sink: QueueSink,
    record_gate: Option<Arc<UsageWorkerRecordConcurrencyGate>>,
    worker_stats: Arc<WorkerStats>,
}

#[derive(Debug, Clone)]
pub struct UsageRuntime {
    inner: Arc<Inner>,
}

impl Default for UsageRuntime {
    fn default() -> Self {
        Self::disabled()
    }
}

impl UsageRuntime {
    pub fn disabled() -> Self {
        Self::inert(UsageRuntimeConfig::disabled())
    }

    /// A runtime that accepts no work but reports `config` in its metrics.
    fn inert(config: UsageRuntimeConfig) -> Self {
        let shutdown = UsageShutdownState::default();
        Self {
            inner: Arc::new(Inner {
                lanes: RequestLanes::new(1),
                pending_writer: BatchWriter::disabled("pending"),
                first_byte_writer: BatchWriter::disabled("first_byte"),
                terminal_gate: TerminalGate::new(1),
                sink: QueueSink::disabled(&config),
                record_gate: None,
                worker_stats: Arc::new(WorkerStats::default()),
                body_policy: tokio::sync::Mutex::new(None),
                shutdown,
                config,
            }),
        }
    }

    pub fn new(config: UsageRuntimeConfig) -> Result<Self, DataLayerError> {
        config.validate()?;
        if !config.enabled {
            return Ok(Self::inert(config));
        }
        let shutdown = UsageShutdownState::default();
        let capacity = config.enqueue_retry_buffer_capacity;
        let pending_writer = BatchWriter::spawn(
            "pending",
            capacity,
            PENDING_WRITER_MAX_CAPACITY,
            &config,
            &shutdown.tasks,
        );
        let first_byte_writer = BatchWriter::spawn(
            "first_byte",
            capacity,
            FIRST_BYTE_WRITER_MAX_CAPACITY,
            &config,
            &shutdown.tasks,
        );
        Ok(Self {
            inner: Arc::new(Inner {
                lanes: RequestLanes::new(capacity),
                pending_writer,
                first_byte_writer,
                terminal_gate: TerminalGate::new(config.terminal_submission_max_in_flight),
                sink: QueueSink::spawn(&config, &shutdown),
                record_gate: config
                    .worker_record_concurrency_limit
                    .map(|limit| Arc::new(UsageWorkerRecordConcurrencyGate::new(limit))),
                worker_stats: Arc::new(WorkerStats::default()),
                body_policy: tokio::sync::Mutex::new(None),
                shutdown,
                config,
            }),
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.config.enabled
    }

    /// Call before spawning a request finalizer that can outlive its HTTP body.
    pub fn track_producer(&self) -> crate::UsageProducerGuard {
        let producers = &self.inner.shutdown.producers;
        producers.fetch_add(1, Ordering::AcqRel);
        crate::UsageProducerGuard(Arc::clone(producers))
    }

    // ---- lifecycle notifications -------------------------------------------------------------

    pub fn record_pending<T>(&self, data: &T, seed: LifecycleUsageSeed)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let observed_at = now_unix_secs();
        self.submit_intermediate(data, seed.request_id.clone(), OpKind::Pending, move || {
            crate::write::build_pending_usage_event_from_owned_seed(seed, observed_at)
        });
    }

    /// Identical to [`Self::record_pending`]; never waits for persistence.
    pub async fn record_pending_direct<T>(&self, data: &T, seed: LifecycleUsageSeed)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        self.record_pending(data, seed);
    }

    pub fn record_stream_started<T>(
        &self,
        data: &T,
        seed: &LifecycleUsageSeed,
        status_code: u16,
        telemetry: Option<&ExecutionTelemetry>,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        self.record_stream_started_immediate_async(
            data,
            seed.clone(),
            status_code,
            telemetry.cloned(),
        );
    }

    /// Identical to [`Self::record_stream_started`]; never waits for persistence.
    pub async fn record_stream_started_direct<T>(
        &self,
        data: &T,
        seed: &LifecycleUsageSeed,
        status_code: u16,
        telemetry: Option<&ExecutionTelemetry>,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        self.record_stream_started(data, seed, status_code, telemetry);
    }

    pub fn record_stream_started_immediate_async<T>(
        &self,
        data: &T,
        seed: LifecycleUsageSeed,
        status_code: u16,
        telemetry: Option<ExecutionTelemetry>,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let kind = if telemetry.as_ref().and_then(|value| value.ttfb_ms).is_some() {
            OpKind::FirstByte
        } else {
            OpKind::Streaming
        };
        let observed_at = now_unix_secs();
        self.submit_intermediate(data, seed.request_id.clone(), kind, move || {
            crate::write::build_streaming_usage_event_from_owned_seed(
                seed,
                status_code,
                telemetry,
                observed_at,
            )
        });
    }

    pub fn record_sync_active_immediate_async<T>(&self, data: &T, seed: LifecycleUsageSeed)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let observed_at = now_unix_secs();
        self.submit_intermediate(
            data,
            seed.request_id.clone(),
            OpKind::Streaming,
            move || crate::write::build_active_usage_event_from_owned_seed(seed, observed_at),
        );
    }

    /// Admission for intermediate phases never waits: when the runtime is
    /// saturated the phase is dropped and the terminal later creates the row.
    fn submit_intermediate<T>(
        &self,
        data: &T,
        request_id: String,
        kind: OpKind,
        build: impl FnOnce() -> Result<UsageEvent, DataLayerError> + Send + 'static,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        if !self.is_enabled() {
            return;
        }
        let Some(admission) = self.inner.lanes.try_admit() else {
            return;
        };
        let (inner, data, id) = (Arc::clone(&self.inner), data.clone(), request_id.clone());
        self.inner.lanes.submit(
            request_id,
            Op::new(kind, admission, async move {
                match build() {
                    Ok(mut event) => {
                        inner.apply_body_policy(&data, &mut event).await;
                        inner.persist_intermediate(&data, event).await;
                    }
                    Err(err) => warn!(
                        event_name = "usage_lifecycle_build_failed",
                        log_type = "event",
                        request_id = %id,
                        lifecycle_phase = ?kind,
                        error = %err,
                        "usage runtime failed to build a lifecycle event"
                    ),
                }
            }),
        );
    }

    // ---- terminal notifications --------------------------------------------------------------

    /// Waits only for admission; the event is built and persisted in order.
    pub async fn record_sync_terminal<T>(
        &self,
        data: &T,
        context: TerminalUsageContextSeed,
        payload: SyncTerminalUsagePayloadSeed,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let request_id = context.request_id.clone();
        self.submit_terminal_seed(data, request_id, TerminalSeed::sync(context, payload))
            .await;
    }

    /// Waits only for admission; the event is built and persisted in order.
    pub async fn record_stream_terminal<T>(
        &self,
        data: &T,
        context: TerminalUsageContextSeed,
        payload: StreamTerminalUsagePayloadSeed,
        cancelled: bool,
    ) where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let request_id = context.request_id.clone();
        self.submit_terminal_seed(
            data,
            request_id,
            TerminalSeed::stream(context, payload, cancelled),
        )
        .await;
    }

    async fn submit_terminal_seed<T>(&self, data: &T, request_id: String, seed: TerminalSeed)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        if !self.is_enabled() {
            return;
        }
        let observed_at_ms = now_unix_ms();
        let seed = seed.prepare_capture_memory(shared_capture_memory_budget());
        let Some(admission) = self.inner.lanes.admit().await else {
            return;
        };
        let (inner, data, id) = (Arc::clone(&self.inner), data.clone(), request_id.clone());
        self.inner.lanes.submit(
            request_id,
            Op::new(OpKind::Terminal, admission, async move {
                let Some(_permit) = inner.terminal_gate.enter(&id).await else {
                    return;
                };
                let Ok(mut event) = seed.build(&id).await else {
                    return;
                };
                event.timestamp_ms = observed_at_ms;
                inner.apply_body_policy(&data, &mut event).await;
                inner.persist_terminal(&data, event).await;
            }),
        );
    }

    /// Queues a prebuilt terminal event behind the request's earlier phases.
    pub async fn submit_terminal_event<T>(&self, data: &T, mut event: UsageEvent)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        if !self.is_enabled() {
            return;
        }
        prepare_event_capture_memory(&mut event, shared_capture_memory_budget());
        let Some(admission) = self.inner.lanes.admit().await else {
            return;
        };
        let (inner, data) = (Arc::clone(&self.inner), data.clone());
        let request_id = event.request_id.clone();
        self.inner.lanes.submit(
            request_id,
            Op::new(OpKind::Terminal, admission, async move {
                let Some(_permit) = inner.terminal_gate.enter(&event.request_id).await else {
                    return;
                };
                inner.apply_body_policy(&data, &mut event).await;
                inner.persist_terminal(&data, event).await;
            }),
        );
    }

    /// Persists a terminal event on the caller's task once every earlier phase
    /// of the request has completed (queue or direct, per configuration).
    pub async fn record_terminal_event<T>(&self, data: &T, event: UsageEvent)
    where
        T: UsageRuntimeAccess,
    {
        self.record_terminal_in_turn(data, event, false).await;
    }

    /// Like [`Self::record_terminal_event`] but always enriches, writes and
    /// settles directly in the database, never through Redis.
    pub async fn record_terminal_event_direct<T>(&self, data: &T, event: UsageEvent)
    where
        T: UsageRuntimeAccess,
    {
        self.record_terminal_in_turn(data, event, true).await;
    }

    async fn record_terminal_in_turn<T>(&self, data: &T, mut event: UsageEvent, direct: bool)
    where
        T: UsageRuntimeAccess,
    {
        if !self.is_enabled() || self.inner.lanes.is_closed() {
            return;
        }
        prepare_event_capture_memory(&mut event, shared_capture_memory_budget());
        // Admission can close between the check above and here; the terminal is
        // still persisted, just without the per-request ordering barrier.
        let _turn = self.inner.lanes.turn(&event.request_id).await;
        let Some(_permit) = self.inner.terminal_gate.enter(&event.request_id).await else {
            return;
        };
        self.inner.apply_body_policy(data, &mut event).await;
        if direct {
            self.inner.persist_terminal_direct(data, event).await;
        } else {
            self.inner.persist_terminal(data, event).await;
        }
    }

    pub async fn body_capture_policy_for<T>(
        &self,
        data: &T,
    ) -> Result<UsageBodyCapturePolicy, DataLayerError>
    where
        T: UsageRuntimeAccess,
    {
        self.inner.body_policy(data).await
    }

    // ---- queue consumers ---------------------------------------------------------------------

    pub fn can_spawn_worker<T>(&self, data: &T) -> bool
    where
        T: UsageRuntimeAccess,
    {
        let config = &self.inner.config;
        config.enabled
            && (config.queue_terminal_events || config.queue_lifecycle_events)
            && data.has_usage_writer()
            && data.has_usage_worker_queue()
    }

    /// Runs the fixed-size queue worker pool until shutdown.
    pub fn spawn_worker_supervisor<T>(&self, data: Arc<T>) -> Option<tokio::task::JoinHandle<()>>
    where
        T: UsageRuntimeAccess + 'static,
    {
        if !self.can_spawn_worker(data.as_ref()) {
            return None;
        }
        let runner = data.usage_worker_queue()?;
        let inner = &self.inner;
        let supervisors = &inner.shutdown.supervisors;
        supervisors.fetch_add(1, Ordering::AcqRel);
        let guard = crate::UsageProducerGuard(Arc::clone(supervisors));
        let pool = workers::run_worker_pool(
            runner,
            data,
            inner.config.clone(),
            inner.record_gate.clone(),
            Arc::clone(&inner.worker_stats),
            inner.shutdown.worker_control.clone(),
        );
        Some(crate::executor::spawn_on_usage_background_runtime(
            async move {
                let _guard = guard;
                pool.await;
            },
        ))
    }

    // ---- shutdown ----------------------------------------------------------------------------

    /// Stop request producers before calling. Queued Redis records remain durable
    /// for the next consumer; local retry buffers must reach Redis or the database.
    /// A timeout leaves the remaining work running so shutdown can be retried.
    pub async fn shutdown(&self, timeout: Duration) -> Result<(), DataLayerError> {
        self.shutdown_with_local_queue(timeout, None).await
    }

    /// A process-local queue must also be consumed before stopping its workers.
    pub async fn shutdown_with_local_queue(
        &self,
        timeout: Duration,
        local_queue: Option<Arc<dyn RuntimeQueueStore>>,
    ) -> Result<(), DataLayerError> {
        let inner = &self.inner;
        let poll = Duration::from_millis(10);
        let drain = async {
            let _lock = inner.shutdown.lock.lock().await;
            while inner.shutdown.producers.load(Ordering::Acquire) != 0 {
                tokio::time::sleep(poll).await;
            }
            inner.lanes.close();
            inner.shutdown.drain.send_replace(true);
            while inner.local_work_pending() != 0 {
                tokio::time::sleep(poll).await;
            }
            if let (true, Some(queue)) = (inner.config.enabled, &local_queue) {
                let config = &inner.config;
                loop {
                    let stats = queue
                        .stats(&config.stream_key, Some(&config.consumer_group))
                        .await?;
                    if stats.stream_length == 0
                        || (stats.group_pending == 0 && stats.group_lag == Some(0))
                    {
                        break;
                    }
                    tokio::time::sleep(poll).await;
                }
                if queue
                    .stats(&config.dlq_stream_key, None)
                    .await?
                    .stream_length
                    != 0
                {
                    return Err(DataLayerError::InvalidInput(
                        "local usage dead-letter queue must be recovered before shutdown".into(),
                    ));
                }
            }
            inner.terminal_gate.semaphore.close();
            inner.shutdown.worker_control.request_shutdown();
            while inner.shutdown.supervisors.load(Ordering::Acquire) != 0 {
                tokio::time::sleep(poll).await;
            }
            inner.shutdown.tasks.stop_idle().await;
            Ok(())
        };
        tokio::time::timeout(timeout, drain).await.map_err(|_| {
            DataLayerError::TimedOut(format!(
                "usage shutdown incomplete: producers={}, local_work={}, retry_pending={}, workers={}",
                inner.shutdown.producers.load(Ordering::Acquire),
                inner.local_work_pending(),
                inner.sink.retry_pending(),
                inner.shutdown.supervisors.load(Ordering::Acquire),
            ))
        })?
    }

    // ---- observability -----------------------------------------------------------------------

    pub async fn queue_health_snapshot<T>(
        &self,
        data: &T,
    ) -> Result<UsageQueueHealthSnapshot, DataLayerError>
    where
        T: UsageRuntimeAccess,
    {
        let config = &self.inner.config;
        let mut snapshot = UsageQueueHealthSnapshot {
            enabled: config.enabled,
            configured: false,
            stream_key: config.stream_key.clone(),
            consumer_group: config.consumer_group.clone(),
            dlq_stream_key: config.dlq_stream_key.clone(),
            stream_length: 0,
            group_pending: 0,
            group_lag: None,
            oldest_pending_idle_ms: None,
            dlq_length: 0,
        };
        let Some(runner) = data.usage_worker_queue().filter(|_| config.enabled) else {
            return Ok(snapshot);
        };
        snapshot.configured = true;
        snapshot.apply_stream_stats(
            runner
                .stats(&config.stream_key, Some(&config.consumer_group))
                .await?,
        );
        snapshot.dlq_length = runner
            .stats(&config.dlq_stream_key, None)
            .await?
            .stream_length;
        Ok(snapshot)
    }

    pub fn metrics_snapshot(&self) -> UsageRuntimeMetricsSnapshot {
        self.inner.metrics_snapshot()
    }
}

impl Inner {
    /// Work admitted but not yet finished, across lanes, writers and buffers.
    fn local_work_pending(&self) -> u64 {
        [
            self.lanes.admitted() as u64,
            self.pending_writer.stats.pending.load(Ordering::Acquire) as u64,
            self.first_byte_writer.stats.pending.load(Ordering::Acquire) as u64,
            self.terminal_gate.waiting.load(Ordering::Acquire) as u64,
            self.terminal_gate.in_flight.load(Ordering::Acquire) as u64,
            self.sink.in_flight(),
            self.sink.retry_pending(),
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    async fn body_policy<T>(&self, data: &T) -> Result<UsageBodyCapturePolicy, DataLayerError>
    where
        T: UsageRuntimeAccess,
    {
        let mut cache = self.body_policy.lock().await;
        if let Some(cached) = cache.as_ref() {
            if cached.loaded_at.elapsed() <= cached.ttl {
                return Ok(cached.policy.unwrap_or_default());
            }
        }
        let loaded = data.body_capture_policy().await;
        *cache = Some(match &loaded {
            Ok(policy) => CachedBodyPolicy {
                loaded_at: Instant::now(),
                ttl: BODY_POLICY_TTL,
                policy: Some(*policy),
            },
            Err(_) => CachedBodyPolicy {
                loaded_at: Instant::now(),
                ttl: BODY_POLICY_ERROR_TTL,
                policy: None,
            },
        });
        loaded
    }

    /// Applies the capture policy within the shared capture memory budget. A
    /// policy read failure disables body capture for this event.
    async fn apply_body_policy<T>(&self, data: &T, event: &mut UsageEvent)
    where
        T: UsageRuntimeAccess,
    {
        let budget = shared_capture_memory_budget();
        prepare_event_capture_memory(event, Arc::clone(&budget));
        let policy = match self.body_policy(data).await {
            Ok(policy) => policy,
            Err(err) => {
                warn!(
                    event_name = "usage_body_capture_policy_read_failed",
                    log_type = "event",
                    request_id = %event.request_id,
                    fallback = "basic",
                    error = %err,
                    "usage runtime failed to read body capture policy; disabling body capture"
                );
                UsageBodyCapturePolicy::default()
            }
        };
        apply_usage_body_capture_policy_to_event(policy, event);
        event.data.apply_capture_memory_budget(budget);
    }

    fn metrics_snapshot(&self) -> UsageRuntimeMetricsSnapshot {
        let load_usize = |value: &AtomicUsize| value.load(Ordering::Acquire);
        let load_u64 = |value: &AtomicU64| value.load(Ordering::Acquire);
        let (capture_budget, capture_retained, capture_downgraded) =
            crate::event_capture_budget::capture_memory_metrics();
        let (payload_downgraded, payload_rejected) = crate::queue::payload_encoding_totals();
        let read = crate::queue_read_budget::queue_read_budget_metrics();
        let dlq = crate::dead_letter_encoding::dead_letter_encoding_metrics();
        let config = &self.config;
        let gate = self.record_gate.as_deref();
        let workers = &self.worker_stats;
        let terminal = &self.terminal_gate;
        let lanes = &self.lanes.stats;
        let pending = &self.pending_writer.stats;
        let first_byte = &self.first_byte_writer.stats;
        let sink = self.sink.metrics();
        UsageRuntimeMetricsSnapshot {
            enabled: config.enabled,
            shutdown_started: *self.shutdown.drain.borrow(),
            producers_in_flight: load_usize(&self.shutdown.producers),
            delayed_lifecycle_pending: 0,
            queue_payload_max_bytes: config.queue_payload_max_bytes,
            queue_payload_downgraded_total: payload_downgraded,
            queue_payload_rejected_total: payload_rejected,
            queue_read_payload_budget_bytes: read.limit_bytes,
            queue_read_batch_payload_bytes: read.batch_limit_bytes,
            queue_read_payload_reserved_bytes: read.reserved_bytes,
            queue_read_payload_waiters: read.waiters,
            queue_read_payload_wait_total: read.wait_total,
            queue_read_actual_field_bytes_total: read.actual_field_bytes_total,
            queue_read_oversized_entries_total: read.oversized_entries_total,
            queue_read_oversized_batches_total: read.oversized_batches_total,
            dlq_encoding_budget_bytes: dlq.limit_bytes,
            dlq_encoding_max_jobs: dlq.job_limit,
            dlq_encoding_reserved_bytes: dlq.reserved_bytes,
            dlq_encoding_active_jobs: dlq.active_jobs,
            dlq_encoding_capacity_rejected_total: dlq.capacity_rejected_total,
            dlq_encoding_oversized_rejected_total: dlq.oversized_rejected_total,
            dlq_encoding_encoded_total: dlq.encoded_total,
            enqueue_retry_permanent_failure_total: sink.retry_permanent_failure_total,
            queue_terminal_events: config.queue_terminal_events,
            queue_lifecycle_events: config.queue_lifecycle_events,
            worker_count: config.worker_count,
            worker_autoscale_enabled: false,
            worker_max_count: config.worker_count,
            worker_record_concurrency_limit: gate.map(|gate| gate.limit()),
            worker_record_concurrency_in_flight: gate.map_or(0, |gate| gate.in_flight()),
            worker_record_concurrency_max_in_flight: gate.map_or(0, |gate| gate.max_in_flight()),
            worker_record_concurrency_wait_total: gate.map_or(0, |gate| gate.wait_total()),
            worker_record_deferred_total: gate.map_or(0, |gate| gate.deferred_total()),
            worker_active_count: load_usize(&workers.active_count),
            worker_desired_count: load_usize(&workers.desired_count),
            worker_read_batches_total: load_u64(&workers.read_batches_total),
            worker_read_entries_total: load_u64(&workers.read_entries_total),
            worker_reclaimed_entries_total: load_u64(&workers.reclaimed_entries_total),
            worker_acked_entries_total: load_u64(&workers.acked_entries_total),
            worker_dead_lettered_entries_total: load_u64(&workers.dead_lettered_entries_total),
            worker_process_failures_total: load_u64(&workers.process_failures_total),
            worker_read_failures_total: load_u64(&workers.read_failures_total),
            worker_reclaim_failures_total: load_u64(&workers.reclaim_failures_total),
            retry_deferred_lifecycle_events: config.retry_deferred_lifecycle_events,
            terminal_submission_limit: terminal.limit,
            terminal_submission_pending: load_usize(&terminal.waiting),
            terminal_submission_max_pending: load_usize(&terminal.max_waiting),
            terminal_submission_in_flight: load_usize(&terminal.in_flight),
            terminal_submission_max_in_flight: load_usize(&terminal.max_in_flight),
            terminal_submission_rejected_total: load_u64(&terminal.rejected_total),
            terminal_enqueue_in_flight: sink.terminal.in_flight,
            terminal_enqueue_deferred_total: sink.terminal.deferred_total,
            terminal_enqueue_deferred_direct_write_total: sink.terminal.direct_write_total,
            terminal_enqueue_deferred_dropped_total: sink.terminal.dropped_total,
            terminal_enqueue_deferred_retry_total: sink.terminal.retry_total,
            terminal_enqueue_failed_total: sink.terminal.failed_total,
            terminal_direct_fallback_limit: sink.fallback_limit,
            terminal_direct_fallback_in_flight: sink.fallback_in_flight,
            terminal_direct_fallback_max_in_flight: sink.fallback_max_in_flight,
            terminal_direct_fallback_succeeded_total: sink.fallback_succeeded_total,
            terminal_direct_fallback_failed_total: sink.fallback_failed_total,
            terminal_direct_fallback_rejected_total: sink.fallback_rejected_total,
            lifecycle_enqueue_in_flight: sink.lifecycle.in_flight,
            lifecycle_enqueue_deferred_total: sink.lifecycle.deferred_total,
            lifecycle_enqueue_deferred_dropped_total: sink.lifecycle.dropped_total,
            lifecycle_enqueue_deferred_retry_total: sink.lifecycle.retry_total,
            lifecycle_enqueue_failed_total: sink.lifecycle.failed_total,
            lifecycle_submission_capacity: self.lanes.capacity(),
            lifecycle_submission_workers: load_usize(&lanes.active_lanes),
            lifecycle_submission_pending: self.lanes.admitted(),
            lifecycle_submission_max_pending: load_usize(&lanes.max_admitted),
            lifecycle_submission_enqueued_total: load_u64(&lanes.enqueued_total),
            lifecycle_submission_coalesced_total: load_u64(&lanes.coalesced_total),
            lifecycle_submission_overflow_total: load_u64(&lanes.overflow_total),
            lifecycle_submission_processed_total: load_u64(&lanes.processed_total),
            ordered_lifecycle_pending: load_usize(&lanes.active_lanes),
            ordered_lifecycle_max_pending: load_usize(&lanes.max_active_lanes),
            pending_persistence_capacity: pending.capacity,
            pending_persistence_pending: load_usize(&pending.pending),
            pending_persistence_max_pending: load_usize(&pending.max_pending),
            pending_persistence_batch_flush_total: load_u64(&pending.batch_flush_total),
            pending_persistence_batch_records_total: load_u64(&pending.batch_records_total),
            pending_persistence_max_batch_size: load_usize(&pending.max_batch_size),
            pending_persistence_batch_failed_total: load_u64(&pending.batch_failed_total),
            pending_persistence_retried_total: load_u64(&pending.retried_total),
            pending_persistence_overflow_total: load_u64(&pending.overflow_total)
                + load_u64(&pending.degraded_total),
            lifecycle_coalescer_entries: 0,
            lifecycle_coalescer_compact_total: 0,
            lifecycle_coalescer_compact_entries_scanned_total: 0,
            first_byte_persistence_capacity: first_byte.capacity,
            first_byte_persistence_pending: load_usize(&first_byte.pending),
            first_byte_persistence_max_pending: load_usize(&first_byte.max_pending),
            first_byte_persistence_dispatched_total: load_u64(&first_byte.dispatched_total),
            first_byte_persistence_overflow_total: load_u64(&first_byte.overflow_total),
            first_byte_persistence_cancelled_total: 0,
            first_byte_persistence_direct_succeeded_total: load_u64(&first_byte.succeeded_total),
            first_byte_persistence_direct_failed_total: load_u64(&first_byte.degraded_total),
            first_byte_persistence_batch_flush_total: load_u64(&first_byte.batch_flush_total),
            first_byte_persistence_batch_records_total: load_u64(&first_byte.batch_records_total),
            first_byte_persistence_max_batch_size: load_usize(&first_byte.max_batch_size),
            first_byte_persistence_batch_failed_total: load_u64(&first_byte.batch_failed_total),
            first_byte_persistence_fallback_accepted_total: 0,
            first_byte_persistence_fallback_failed_total: 0,
            enqueue_retry_scheduled_total: sink.retry_scheduled_total,
            enqueue_retry_recovered_total: sink.retry_recovered_total,
            enqueue_retry_pending: sink.retry_pending,
            enqueue_retry_failed_total: sink.retry_failed_total,
            enqueue_retry_closed_or_unavailable_total: sink.retry_closed_or_unavailable_total,
            event_capture_memory_budget_bytes: capture_budget,
            event_capture_memory_retained_bytes: capture_retained,
            event_capture_memory_downgraded_total: capture_downgraded,
        }
    }
}

#[cfg(test)]
mod tests;
