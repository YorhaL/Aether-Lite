//! Queue runtime: metrics, terminal barriers, enqueue paths and worker spawning.

use super::*;

#[derive(Debug, Default)]
pub(super) struct RequestCandidateQueueMetrics {
    pub(super) queued_current: AtomicUsize,
    pub(super) pending_current: AtomicUsize,
    pub(super) priority_queued_current: AtomicUsize,
    pub(super) priority_max_queued: AtomicUsize,
    pub(super) priority_pending_current: AtomicUsize,
    pub(super) active_queued_current: AtomicUsize,
    pub(super) active_max_queued: AtomicUsize,
    pub(super) active_pending_current: AtomicUsize,
    pub(super) terminal_queued_current: AtomicUsize,
    pub(super) terminal_max_queued: AtomicUsize,
    pub(super) terminal_pending_current: AtomicUsize,
    pub(super) terminal_barrier_pending: AtomicUsize,
    pub(super) terminal_barrier_max_pending: AtomicUsize,
    pub(super) enqueued_total: AtomicU64,
    pub(super) priority_enqueued_total: AtomicU64,
    pub(super) priority_async_overflow_total: AtomicU64,
    pub(super) dropped_total: AtomicU64,
    pub(super) flushed_total: AtomicU64,
    pub(super) priority_flushed_total: AtomicU64,
    pub(super) flush_failed_total: AtomicU64,
    pub(super) permanent_dropped_total: AtomicU64,
    pub(super) flush_batches_total: AtomicU64,
    pub(super) flush_sql_ops_total: AtomicU64,
    pub(super) flush_sql_records_total: AtomicU64,
    pub(super) db_write_in_flight: AtomicUsize,
    pub(super) db_write_max_in_flight: AtomicUsize,
    pub(super) db_write_wait_total: AtomicU64,
    pub(super) compacted_total: AtomicU64,
    pub(super) sync_fallback_total: AtomicU64,
    pub(super) retry_states:
        Mutex<HashMap<(usize, RequestCandidateQueueLane), RequestCandidateRetryState>>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RequestCandidateRetryState {
    pub(super) attempt: u32,
    pub(super) retry_not_before: Instant,
}

#[derive(Debug)]
pub(super) struct RequestCandidateTerminalBarrier {
    pub(super) ready: AtomicBool,
}

impl RequestCandidateTerminalBarrier {
    pub(super) fn new() -> Self {
        Self {
            ready: AtomicBool::new(false),
        }
    }

    pub(super) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub(super) fn release(&self, metrics: &RequestCandidateQueueMetrics) {
        if self
            .ready
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            decrement_atomic_usize(&metrics.terminal_barrier_pending);
        }
    }
}

#[derive(Debug)]
pub(super) enum RequestCandidateActiveQueueMessage {
    Record(UpsertRequestCandidateRecord),
    Barrier(Arc<RequestCandidateTerminalBarrier>),
}

#[derive(Debug)]
pub(super) struct RequestCandidateTerminalQueueRecord {
    pub(super) record: UpsertRequestCandidateRecord,
    pub(super) barrier: Arc<RequestCandidateTerminalBarrier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RequestCandidateLifecycleLane {
    Active,
    Terminal,
}

#[derive(Debug)]
pub(super) enum RequestCandidatePriorityEnqueueError {
    Full(UpsertRequestCandidateRecord),
    Closed(UpsertRequestCandidateRecord),
}

#[derive(Clone)]
pub(crate) struct RequestCandidateQueueRuntime {
    pub(super) senders: Vec<mpsc::Sender<UpsertRequestCandidateRecord>>,
    pub(super) active_senders: Vec<mpsc::Sender<RequestCandidateActiveQueueMessage>>,
    pub(super) terminal_senders: Vec<mpsc::Sender<RequestCandidateTerminalQueueRecord>>,
    pub(super) normal_admission: Arc<Semaphore>,
    pub(super) priority_admission: Arc<Semaphore>,
    pub(super) priority_capacity: usize,
    pub(super) repository: Arc<dyn RequestCandidateWriteRepository>,
    pub(super) config: RequestCandidateQueueConfig,
    pub(super) metrics: Arc<RequestCandidateQueueMetrics>,
    pub(super) db_write_gate: Option<Arc<RequestCandidateDbWriteGate>>,
}

impl std::fmt::Debug for RequestCandidateQueueRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestCandidateQueueRuntime")
            .field("config", &self.config)
            .field(
                "queued_current",
                &self.metrics.queued_current.load(Ordering::Acquire),
            )
            .field(
                "priority_queued_current",
                &self.metrics.priority_queued_current.load(Ordering::Acquire),
            )
            .finish_non_exhaustive()
    }
}

