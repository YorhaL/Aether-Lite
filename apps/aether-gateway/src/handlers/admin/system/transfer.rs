//! Narrow entry points into the legacy system import/export engine, used by the
//! native `/api/admin/system/{config,users,data}/{export,import}` routes until
//! the engine itself is rewritten.

use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::Value;

use crate::handlers::admin::request::{AdminAppState, SystemExportMode};
use crate::{AppState, GatewayError};

#[derive(Debug, Clone, Copy)]
pub(crate) enum SystemTransferKind {
    Config,
    Users,
    Data,
}

pub(crate) async fn export_system_data(
    state: &AppState,
    kind: SystemTransferKind,
) -> Result<Value, GatewayError> {
    let state = AdminAppState::new(state);
    let mode = SystemExportMode::InteractiveDownload;
    match kind {
        SystemTransferKind::Config => state.build_admin_system_config_export_payload(mode).await,
        SystemTransferKind::Users => state.build_admin_system_users_export_payload(mode).await,
        SystemTransferKind::Data => state.build_admin_system_data_export_payload(mode).await,
    }
}

pub(crate) async fn import_system_data(
    state: &AppState,
    kind: SystemTransferKind,
    body: &Bytes,
    operator_id: Option<&str>,
) -> Result<Result<Value, (StatusCode, Value)>, GatewayError> {
    let state = AdminAppState::new(state);
    match kind {
        SystemTransferKind::Config => state.import_admin_system_config(body).await,
        SystemTransferKind::Users => state.import_admin_system_users(body, operator_id).await,
        SystemTransferKind::Data => state.import_admin_system_data(body, operator_id).await,
    }
}
