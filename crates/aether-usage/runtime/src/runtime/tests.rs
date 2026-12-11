//! Behavior tests for the usage runtime, written against its public API with an
//! in-memory store and the in-memory Redis-compatible queue.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aether_common::contracts::{ExecutionPlan, ExecutionTelemetry, RequestBody};
use aether_db::repository::settlement::{StoredUsageSettlement, UsageSettlementInput};
use aether_db::repository::usage::{
    StoredRequestUsageAudit, UpsertUsageRecord, UsageBodyCaptureState,
};
use aether_db::DataLayerError;
use aether_runtime_state::{
    MemoryRuntimeStateConfig, RuntimeQueueEntry, RuntimeQueueReclaimConfig, RuntimeQueueStats,
    RuntimeQueueStore, RuntimeState,
};
use async_trait::async_trait;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::time::{sleep, timeout};

use super::*;
use crate::{
    build_lifecycle_usage_seed, build_terminal_usage_context_seed, UsageEventData, UsageEventType,
};

// ---- fixtures ----------------------------------------------------------------------------------

fn memory_queue() -> Arc<dyn RuntimeQueueStore> {
    Arc::new(RuntimeState::memory(MemoryRuntimeStateConfig::default()))
}

fn direct_config() -> UsageRuntimeConfig {
    UsageRuntimeConfig {
        enabled: true,
        enqueue_retry_initial_backoff_ms: 1,
        enqueue_retry_max_backoff_ms: 5,
        ..UsageRuntimeConfig::default()
    }
}

fn queue_config(name: &str) -> UsageRuntimeConfig {
    UsageRuntimeConfig {
        queue_terminal_events: true,
        queue_lifecycle_events: true,
        stream_key: format!("usage:events:test:{name}"),
        consumer_group: format!("usage_consumers_test_{}", name.replace('-', "_")),
        dlq_stream_key: format!("usage:events:test:{name}:dlq"),
        consumer_block_ms: 1,
        worker_count: 2,
        enqueue_retry_buffer_capacity: 256,
        ..direct_config()
    }
}

fn plan(request_id: &str) -> ExecutionPlan {
    ExecutionPlan {
        request_id: request_id.to_string(),
        candidate_id: Some(format!("candidate-{request_id}")),
        provider_name: Some("openai".to_string()),
        provider_id: "provider-test".to_string(),
        endpoint_id: "endpoint-test".to_string(),
        key_id: "key-test".to_string(),
        method: "POST".to_string(),
        url: "https://example.com/v1/responses".to_string(),
        headers: BTreeMap::new(),
        content_type: Some("application/json".to_string()),
        content_encoding: None,
        body: RequestBody::from_json(json!({"model": "gpt-5"})),
        stream: false,
        client_api_format: "openai:responses".to_string(),
        provider_api_format: "openai:responses".to_string(),
        model_name: Some("gpt-5".to_string()),
        transport_profile: None,
        timeouts: None,
    }
}

fn seed(request_id: &str) -> LifecycleUsageSeed {
    build_lifecycle_usage_seed(&plan(request_id), None)
}

fn first_byte() -> ExecutionTelemetry {
    ExecutionTelemetry {
        ttfb_ms: Some(5),
        elapsed_ms: None,
        upstream_bytes: None,
    }
}

fn sync_terminal(request_id: &str) -> (TerminalUsageContextSeed, SyncTerminalUsagePayloadSeed) {
    (
        build_terminal_usage_context_seed(&plan(request_id), None),
        SyncTerminalUsagePayloadSeed {
            report_kind: "sync_completed".to_string(),
            status_code: 200,
            response_time_ms: Some(12),
            first_byte_time_ms: None,
            provider_response_headers: None,
            client_response_headers: None,
            provider_response_full: Some(json!({"id": request_id})),
            provider_response_body_state: None,
            client_response: Some(json!({"id": request_id})),
            client_response_body_state: None,
            standardized_usage: None,
            capture_metadata: None,
        },
    )
}

fn terminal(request_id: &str) -> UsageEvent {
    UsageEvent::new(
        UsageEventType::Completed,
        request_id,
        UsageEventData {
            provider_name: "openai".to_string(),
            model: "test".to_string(),
            status_code: Some(200),
            input_tokens: Some(3),
            output_tokens: Some(7),
            total_tokens: Some(10),
            ..UsageEventData::default()
        },
    )
}

/// Configurable in-memory usage store. `writes` records every persisted row as
/// `(request_id, status)` in persistence order.
#[derive(Clone)]
struct TestStore(Arc<StoreState>);

struct StoreState {
    writer: bool,
    fast_path: bool,
    batching: bool,
    queue: Option<Arc<dyn RuntimeQueueStore>>,
    writes: Mutex<Vec<(String, String)>>,
    failing_requests: Mutex<HashSet<String>>,
    write_failures: AtomicUsize,
    enrichment_failures: AtomicUsize,
    enrichment_calls: AtomicUsize,
    write_gate: Option<Arc<Semaphore>>,
    policy_failures: AtomicUsize,
    policy_reads: AtomicUsize,
    db_pressure: AtomicBool,
    /// When set, upserts return the stored row so terminal writes are settled.
    settling: bool,
    settlements: Mutex<Vec<UsageSettlementInput>>,
}

