use super::{unix_secs_to_rfc3339, AppState};
use crate::api::wallet::WalletSummary;
use crate::handlers::shared::round_to;
use aether_db::repository::usage::UsageSettledCostSummaryQuery;
use aether_db::repository::wallet::stored_timestamp_unix_secs;
use chrono::{TimeZone, Utc};
use serde_json::json;

const WALLET_USAGE_TIMEZONE: &str = "Asia/Shanghai";

/// The balance block shared by the dashboard and CC Switch.
fn build_wallet_balance_payload(
    wallet: Option<&aether_db::repository::wallet::StoredWalletSnapshot>,
) -> serde_json::Value {
    let summary = WalletSummary::from(wallet);
    json!({
        "unlimited": summary.unlimited,
        "limit_mode": summary.limit_mode,
        "balance": summary.balance,
        "wallet_balance": summary.balance,
        "total_available_balance": (!summary.unlimited).then_some(summary.balance),
        "currency": summary.currency,
        "wallet": summary,
    })
}

pub(in crate::handlers::public::support) async fn build_wallet_balance_payload_for_user(
    _state: &AppState,
    _user_id: &str,
    wallet: Option<&aether_db::repository::wallet::StoredWalletSnapshot>,
) -> serde_json::Value {
    build_wallet_balance_payload(wallet)
}

pub(in crate::handlers::public::support) async fn build_wallet_balance_payload_for_auth_scope(
    _state: &AppState,
    _user_id: &str,
    _api_key_is_standalone: bool,
    wallet: Option<&aether_db::repository::wallet::StoredWalletSnapshot>,
) -> serde_json::Value {
    build_wallet_balance_payload(wallet)
}

fn wallet_today_usage_window() -> Result<(String, String, u64, u64), String> {
    let offset = chrono::FixedOffset::east_opt(8 * 3600)
        .ok_or_else(|| "wallet usage timezone is invalid".to_string())?;
    let today = Utc::now().with_timezone(&offset).date_naive();
    let local_start_naive = today
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| "wallet today start is invalid".to_string())?;
    let local_start = offset
        .from_local_datetime(&local_start_naive)
        .single()
        .ok_or_else(|| "wallet today local start is ambiguous".to_string())?;
    let local_end = local_start + chrono::Duration::days(1);
    Ok((
        today.to_string(),
        WALLET_USAGE_TIMEZONE.to_string(),
        local_start.timestamp().max(0) as u64,
        local_end.timestamp().max(0) as u64,
    ))
}

async fn build_wallet_live_today_usage_payload_for_auth_scope(
    state: &AppState,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
) -> Result<Option<serde_json::Value>, String> {
    if !state.has_usage_data_reader() {
        return Ok(None);
    }
    let (date, timezone, start_unix_secs, end_unix_secs) = wallet_today_usage_window()?;
    let summary = state
        .summarize_usage_settled_cost(&UsageSettledCostSummaryQuery {
            created_from_unix_secs: start_unix_secs,
            created_until_unix_secs: end_unix_secs,
            user_id: user_id.map(ToOwned::to_owned),
            api_key_id: api_key_id.map(ToOwned::to_owned),
        })
        .await
        .map_err(|err| format!("today usage lookup failed: {err:?}"))?;
    Ok(Some(json!({
        "date": date,
        "timezone": timezone,
        "total_cost": round_to(summary.total_cost_usd, 6),
        "total_requests": summary.total_requests,
        "input_tokens": summary.input_tokens,
        "output_tokens": summary.output_tokens,
        "cache_creation_tokens": summary.cache_creation_tokens,
        "cache_read_tokens": summary.cache_read_tokens,
        "first_finalized_at": summary.first_finalized_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "last_finalized_at": summary.last_finalized_at_unix_secs.and_then(unix_secs_to_rfc3339),
        "aggregated_at": Utc::now().to_rfc3339(),
        "is_today": true,
    })))
}

pub(in crate::handlers::public::support) async fn build_wallet_live_today_usage_payload_for_user(
    state: &AppState,
    user_id: &str,
) -> Result<Option<serde_json::Value>, String> {
    build_wallet_live_today_usage_payload_for_auth_scope(state, Some(user_id), None).await
}

pub(in crate::handlers::public::support) async fn build_wallet_live_today_usage_payload_for_api_key(
    state: &AppState,
    api_key_id: &str,
) -> Result<Option<serde_json::Value>, String> {
    build_wallet_live_today_usage_payload_for_auth_scope(state, None, Some(api_key_id)).await
}
