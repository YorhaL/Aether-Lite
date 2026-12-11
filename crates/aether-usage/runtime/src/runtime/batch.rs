//! Micro-batched persistence for high-volume intermediate rows (pending and
//! first-byte usage). Callers await their own record's outcome, which keeps a
//! request's later phases ordered behind it, while the writer coalesces
//! concurrent requests into one statement per writer identity.
//!
//! Failure policy: a batch is retried, then split into per-record writes with
//! their own bounded retries; a record that still fails is reported as degraded
//! (the caller drops only that intermediate phase).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aether_db::repository::usage::UpsertUsageRecord;
use aether_db::DataLayerError;
use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::{mpsc, oneshot};
use tracing::warn;

use super::support::{catch_writer_panic, retry_delay, should_log_counter};
use crate::shutdown::UsageBackgroundTasks;
use crate::UsageRuntimeConfig;

const BATCH_SIZE: usize = 512;
const BATCH_FLUSH_INTERVAL: Duration = Duration::from_millis(1);
const MAX_CONCURRENT_BATCHES: usize = 4;
const SINGLE_WRITE_CONCURRENCY_PER_BATCH: usize = 8;
const BATCH_ATTEMPTS: u64 = 2;
const SINGLE_ATTEMPTS: u64 = 3;
const MIN_CAPACITY: usize = 1_024;

/// Destination of batched records. Records from sinks sharing an identity are
/// written in one call; `None` means the sink cannot batch.
#[async_trait]
pub(super) trait RecordSink: Send + Sync {
    fn identity(&self) -> Option<usize>;
    async fn write(&self, records: Vec<UpsertUsageRecord>) -> Result<(), DataLayerError>;
}

struct Job {
    sink: Arc<dyn RecordSink>,
    request_id: String,
    record: UpsertUsageRecord,
    reply: oneshot::Sender<bool>,
}

#[derive(Debug, Default)]
pub(super) struct BatchStats {
    pub(super) capacity: usize,
    pub(super) pending: AtomicUsize,
    pub(super) max_pending: AtomicUsize,
    pub(super) dispatched_total: AtomicU64,
    pub(super) succeeded_total: AtomicU64,
    pub(super) degraded_total: AtomicU64,
    pub(super) overflow_total: AtomicU64,
    pub(super) batch_flush_total: AtomicU64,
    pub(super) batch_records_total: AtomicU64,
    pub(super) max_batch_size: AtomicUsize,
    pub(super) batch_failed_total: AtomicU64,
    pub(super) retried_total: AtomicU64,
}

#[derive(Debug)]
pub(super) struct BatchWriter {
    label: &'static str,
    sender: Option<mpsc::Sender<Job>>,
    pub(super) stats: Arc<BatchStats>,
}

impl BatchWriter {
    pub(super) fn disabled(label: &'static str) -> Self {
        Self {
            label,
            sender: None,
            stats: Arc::new(BatchStats::default()),
        }
    }

    pub(super) fn spawn(
        label: &'static str,
        capacity: usize,
        max_capacity: usize,
        config: &UsageRuntimeConfig,
        tasks: &UsageBackgroundTasks,
    ) -> Self {
        let capacity = capacity.clamp(MIN_CAPACITY, max_capacity);
        let stats = Arc::new(BatchStats {
            capacity,
            ..BatchStats::default()
        });
        let (sender, receiver) = mpsc::channel(capacity);
        tasks.spawn(run(label, receiver, Arc::clone(&stats), config.clone()));
        Self {
            label,
            sender: Some(sender),
            stats,
        }
    }

