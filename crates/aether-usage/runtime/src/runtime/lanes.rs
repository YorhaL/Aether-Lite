//! Per-request ordered execution.
//!
//! Every request id owns a *lane*: a FIFO of lifecycle operations drained by a
//! single short-lived task. Operations of one request therefore run strictly in
//! submission order (pending → streaming → terminal), while different requests
//! never block each other. A shared admission semaphore bounds resident work:
//! intermediate phases are dropped when it is exhausted, terminals wait.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use tokio::sync::{oneshot, OwnedSemaphorePermit, Semaphore};
use tracing::warn;

use crate::executor::spawn_on_usage_background_runtime;

/// Upper bound for `enqueue_retry_buffer_capacity` when used as lane admission.
const MAX_LANE_ADMISSION: usize = 1_048_576;

type OpFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Lifecycle phase of a lane operation; intermediates of the same class coalesce
/// while still queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum OpKind {
    Pending,
    Streaming,
    FirstByte,
    Terminal,
}

impl OpKind {
    /// Intermediates coalesce within a class; terminals never coalesce.
    fn coalesce_class(self) -> Option<u8> {
        match self {
            Self::Pending => Some(0),
            Self::Streaming | Self::FirstByte => Some(1),
            Self::Terminal => None,
        }
    }
}

pub(super) struct Op {
    kind: OpKind,
    run: OpFuture,
    _admission: OwnedSemaphorePermit,
}

impl Op {
    pub(super) fn new(
        kind: OpKind,
        admission: OwnedSemaphorePermit,
        run: impl Future<Output = ()> + Send + 'static,
    ) -> Self {
        Self {
            kind,
            run: Box::pin(run),
            _admission: admission,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct LaneStats {
    pub(super) enqueued_total: AtomicU64,
    pub(super) coalesced_total: AtomicU64,
    pub(super) overflow_total: AtomicU64,
    pub(super) processed_total: AtomicU64,
    pub(super) active_lanes: AtomicUsize,
    pub(super) max_active_lanes: AtomicUsize,
    pub(super) max_admitted: AtomicUsize,
}

pub(super) struct RequestLanes {
    lanes: Mutex<HashMap<String, VecDeque<Op>>>,
    admission: Arc<Semaphore>,
    capacity: usize,
    pub(super) stats: LaneStats,
}

impl std::fmt::Debug for RequestLanes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RequestLanes")
            .field("capacity", &self.capacity)
            .field("admitted", &self.admitted())
            .finish()
    }
}

impl RequestLanes {
    pub(super) fn new(capacity: usize) -> Arc<Self> {
        let capacity = capacity.clamp(1, MAX_LANE_ADMISSION);
        Arc::new(Self {
            lanes: Mutex::new(HashMap::new()),
            admission: Arc::new(Semaphore::new(capacity)),
            capacity,
            stats: LaneStats::default(),
        })
    }

    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }

    /// Operations admitted and not yet finished (queued or running).
    pub(super) fn admitted(&self) -> usize {
        self.capacity
            .saturating_sub(self.admission.available_permits())
    }

    pub(super) fn is_closed(&self) -> bool {
        self.admission.is_closed()
    }

    pub(super) fn close(&self) {
        self.admission.close();
    }

    /// Non-blocking admission for intermediate phases; `None` drops the phase.
    pub(super) fn try_admit(&self) -> Option<OwnedSemaphorePermit> {
        match Arc::clone(&self.admission).try_acquire_owned() {
            Ok(permit) => {
                self.record_admitted();
                Some(permit)
            }
            Err(_) => {
                self.stats.overflow_total.fetch_add(1, Ordering::AcqRel);
                None
            }
        }
    }

    /// Waiting admission for terminals; `None` once shutdown closed admission.
    pub(super) async fn admit(&self) -> Option<OwnedSemaphorePermit> {
        let permit = Arc::clone(&self.admission).acquire_owned().await.ok()?;
        self.record_admitted();
        Some(permit)
    }