impl TestStore {
    fn new() -> Self {
        Self(Arc::new(StoreState {
            writer: true,
            fast_path: true,
            batching: true,
            queue: None,
            writes: Mutex::new(Vec::new()),
            failing_requests: Mutex::new(HashSet::new()),
            write_failures: AtomicUsize::new(0),
            enrichment_failures: AtomicUsize::new(0),
            enrichment_calls: AtomicUsize::new(0),
            write_gate: None,
            policy_failures: AtomicUsize::new(0),
            policy_reads: AtomicUsize::new(0),
            db_pressure: AtomicBool::new(false),
            settling: false,
            settlements: Mutex::new(Vec::new()),
        }))
    }

    fn configure(self, apply: impl FnOnce(&mut StoreState)) -> Self {
        let mut state = Arc::try_unwrap(self.0).ok().expect("unshared store");
        apply(&mut state);
        Self(Arc::new(state))
    }

    fn with_queue(self, queue: Arc<dyn RuntimeQueueStore>) -> Self {
        self.configure(|state| state.queue = Some(queue))
    }

    fn statuses(&self, request_id: &str) -> Vec<String> {
        self.0
            .writes
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| id == request_id)
            .map(|(_, status)| status.clone())
            .collect()
    }

    fn write_count(&self) -> usize {
        self.0.writes.lock().unwrap().len()
    }

    fn settled(&self) -> Vec<UsageSettlementInput> {
        self.0.settlements.lock().unwrap().clone()
    }

    async fn persist(&self, record: UpsertUsageRecord) -> Result<(), DataLayerError> {
        let _permit = match &self.0.write_gate {
            Some(gate) => Some(gate.acquire().await.expect("gate")),
            None => None,
        };
        let failing = self
            .0
            .failing_requests
            .lock()
            .unwrap()
            .contains(&record.request_id);
        let injected = self
            .0
            .write_failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok();
        if failing || injected {
            return Err(DataLayerError::TimedOut("injected write failure".into()));
        }
        self.0
            .writes
            .lock()
            .unwrap()
            .push((record.request_id, record.status));
        Ok(())
    }
}

#[async_trait]
impl UsageRecordWriter for TestStore {
    fn supports_first_byte_usage_batch(&self) -> bool {
        self.0.batching
    }
    fn first_byte_usage_writer_identity(&self) -> Option<usize> {
        Some(Arc::as_ptr(&self.0) as usize)
    }
    fn supports_pending_usage_batch(&self) -> bool {
        self.0.batching
    }
    fn pending_usage_writer_identity(&self) -> Option<usize> {
        Some(Arc::as_ptr(&self.0) as usize)
    }

    async fn upsert_usage_record(
        &self,
        record: UpsertUsageRecord,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        let stored = self.0.settling.then(|| {
            let mut stored = crate::settlement::tests::sample_usage();
            stored.request_id = record.request_id.clone();
            stored.user_id = record.user_id.clone();
            stored.api_key_id = record.api_key_id.clone();
            stored.status = record.status.clone();
            stored.billing_status = record.billing_status.clone();
            stored.total_cost_usd = record.total_cost_usd.unwrap_or_default();
            stored.actual_total_cost_usd = record.actual_total_cost_usd.unwrap_or_default();
            stored.request_metadata = record.request_metadata.clone();
            stored.finalized_at_unix_secs = record.finalized_at_unix_secs;
            stored
        });
        self.persist(record).await.map(|()| stored)
    }

    async fn upsert_first_byte_usage_records(
        &self,
        records: Vec<UpsertUsageRecord>,
    ) -> Result<(), DataLayerError> {
        for mut record in records {
            record.status = "streaming".to_string();
            self.persist(record).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl UsageSettlementWriter for TestStore {
    fn has_usage_settlement_writer(&self) -> bool {
        self.0.settling
    }
    async fn settle_usage(
        &self,
        input: UsageSettlementInput,
    ) -> Result<Option<StoredUsageSettlement>, DataLayerError> {
        assert!(
            self.statuses(&input.request_id)
                .iter()
                .any(|status| status == &input.status),
            "usage must be durable before the wallet is settled"
        );
        tokio::task::yield_now().await;
        self.0.settlements.lock().unwrap().push(input);
        Ok(None)
    }
}

#[async_trait]
impl UsageBillingEventEnricher for TestStore {
    async fn enrich_usage_event(&self, event: &mut UsageEvent) -> Result<(), DataLayerError> {
        self.0.enrichment_calls.fetch_add(1, Ordering::AcqRel);
        if self
            .0
            .enrichment_failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(DataLayerError::TimedOut("pricing unavailable".into()));
        }
        event.data.total_cost_usd = Some(0.25);
        Ok(())
    }
}

#[async_trait]
impl UsageRuntimeAccess for TestStore {
    fn has_usage_writer(&self) -> bool {
        self.0.writer
    }
    fn has_usage_worker_queue(&self) -> bool {
        self.0.queue.is_some()
    }
    fn usage_worker_queue(&self) -> Option<Arc<dyn RuntimeQueueStore>> {
        self.0.queue.clone()
    }
    fn supports_first_byte_usage_fast_path(&self) -> bool {
        self.0.fast_path
    }
    fn usage_worker_should_defer_for_database_pressure(&self) -> bool {
        self.0.db_pressure.load(Ordering::Acquire)
    }
    async fn body_capture_policy(&self) -> Result<UsageBodyCapturePolicy, DataLayerError> {
        self.0.policy_reads.fetch_add(1, Ordering::AcqRel);
        if self
            .0
            .policy_failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(DataLayerError::TimedOut("policy unavailable".into()));
        }
        Ok(UsageBodyCapturePolicy {
            record_level: UsageRequestRecordLevel::Full,
            ..UsageBodyCapturePolicy::default()
        })
    }
}

/// Wraps a queue, failing the next `failures` appends.
struct FlakyQueue {
    inner: Arc<dyn RuntimeQueueStore>,
    failures: AtomicUsize,
    attempts: AtomicUsize,
}

impl FlakyQueue {
    fn new(inner: Arc<dyn RuntimeQueueStore>, failures: usize) -> Arc<Self> {
        Arc::new(Self {
            inner,
            failures: AtomicUsize::new(failures),
            attempts: AtomicUsize::new(0),
        })
    }
}

#[async_trait]
impl RuntimeQueueStore for FlakyQueue {
    async fn ensure_consumer_group(
        &self,
        stream: &str,
        group: &str,
        start_id: &str,
    ) -> Result<(), DataLayerError> {
        self.inner
            .ensure_consumer_group(stream, group, start_id)
            .await
    }

