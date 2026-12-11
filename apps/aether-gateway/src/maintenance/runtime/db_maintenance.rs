use aether_db::DataLayerError;
use tracing::warn;

use crate::data::GatewayDataState;

use super::{system_config_bool, DB_MAINTENANCE_TABLES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DbMaintenanceRunSummary {
    pub(super) attempted: usize,
    pub(super) succeeded: usize,
}

pub(super) async fn perform_db_maintenance_once(
    data: &GatewayDataState,
) -> Result<DbMaintenanceRunSummary, DataLayerError> {
    if !data.has_database_maintenance_backend() {
        return Ok(DbMaintenanceRunSummary {
            attempted: 0,
            succeeded: 0,
        });
    }

    if !system_config_bool(data, "enable_db_maintenance", true).await? {
        return Ok(DbMaintenanceRunSummary {
            attempted: 0,
            succeeded: 0,
        });
    }

    let summary = data.run_database_maintenance(DB_MAINTENANCE_TABLES).await?;
    Ok(DbMaintenanceRunSummary {
        attempted: summary.attempted,
        succeeded: summary.succeeded,
    })
}