    /// Persists `record`; `false` means the record was degraded (dropped).
    pub(super) async fn write(
        &self,
        sink: Arc<dyn RecordSink>,
        request_id: &str,
        record: UpsertUsageRecord,
    ) -> bool {
        self.stats.dispatched_total.fetch_add(1, Ordering::AcqRel);
        let Some(sender) = &self.sender else {
            self.stats.overflow_total.fetch_add(1, Ordering::AcqRel);
            return false;
        };
        let (reply, outcome) = oneshot::channel();
        let job = Job {
            sink,
            request_id: request_id.to_string(),
            record,
            reply,
        };
        let pending = self.stats.pending.fetch_add(1, Ordering::AcqRel) + 1;
        self.stats.max_pending.fetch_max(pending, Ordering::AcqRel);
        if let Err(err) = sender.try_send(job) {
            self.stats.pending.fetch_sub(1, Ordering::AcqRel);
            let overflow = self.stats.overflow_total.fetch_add(1, Ordering::AcqRel) + 1;
            if should_log_counter(overflow) {
                warn!(
                    event_name = "usage_batch_writer_overflow",
                    log_type = "ops",
                    writer = self.label,
                    request_id,
                    capacity = self.stats.capacity,
                    overflow_total = overflow,
                    closed = matches!(err, mpsc::error::TrySendError::Closed(_)),
                    fallback = "drop_intermediate_only",
                    "usage batch writer is full; dropping this intermediate phase"
                );
            }
            return false;
        }
        let persisted = outcome.await.unwrap_or(false);
        let counter = if persisted {
            &self.stats.succeeded_total
        } else {
            &self.stats.degraded_total
        };
        counter.fetch_add(1, Ordering::AcqRel);
        persisted
    }
}

async fn run(
    label: &'static str,
    mut receiver: mpsc::Receiver<Job>,
    stats: Arc<BatchStats>,
    config: UsageRuntimeConfig,
) {
    let mut batches = tokio::task::JoinSet::new();
    loop {
        while batches.len() >= MAX_CONCURRENT_BATCHES {
            let _ = batches.join_next().await;
        }
        let Some(first) = receiver.recv().await else {
            break;
        };
        let mut batch = vec![first];
        while batch.len() < BATCH_SIZE {
            match receiver.try_recv() {
                Ok(job) => batch.push(job),
                Err(_) => match tokio::time::timeout(BATCH_FLUSH_INTERVAL, receiver.recv()).await {
                    Ok(Some(job)) => batch.push(job),
                    Ok(None) | Err(_) => break,
                },
            }
        }
        stats
            .max_batch_size
            .fetch_max(batch.len(), Ordering::AcqRel);
        let (stats, config) = (Arc::clone(&stats), config.clone());
        batches.spawn(async move { flush(label, batch, &stats, &config).await });
        while batches.try_join_next().is_some() {}
    }
    while batches.join_next().await.is_some() {}
}

async fn flush(
    label: &'static str,
    batch: Vec<Job>,
    stats: &BatchStats,
    config: &UsageRuntimeConfig,
) {
    stats.batch_flush_total.fetch_add(1, Ordering::AcqRel);
    stats
        .batch_records_total
        .fetch_add(batch.len() as u64, Ordering::AcqRel);
    let mut groups = HashMap::<usize, Vec<Job>>::new();
    let mut singles = Vec::new();
    for job in batch {
        match job.sink.identity() {
            Some(identity) => groups.entry(identity).or_default().push(job),
            None => singles.push(job),
        }
    }
    for (_, group) in groups {
        let records = group
            .iter()
            .map(|job| job.record.clone())
            .collect::<Vec<_>>();
        let count = records.len() as u64;
        let mut attempts = 0;
        let written = loop {
            match catch_writer_panic("batched usage write", group[0].sink.write(records.clone()))
                .await
            {
                Ok(()) => break true,
                Err(err) => {
                    attempts += 1;
                    stats.batch_failed_total.fetch_add(1, Ordering::AcqRel);
                    stats.retried_total.fetch_add(count, Ordering::AcqRel);
                    if attempts >= BATCH_ATTEMPTS {
                        warn!(
                            event_name = "usage_batch_isolated",
                            log_type = "ops",
                            writer = label,
                            records = count,
                            error = %err,
                            fallback = "per_record_retry",
                            "usage batch repeatedly failed; retrying records individually"
                        );
                        break false;
                    }
                    tokio::time::sleep(retry_delay(config, attempts)).await;
                }
            }
        };
        if written {
            for job in group {
                stats.pending.fetch_sub(1, Ordering::AcqRel);
                let _ = job.reply.send(true);
            }
        } else {
            singles.extend(group);
        }
    }
    futures_util::stream::iter(singles)
        .for_each_concurrent(SINGLE_WRITE_CONCURRENCY_PER_BATCH, |job| async move {
            let persisted = write_single(label, &job, stats, config).await;
            stats.pending.fetch_sub(1, Ordering::AcqRel);
            let _ = job.reply.send(persisted);
        })
        .await;
}

