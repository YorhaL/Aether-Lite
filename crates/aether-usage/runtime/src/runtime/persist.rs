//! Direct database persistence of lifecycle phases.

use std::sync::Arc;

use aether_db::repository::usage::UpsertUsageRecord;
use aether_db::DataLayerError;
use async_trait::async_trait;
use tracing::{info, warn};

use super::batch::RecordSink;
use super::support::{catch_writer_panic, retry_delay};
use super::{Inner, UsageRuntimeAccess, UsageWorkerRecordConcurrencyGate};
use crate::request_metadata::retain_first_byte_request_metadata;
use crate::worker::write_event_record;
use crate::{build_upsert_usage_record_from_event, UsageEvent, UsageEventType};

/// Attempts for a directly written intermediate phase before it is dropped.
const INTERMEDIATE_ATTEMPTS: u64 = 3;

impl Inner {
    /// Persists a pending / streaming / first-byte phase. Failures only drop the
    /// phase: the terminal event later creates or completes the row.
    pub(super) async fn persist_intermediate<T>(&self, data: &T, event: UsageEvent)
    where
        T: UsageRuntimeAccess + Clone + 'static,
    {
        let has_writer = data.has_usage_writer();
        let first_byte = event.event_type == UsageEventType::Streaming
            && event.data.first_byte_time_ms.is_some();
        match (event.event_type, has_writer, first_byte) {
            (UsageEventType::Pending, true, _) => {
                self.write_batched(&self.pending_writer, BatchSink::pending(data, self), &event)
                    .await;
            }
            (_, true, true) if data.supports_first_byte_usage_fast_path() => {
                let written = self
                    .write_batched(
                        &self.first_byte_writer,
                        BatchSink::first_byte(data, self),
                        &slim_first_byte_event(event.clone()),
                    )
                    .await;
                // A degraded fast-path write falls back to the queue when one is
                // configured; otherwise only this phase is lost.
                if !written && self.config.queue_lifecycle_events && data.has_usage_worker_queue() {
                    self.enqueue_lifecycle(data, event).await;
                }
            }
            (_, true, true) => {
                self.write_with_retry(data, &slim_first_byte_event(event))
                    .await;
            }
            (_, true, false) => {
                self.write_with_retry(data, &event).await;
            }
            (_, false, true) => {
                self.enqueue_lifecycle(data, event).await;
            }
            (_, false, false) => {
                if self.config.queue_lifecycle_events {
                    self.enqueue_lifecycle(data, event).await;
                } else {
                    self.write_event_direct(data, &event).await;
                }
            }
        }
    }

    async fn write_batched(
        &self,
        writer: &super::batch::BatchWriter,
        sink: Arc<dyn RecordSink>,
        event: &UsageEvent,
    ) -> bool {
        match build_upsert_usage_record_from_event(event) {
            Ok(record) => writer.write(sink, &event.request_id, record).await,
            Err(err) => {
                warn!(
                event_name = "usage_intermediate_record_build_failed",
                log_type = "event",
                request_id = %event.request_id,
                error = %err,
                fallback = "drop_intermediate_only",
                "usage runtime failed to build an intermediate usage record"
                );
                false
            }
        }
    }

    /// Writes one intermediate phase behind the shared record gate, retrying a
    /// bounded number of times before dropping it.
    async fn write_with_retry<T>(&self, data: &T, event: &UsageEvent) -> bool
    where
        T: UsageRuntimeAccess,
    {
        let mut attempts = 0;
        loop {
            let written = match &self.record_gate {
                Some(gate) => {
                    let _permit = gate.acquire().await;
                    self.write_event_direct(data, event).await
                }
                None => self.write_event_direct(data, event).await,
            };
            if written {
                if attempts > 0 {
                    info!(
                        event_name = "usage_intermediate_write_recovered",
                        log_type = "ops",
                        request_id = %event.request_id,
                        retry_attempts = attempts,
                        "usage intermediate write recovered before the next phase"
                    );
                }
                return true;
            }
            attempts += 1;
            if attempts >= INTERMEDIATE_ATTEMPTS {
                warn!(
                    event_name = "usage_intermediate_write_degraded",
                    log_type = "ops",
                    request_id = %event.request_id,
                    retry_attempts = attempts,
                    fallback = "drop_intermediate_only",
                    "usage intermediate write exhausted its retry budget"
                );
                return false;
            }
            tokio::time::sleep(retry_delay(&self.config, attempts)).await;
        }
    }