    async fn append_fields_with_maxlen(
        &self,
        stream: &str,
        fields: &BTreeMap<String, String>,
        maxlen: Option<usize>,
    ) -> Result<String, DataLayerError> {
        self.attempts.fetch_add(1, Ordering::AcqRel);
        if self
            .failures
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(DataLayerError::Redis("forced append failure".into()));
        }
        self.inner
            .append_fields_with_maxlen(stream, fields, maxlen)
            .await
    }

    async fn read_group(
        &self,
        stream: &str,
        group: &str,
        consumer: &str,
        count: usize,
        block_ms: Option<u64>,
    ) -> Result<Vec<RuntimeQueueEntry>, DataLayerError> {
        self.inner
            .read_group(stream, group, consumer, count, block_ms)
            .await
    }

    async fn claim_stale(
        &self,
        stream: &str,
        group: &str,
        consumer: &str,
        start_id: &str,
        config: RuntimeQueueReclaimConfig,
    ) -> Result<Vec<RuntimeQueueEntry>, DataLayerError> {
        self.inner
            .claim_stale(stream, group, consumer, start_id, config)
            .await
    }

    async fn ack(
        &self,
        stream: &str,
        group: &str,
        ids: &[String],
    ) -> Result<usize, DataLayerError> {
        self.inner.ack(stream, group, ids).await
    }

    async fn delete(&self, stream: &str, ids: &[String]) -> Result<usize, DataLayerError> {
        self.inner.delete(stream, ids).await
    }

    async fn stats(
        &self,
        stream: &str,
        group: Option<&str>,
    ) -> Result<RuntimeQueueStats, DataLayerError> {
        self.inner.stats(stream, group).await
    }
}

async fn stream_len(queue: &Arc<dyn RuntimeQueueStore>, config: &UsageRuntimeConfig) -> u64 {
    queue
        .stats(&config.stream_key, None)
        .await
        .unwrap()
        .stream_length
}

