use aether_db::DataLayerError;
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::data::GatewayDataState;

use super::{UsageCleanupSettings, UsageCleanupWindow};

pub(super) async fn system_config_bool(
    data: &GatewayDataState,
    key: &str,
    default: bool,
) -> Result<bool, DataLayerError> {
    let value = data.find_system_config_value(key).await?;
    Ok(crate::handlers::shared::system_config_bool(
        value.as_ref(),
        default,
    ))
}

/// A non-negative integer stored as a number or numeric string.
async fn system_config_unsigned(
    data: &GatewayDataState,
    key: &str,
) -> Result<Option<u64>, DataLayerError> {
    Ok(match data.find_system_config_value(key).await? {
        Some(Value::Number(value)) => value.as_u64(),
        Some(Value::String(value)) => value.trim().parse().ok(),
        _ => None,
    })
}

pub(super) async fn system_config_u64(
    data: &GatewayDataState,
    key: &str,
    default: u64,
) -> Result<u64, DataLayerError> {
    Ok(system_config_unsigned(data, key).await?.unwrap_or(default))
}

pub(super) async fn system_config_usize(
    data: &GatewayDataState,
    key: &str,
    default: usize,
) -> Result<usize, DataLayerError> {
    let value = system_config_unsigned(data, key).await?;
    Ok(value
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(default))
}

pub(super) async fn pending_cleanup_timeout_minutes(
    data: &GatewayDataState,
) -> Result<u64, DataLayerError> {
    system_config_u64(data, "pending_request_timeout_minutes", 10).await
}

pub(super) async fn pending_cleanup_batch_size(
    data: &GatewayDataState,
) -> Result<usize, DataLayerError> {
    Ok(system_config_usize(data, "cleanup_batch_size", 1_000)
        .await?
        .clamp(1, 200))
}

pub(super) async fn usage_cleanup_settings(
    data: &GatewayDataState,
) -> Result<UsageCleanupSettings, DataLayerError> {
    Ok(UsageCleanupSettings {
        detail_retention_days: system_config_u64(data, "detail_log_retention_days", 7).await?,
        compressed_retention_days: system_config_u64(data, "compressed_log_retention_days", 30)
            .await?,
        header_retention_days: system_config_u64(data, "header_retention_days", 90).await?,
        log_retention_days: system_config_u64(data, "log_retention_days", 365).await?,
        batch_size: system_config_usize(data, "cleanup_batch_size", 1_000)
            .await?
            .max(1),
        auto_delete_expired_keys: system_config_bool(data, "auto_delete_expired_keys", false)
            .await?,
    })
}

pub(super) fn usage_cleanup_window(
    now_utc: DateTime<Utc>,
    settings: UsageCleanupSettings,
) -> UsageCleanupWindow {
    usage_cleanup_window_with_override(now_utc, settings, None)
}

pub(super) fn usage_cleanup_window_with_override(
    now_utc: DateTime<Utc>,
    settings: UsageCleanupSettings,
    override_older_than: Option<chrono::Duration>,
) -> UsageCleanupWindow {
    let minutes = |days: u64| chrono::Duration::days(i64::try_from(days).unwrap_or(i64::MAX));
    let policy = UsageCleanupWindow {
        detail_cutoff: now_utc - minutes(settings.detail_retention_days),
        compressed_cutoff: now_utc - minutes(settings.compressed_retention_days),
        header_cutoff: now_utc - minutes(settings.header_retention_days),
        log_cutoff: now_utc - minutes(settings.log_retention_days),
    };
    let Some(override_duration) = override_older_than else {
        return policy;
    };
    let manual_cutoff = now_utc - override_duration;
    UsageCleanupWindow {
        detail_cutoff: policy.detail_cutoff.min(manual_cutoff),
        compressed_cutoff: policy.compressed_cutoff.min(manual_cutoff),
        header_cutoff: policy.header_cutoff.min(manual_cutoff),
        log_cutoff: policy.log_cutoff.min(manual_cutoff),
    }
}
