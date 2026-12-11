//! `/api/admin/wallets`: wallet listing, detail and manual balance adjustment.

use aether_db::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use axum::body::Bytes;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::Json;
use serde_json::{json, Value};

use super::support::{
    bad_request, not_found, parse_json, service_unavailable, AdminPath, AdminResult,
};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::{
    attach_admin_audit_response, query_param_value, unix_secs_to_rfc3339,
};
use crate::{AppState, GatewayError};

const LIST: AdminRouteSpec = AdminRouteSpec::new("wallets_manage", "list_wallets", "admin:wallets");
const DETAIL: AdminRouteSpec =
    AdminRouteSpec::new("wallets_manage", "wallet_detail", "admin:wallets");
const ADJUST: AdminRouteSpec =
    AdminRouteSpec::new("wallets_manage", "adjust_balance", "admin:wallets");

const DATA_UNAVAILABLE_DETAIL: &str = "Admin wallets data unavailable";
const WALLET_NOT_FOUND_DETAIL: &str = "Wallet not found";

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get("/api/admin/wallets/", LIST, list_wallets)
        .get("/api/admin/wallets/{wallet_id}", DETAIL, wallet_detail)
        .post(
            "/api/admin/wallets/{wallet_id}/adjust",
            ADJUST,
            adjust_balance,
        )
}

async fn list_wallets(State(state): State<AppState>, admin: AdminContext) -> AdminResult {
    let query = admin.query_string();
    let limit = match parse_limit(query) {
        Ok(value) => value,
        Err(detail) => return Ok(bad_request(detail)),
    };
    let offset = match query_param_value(query, "offset") {
        None => 0,
        Some(value) => match value.parse::<usize>() {
            Ok(value) => value,
            Err(_) => return Ok(bad_request("offset must be a non-negative integer")),
        },
    };
    let owner_type = match query_param_value(query, "owner_type") {
        Some(value) if value.eq_ignore_ascii_case("user") => Some("user"),
        Some(value) if value.eq_ignore_ascii_case("api_key") => Some("api_key"),
        _ => None,
    };
    let user_id = query_param_value(query, "user_id");
    let status = query_param_value(query, "status");

    let (wallets, total) = state
        .list_admin_wallets(
            user_id.as_deref(),
            status.as_deref(),
            owner_type,
            limit,
            offset,
        )
        .await?;
    let items = wallets
        .into_iter()
        .map(|wallet| {
            let (owner_type, owner_name) = owner_from_fields(
                wallet.user_id.as_deref(),
                wallet.user_name,
                wallet.api_key_id.as_deref(),
                wallet.api_key_name,
            );
            let unlimited = wallet.limit_mode.eq_ignore_ascii_case("unlimited");
            json!({
                "id": wallet.id,
                "user_id": wallet.user_id,
                "api_key_id": wallet.api_key_id,
                "owner_type": owner_type,
                "owner_name": owner_name,
                "balance": wallet.balance,
                "currency": wallet.currency,
                "status": wallet.status,
                "limit_mode": wallet.limit_mode,
                "unlimited": unlimited,
                "total_consumed": wallet.total_consumed,
                "created_at": wallet.created_at_unix_ms.and_then(unix_secs_to_rfc3339),
                "updated_at": wallet.updated_at_unix_secs.and_then(unix_secs_to_rfc3339),
            })
        })
        .collect::<Vec<_>>();

    Ok(Json(json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    }))
    .into_response())
}

async fn wallet_detail(
    State(state): State<AppState>,
    AdminPath(wallet_id): AdminPath<String>,
) -> AdminResult {
    let Some(wallet) = state
        .find_wallet(WalletLookupKey::WalletId(&wallet_id))
        .await?
    else {
        return Ok(not_found(WALLET_NOT_FOUND_DETAIL));
    };
    Ok(Json(wallet_summary_payload(&state, &wallet).await?).into_response())
}