impl RequestCandidateQueueRuntime {
    pub(crate) fn spawn(
        repository: Arc<dyn RequestCandidateWriteRepository>,
        mut config: RequestCandidateQueueConfig,
    ) -> Arc<Self> {
        config.workers = config.workers.min(config.capacity).max(1);
        config.batch_size = config.batch_size.max(1);
        config.db_batch_size = config.db_batch_size.clamp(1, MAX_DB_BATCH_SIZE);
        let mut senders = Vec::with_capacity(config.workers);
        let mut receivers = Vec::with_capacity(config.workers);
        let priority_capacity = priority_queue_capacity(config.capacity, config.workers);
        let mut active_senders = Vec::with_capacity(config.workers);
        let mut active_receivers = Vec::with_capacity(config.workers);
        let mut terminal_senders = Vec::with_capacity(config.workers);
        let mut terminal_receivers = Vec::with_capacity(config.workers);
        for worker_index in 0..config.workers {
            let capacity = worker_queue_capacity(config.capacity, config.workers, worker_index);
            let (sender, receiver) = mpsc::channel(capacity);
            senders.push(sender);
            receivers.push(receiver);
            let (active_sender, active_receiver) = mpsc::channel(capacity);
            active_senders.push(active_sender);
            active_receivers.push(active_receiver);
            let (terminal_sender, terminal_receiver) = mpsc::channel(capacity);
            terminal_senders.push(terminal_sender);
            terminal_receivers.push(terminal_receiver);
        }
        let db_write_gate = config
            .db_write_concurrency_limit
            .map(RequestCandidateDbWriteGate::new)
            .map(Arc::new);
        let runtime = Arc::new(Self {
            senders,
            active_senders,
            terminal_senders,
            normal_admission: Arc::new(Semaphore::new(config.capacity)),
            priority_admission: Arc::new(Semaphore::new(priority_capacity)),
            priority_capacity,
            repository,
            config,
            metrics: Arc::new(RequestCandidateQueueMetrics::default()),
            db_write_gate,
        });
        runtime.spawn_workers(receivers, active_receivers, terminal_receivers);
        runtime
    }