/// Polls until `condition` holds (5 s limit).
async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    timeout(Duration::from_secs(5), async {
        while !condition() {
            sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

async fn idle(runtime: &UsageRuntime) {
    let inner = Arc::clone(&runtime.inner);
    eventually("runtime to become idle", move || {
        inner.local_work_pending() == 0
    })
    .await;
}

// ---- ordering ----------------------------------------------------------------------------------

#[tokio::test]
async fn phases_of_one_request_persist_in_order() {
    for (fast_path, batching) in [(true, true), (true, false), (false, false)] {
        let runtime = UsageRuntime::new(direct_config()).unwrap();
        let store = TestStore::new().configure(|state| {
            state.fast_path = fast_path;
            state.batching = batching;
        });
        runtime.record_pending(&store, seed("req"));
        runtime.record_stream_started(&store, &seed("req"), 200, Some(&first_byte()));
        let (context, payload) = sync_terminal("req");
        runtime.record_sync_terminal(&store, context, payload).await;
        idle(&runtime).await;
        assert_eq!(
            store.statuses("req"),
            ["pending", "streaming", "completed"],
            "fast_path={fast_path} batching={batching}"
        );
    }
}

#[tokio::test]
async fn a_slow_request_does_not_block_other_requests() {
    let gate = Arc::new(Semaphore::new(0));
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let blocked = TestStore::new().configure(|state| state.write_gate = Some(Arc::clone(&gate)));
    let free = TestStore::new();
    runtime.record_pending(&blocked, seed("slow"));
    runtime
        .record_terminal_event_direct(&free, terminal("fast"))
        .await;
    assert_eq!(free.statuses("fast"), ["completed"]);
    assert!(blocked.statuses("slow").is_empty());
    gate.add_permits(16);
    idle(&runtime).await;
    assert_eq!(blocked.statuses("slow"), ["pending"]);
}

#[tokio::test]
async fn the_direct_terminal_api_waits_for_earlier_phases() {
    let gate = Arc::new(Semaphore::new(0));
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new().configure(|state| state.write_gate = Some(Arc::clone(&gate)));
    runtime.record_pending(&store, seed("ordered"));
    let terminal_task = {
        let (runtime, store) = (runtime.clone(), store.clone());
        tokio::spawn(async move {
            runtime
                .record_terminal_event_direct(&store, terminal("ordered"))
                .await
        })
    };
    sleep(Duration::from_millis(30)).await;
    assert!(
        !terminal_task.is_finished(),
        "terminal must wait for pending"
    );
    gate.add_permits(16);
    terminal_task.await.unwrap();
    assert_eq!(store.statuses("ordered"), ["pending", "completed"]);
}

#[tokio::test]
async fn a_failing_intermediate_degrades_and_the_terminal_still_lands() {
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new();
    store
        .0
        .failing_requests
        .lock()
        .unwrap()
        .insert("poison".into());
    runtime.record_pending(&store, seed("poison"));
    runtime.record_stream_started(&store, &seed("poison"), 200, Some(&first_byte()));
    idle(&runtime).await;
    store.0.failing_requests.lock().unwrap().clear();
    runtime
        .record_terminal_event_direct(&store, terminal("poison"))
        .await;
    assert_eq!(store.statuses("poison"), ["completed"]);
    idle(&runtime).await;
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(snapshot.pending_persistence_overflow_total, 1);
    assert_eq!(snapshot.first_byte_persistence_direct_failed_total, 1);
    assert_eq!(snapshot.lifecycle_submission_pending, 0);
}

#[tokio::test]
async fn concurrent_pending_rows_share_a_batch() {
    let gate = Arc::new(Semaphore::new(0));
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new().configure(|state| state.write_gate = Some(Arc::clone(&gate)));
    for index in 0..64 {
        runtime.record_pending(&store, seed(&format!("batch-{index}")));
    }
    sleep(Duration::from_millis(20)).await;
    gate.add_permits(1_000);
    idle(&runtime).await;
    assert_eq!(store.write_count(), 64);
    let snapshot = runtime.metrics_snapshot();
    assert!(
        snapshot.pending_persistence_max_batch_size > 1,
        "expected batching, got max batch {}",
        snapshot.pending_persistence_max_batch_size
    );
}

// ---- terminal persistence ----------------------------------------------------------------------

#[tokio::test]
async fn failed_enrichment_writes_nothing_until_a_retry_succeeds() {
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new();
    store.0.enrichment_failures.store(1, Ordering::Release);
    runtime
        .record_terminal_event_direct(&store, terminal("priced"))
        .await;
    assert!(store.statuses("priced").is_empty());
    runtime
        .record_terminal_event_direct(&store, terminal("priced"))
        .await;
    assert_eq!(store.statuses("priced"), ["completed"]);
    idle(&runtime).await;
}

#[tokio::test]
async fn queued_terminals_are_appended_without_local_enrichment_or_writes() {
    let queue = memory_queue();
    let config = queue_config("queued-terminal");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    runtime
        .submit_terminal_event(&store, terminal("queued"))
        .await;
    runtime
        .record_terminal_event(&store, terminal("queued-2"))
        .await;
    idle(&runtime).await;
    assert_eq!(stream_len(&queue, &config).await, 2);
    assert_eq!(store.write_count(), 0);
    assert_eq!(store.0.enrichment_calls.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn the_direct_api_never_touches_the_queue() {
    let queue = memory_queue();
    let config = queue_config("direct-api");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    runtime
        .record_terminal_event_direct(&store, terminal("direct"))
        .await;
    assert_eq!(store.statuses("direct"), ["completed"]);
    assert_eq!(stream_len(&queue, &config).await, 0);
}

#[tokio::test]
async fn an_append_failure_prefers_a_bounded_direct_write() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 1);
    let config = queue_config("append-failure-direct");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(flaky.clone());
    runtime
        .submit_terminal_event(&store, terminal("fallback"))
        .await;
    idle(&runtime).await;
    assert_eq!(store.statuses("fallback"), ["completed"]);
    assert_eq!(store.0.enrichment_calls.load(Ordering::Acquire), 1);
    assert_eq!(stream_len(&queue, &config).await, 0);
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(snapshot.terminal_direct_fallback_succeeded_total, 1);
    assert_eq!(snapshot.terminal_enqueue_failed_total, 1);
    assert_eq!(snapshot.terminal_enqueue_deferred_direct_write_total, 1);
}

#[tokio::test]
async fn without_a_writer_failed_appends_are_retried_until_queued() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 3);
    let config = queue_config("append-failure-retry");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new()
        .configure(|state| state.writer = false)
        .with_queue(flaky.clone());
    for index in 0..4 {
        runtime
            .submit_terminal_event(&store, terminal(&format!("retry-{index}")))
            .await;
    }
    idle(&runtime).await;
    assert_eq!(stream_len(&queue, &config).await, 4);
    let snapshot = runtime.metrics_snapshot();
    assert!(snapshot.enqueue_retry_recovered_total >= 1);
    assert_eq!(snapshot.enqueue_retry_pending, 0);
    assert_eq!(store.write_count(), 0);
}

#[tokio::test]
async fn database_pressure_skips_the_direct_fallback_in_favour_of_retry() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 1);
    let config = queue_config("pressure-retry");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(flaky.clone());
    store.0.db_pressure.store(true, Ordering::Release);
    runtime
        .submit_terminal_event(&store, terminal("pressured"))
        .await;
    idle(&runtime).await;
    assert_eq!(store.write_count(), 0);
    assert_eq!(stream_len(&queue, &config).await, 1);
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(snapshot.terminal_direct_fallback_rejected_total, 1);
    assert_eq!(snapshot.terminal_enqueue_deferred_retry_total, 1);
}

