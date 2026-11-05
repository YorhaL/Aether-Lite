use super::data::GatewayDataState;
use super::error::GatewayError;

mod admin_types;
mod app;
mod bootstrap_admin;
mod cache;
mod catalog;
mod catalog_credentials;

mod core;
mod cors;
mod integrations;
mod oauth;
mod routing_profiles;
mod runtime;

mod transport_snapshots;
mod types;

pub(crate) use self::admin_types::AdminSecurityBlacklistEntry;
pub use self::app::AppState;
pub(crate) use self::app::{
    upstream_target_gate_auto_limit, upstream_target_gate_limit_from_env,
    FrontdoorRuntimeGuardConfig, REQUEST_BODY_BUFFER_PERMIT_BYTES,
};
pub(crate) use self::cache::{
    CachedProviderTransportSnapshot, ProviderTransportSnapshotFlight,
    ProviderTransportSnapshotFlightResult, AUTH_API_KEY_LAST_USED_MAX_ENTRIES,
    AUTH_API_KEY_LAST_USED_TTL, PROVIDER_TRANSPORT_SNAPSHOT_CACHE_MAX_ENTRIES,
    PROVIDER_TRANSPORT_SNAPSHOT_CACHE_STALE_TTL, PROVIDER_TRANSPORT_SNAPSHOT_CACHE_TTL,
};
pub use self::cors::FrontdoorCorsConfig;
pub(crate) use self::types::{
    GatewayUserPreferenceView, GatewayUserSessionView, LocalExecutionRuntimeMissDiagnostic,
    LocalMutationOutcome, LocalProviderDeleteTaskState,
};
pub(crate) use super::provider_transport::ProviderTransportSnapshotCacheKey;

#[cfg(test)]
mod testing;