    /// Enriches, writes and settles a terminal event without Redis.
    pub(super) async fn persist_terminal_direct<T>(&self, data: &T, mut event: UsageEvent) -> bool
    where
        T: UsageRuntimeAccess,
    {
        enrich_terminal_event(data, &mut event).await.is_ok()
            && self.write_event_direct(data, &event).await
    }

    /// Upserts the event's row and settles billing when the row became billable.
    pub(super) async fn write_event_direct<T>(&self, data: &T, event: &UsageEvent) -> bool
    where
        T: UsageRuntimeAccess,
    {
        match catch_writer_panic("direct usage write", write_event_record(data, event)).await {
            Ok(()) => true,
            Err(err) => {
                warn!(
                    event_name = "usage_event_upsert_failed",
                    log_type = "event",
                    usage_event_type = ?event.event_type,
                    request_id = %event.request_id,
                    error = %err,
                    "usage runtime failed to write usage event directly"
                );
                false
            }
        }
    }
}

pub(super) async fn enrich_terminal_event<T>(
    data: &T,
    event: &mut UsageEvent,
) -> Result<(), DataLayerError>
where
    T: super::UsageBillingEventEnricher + Send + Sync,
{
    data.enrich_usage_event(event).await.inspect_err(|err| {
        warn!(
            event_name = "usage_terminal_billing_enrichment_failed",
            log_type = "event",
            request_id = %event.request_id,
            error = %err,
            "usage runtime failed to enrich terminal usage event with billing"
        );
    })
}

/// The first-byte transition only needs timing and routing facts; bodies and
/// headers stay with the pending row and the terminal event.
fn slim_first_byte_event(mut event: UsageEvent) -> UsageEvent {
    let data = &mut event.data;
    data.request_headers = None;
    data.request_body = None;
    data.provider_request_headers = None;
    data.provider_request_body = None;
    data.response_headers = None;
    data.response_body = None;
    data.client_response_headers = None;
    data.client_response_body = None;
    data.request_metadata = retain_first_byte_request_metadata(data.request_metadata.take());
    event
}

/// Adapts a store to the batch writer for one kind of intermediate row.
struct BatchSink<T> {
    data: T,
    kind: BatchKind,
    gate: Option<Arc<UsageWorkerRecordConcurrencyGate>>,
}

#[derive(Clone, Copy)]
enum BatchKind {
    Pending,
    FirstByte,
}

impl<T> BatchSink<T>
where
    T: UsageRuntimeAccess + Clone + 'static,
{
    fn pending(data: &T, inner: &Inner) -> Arc<dyn RecordSink> {
        Self::shared(data, inner, BatchKind::Pending)
    }

    fn first_byte(data: &T, inner: &Inner) -> Arc<dyn RecordSink> {
        Self::shared(data, inner, BatchKind::FirstByte)
    }

    fn shared(data: &T, inner: &Inner, kind: BatchKind) -> Arc<dyn RecordSink> {
        Arc::new(Self {
            data: data.clone(),
            kind,
            gate: inner.record_gate.clone(),
        })
    }
}

#[async_trait]
impl<T> RecordSink for BatchSink<T>
where
    T: UsageRuntimeAccess + Clone + 'static,
{
    fn identity(&self) -> Option<usize> {
        let data = &self.data;
        match self.kind {
            BatchKind::Pending => data
                .supports_pending_usage_batch()
                .then(|| data.pending_usage_writer_identity())
                .flatten(),
            BatchKind::FirstByte => data
                .supports_first_byte_usage_batch()
                .then(|| data.first_byte_usage_writer_identity())
                .flatten(),
        }
    }

    async fn write(&self, records: Vec<UpsertUsageRecord>) -> Result<(), DataLayerError> {
        let _permit = match &self.gate {
            Some(gate) => Some(gate.acquire().await),
            None => None,
        };
        match self.kind {
            BatchKind::Pending => self.data.upsert_pending_usage_records(records).await,
            BatchKind::FirstByte => self.data.upsert_first_byte_usage_records(records).await,
        }
    }
}