#[tokio::test]
async fn lifecycle_events_without_a_writer_go_to_the_queue() {
    let queue = memory_queue();
    let config = queue_config("lifecycle-queue");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new()
        .configure(|state| state.writer = false)
        .with_queue(Arc::clone(&queue));
    runtime.record_pending(&store, seed("queued-lifecycle"));
    runtime.record_stream_started(&store, &seed("queued-lifecycle"), 200, Some(&first_byte()));
    idle(&runtime).await;
    assert_eq!(stream_len(&queue, &config).await, 2);
}

#[tokio::test]
async fn pending_with_a_writer_is_written_directly_even_when_lifecycle_queueing_is_on() {
    let queue = memory_queue();
    let config = queue_config("pending-direct");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    runtime.record_pending(&store, seed("pending-direct"));
    idle(&runtime).await;
    assert_eq!(store.statuses("pending-direct"), ["pending"]);
    assert_eq!(stream_len(&queue, &config).await, 0);
}

// ---- backpressure ------------------------------------------------------------------------------

#[tokio::test]
async fn saturation_drops_intermediates_but_never_terminals() {
    let gate = Arc::new(Semaphore::new(0));
    let config = UsageRuntimeConfig {
        enqueue_retry_buffer_capacity: 4,
        ..direct_config()
    };
    let runtime = UsageRuntime::new(config).unwrap();
    let store = TestStore::new().configure(|state| state.write_gate = Some(Arc::clone(&gate)));
    for index in 0..16 {
        runtime.record_pending(&store, seed(&format!("burst-{index}")));
    }
    assert_eq!(runtime.metrics_snapshot().lifecycle_submission_pending, 4);
    assert_eq!(
        runtime
            .metrics_snapshot()
            .lifecycle_submission_overflow_total,
        12
    );
    let terminals = {
        let (runtime, store) = (runtime.clone(), store.clone());
        tokio::spawn(async move {
            for index in 0..16 {
                runtime
                    .submit_terminal_event(&store, terminal(&format!("burst-{index}")))
                    .await;
            }
        })
    };
    gate.add_permits(10_000);
    terminals.await.unwrap();
    idle(&runtime).await;
    for index in 0..16 {
        assert!(
            store
                .statuses(&format!("burst-{index}"))
                .ends_with(&["completed".to_string()]),
            "burst-{index}"
        );
    }
}

// ---- body capture policy -----------------------------------------------------------------------

#[tokio::test]
async fn a_policy_read_failure_is_cached_briefly_as_basic_capture() {
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new();
    store.0.policy_failures.store(1, Ordering::Release);
    assert!(runtime.body_capture_policy_for(&store).await.is_err());
    let cached = runtime.body_capture_policy_for(&store).await.unwrap();
    assert_eq!(cached, UsageBodyCapturePolicy::default());
    assert_eq!(store.0.policy_reads.load(Ordering::Acquire), 1);
    sleep(BODY_POLICY_ERROR_TTL + Duration::from_millis(50)).await;
    let loaded = runtime.body_capture_policy_for(&store).await.unwrap();
    assert_eq!(loaded.record_level, UsageRequestRecordLevel::Full);
    assert_eq!(
        runtime.body_capture_policy_for(&store).await.unwrap(),
        loaded
    );
    assert_eq!(store.0.policy_reads.load(Ordering::Acquire), 2);
}

// ---- shutdown ----------------------------------------------------------------------------------

#[tokio::test]
async fn shutdown_waits_for_producers_then_rejects_new_work() {
    let queue = memory_queue();
    let config = queue_config("shutdown-producer");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    let producer = runtime.track_producer();
    let shutdown = {
        let runtime = runtime.clone();
        tokio::spawn(async move { runtime.shutdown(Duration::from_secs(3)).await })
    };
    sleep(Duration::from_millis(30)).await;
    assert!(!shutdown.is_finished());
    runtime
        .submit_terminal_event(&store, terminal("last"))
        .await;
    drop(producer);
    shutdown.await.unwrap().unwrap();
    assert_eq!(stream_len(&queue, &config).await, 1);
    runtime
        .submit_terminal_event(&store, terminal("closed"))
        .await;
    runtime
        .record_terminal_event(&store, terminal("closed-2"))
        .await;
    runtime.record_pending(&store, seed("closed-3"));
    assert_eq!(stream_len(&queue, &config).await, 1);
    assert_eq!(store.write_count(), 0);
}

