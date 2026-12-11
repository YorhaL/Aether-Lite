use chrono::Utc;

use crate::data::GatewayDataState;
use aether_db::DataLayerError;

use super::{pending_cleanup_batch_size, pending_cleanup_timeout_minutes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PendingCleanupSummary {
    pub(crate) failed: usize,
    pub(crate) recovered: usize,
}

pub(crate) async fn cleanup_stale_pending_requests_once(
    data: &GatewayDataState,
) -> Result<PendingCleanupSummary, DataLayerError> {
    if !data.has_usage_writer() {
        return Ok(PendingCleanupSummary::default());
    }

    let timeout_minutes = pending_cleanup_timeout_minutes(data).await?;
    let batch_size = pending_cleanup_batch_size(data).await?;
    let now_unix_secs = Utc::now().timestamp().max(0) as u64;
    let cutoff_unix_secs = now_unix_secs.saturating_sub(timeout_minutes.saturating_mul(60));
    let summary = data
        .cleanup_stale_pending_requests(
            cutoff_unix_secs,
            now_unix_secs,
            timeout_minutes,
            batch_size,
        )
        .await?;

    Ok(PendingCleanupSummary {
        failed: summary.failed,
        recovered: summary.recovered,
    })
}