#[derive(Debug, serde::Deserialize)]
struct AdjustBalanceRequest {
    amount_usd: f64,
}

async fn adjust_balance(
    State(state): State<AppState>,
    AdminPath(wallet_id): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    let payload = match parse_json::<AdjustBalanceRequest>(&body, "请求体格式无效") {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let amount_usd = payload.amount_usd;
    if !amount_usd.is_finite() || amount_usd == 0.0 {
        return Ok(bad_request("amount_usd 不能为 0，且必须为有限数字"));
    }
    if state
        .find_wallet(WalletLookupKey::WalletId(&wallet_id))
        .await?
        .is_none()
    {
        return Ok(not_found(WALLET_NOT_FOUND_DETAIL));
    }
    let Some(wallet) = state
        .admin_adjust_wallet_balance(&wallet_id, amount_usd)
        .await?
    else {
        return Ok(if state.has_wallet_data_writer() {
            not_found(WALLET_NOT_FOUND_DETAIL)
        } else {
            service_unavailable(DATA_UNAVAILABLE_DETAIL)
        });
    };
    let response = Json(json!({
        "wallet": wallet_summary_payload(&state, &wallet).await?,
    }))
    .into_response();
    Ok(attach_admin_audit_response(
        response,
        "admin_wallet_balance_adjusted",
        "adjust_wallet_balance",
        "wallet",
        &wallet_id,
    ))
}

fn parse_limit(query: Option<&str>) -> Result<usize, &'static str> {
    const INVALID: &str = "limit must be an integer between 1 and 200";
    match query_param_value(query, "limit") {
        None => Ok(50),
        Some(value) => value
            .parse::<usize>()
            .ok()
            .filter(|limit| (1..=200).contains(limit))
            .ok_or(INVALID),
    }
}

/// Fallback display name for an API-key owned wallet without a key name.
fn api_key_display_name(api_key_id: &str) -> String {
    format!("Key-{}", api_key_id.chars().take(8).collect::<String>())
}

fn owner_from_fields(
    user_id: Option<&str>,
    user_name: Option<String>,
    api_key_id: Option<&str>,
    api_key_name: Option<String>,
) -> (&'static str, Option<String>) {
    match (user_id, api_key_id) {
        (Some(_), _) => ("user", user_name),
        (None, Some(api_key_id)) => (
            "api_key",
            Some(
                api_key_name
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| api_key_display_name(api_key_id)),
            ),
        ),
        (None, None) => ("orphaned", None),
    }
}

async fn wallet_summary_payload(
    state: &AppState,
    wallet: &StoredWalletSnapshot,
) -> Result<Value, GatewayError> {
    let (owner_type, owner_name) = if let Some(user_id) = wallet.user_id.as_deref() {
        let user = state.find_user_auth_by_id(user_id).await?;
        ("user", user.map(|record| record.username))
    } else if let Some(api_key_id) = wallet.api_key_id.as_deref() {
        let api_key_name = state
            .data
            .list_auth_api_key_snapshots_by_ids(&[api_key_id.to_string()])
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?
            .into_iter()
            .find(|snapshot| snapshot.api_key_id == api_key_id)
            .and_then(|snapshot| snapshot.api_key_name);
        owner_from_fields(None, None, Some(api_key_id), api_key_name)
    } else {
        ("orphaned", None)
    };
    Ok(json!({
        "id": wallet.id,
        "user_id": wallet.user_id,
        "api_key_id": wallet.api_key_id,
        "owner_type": owner_type,
        "owner_name": owner_name,
        "balance": wallet.balance,
        "currency": wallet.currency,
        "status": wallet.status,
        "limit_mode": wallet.limit_mode,
        "unlimited": wallet.limit_mode.eq_ignore_ascii_case("unlimited"),
        "total_consumed": wallet.total_consumed,
        "created_at": Value::Null,
        "updated_at": unix_secs_to_rfc3339(wallet.updated_at_unix_secs),
    }))
}