#[tokio::test]
async fn shutdown_persists_every_accepted_handoff_in_order() {
    let runtime = UsageRuntime::new(direct_config()).unwrap();
    let store = TestStore::new();
    let mut producers = tokio::task::JoinSet::new();
    for index in 0..64 {
        let (runtime, store, guard) = (runtime.clone(), store.clone(), runtime.track_producer());
        producers.spawn(async move {
            let _guard = guard;
            let id = format!("drain-{index}");
            runtime.record_pending(&store, seed(&id));
            runtime.record_stream_started(&store, &seed(&id), 200, Some(&first_byte()));
            runtime.submit_terminal_event(&store, terminal(&id)).await;
        });
    }
    runtime.shutdown(Duration::from_secs(5)).await.unwrap();
    while producers.join_next().await.is_some() {}
    for index in 0..64 {
        assert_eq!(
            store.statuses(&format!("drain-{index}")),
            ["pending", "streaming", "completed"]
        );
    }
    assert_eq!(runtime.inner.local_work_pending(), 0);
}

#[tokio::test]
async fn shutdown_drains_the_retry_buffer_and_can_be_retried_after_a_timeout() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), usize::MAX);
    let config = UsageRuntimeConfig {
        enqueue_retry_initial_backoff_ms: 60_000,
        enqueue_retry_max_backoff_ms: 60_000,
        ..queue_config("shutdown-retry")
    };
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new()
        .configure(|state| state.writer = false)
        .with_queue(flaky.clone());
    runtime
        .submit_terminal_event(&store, terminal("buffered"))
        .await;
    let inner = Arc::clone(&runtime.inner);
    eventually("retry to be buffered", move || {
        inner.sink.retry_pending() == 1
    })
    .await;
    let first = runtime.shutdown(Duration::from_millis(250)).await;
    assert!(matches!(first, Err(DataLayerError::TimedOut(_))));
    assert_eq!(
        runtime.inner.sink.retry_pending(),
        1,
        "retry work survives a timeout"
    );
    flaky.failures.store(0, Ordering::Release);
    runtime.shutdown(Duration::from_secs(3)).await.unwrap();
    assert_eq!(stream_len(&queue, &config).await, 1);
}

#[tokio::test]
async fn shutdown_stops_the_worker_pool_after_consuming_a_local_queue() {
    let queue = memory_queue();
    let config = queue_config("shutdown-local-queue");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    let pool = runtime
        .spawn_worker_supervisor(Arc::new(store.clone()))
        .expect("worker pool");
    for index in 0..32 {
        runtime
            .submit_terminal_event(&store, terminal(&format!("local-{index}")))
            .await;
    }
    runtime
        .shutdown_with_local_queue(Duration::from_secs(5), Some(Arc::clone(&queue)))
        .await
        .unwrap();
    timeout(Duration::from_secs(1), pool)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(store.write_count(), 32);
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(snapshot.worker_active_count, 0);
    assert!(snapshot.worker_acked_entries_total >= 32);
}

