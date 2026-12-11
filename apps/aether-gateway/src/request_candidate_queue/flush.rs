//! Batch flushing: slot compaction, ordered stages and database writes.

use super::*;

pub(super) async fn flush_batch(
    repository: &Arc<dyn RequestCandidateWriteRepository>,
    config: &RequestCandidateQueueConfig,
    metrics: &RequestCandidateQueueMetrics,
    db_write_gate: Option<&Arc<RequestCandidateDbWriteGate>>,
    worker_index: usize,
    lane: RequestCandidateQueueLane,
    batch: &mut Vec<UpsertRequestCandidateRecord>,
    admission: Option<&Semaphore>,
) {
    if batch.is_empty() || !request_candidate_retry_is_ready(metrics, worker_index, lane) {
        return;
    }
    let records = std::mem::take(batch);
    let source_count = records.len();
    let flush_plan = compact_records_for_flush(records);
    let compacted = source_count.saturating_sub(flush_plan.record_count());
    if compacted > 0 {
        metrics
            .compacted_total
            .fetch_add(compacted as u64, Ordering::AcqRel);
    }
    metrics.flush_batches_total.fetch_add(1, Ordering::AcqRel);
    let mut retry_normal = Vec::new();
    let mut retry_pending = Vec::new();
    let mut retry_streaming = Vec::new();
    let mut retry_terminal = Vec::new();
    let mut blocked_slots = HashSet::new();
    let mut retry_failed = 0_u64;
    let mut deferred_source_count = 0_u64;
    let mut permanent_dropped = 0_u64;

    let normal_result = flush_ordered_stage(
        repository,
        config,
        metrics,
        db_write_gate,
        worker_index,
        lane,
        false,
        flush_plan.normal,
        &blocked_slots,
        &mut retry_normal,
    )
    .await;
    retry_failed = retry_failed.saturating_add(normal_result.retry_source_count);
    deferred_source_count =
        deferred_source_count.saturating_add(normal_result.deferred_source_count);
    permanent_dropped =
        permanent_dropped.saturating_add(normal_result.permanent_dropped_source_count);
    blocked_slots.extend(normal_result.failed_slots);
    let mut abort_batch = normal_result.abort_batch;

    let pending_result = flush_ordered_stage(
        repository,
        config,
        metrics,
        db_write_gate,
        worker_index,
        lane,
        abort_batch,
        flush_plan.pending,
        &blocked_slots,
        &mut retry_pending,
    )
    .await;
    retry_failed = retry_failed.saturating_add(pending_result.retry_source_count);
    deferred_source_count =
        deferred_source_count.saturating_add(pending_result.deferred_source_count);
    permanent_dropped =
        permanent_dropped.saturating_add(pending_result.permanent_dropped_source_count);
    blocked_slots.extend(pending_result.failed_slots);
    abort_batch |= pending_result.abort_batch;

    let streaming_result = flush_ordered_stage(
        repository,
        config,
        metrics,
        db_write_gate,
        worker_index,
        lane,
        abort_batch,
        flush_plan.streaming,
        &blocked_slots,
        &mut retry_streaming,
    )
    .await;
    retry_failed = retry_failed.saturating_add(streaming_result.retry_source_count);
    deferred_source_count =
        deferred_source_count.saturating_add(streaming_result.deferred_source_count);
    permanent_dropped =
        permanent_dropped.saturating_add(streaming_result.permanent_dropped_source_count);
    blocked_slots.extend(streaming_result.failed_slots);
    abort_batch |= streaming_result.abort_batch;

    let terminal_result = flush_ordered_stage(
        repository,
        config,
        metrics,
        db_write_gate,
        worker_index,
        lane,
        abort_batch,
        flush_plan.terminal,
        &blocked_slots,
        &mut retry_terminal,
    )
    .await;
    retry_failed = retry_failed.saturating_add(terminal_result.retry_source_count);
    deferred_source_count =
        deferred_source_count.saturating_add(terminal_result.deferred_source_count);
    permanent_dropped =
        permanent_dropped.saturating_add(terminal_result.permanent_dropped_source_count);
    abort_batch |= terminal_result.abort_batch;

    if abort_batch {
        let retry_record_count = retry_normal
            .len()
            .saturating_add(retry_pending.len())
            .saturating_add(retry_streaming.len())
            .saturating_add(retry_terminal.len());
        if retry_record_count > 0 {
            decrement_atomic_usize_by(&metrics.pending_current, retry_record_count);
            decrement_lifecycle_pending_by(metrics, lane, retry_record_count);
            metrics
                .permanent_dropped_total
                .fetch_add(deferred_source_count, Ordering::AcqRel);
            permanent_dropped = permanent_dropped.saturating_add(deferred_source_count);
            retry_failed = 0;
            retry_normal.clear();
            retry_pending.clear();
            retry_streaming.clear();
            retry_terminal.clear();
        }
    }

    let failed = retry_failed.saturating_add(permanent_dropped);
    if failed > 0 {
        metrics
            .flush_failed_total
            .fetch_add(failed, Ordering::AcqRel);
    }
    if retry_failed > 0 {
        batch.extend(retry_normal);
        batch.extend(retry_pending);
        batch.extend(retry_streaming);
        batch.extend(retry_terminal);
        let delay = request_candidate_retry_delay(metrics, worker_index, lane);
        warn!(
            event_name = "request_candidate_async_flush_retry_scheduled",
            log_type = "event",
            worker_index,
            lane = ?lane,
            retry_failed,
            retry_delay_ms = delay.as_millis() as u64,
            "gateway scheduled request candidate persistence retry with backoff"
        );
    } else {
        reset_request_candidate_retry_delay(metrics, worker_index, lane);
    }
    let released = source_count.saturating_sub(batch.len());
    if released > 0 {
        if let Some(admission) = admission {
            admission.add_permits(released);
        }
    }
    debug!(
        event_name = "request_candidate_async_flush_completed",
        log_type = "event",
        worker_index,
        lane = ?lane,
        failed,
        retry_failed,
        permanent_dropped,
        "gateway completed request candidate async flush batch"
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn flush_ordered_stage(
    repository: &Arc<dyn RequestCandidateWriteRepository>,
    config: &RequestCandidateQueueConfig,
    metrics: &RequestCandidateQueueMetrics,
    db_write_gate: Option<&Arc<RequestCandidateDbWriteGate>>,
    worker_index: usize,
    lane: RequestCandidateQueueLane,
    abort_batch: bool,
    records: Vec<CompactedRequestCandidateRecord>,
    blocked_slots: &HashSet<RequestCandidateSlot>,
    retry_records: &mut Vec<UpsertRequestCandidateRecord>,
) -> FlushCompactedRecordsResult {
    if abort_batch {
        return drop_compacted_records_without_write(metrics, lane, records);
    }
    let retry_records_start = retry_records.len();
    let mut blocked_source_count = 0_u64;
    let mut ready_records = Vec::with_capacity(records.len());
    for record in records {
        if blocked_slots.contains(&request_candidate_slot(&record.record)) {
            blocked_source_count = blocked_source_count.saturating_add(record.source_count as u64);
            compact_retry_record(metrics, lane, &record);
            retry_records.push(record.record);
        } else {
            ready_records.push(record);
        }
    }
    let mut result = flush_compacted_records(
        repository,
        config,
        metrics,
        db_write_gate,
        worker_index,
        lane,
        ready_records,
        retry_records,
    )
    .await;
    if result.abort_batch {
        let blocked_record_count = retry_records.len().saturating_sub(retry_records_start);
        retry_records.truncate(retry_records_start);
        decrement_atomic_usize_by(&metrics.pending_current, blocked_record_count);
        decrement_lifecycle_pending_by(metrics, lane, blocked_record_count);
        metrics
            .permanent_dropped_total
            .fetch_add(blocked_source_count, Ordering::AcqRel);
        result.permanent_dropped_source_count = result
            .permanent_dropped_source_count
            .saturating_add(blocked_source_count);
    } else {
        result.deferred_source_count = result
            .deferred_source_count
            .saturating_add(blocked_source_count);
    }
    result
}

#[derive(Debug, Default)]
pub(super) struct FlushCompactedRecordsResult {
    pub(super) retry_source_count: u64,
    pub(super) deferred_source_count: u64,
    pub(super) permanent_dropped_source_count: u64,
    pub(super) failed_slots: HashSet<RequestCandidateSlot>,
    pub(super) abort_batch: bool,
}

pub(super) fn drop_compacted_records_without_write(
    metrics: &RequestCandidateQueueMetrics,
    lane: RequestCandidateQueueLane,
    records: Vec<CompactedRequestCandidateRecord>,
) -> FlushCompactedRecordsResult {
    let source_count = records
        .iter()
        .map(|record| record.source_count)
        .sum::<usize>();
    if source_count > 0 {
        metrics
            .permanent_dropped_total
            .fetch_add(source_count as u64, Ordering::AcqRel);
        decrement_atomic_usize_by(&metrics.pending_current, source_count);
        decrement_lifecycle_pending_by(metrics, lane, source_count);
    }
    FlushCompactedRecordsResult {
        permanent_dropped_source_count: source_count as u64,
        abort_batch: true,
        ..FlushCompactedRecordsResult::default()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn flush_compacted_records(
    repository: &Arc<dyn RequestCandidateWriteRepository>,
    config: &RequestCandidateQueueConfig,
    metrics: &RequestCandidateQueueMetrics,
    db_write_gate: Option<&Arc<RequestCandidateDbWriteGate>>,
    worker_index: usize,
    lane: RequestCandidateQueueLane,
    records: Vec<CompactedRequestCandidateRecord>,
    retry_records: &mut Vec<UpsertRequestCandidateRecord>,
) -> FlushCompactedRecordsResult {
    let mut result = FlushCompactedRecordsResult::default();
    let total_source_count = records
        .iter()
        .map(|record| record.source_count)
        .sum::<usize>();
    let retry_records_start = retry_records.len();
    let mut resolved_source_count = 0usize;
    for chunk in records.chunks(config.db_batch_size.max(1)) {
        let mut attempts = vec![chunk.to_vec()];
        while let Some(mut attempt) = attempts.pop() {
            let source_count = attempt
                .iter()
                .map(|record| record.source_count)
                .sum::<usize>();
            let record_count = attempt.len();
            let upsert_records = attempt
                .iter()
                .map(|record| record.record.clone())
                .collect::<Vec<_>>();
            debug_assert!(request_candidate_slots_are_unique(&upsert_records));
            metrics.flush_sql_ops_total.fetch_add(1, Ordering::AcqRel);
            metrics
                .flush_sql_records_total
                .fetch_add(record_count as u64, Ordering::AcqRel);
            let _db_write_permit = match db_write_gate {
                Some(gate) => Some(gate.acquire(metrics).await),
                None => None,
            };
            let _db_write_in_flight = RequestCandidateDbWriteInFlightGuard::new(metrics);
            match repository.upsert_many(upsert_records).await {
                Ok(_) => {
                    resolved_source_count = resolved_source_count.saturating_add(source_count);
                    metrics
                        .flushed_total
                        .fetch_add(source_count as u64, Ordering::AcqRel);
                    decrement_atomic_usize_by(&metrics.pending_current, source_count);
                    if lane != RequestCandidateQueueLane::Normal {
                        metrics
                            .priority_flushed_total
                            .fetch_add(source_count as u64, Ordering::AcqRel);
                    }
                    decrement_lifecycle_pending_by(metrics, lane, source_count);
                }
                Err(error) => match request_candidate_write_error_disposition(&error) {
                    RequestCandidateWriteErrorDisposition::Retry => {
                        resolved_source_count = resolved_source_count.saturating_add(source_count);
                        result.retry_source_count = result
                            .retry_source_count
                            .saturating_add(source_count as u64);
                        result.deferred_source_count = result
                            .deferred_source_count
                            .saturating_add(source_count as u64);
                        result.failed_slots.extend(
                            attempt
                                .iter()
                                .map(|record| request_candidate_slot(&record.record)),
                        );
                        let compacted = source_count.saturating_sub(record_count);
                        decrement_atomic_usize_by(&metrics.pending_current, compacted);
                        decrement_lifecycle_pending_by(metrics, lane, compacted);
                        warn!(
                            event_name = "request_candidate_async_flush_failed",
                            log_type = "event",
                            worker_index,
                            lane = ?lane,
                            record_count,
                            source_count,
                            error_kind = request_candidate_write_error_kind(&error),
                            sqlstate = request_candidate_write_error_sqlstate(&error),
                            "gateway failed to asynchronously persist request candidate DB batch"
                        );
                        retry_records.extend(attempt.into_iter().map(|record| record.record));
                    }
                    RequestCandidateWriteErrorDisposition::IsolateRecord if attempt.len() > 1 => {
                        let right = attempt.split_off(attempt.len() / 2);
                        attempts.push(right);
                        attempts.push(attempt);
                    }
                    RequestCandidateWriteErrorDisposition::IsolateRecord => {
                        let record = attempt
                            .pop()
                            .expect("non-empty isolated candidate persistence attempt");
                        resolved_source_count =
                            resolved_source_count.saturating_add(record.source_count);
                        result.permanent_dropped_source_count = result
                            .permanent_dropped_source_count
                            .saturating_add(record.source_count as u64);
                        metrics
                            .permanent_dropped_total
                            .fetch_add(record.source_count as u64, Ordering::AcqRel);
                        decrement_atomic_usize_by(&metrics.pending_current, record.source_count);
                        decrement_lifecycle_pending_by(metrics, lane, record.source_count);
                        warn!(
                            event_name = "request_candidate_async_permanent_write_dropped",
                            log_type = "event",
                            worker_index,
                            lane = ?lane,
                            candidate_index = record.record.candidate_index,
                            retry_index = record.record.retry_index,
                            status = ?record.record.status,
                            source_count = record.source_count,
                            error_kind = request_candidate_write_error_kind(&error),
                            sqlstate = request_candidate_write_error_sqlstate(&error),
                            "gateway dropped one non-retryable request candidate persistence record"
                        );
                    }
                    RequestCandidateWriteErrorDisposition::DropBatch => {
                        let unresolved_source_count =
                            total_source_count.saturating_sub(resolved_source_count);
                        let prior_retry_record_count =
                            retry_records.len().saturating_sub(retry_records_start);
                        let prior_deferred_source_count = result.deferred_source_count;
                        retry_records.truncate(retry_records_start);
                        decrement_atomic_usize_by(
                            &metrics.pending_current,
                            unresolved_source_count.saturating_add(prior_retry_record_count),
                        );
                        decrement_lifecycle_pending_by(
                            metrics,
                            lane,
                            unresolved_source_count.saturating_add(prior_retry_record_count),
                        );
                        let dropped_source_count = (unresolved_source_count as u64)
                            .saturating_add(prior_deferred_source_count);
                        result.permanent_dropped_source_count = result
                            .permanent_dropped_source_count
                            .saturating_add(dropped_source_count);
                        result.retry_source_count = 0;
                        result.deferred_source_count = 0;
                        result.failed_slots.clear();
                        result.abort_batch = true;
                        metrics
                            .permanent_dropped_total
                            .fetch_add(dropped_source_count, Ordering::AcqRel);
                        warn!(
                            event_name = "request_candidate_async_permanent_batch_dropped",
                            log_type = "event",
                            worker_index,
                            lane = ?lane,
                            record_count = records.len(),
                            source_count = dropped_source_count,
                            error_kind = request_candidate_write_error_kind(&error),
                            sqlstate = request_candidate_write_error_sqlstate(&error),
                            "gateway dropped a request candidate batch after a non-retryable global persistence error"
                        );
                        return result;
                    }
                },
            }
        }
    }
    result
}

pub(super) fn compact_retry_record(
    metrics: &RequestCandidateQueueMetrics,
    lane: RequestCandidateQueueLane,
    record: &CompactedRequestCandidateRecord,
) {
    let compacted = record.source_count.saturating_sub(1);
    decrement_atomic_usize_by(&metrics.pending_current, compacted);
    decrement_lifecycle_pending_by(metrics, lane, compacted);
}

pub(super) fn decrement_lifecycle_pending_by(
    metrics: &RequestCandidateQueueMetrics,
    lane: RequestCandidateQueueLane,
    count: usize,
) {
    if lane == RequestCandidateQueueLane::Normal {
        return;
    }
    decrement_atomic_usize_by(&metrics.priority_pending_current, count);
    match lane {
        RequestCandidateQueueLane::Active => {
            decrement_atomic_usize_by(&metrics.active_pending_current, count);
        }
        RequestCandidateQueueLane::Terminal => {
            decrement_atomic_usize_by(&metrics.terminal_pending_current, count);
        }
        RequestCandidateQueueLane::Normal => {}
    }
}

#[derive(Debug, Clone)]
pub(super) struct CompactedRequestCandidateRecord {
    pub(super) record: UpsertRequestCandidateRecord,
    pub(super) source_count: usize,
}

pub(super) type RequestCandidateSlot = (String, u32, u32);

#[derive(Debug, Default)]
pub(super) struct CompactedRequestCandidateFlushPlan {
    pub(super) normal: Vec<CompactedRequestCandidateRecord>,
    pub(super) pending: Vec<CompactedRequestCandidateRecord>,
    pub(super) streaming: Vec<CompactedRequestCandidateRecord>,
    pub(super) terminal: Vec<CompactedRequestCandidateRecord>,
}

impl CompactedRequestCandidateFlushPlan {
    pub(super) fn record_count(&self) -> usize {
        self.normal
            .len()
            .saturating_add(self.pending.len())
            .saturating_add(self.streaming.len())
            .saturating_add(self.terminal.len())
    }
}

#[derive(Debug, Default)]
pub(super) struct RequestCandidateSlotCompaction {
    pub(super) normal: Option<CompactedRequestCandidateRecord>,
    pub(super) pending: Option<CompactedRequestCandidateRecord>,
    pub(super) streaming: Option<CompactedRequestCandidateRecord>,
    pub(super) terminal: Option<CompactedRequestCandidateRecord>,
}

impl RequestCandidateSlotCompaction {
    pub(super) fn merge(&mut self, record: UpsertRequestCandidateRecord) {
        let stage = match record.status {
            RequestCandidateStatus::Available | RequestCandidateStatus::Unused => &mut self.normal,
            RequestCandidateStatus::Pending => &mut self.pending,
            RequestCandidateStatus::Streaming => &mut self.streaming,
            RequestCandidateStatus::Success
            | RequestCandidateStatus::Failed
            | RequestCandidateStatus::Cancelled
            | RequestCandidateStatus::Skipped => &mut self.terminal,
        };
        match stage.as_mut() {
            Some(compacted) => {
                merge_request_candidate_record_for_flush(&mut compacted.record, record);
                compacted.source_count = compacted.source_count.saturating_add(1);
            }
            None => {
                *stage = Some(CompactedRequestCandidateRecord {
                    record,
                    source_count: 1,
                });
            }
        }
    }
}

pub(super) fn append_compacted_stage(
    target: &mut Vec<CompactedRequestCandidateRecord>,
    stage: Option<CompactedRequestCandidateRecord>,
    inherited: &mut Option<UpsertRequestCandidateRecord>,
    status: Option<RequestCandidateStatus>,
    has_later_stage: bool,
) {
    let Some(mut stage) = stage else {
        return;
    };
    if let Some(mut inherited_record) = inherited.take() {
        merge_request_candidate_record_for_flush(&mut inherited_record, stage.record);
        stage.record = inherited_record;
    }
    if let Some(status) = status {
        stage.record.status = status;
    }
    if has_later_stage {
        *inherited = Some(stage.record.clone());
    }
    target.push(stage);
}

pub(super) fn compact_records_for_flush(
    records: Vec<UpsertRequestCandidateRecord>,
) -> CompactedRequestCandidateFlushPlan {
    let mut latest_slot = HashMap::<RequestCandidateSlot, usize>::new();
    let mut compacted = Vec::<RequestCandidateSlotCompaction>::with_capacity(records.len());
    for record in records {
        let slot = request_candidate_slot(&record);
        match latest_slot.get(&slot).copied() {
            Some(index) => compacted[index].merge(record),
            _ => {
                latest_slot.insert(slot, compacted.len());
                let mut slot = RequestCandidateSlotCompaction::default();
                slot.merge(record);
                compacted.push(slot);
            }
        }
    }

    let mut plan = CompactedRequestCandidateFlushPlan {
        normal: Vec::with_capacity(compacted.len()),
        pending: Vec::with_capacity(compacted.len()),
        streaming: Vec::with_capacity(compacted.len()),
        terminal: Vec::with_capacity(compacted.len()),
    };
    for slot in compacted {
        let has_pending = slot.pending.is_some();
        let has_streaming = slot.streaming.is_some();
        let has_terminal = slot.terminal.is_some();
        let mut inherited = None;
        append_compacted_stage(
            &mut plan.normal,
            slot.normal,
            &mut inherited,
            None,
            has_pending || has_streaming || has_terminal,
        );
        append_compacted_stage(
            &mut plan.pending,
            slot.pending,
            &mut inherited,
            Some(RequestCandidateStatus::Pending),
            has_streaming || has_terminal,
        );
        append_compacted_stage(
            &mut plan.streaming,
            slot.streaming,
            &mut inherited,
            Some(RequestCandidateStatus::Streaming),
            has_terminal,
        );
        append_compacted_stage(
            &mut plan.terminal,
            slot.terminal,
            &mut inherited,
            None,
            false,
        );
    }
    plan
}

pub(super) fn request_candidate_slot(
    record: &UpsertRequestCandidateRecord,
) -> RequestCandidateSlot {
    (
        record.request_id.clone(),
        record.candidate_index,
        record.retry_index,
    )
}

pub(super) fn request_candidate_slots_are_unique(records: &[UpsertRequestCandidateRecord]) -> bool {
    let mut slots = HashSet::with_capacity(records.len());
    records
        .iter()
        .all(|record| slots.insert(request_candidate_slot(record)))
}

pub(super) fn request_candidate_slot_hash(record: &UpsertRequestCandidateRecord) -> u64 {
    const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
    const FNV_PRIME: u64 = 1_099_511_628_211;

    let mut hash = FNV_OFFSET;
    for byte in record.request_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for byte in record.candidate_index.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for byte in record.retry_index.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}
