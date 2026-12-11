//! The signed-in user's wallet under `/api/me/wallet`, and the one
//! `WalletSummary` shape every user-facing payload (`/api/auth/me` billing,
//! usage, dashboard, CC Switch) builds from.

use aether_db::repository::wallet::StoredWalletSnapshot;
use axum::extract::State;
use axum::routing::MethodFilter;
use chrono::{DateTime, Utc};
use serde::Serialize;
use ts_rs::TS;

use super::http::{ApiResult, Json};
use super::public::{LocalUser, PublicRouteSpec, PublicRoutes};
use crate::AppState;

/// A user's wallet; users without one see an empty, finite USD wallet.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
pub(crate) struct WalletSummary {
    pub(crate) id: Option<String>,
    pub(crate) balance: f64,
    pub(crate) currency: String,
    pub(crate) status: String,
    #[ts(type = "'finite' | 'unlimited'")]
    pub(crate) limit_mode: String,
    pub(crate) unlimited: bool,
    pub(crate) total_consumed: f64,
    pub(crate) updated_at: Option<DateTime<Utc>>,
}

impl From<Option<&StoredWalletSnapshot>> for WalletSummary {
    fn from(wallet: Option<&StoredWalletSnapshot>) -> Self {
        let Some(wallet) = wallet else {
            return Self {
                id: None,
                balance: 0.0,
                currency: "USD".to_owned(),
                status: "active".to_owned(),
                limit_mode: "finite".to_owned(),
                unlimited: false,
                total_consumed: 0.0,
                updated_at: None,
            };
        };
        Self {
            id: Some(wallet.id.clone()),
            balance: wallet.balance,
            currency: wallet.currency.clone(),
            status: wallet.status.clone(),
            limit_mode: wallet.limit_mode.clone(),
            unlimited: wallet.limit_mode.eq_ignore_ascii_case("unlimited"),
            total_consumed: wallet.total_consumed,
            updated_at: i64::try_from(wallet.updated_at_unix_secs)
                .ok()
                .and_then(|secs| DateTime::from_timestamp(secs, 0)),
        }
    }
}

/// Contract types exported to `frontend/src/api/types`.
pub(crate) const API_TYPES: &[super::types::Export] = &[WalletSummary::export_all];

pub(crate) fn user_routes(routes: PublicRoutes) -> PublicRoutes {
    routes.handle(
        MethodFilter::GET,
        "/api/me/wallet",
        PublicRouteSpec::new("wallet", "detail", "user:wallet"),
        my_wallet,
    )
}

async fn my_wallet(
    State(state): State<AppState>,
    LocalUser(user): LocalUser,
) -> ApiResult<Json<WalletSummary>> {
    let wallet = state
        .read_wallet_snapshot_for_auth(&user.id, "", false)
        .await?;
    Ok(Json(WalletSummary::from(wallet.as_ref())))
}