#[tokio::test]
async fn shutdown_rejects_an_unconsumed_local_queue() {
    let queue = memory_queue();
    let config = queue_config("shutdown-unconsumed");
    let runtime = UsageRuntime::new(config).unwrap();
    let store = TestStore::new().with_queue(Arc::clone(&queue));
    runtime
        .submit_terminal_event(&store, terminal("unconsumed"))
        .await;
    let result = runtime
        .shutdown_with_local_queue(Duration::from_millis(100), Some(Arc::clone(&queue)))
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_disabled_runtime_accepts_nothing_and_shuts_down_immediately() {
    let runtime = UsageRuntime::disabled();
    let store = TestStore::new();
    runtime.record_pending(&store, seed("ignored"));
    runtime
        .record_terminal_event_direct(&store, terminal("ignored"))
        .await;
    assert_eq!(store.write_count(), 0);
    runtime.shutdown(Duration::from_secs(1)).await.unwrap();
}

// ---- queue payload limits ----------------------------------------------------------------------

const PAYLOAD_LIMIT: usize = 4 * 1024;

fn payload_event(request_id: &str, oversized: bool) -> UsageEvent {
    UsageEvent {
        event_type: UsageEventType::Completed,
        request_id: request_id.to_string(),
        timestamp_ms: 123_000,
        data: UsageEventData {
            user_id: Some("user-payload".to_string()),
            api_key_id: Some("key-payload".to_string()),
            provider_name: "openai".to_string(),
            provider_id: Some("provider-payload".to_string()),
            provider_api_key_id: Some("provider-key-payload".to_string()),
            // Model identity is a core field, so omitting diagnostic bodies cannot make this fit.
            model: if oversized {
                "m".repeat(PAYLOAD_LIMIT * 2)
            } else {
                "gpt-5".to_string()
            },
            target_model: Some("gpt-5".to_string()),
            api_format: Some("openai:responses".to_string()),
            endpoint_api_format: Some("openai:responses".to_string()),
            input_tokens: Some(100),
            output_tokens: Some(25),
            total_tokens: Some(125),
            cache_creation_input_tokens: Some(30),
            cache_creation_ephemeral_5m_input_tokens: Some(0),
            cache_creation_ephemeral_1h_input_tokens: Some(30),
            cache_read_input_tokens: Some(0),
            total_cost_usd: Some(0.5),
            actual_total_cost_usd: Some(0.25),
            status_code: Some(200),
            error_message: Some("preserve error presence and text".to_string()),
            first_byte_time_ms: Some(12),
            response_time_ms: Some(34),
            request_headers: Some(json!({"x-request": "original"})),
            provider_request_headers: Some(json!({"x-provider-request": "original"})),
            response_headers: Some(json!({"x-provider-response": "original"})),
            client_response_headers: Some(json!({"x-client-response": "original"})),
            request_body: Some(json!({"reasoning": {"effort": "high"}, "input": "original"})),
            request_body_state: Some(UsageBodyCaptureState::Inline),
            provider_request_body: Some(json!({
                "model": "gpt-5", "service_tier": "priority",
                "prompt_cache_retention": "24h", "input": "original provider input"
            })),
            provider_request_body_state: Some(UsageBodyCaptureState::Inline),
            response_body: Some(json!({"service_tier": "default", "output": "original output"})),
            response_body_state: Some(UsageBodyCaptureState::Inline),
            client_response_body: Some(json!({"output": "original client output"})),
            client_response_body_state: Some(UsageBodyCaptureState::Inline),
            request_metadata: Some(json!({
                "api_key_is_standalone": true,
                "plan_usage_reservation_token": "550e8400-e29b-41d4-a716-446655440000",
                "usage_available": true,
                "usage_pricing_available": true,
                "provider_cache_ttl_minutes": 1440,
                "provider_service_tier": "priority",
                "provider_actual_service_tier": "default",
                "dimensions": {
                    "image_count": 2, "image_size": "1024x1024", "image_quality": "high",
                    "image_output_format": "png", "reasoning_tokens": 0
                }
            })),
            ..UsageEventData::default()
        },
    }
}

fn payload_config(name: &str) -> UsageRuntimeConfig {
    UsageRuntimeConfig {
        queue_payload_max_bytes: PAYLOAD_LIMIT,
        enqueue_retry_buffer_capacity: 8,
        enqueue_retry_workers: 1,
        ..queue_config(name)
    }
}

#[tokio::test]
async fn an_oversized_terminal_is_written_directly_in_full_without_tripping_the_circuit() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 0);
    let config = payload_config("payload-terminal");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new().with_queue(flaky.clone());
    let event = payload_event("payload-terminal", true);
    assert!(runtime.inner.persist_terminal(&store, event).await);
    assert_eq!(store.statuses("payload-terminal"), ["completed"]);
    assert_eq!(
        flaky.attempts.load(Ordering::Acquire),
        0,
        "oversize is never appended"
    );
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(snapshot.terminal_direct_fallback_succeeded_total, 1);
    assert_eq!(
        snapshot.terminal_enqueue_failed_total, 0,
        "circuit stays closed"
    );
    assert_eq!(snapshot.enqueue_retry_scheduled_total, 0);
    assert!(
        runtime
            .inner
            .persist_terminal(&store, payload_event("payload-next", false))
            .await
    );
    assert_eq!(
        stream_len(&queue, &config).await,
        1,
        "the next event is queued normally"
    );
}

#[tokio::test]
async fn an_oversized_lifecycle_event_is_dropped_without_blocking_the_next_one() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 0);
    let config = payload_config("payload-lifecycle");
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new()
        .configure(|state| state.writer = false)
        .with_queue(flaky.clone());
    let mut oversized = payload_event("payload-lifecycle-big", true);
    oversized.event_type = UsageEventType::Streaming;
    assert!(!runtime.inner.enqueue_lifecycle(&store, oversized).await);
    let snapshot = runtime.metrics_snapshot();
    assert_eq!(
        snapshot.lifecycle_enqueue_failed_total, 0,
        "circuit stays closed"
    );
    assert_eq!(snapshot.enqueue_retry_scheduled_total, 0);
    let mut small = payload_event("payload-lifecycle-small", false);
    small.event_type = UsageEventType::Streaming;
    assert!(runtime.inner.enqueue_lifecycle(&store, small).await);
    assert_eq!(stream_len(&queue, &config).await, 1);
}

// ---- settlement: persist first, settle exactly once, only billable states ------------------------

fn settling_store() -> TestStore {
    TestStore::new().configure(|state| state.settling = true)
}

fn billable(request_id: &str, event_type: UsageEventType, user_id: &str) -> UsageEvent {
    let mut event = terminal(request_id);
    event.event_type = event_type;
    event.data.user_id = Some(user_id.to_string());
    event.data.api_key_id = Some("key-1".to_string());
    event.data.actual_total_cost_usd = Some(0.75);
    event.timestamp_ms = 200_999;
    event
}