    fn record_admitted(&self) {
        self.stats
            .max_admitted
            .fetch_max(self.admitted(), Ordering::AcqRel);
    }

    /// Appends `op` to the request's lane, starting a driver if the lane is idle.
    pub(super) fn submit(self: &Arc<Self>, request_id: String, op: Op) {
        self.stats.enqueued_total.fetch_add(1, Ordering::AcqRel);
        let mut lanes = self.lock();
        if let Some(queue) = lanes.get_mut(&request_id) {
            self.coalesce(queue, op);
            return;
        }
        lanes.insert(request_id.clone(), VecDeque::from([op]));
        drop(lanes);
        let active = self.stats.active_lanes.fetch_add(1, Ordering::AcqRel) + 1;
        self.stats
            .max_active_lanes
            .fetch_max(active, Ordering::AcqRel);
        let lanes = Arc::clone(self);
        spawn_on_usage_background_runtime(async move { lanes.drive(request_id).await });
    }

    /// Queues `op`, replacing or absorbing a queued intermediate of the same
    /// class: a newer pending replaces an older one, and first-byte outranks a
    /// plain streaming update.
    fn coalesce(&self, queue: &mut VecDeque<Op>, op: Op) {
        let Some(class) = op.kind.coalesce_class() else {
            queue.push_back(op);
            return;
        };
        let Some(existing) = queue
            .iter_mut()
            .find(|queued| queued.kind.coalesce_class() == Some(class))
        else {
            queue.push_back(op);
            return;
        };
        self.stats.coalesced_total.fetch_add(1, Ordering::AcqRel);
        if op.kind >= existing.kind {
            *existing = op;
        }
    }