async fn write_single(
    label: &'static str,
    job: &Job,
    stats: &BatchStats,
    config: &UsageRuntimeConfig,
) -> bool {
    let mut attempts = 0;
    loop {
        match catch_writer_panic(
            "single usage write",
            job.sink.write(vec![job.record.clone()]),
        )
        .await
        {
            Ok(()) => return true,
            Err(err) => {
                attempts += 1;
                stats.retried_total.fetch_add(1, Ordering::AcqRel);
                if attempts >= SINGLE_ATTEMPTS {
                    warn!(
                        event_name = "usage_intermediate_write_degraded",
                        log_type = "ops",
                        writer = label,
                        request_id = %job.request_id,
                        retry_attempts = attempts,
                        error = %err,
                        fallback = "drop_intermediate_only",
                        "usage intermediate write exhausted its retry budget"
                    );
                    return false;
                }
                tokio::time::sleep(retry_delay(config, attempts)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Recorder {
        identity: Option<usize>,
        calls: Mutex<Vec<usize>>,
        fail_batches_over: usize,
        fail_request: Option<String>,
    }

    #[async_trait]
    impl RecordSink for Recorder {
        fn identity(&self) -> Option<usize> {
            self.identity
        }
        async fn write(&self, records: Vec<UpsertUsageRecord>) -> Result<(), DataLayerError> {
            self.calls.lock().unwrap().push(records.len());
            if records.len() > self.fail_batches_over
                || records
                    .iter()
                    .any(|record| Some(&record.request_id) == self.fail_request.as_ref())
            {
                return Err(DataLayerError::TimedOut("injected".into()));
            }
            Ok(())
        }
    }

    fn record(request_id: &str) -> UpsertUsageRecord {
        let event = crate::UsageEvent::new(
            crate::UsageEventType::Pending,
            request_id,
            crate::UsageEventData::default(),
        );
        crate::build_upsert_usage_record_from_event(&event).expect("pending record")
    }

    fn config() -> UsageRuntimeConfig {
        UsageRuntimeConfig {
            enabled: true,
            enqueue_retry_initial_backoff_ms: 1,
            enqueue_retry_max_backoff_ms: 1,
            ..UsageRuntimeConfig::default()
        }
    }

    #[tokio::test]
    async fn concurrent_records_share_one_batch_and_failures_degrade_only_themselves() {
        let tasks = UsageBackgroundTasks::default();
        let writer = Arc::new(BatchWriter::spawn("test", 1_024, 4_096, &config(), &tasks));
        let sink = Arc::new(Recorder {
            identity: Some(7),
            calls: Mutex::new(Vec::new()),
            fail_batches_over: usize::MAX,
            fail_request: Some("poison".into()),
        });
        let results = futures_util::future::join_all(["a", "b", "poison", "c"].map(|id| {
            let (writer, sink) = (
                Arc::clone(&writer),
                Arc::clone(&sink) as Arc<dyn RecordSink>,
            );
            async move { (id, writer.write(sink, id, record(id)).await) }
        }))
        .await;
        for (id, persisted) in results {
            assert_eq!(persisted, id != "poison", "{id}");
        }
        assert_eq!(
            sink.calls.lock().unwrap()[0],
            4,
            "first attempt is one batch"
        );
        assert_eq!(writer.stats.pending.load(Ordering::Acquire), 0);
        assert_eq!(writer.stats.degraded_total.load(Ordering::Acquire), 1);
        assert_eq!(writer.stats.succeeded_total.load(Ordering::Acquire), 3);
    }

    #[tokio::test]
    async fn disabled_writer_degrades_immediately() {
        let writer = BatchWriter::disabled("test");
        let sink: Arc<dyn RecordSink> = Arc::new(Recorder {
            identity: None,
            calls: Mutex::new(Vec::new()),
            fail_batches_over: usize::MAX,
            fail_request: None,
        });
        assert!(!writer.write(sink, "a", record("a")).await);
    }
}