/// Writes a terminal event through the queue worker path or the direct runtime path.
async fn write_terminal(store: &TestStore, event: UsageEvent, direct: bool) -> bool {
    if direct {
        let runtime = UsageRuntime::new(direct_config()).unwrap();
        runtime.record_terminal_event_direct(store, event).await;
        true
    } else {
        crate::worker::write_event_record(store, &event)
            .await
            .is_ok()
    }
}

#[tokio::test]
async fn terminal_usage_is_persisted_before_the_wallet_is_settled_exactly_once() {
    for direct in [false, true] {
        let store = settling_store();
        assert!(
            write_terminal(
                &store,
                billable("bill-1", UsageEventType::Completed, "u1"),
                direct
            )
            .await
        );
        assert_eq!(store.statuses("bill-1"), ["completed"], "direct={direct}");
        let settled = store.settled();
        assert_eq!(settled.len(), 1, "direct={direct}");
        assert_eq!(settled[0].request_id, "bill-1");
        assert_eq!(settled[0].user_id.as_deref(), Some("u1"));
        assert_eq!(settled[0].actual_total_cost_usd, 0.75);
        assert_eq!(settled[0].finalized_at_unix_secs, Some(200));
    }
}

#[tokio::test]
async fn a_failed_upsert_never_settles_and_its_retry_settles_once() {
    let store = settling_store().configure(|state| state.write_failures = AtomicUsize::new(1));
    let event = billable("bill-retry", UsageEventType::Completed, "u1");
    assert!(!write_terminal(&store, event.clone(), false).await);
    assert!(
        store.settled().is_empty(),
        "nothing durable, nothing charged"
    );
    assert!(write_terminal(&store, event, false).await);
    assert_eq!(store.settled().len(), 1);

    // The caller-awaited direct API makes a single attempt; a failed write charges nothing.
    let store = settling_store().configure(|state| state.write_failures = AtomicUsize::new(1));
    write_terminal(
        &store,
        billable("bill-direct", UsageEventType::Completed, "u1"),
        true,
    )
    .await;
    assert!(store.statuses("bill-direct").is_empty());
    assert!(store.settled().is_empty());
}

#[tokio::test]
async fn only_billable_terminal_states_are_settled() {
    let cases = [
        ("ok", UsageEventType::Completed),
        ("failed", UsageEventType::Failed),
        ("cancelled", UsageEventType::Cancelled),
    ];
    // Settlement follows the stored billing status, which the record builder derives.
    let billing: Vec<_> = cases
        .iter()
        .map(|(id, event_type)| {
            let record =
                crate::build_upsert_usage_record_from_event(&billable(id, *event_type, "u1"))
                    .unwrap();
            (*id, record.status, record.billing_status)
        })
        .collect();
    assert!(billing.contains(&("ok", "completed".into(), "pending".into())));
    let expected: Vec<_> = billing
        .iter()
        .filter(|(_, status, billing)| billing == "pending" && status != "cancelled")
        .map(|(id, _, _)| id.to_string())
        .collect();
    for direct in [false, true] {
        let store = settling_store();
        for (id, event_type) in cases {
            write_terminal(&store, billable(id, event_type, "u1"), direct).await;
        }
        let mut settled: Vec<_> = store
            .settled()
            .into_iter()
            .map(|input| input.request_id)
            .collect();
        settled.sort();
        assert_eq!(settled, expected, "direct={direct}");
    }
}

#[tokio::test]
async fn concurrent_writes_for_one_user_settle_every_request_once() {
    let store = settling_store();
    let writes = (0..16).map(|index| {
        let store = store.clone();
        async move {
            let event = billable(
                &format!("bill-{index}"),
                UsageEventType::Completed,
                "shared-user",
            );
            write_terminal(&store, event, index % 2 == 0).await
        }
    });
    assert!(futures_util::future::join_all(writes)
        .await
        .into_iter()
        .all(|ok| ok));
    let mut settled: Vec<_> = store
        .settled()
        .into_iter()
        .map(|input| input.request_id)
        .collect();
    settled.sort();
    settled.dedup();
    assert_eq!(settled.len(), 16);
    assert_eq!(store.settled().len(), 16);
}

#[tokio::test]
async fn a_retry_backlog_drains_back_to_back_once_the_queue_recovers() {
    let queue = memory_queue();
    let flaky = FlakyQueue::new(Arc::clone(&queue), 1);
    let config = UsageRuntimeConfig {
        enqueue_retry_workers: 1,
        enqueue_retry_initial_backoff_ms: 200,
        enqueue_retry_max_backoff_ms: 200,
        ..queue_config("retry-backlog")
    };
    let runtime = UsageRuntime::new(config.clone()).unwrap();
    let store = TestStore::new()
        .configure(|state| state.writer = false)
        .with_queue(flaky.clone());
    for index in 0..20 {
        runtime
            .submit_terminal_event(&store, terminal(&format!("backlog-{index}")))
            .await;
    }
    // One backoff for the outage, then the backlog is sent without per-item delays
    // (backing off before every item would take 20 x 200ms).
    timeout(Duration::from_millis(1_500), async {
        while stream_len(&queue, &config).await < 20 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("backlog drains promptly after recovery");
    assert_eq!(runtime.metrics_snapshot().enqueue_retry_pending, 0);
}