    async fn drive(self: Arc<Self>, request_id: String) {
        loop {
            let op = {
                let mut lanes = self.lock();
                let Some(queue) = lanes.get_mut(&request_id) else {
                    break;
                };
                match queue.pop_front() {
                    Some(op) => op,
                    None => {
                        lanes.remove(&request_id);
                        break;
                    }
                }
            };
            let Op {
                kind,
                run,
                _admission,
            } = op;
            if AssertUnwindSafe(run).catch_unwind().await.is_err() {
                warn!(
                    event_name = "usage_lane_operation_panicked",
                    log_type = "ops",
                    request_id,
                    lifecycle_phase = ?kind,
                    fallback = "advance_lane",
                    "usage lifecycle operation panicked; the request lane continues"
                );
            }
            drop(_admission);
            self.stats.processed_total.fetch_add(1, Ordering::AcqRel);
        }
        self.stats.active_lanes.fetch_sub(1, Ordering::AcqRel);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, VecDeque<Op>>> {
        self.lanes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Reserves this request's next turn for work performed by the caller.
    /// The lane stays blocked until the returned guard is dropped.
    pub(super) async fn turn(self: &Arc<Self>, request_id: &str) -> Option<LaneTurn> {
        let admission = self.admit().await?;
        let (turn_tx, turn_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        self.submit(
            request_id.to_string(),
            Op::new(OpKind::Terminal, admission, async move {
                if turn_tx.send(()).is_ok() {
                    let _ = done_rx.await;
                }
            }),
        );
        if turn_rx.await.is_err() {
            warn!(
                event_name = "usage_lane_turn_dropped",
                log_type = "ops",
                request_id,
                fallback = "continue_without_turn",
                "usage lane turn was dropped before it started"
            );
        }
        Some(LaneTurn { _done: done_tx })
    }
}

/// Holds a request lane until dropped.
pub(super) struct LaneTurn {
    _done: oneshot::Sender<()>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    #[tokio::test]
    async fn runs_one_requests_operations_in_order_and_others_concurrently() {
        let lanes = RequestLanes::new(16);
        let log = Arc::new(Mutex::new(Vec::new()));
        let (release_tx, release_rx) = oneshot::channel::<()>();
        let blocked_log = Arc::clone(&log);
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Pending, lanes.try_admit().unwrap(), async move {
                let _ = release_rx.await;
                blocked_log.lock().unwrap().push("a1");
            }),
        );
        let second = Arc::clone(&log);
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Terminal, lanes.try_admit().unwrap(), async move {
                second.lock().unwrap().push("a2");
            }),
        );
        let other = Arc::clone(&log);
        lanes.submit(
            "b".into(),
            Op::new(OpKind::Terminal, lanes.try_admit().unwrap(), async move {
                other.lock().unwrap().push("b1");
            }),
        );
        settle().await;
        assert_eq!(*log.lock().unwrap(), vec!["b1"]);
        release_tx.send(()).unwrap();
        settle().await;
        assert_eq!(*log.lock().unwrap(), vec!["b1", "a1", "a2"]);
        assert_eq!(lanes.admitted(), 0);
        assert_eq!(lanes.stats.active_lanes.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn queued_intermediates_coalesce_but_terminals_do_not() {
        let lanes = RequestLanes::new(16);
        let log = Arc::new(Mutex::new(Vec::new()));
        let (release_tx, release_rx) = oneshot::channel::<()>();
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Terminal, lanes.try_admit().unwrap(), async move {
                let _ = release_rx.await;
            }),
        );
        for (kind, label) in [
            (OpKind::Pending, "pending-old"),
            (OpKind::Pending, "pending-new"),
            (OpKind::FirstByte, "first-byte"),
            (OpKind::Streaming, "streaming-late"),
            (OpKind::Terminal, "terminal-1"),
            (OpKind::Terminal, "terminal-2"),
        ] {
            let log = Arc::clone(&log);
            lanes.submit(
                "a".into(),
                Op::new(kind, lanes.try_admit().unwrap(), async move {
                    log.lock().unwrap().push(label);
                }),
            );
        }
        release_tx.send(()).unwrap();
        settle().await;
        assert_eq!(
            *log.lock().unwrap(),
            vec!["pending-new", "first-byte", "terminal-1", "terminal-2"]
        );
        assert_eq!(lanes.stats.coalesced_total.load(Ordering::Acquire), 2);
        assert_eq!(
            lanes.admitted(),
            0,
            "coalesced operations release admission"
        );
    }

    #[tokio::test]
    async fn exhausted_admission_drops_intermediates_and_close_rejects_terminals() {
        let lanes = RequestLanes::new(1);
        let held = lanes.try_admit().unwrap();
        assert!(lanes.try_admit().is_none());
        assert_eq!(lanes.stats.overflow_total.load(Ordering::Acquire), 1);
        drop(held);
        lanes.close();
        assert!(lanes.admit().await.is_none());
    }

    #[tokio::test]
    async fn a_panicking_operation_does_not_stall_its_lane() {
        let lanes = RequestLanes::new(4);
        let ran = Arc::new(AtomicUsize::new(0));
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Pending, lanes.try_admit().unwrap(), async {
                panic!("boom");
            }),
        );
        let after = Arc::clone(&ran);
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Terminal, lanes.try_admit().unwrap(), async move {
                after.fetch_add(1, Ordering::AcqRel);
            }),
        );
        settle().await;
        assert_eq!(ran.load(Ordering::Acquire), 1);
        assert_eq!(lanes.admitted(), 0);
    }

    #[tokio::test]
    async fn a_turn_blocks_later_operations_until_released() {
        let lanes = RequestLanes::new(4);
        let turn = lanes.turn("a").await.expect("turn");
        let ran = Arc::new(AtomicUsize::new(0));
        let after = Arc::clone(&ran);
        lanes.submit(
            "a".into(),
            Op::new(OpKind::Terminal, lanes.try_admit().unwrap(), async move {
                after.fetch_add(1, Ordering::AcqRel);
            }),
        );
        settle().await;
        assert_eq!(ran.load(Ordering::Acquire), 0);
        drop(turn);
        settle().await;
        assert_eq!(ran.load(Ordering::Acquire), 1);
    }
}
