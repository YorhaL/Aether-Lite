//! Small helpers shared by the runtime's components.

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

use aether_db::DataLayerError;
use futures_util::FutureExt;

use crate::UsageRuntimeConfig;

/// Exponential backoff for retries: `initial * 2^(attempts-1)`, capped at max.
pub(crate) fn retry_delay(config: &UsageRuntimeConfig, attempts: u64) -> Duration {
    let exponent = attempts.saturating_sub(1).min(16);
    let multiplier = 1_u64.checked_shl(exponent as u32).unwrap_or(u64::MAX);
    let delay_ms = config
        .enqueue_retry_initial_backoff_ms
        .saturating_mul(multiplier)
        .min(config.enqueue_retry_max_backoff_ms);
    Duration::from_millis(delay_ms.max(1))
}

/// Turns a panic inside a store call into an error so it cannot poison a task.
pub(crate) async fn catch_writer_panic<T, F>(
    operation: &'static str,
    future: F,
) -> Result<T, DataLayerError>
where
    F: Future<Output = Result<T, DataLayerError>>,
{
    AssertUnwindSafe(future)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| {
            Err(DataLayerError::UnexpectedValue(format!(
                "{operation} panicked"
            )))
        })
}

/// Rate-limits repetitive warnings: first eight, powers of two, every 1000th.
pub(crate) fn should_log_counter(value: u64) -> bool {
    value <= 8 || value.is_power_of_two() || value.is_multiple_of(1_000)
}

pub(crate) fn fnv_hash(bytes: &[u8]) -> u64 {
    const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
    const FNV_PRIME: u64 = 1_099_511_628_211;
    bytes.iter().fold(FNV_OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

pub(crate) fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn now_unix_secs() -> u64 {
    now_unix_ms() / 1_000
}