    pub(crate) async fn enqueue_or_fallback(
        &self,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), aether_db::DataLayerError> {
        let worker_index = self.worker_index_for(&record);
        if request_candidate_status_is_priority(record.status) {
            return self
                .enqueue_priority_or_fallback(worker_index, record)
                .await;
        }

        let Some(sender) = self.senders.get(worker_index) else {
            self.metrics
                .sync_fallback_total
                .fetch_add(1, Ordering::AcqRel);
            return self.repository.upsert(record).await.map(|_| ());
        };
        let admission = match self.normal_admission.try_acquire() {
            Ok(admission) => admission,
            Err(tokio::sync::TryAcquireError::NoPermits) => {
                return self.handle_normal_queue_full(worker_index, record).await;
            }
            Err(tokio::sync::TryAcquireError::Closed) => {
                self.metrics
                    .sync_fallback_total
                    .fetch_add(1, Ordering::AcqRel);
                return self.repository.upsert(record).await.map(|_| ());
            }
        };
        self.metrics.queued_current.fetch_add(1, Ordering::AcqRel);
        self.metrics.pending_current.fetch_add(1, Ordering::AcqRel);
        match sender.try_send(record) {
            Ok(()) => {
                admission.forget();
                self.metrics.enqueued_total.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
            Err(mpsc::error::TrySendError::Full(record)) => {
                drop(admission);
                decrement_atomic_usize(&self.metrics.queued_current);
                decrement_atomic_usize(&self.metrics.pending_current);
                self.handle_normal_queue_full(worker_index, record).await
            }
            Err(mpsc::error::TrySendError::Closed(record)) => {
                drop(admission);
                decrement_atomic_usize(&self.metrics.queued_current);
                decrement_atomic_usize(&self.metrics.pending_current);
                self.metrics
                    .sync_fallback_total
                    .fetch_add(1, Ordering::AcqRel);
                self.repository.upsert(record).await.map(|_| ())
            }
        }
    }

    pub(super) async fn handle_normal_queue_full(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), aether_db::DataLayerError> {
        warn!(
            event_name = "request_candidate_queue_full",
            log_type = "event",
            full_policy = ?self.config.full_policy,
            priority = false,
            worker_index,
            queued = self.metrics.queued_current.load(Ordering::Acquire),
            capacity = self.config.capacity,
            "gateway request candidate async queue is full"
        );
        match self.config.full_policy {
            RequestCandidateQueueFullPolicy::Sync => {
                self.metrics
                    .sync_fallback_total
                    .fetch_add(1, Ordering::AcqRel);
                self.repository.upsert(record).await.map(|_| ())
            }
            RequestCandidateQueueFullPolicy::Drop => {
                self.metrics.dropped_total.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
        }
    }

    /// Enqueue a lifecycle status without yielding to the Tokio scheduler.
    ///
    /// The bounded priority lane keeps a synchronous fast path. A returned
    /// record must be handed to the async enqueue path, which waits for
    /// admission without dropping lifecycle state.
    pub(crate) fn try_enqueue_priority_status(
        &self,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), UpsertRequestCandidateRecord> {
        if !request_candidate_status_is_priority(record.status) {
            return Err(record);
        }
        let worker_index = self.worker_index_for(&record);
        match self.try_enqueue_priority(worker_index, record) {
            Ok(()) => Ok(()),
            Err(RequestCandidatePriorityEnqueueError::Full(record)) => {
                self.observe_priority_backpressure(worker_index);
                Err(record)
            }
            Err(RequestCandidatePriorityEnqueueError::Closed(record)) => Err(record),
        }
    }

    pub(super) async fn enqueue_priority_or_fallback(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), aether_db::DataLayerError> {
        let record = match self
            .enqueue_priority_with_backpressure(worker_index, record)
            .await
        {
            Ok(()) => return Ok(()),
            Err(record) => record,
        };
        self.metrics
            .sync_fallback_total
            .fetch_add(1, Ordering::AcqRel);
        self.repository.upsert(record).await.map(|_| ())
    }

    pub(super) fn try_enqueue_priority(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), RequestCandidatePriorityEnqueueError> {
        if request_candidate_status_is_active(record.status) {
            return self.try_enqueue_active(worker_index, record);
        }
        if request_candidate_status_is_terminal(record.status) {
            return self.try_enqueue_terminal(worker_index, record);
        }
        Err(RequestCandidatePriorityEnqueueError::Closed(record))
    }

    pub(super) fn try_enqueue_active(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), RequestCandidatePriorityEnqueueError> {
        let Some(sender) = self.active_senders.get(worker_index) else {
            return Err(RequestCandidatePriorityEnqueueError::Closed(record));
        };
        let admission = match self.priority_admission.try_acquire() {
            Ok(admission) => admission,
            Err(tokio::sync::TryAcquireError::NoPermits) => {
                return Err(RequestCandidatePriorityEnqueueError::Full(record));
            }
            Err(tokio::sync::TryAcquireError::Closed) => {
                return Err(RequestCandidatePriorityEnqueueError::Closed(record));
            }
        };
        let sender_permit = match sender.try_reserve() {
            Ok(permit) => permit,
            Err(mpsc::error::TrySendError::Full(_)) => {
                return Err(RequestCandidatePriorityEnqueueError::Full(record));
            }
            Err(_) => return Err(RequestCandidatePriorityEnqueueError::Closed(record)),
        };
        self.begin_lifecycle_enqueue(RequestCandidateLifecycleLane::Active);
        sender_permit.send(RequestCandidateActiveQueueMessage::Record(record));
        admission.forget();
        self.finish_lifecycle_enqueue();
        Ok(())
    }

    pub(super) fn try_enqueue_terminal(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), RequestCandidatePriorityEnqueueError> {
        let (Some(active_sender), Some(terminal_sender)) = (
            self.active_senders.get(worker_index),
            self.terminal_senders.get(worker_index),
        ) else {
            return Err(RequestCandidatePriorityEnqueueError::Closed(record));
        };
        let admission = match self.priority_admission.try_acquire() {
            Ok(admission) => admission,
            Err(tokio::sync::TryAcquireError::NoPermits) => {
                return Err(RequestCandidatePriorityEnqueueError::Full(record));
            }
            Err(tokio::sync::TryAcquireError::Closed) => {
                return Err(RequestCandidatePriorityEnqueueError::Closed(record));
            }
        };
        let active_permit = match active_sender.try_reserve() {
            Ok(permit) => permit,
            Err(mpsc::error::TrySendError::Full(_)) => {
                return Err(RequestCandidatePriorityEnqueueError::Full(record));
            }
            Err(_) => return Err(RequestCandidatePriorityEnqueueError::Closed(record)),
        };
        let terminal_permit = match terminal_sender.try_reserve() {
            Ok(permit) => permit,
            Err(mpsc::error::TrySendError::Full(_)) => {
                return Err(RequestCandidatePriorityEnqueueError::Full(record));
            }
            Err(_) => return Err(RequestCandidatePriorityEnqueueError::Closed(record)),
        };
        self.begin_lifecycle_enqueue(RequestCandidateLifecycleLane::Terminal);
        let barrier_pending = self
            .metrics
            .terminal_barrier_pending
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.metrics
            .terminal_barrier_max_pending
            .fetch_max(barrier_pending, Ordering::AcqRel);
        let barrier = Arc::new(RequestCandidateTerminalBarrier::new());
        active_permit.send(RequestCandidateActiveQueueMessage::Barrier(Arc::clone(
            &barrier,
        )));
        terminal_permit.send(RequestCandidateTerminalQueueRecord { record, barrier });
        admission.forget();
        self.finish_lifecycle_enqueue();
        Ok(())
    }

    pub(super) async fn enqueue_priority_with_backpressure(
        &self,
        worker_index: usize,
        record: UpsertRequestCandidateRecord,
    ) -> Result<(), UpsertRequestCandidateRecord> {
        let (Some(active_sender), Some(terminal_sender)) = (
            self.active_senders.get(worker_index),
            self.terminal_senders.get(worker_index),
        ) else {
            return Err(record);
        };
        let lane = if request_candidate_status_is_active(record.status) {
            RequestCandidateLifecycleLane::Active
        } else if request_candidate_status_is_terminal(record.status) {
            RequestCandidateLifecycleLane::Terminal
        } else {
            return Err(record);
        };
        if self.priority_admission.available_permits() == 0
            || active_sender.capacity() == 0
            || (lane == RequestCandidateLifecycleLane::Terminal && terminal_sender.capacity() == 0)
        {
            self.observe_priority_backpressure(worker_index);
        }
        let active_permit = match active_sender.reserve().await {
            Ok(permit) => permit,
            Err(_) => return Err(record),
        };
        if lane == RequestCandidateLifecycleLane::Active {
            let admission = match Arc::clone(&self.priority_admission).acquire_owned().await {
                Ok(admission) => admission,
                Err(_) => return Err(record),
            };
            self.begin_lifecycle_enqueue(lane);
            active_permit.send(RequestCandidateActiveQueueMessage::Record(record));
            admission.forget();
            self.finish_lifecycle_enqueue();
            return Ok(());
        }

        let terminal_permit = match terminal_sender.reserve().await {
            Ok(permit) => permit,
            Err(_) => return Err(record),
        };
        let admission = match Arc::clone(&self.priority_admission).acquire_owned().await {
            Ok(admission) => admission,
            Err(_) => return Err(record),
        };
        self.begin_lifecycle_enqueue(lane);
        let barrier_pending = self
            .metrics
            .terminal_barrier_pending
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.metrics
            .terminal_barrier_max_pending
            .fetch_max(barrier_pending, Ordering::AcqRel);
        let barrier = Arc::new(RequestCandidateTerminalBarrier::new());
        active_permit.send(RequestCandidateActiveQueueMessage::Barrier(Arc::clone(
            &barrier,
        )));
        terminal_permit.send(RequestCandidateTerminalQueueRecord { record, barrier });
        admission.forget();
        self.finish_lifecycle_enqueue();
        Ok(())
    }

    pub(super) fn begin_lifecycle_enqueue(&self, lane: RequestCandidateLifecycleLane) {
        self.metrics.queued_current.fetch_add(1, Ordering::AcqRel);
        self.metrics.pending_current.fetch_add(1, Ordering::AcqRel);
        let priority_queued = self
            .metrics
            .priority_queued_current
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        self.metrics
            .priority_max_queued
            .fetch_max(priority_queued, Ordering::AcqRel);
        self.metrics
            .priority_pending_current
            .fetch_add(1, Ordering::AcqRel);
        match lane {
            RequestCandidateLifecycleLane::Active => {
                let queued = self
                    .metrics
                    .active_queued_current
                    .fetch_add(1, Ordering::AcqRel)
                    + 1;
                self.metrics
                    .active_max_queued
                    .fetch_max(queued, Ordering::AcqRel);
                self.metrics
                    .active_pending_current
                    .fetch_add(1, Ordering::AcqRel);
            }
            RequestCandidateLifecycleLane::Terminal => {
                let queued = self
                    .metrics
                    .terminal_queued_current
                    .fetch_add(1, Ordering::AcqRel)
                    + 1;
                self.metrics
                    .terminal_max_queued
                    .fetch_max(queued, Ordering::AcqRel);
                self.metrics
                    .terminal_pending_current
                    .fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    pub(super) fn finish_lifecycle_enqueue(&self) {
        self.metrics.enqueued_total.fetch_add(1, Ordering::AcqRel);
        self.metrics
            .priority_enqueued_total
            .fetch_add(1, Ordering::AcqRel);
    }

    pub(super) fn observe_priority_backpressure(&self, worker_index: usize) {
        let backpressure_total = self
            .metrics
            .priority_async_overflow_total
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        if should_log_queue_counter(backpressure_total) {
            warn!(
                event_name = "request_candidate_priority_queue_backpressure",
                log_type = "event",
                worker_index,
                queued = self.metrics.priority_queued_current.load(Ordering::Acquire),
                capacity = self.priority_capacity,
                backpressure_total,
                "gateway applied bounded lifecycle candidate queue backpressure"
            );
        }
    }

    pub(crate) fn pending_writes(&self) -> usize {
        [
            self.metrics.pending_current.load(Ordering::Acquire),
            self.metrics
                .priority_pending_current
                .load(Ordering::Acquire),
            self.metrics.active_pending_current.load(Ordering::Acquire),
            self.metrics
                .terminal_pending_current
                .load(Ordering::Acquire),
            self.metrics
                .terminal_barrier_pending
                .load(Ordering::Acquire),
        ]
        .into_iter()
        .fold(0_usize, usize::saturating_add)
    }

    pub(crate) fn metric_samples(&self) -> Vec<MetricSample> {
        let m = &self.metrics;
        aether_common::metric_samples! {
            Gauge "request_candidate_queue_depth" => m.queued_current.load(Ordering::Acquire) as u64, "Current number of request candidate records waiting in the async persistence queue.";
            Gauge "request_candidate_queue_pending_depth" => m.pending_current.load(Ordering::Acquire) as u64, "Current number of request candidate records accepted into the async persistence queue but not yet flushed.";
            Gauge "request_candidate_priority_queue_depth" => m.priority_queued_current.load(Ordering::Acquire) as u64, "Current number of lifecycle request candidate records waiting in the priority persistence queue.";
            Gauge "request_candidate_priority_queue_pending_depth" => m.priority_pending_current.load(Ordering::Acquire) as u64, "Current number of lifecycle request candidate records accepted into the priority persistence queue but not yet flushed.";
            Gauge "request_candidate_active_queue_depth" => m.active_queued_current.load(Ordering::Acquire) as u64, "Current number of pending or streaming request candidate records waiting in the active lifecycle lane.";
            Gauge "request_candidate_active_queue_pending_depth" => m.active_pending_current.load(Ordering::Acquire) as u64, "Current number of active lifecycle records accepted but not yet flushed.";
            Gauge "request_candidate_active_queue_max_depth" => m.active_max_queued.load(Ordering::Acquire) as u64, "Maximum observed active lifecycle backlog depth since process start.";
            Gauge "request_candidate_terminal_queue_depth" => m.terminal_queued_current.load(Ordering::Acquire) as u64, "Current number of terminal request candidate records waiting in the terminal lifecycle lane.";
            Gauge "request_candidate_terminal_queue_pending_depth" => m.terminal_pending_current.load(Ordering::Acquire) as u64, "Current number of terminal lifecycle records accepted but not yet flushed.";
            Gauge "request_candidate_terminal_queue_max_depth" => m.terminal_max_queued.load(Ordering::Acquire) as u64, "Maximum observed terminal lifecycle backlog depth since process start.";
            Gauge "request_candidate_terminal_barrier_pending" => m.terminal_barrier_pending.load(Ordering::Acquire) as u64, "Current number of terminal records waiting for earlier active lifecycle writes to commit.";
            Gauge "request_candidate_terminal_barrier_max_pending" => m.terminal_barrier_max_pending.load(Ordering::Acquire) as u64, "Maximum observed number of unresolved terminal ordering barriers since process start.";
            Gauge "request_candidate_queue_capacity" => self.config.capacity as u64, "Configured request candidate async persistence queue capacity.";
            Gauge "request_candidate_priority_queue_capacity" => self.priority_capacity as u64, "Configured hard admission limit shared by the active and terminal lifecycle queues.";
            Gauge "request_candidate_priority_queue_soft_limit" => self.priority_capacity as u64, "Compatibility alias for the bounded priority lifecycle admission limit.";
            Gauge "request_candidate_priority_queue_max_depth" => m.priority_max_queued.load(Ordering::Acquire) as u64, "Maximum observed priority lifecycle backlog depth since process start.";
            Gauge "request_candidate_priority_queue_over_limit_depth" => m.priority_queued_current.load(Ordering::Acquire).saturating_sub(self.priority_capacity) as u64, "Current priority lifecycle backlog above its configured admission limit; expected to remain zero.";
            Counter "request_candidate_queue_enqueued_total" => m.enqueued_total.load(Ordering::Acquire), "Total request candidate records accepted into the async persistence queue.";
            Counter "request_candidate_priority_queue_enqueued_total" => m.priority_enqueued_total.load(Ordering::Acquire), "Total lifecycle request candidate records accepted into the priority persistence queue.";
            Counter "request_candidate_priority_queue_async_overflow_total" => m.priority_async_overflow_total.load(Ordering::Acquire), "Total lifecycle enqueue attempts that encountered bounded queue backpressure.";
            Counter "request_candidate_queue_dropped_total" => m.dropped_total.load(Ordering::Acquire), "Total request candidate records dropped because the async persistence queue was full.";
            Counter "request_candidate_queue_flushed_total" => m.flushed_total.load(Ordering::Acquire), "Total request candidate records flushed by async persistence workers.";
            Counter "request_candidate_priority_queue_flushed_total" => m.priority_flushed_total.load(Ordering::Acquire), "Total lifecycle request candidate records flushed by priority persistence workers.";
            Counter "request_candidate_queue_flush_failed_total" => m.flush_failed_total.load(Ordering::Acquire), "Total request candidate records that failed during async persistence flush.";
            Counter "request_candidate_queue_permanent_dropped_total" => m.permanent_dropped_total.load(Ordering::Acquire), "Total request candidate records dropped after isolation identified a non-retryable persistence error.";
            Counter "request_candidate_queue_flush_batches_total" => m.flush_batches_total.load(Ordering::Acquire), "Total async request candidate persistence flush batches.";
            Counter "request_candidate_queue_flush_sql_ops_total" => m.flush_sql_ops_total.load(Ordering::Acquire), "Total repository batch upsert operations issued by async request candidate persistence workers after compaction.";
            Counter "request_candidate_queue_flush_sql_records_total" => m.flush_sql_records_total.load(Ordering::Acquire), "Total request candidate records submitted to repository batch upsert operations after compaction.";
            Gauge "request_candidate_queue_db_batch_size" => self.config.db_batch_size as u64, "Maximum request candidate records submitted in one async DB batch upsert after compaction.";
            Gauge "request_candidate_queue_db_write_concurrency_limit" => self.config.db_write_concurrency_limit.unwrap_or_default() as u64, "Maximum concurrent request candidate async DB write batches; zero means unlimited.";
            Gauge "request_candidate_queue_db_write_in_flight" => m.db_write_in_flight.load(Ordering::Acquire) as u64, "Current request candidate async DB write batches in flight.";
            Gauge "request_candidate_queue_db_write_max_in_flight" => m.db_write_max_in_flight.load(Ordering::Acquire) as u64, "Maximum observed request candidate async DB write batches in flight.";
            Counter "request_candidate_queue_db_write_wait_total" => m.db_write_wait_total.load(Ordering::Acquire), "Total request candidate async DB write batches that had to wait for the DB write gate.";
            Counter "request_candidate_queue_compacted_total" => m.compacted_total.load(Ordering::Acquire), "Total request candidate records compacted before async persistence because a later queued record covered the same request candidate slot.";
            Counter "request_candidate_queue_sync_fallback_total" => m.sync_fallback_total.load(Ordering::Acquire), "Total request candidate records synchronously persisted after async queue fallback.";
        }
    }

    pub(super) fn spawn_workers(
        self: &Arc<Self>,
        receivers: Vec<mpsc::Receiver<UpsertRequestCandidateRecord>>,
        active_receivers: Vec<mpsc::Receiver<RequestCandidateActiveQueueMessage>>,
        terminal_receivers: Vec<mpsc::Receiver<RequestCandidateTerminalQueueRecord>>,
    ) {
        for (worker_index, ((receiver, active_receiver), terminal_receiver)) in receivers
            .into_iter()
            .zip(active_receivers)
            .zip(terminal_receivers)
            .enumerate()
        {
            let repository = Arc::clone(&self.repository);
            let config = self.config.clone();
            let metrics = Arc::clone(&self.metrics);
            let db_write_gate = self.db_write_gate.clone();
            let normal_admission = Arc::clone(&self.normal_admission);
            let priority_admission = Arc::clone(&self.priority_admission);
            spawn_on_request_candidate_background_runtime(async move {
                run_worker(
                    repository,
                    config,
                    metrics,
                    db_write_gate,
                    worker_index,
                    receiver,
                    active_receiver,
                    terminal_receiver,
                    normal_admission,
                    priority_admission,
                )
                .await;
            });
        }
    }

    pub(super) fn worker_index_for(&self, record: &UpsertRequestCandidateRecord) -> usize {
        let worker_count = self.senders.len();
        if worker_count <= 1 {
            return 0;
        }
        (request_candidate_slot_hash(record) % worker_count as u64) as usize
    }
}
