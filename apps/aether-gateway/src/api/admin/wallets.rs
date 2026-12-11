//! `/api/admin/wallets`: wallet listing, detail and manual balance adjustment.

use aether_db::repository::wallet::{
    AdjustWalletBalanceInput, AdminWallet, AdminWalletFilter, SqlxWalletRepository,
};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::handlers::shared::attach_admin_audit_response;
use crate::AppState;

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("wallets_manage", kind, "admin:wallets")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    routes
        .get("/api/admin/wallets/", spec("list_wallets"), list_wallets)
        .get(
            "/api/admin/wallets/{wallet_id}",
            spec("wallet_detail"),
            wallet_detail,
        )
        .post(
            "/api/admin/wallets/{wallet_id}/adjust",
            spec("adjust_balance"),
            adjust_balance,
        )
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default = "default_limit", deserialize_with = "limit")]
    limit: i64,
    #[serde(default, deserialize_with = "offset")]
    offset: i64,
    #[serde(default, deserialize_with = "owner_type")]
    owner_type: Option<String>,
    user_id: Option<String>,
    status: Option<String>,
}

fn default_limit() -> i64 {
    50
}

fn limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    de::checked(
        deserializer,
        |limit| (1..=200).contains(limit),
        "limit must be an integer between 1 and 200",
    )
}

fn offset<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    de::checked(
        deserializer,
        |offset| *offset >= 0,
        "offset must be a non-negative integer",
    )
}

/// Unknown owner types do not filter.
fn owner_type<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = String::deserialize(deserializer)?.to_ascii_lowercase();
    Ok(matches!(value.as_str(), "user" | "api_key").then_some(value))
}

#[derive(Serialize)]
struct WalletPage {
    items: Vec<AdminWallet>,
    total: i64,
    limit: i64,
    offset: i64,
}

async fn list_wallets(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<WalletPage>> {
    let filter = AdminWalletFilter {
        user_id: query.user_id,
        status: query.status,
        owner_type: query.owner_type,
    };
    let (items, total) = state
        .db()?
        .wallets()
        .list_admin(&filter, query.limit, query.offset)
        .await?;
    Ok(Json(WalletPage {
        items,
        total,
        limit: query.limit,
        offset: query.offset,
    }))
}

/// Single-wallet views have always reported `created_at: null`.
async fn find_wallet(wallets: &SqlxWalletRepository, id: &str) -> ApiResult<AdminWallet> {
    let wallet = wallets.find_admin(id).await?;
    let wallet = wallet.ok_or_else(|| ApiError::not_found("Wallet not found"))?;
    Ok(AdminWallet {
        created_at: None,
        ..wallet
    })
}

async fn wallet_detail(
    State(state): State<AppState>,
    Path(wallet_id): Path<String>,
) -> ApiResult<Json<AdminWallet>> {
    Ok(Json(find_wallet(&state.db()?.wallets(), &wallet_id).await?))
}

#[derive(Deserialize)]
struct AdjustBalance {
    amount_usd: f64,
}

impl JsonBody for AdjustBalance {
    const INVALID: &'static str = "请求体格式无效";
}

async fn adjust_balance(
    State(state): State<AppState>,
    Path(wallet_id): Path<String>,
    Json(body): Json<AdjustBalance>,
) -> ApiResult<Response> {
    if !body.amount_usd.is_finite() || body.amount_usd == 0.0 {
        return Err(ApiError::bad_request(
            "amount_usd 不能为 0，且必须为有限数字",
        ));
    }
    let wallets = state.db()?.wallets();
    let adjusted = wallets
        .adjust_wallet_balance(AdjustWalletBalanceInput {
            wallet_id: wallet_id.clone(),
            amount_usd: body.amount_usd,
            clamp_deduction_to_available_balance: false,
            batch_context: None,
        })
        .await?;
    if adjusted.is_none() {
        return Err(ApiError::not_found("Wallet not found"));
    }
    state.invalidate_auth_context_cache();
    let wallet = find_wallet(&wallets, &wallet_id).await?;
    Ok(attach_admin_audit_response(
        Json(json!({ "wallet": wallet })).into_response(),
        "admin_wallet_balance_adjusted",
        "adjust_wallet_balance",
        "wallet",
        &wallet_id,
    ))
}
