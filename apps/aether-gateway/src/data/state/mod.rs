use std::collections::BTreeMap;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::RwLock;

use super::auth::GatewayAuthApiKeySnapshot;
use super::candidates::{read_request_candidate_trace, RequestCandidateTrace};
use super::config::GatewayDataConfig;
use super::decision_trace::{read_decision_trace, DecisionTrace};
use crate::provider_transport::{
    read_provider_transport_snapshot, GatewayProviderTransportSnapshot,
};
use aether_common::cache::ExpiringMap;
use aether_db::repository::announcements::{
    AnnouncementListQuery, CreateAnnouncementRecord, StoredAnnouncement, StoredAnnouncementPage,
    UpdateAnnouncementRecord,
};
use aether_db::repository::audit::RequestAuditBundle;
use aether_db::repository::auth::{
    AuthApiKeyLookupKey, AuthApiKeyReadRepository, StoredAuthApiKeyExportRecord,
    StoredAuthApiKeySnapshot,
};
use aether_db::repository::background_tasks::{
    BackgroundTaskListQuery, BackgroundTaskSummary, StoredBackgroundTaskEvent,
    StoredBackgroundTaskRun, StoredBackgroundTaskRunPage, UpsertBackgroundTaskEvent,
    UpsertBackgroundTaskRun,
};
use aether_db::repository::billing::StoredBillingModelContext;
use aether_db::repository::candidate_selection::{
    MinimalCandidateSelectionReadRepository, StoredApiFormatCandidateRowsQuery,
    StoredMinimalCandidateSelectionRow, StoredRequestedModelCandidateRowsQuery,
};
use aether_db::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateWriteRepository, StoredRequestCandidate,
    UpsertRequestCandidateRecord,
};
use aether_db::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, CreateAdminGlobalModelRecord,
    PublicCatalogModelListQuery, PublicCatalogModelSearchQuery, PublicGlobalModelQuery,
    StoredAdminGlobalModel, StoredAdminGlobalModelPage, StoredAdminProviderModel,
    StoredProviderActiveGlobalModel, StoredProviderModelStats, StoredPublicCatalogModel,
    StoredPublicGlobalModel, StoredPublicGlobalModelPage, UpdateAdminGlobalModelRecord,
    UpsertAdminProviderModelRecord,
};
use aether_db::repository::management_tokens::{
    CreateManagementTokenRecord, ManagementTokenListQuery, RegenerateManagementTokenSecret,
    StoredManagementToken, StoredManagementTokenListPage, StoredManagementTokenWithUser,
    UpdateManagementTokenRecord,
};
use aether_db::repository::oauth_providers::{
    StoredOAuthProviderConfig, UpsertOAuthProviderConfigRecord,
};
use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, ProviderCatalogKeyHealthStateUpdate,
    ProviderCatalogKeyListQuery, ProviderCatalogKeyRuntimeMetadataUpdate,
    ProviderCatalogReadRepository, StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
    StoredProviderCatalogKeyMaintenanceSummary, StoredProviderCatalogKeyPage,
    StoredProviderCatalogKeyStats, StoredProviderCatalogProvider,
};
use aether_db::repository::routing_profiles::RoutingGroupReadRepository;
use aether_db::repository::settlement::{StoredUsageSettlement, UsageSettlementInput};
pub(crate) use aether_db::repository::system::{AdminSystemStats, StoredSystemConfigEntry};
use aether_db::repository::usage::{
    ApiKeyLastUsedDelta, ManagementTokenCounterDelta, PendingUsageCleanupSummary,
    StoredRequestUsageAudit, StoredUsageDailyActualCostRollup, UpsertUsageRecord,
    UsageDailyActualCostRollupQuery,
};
use aether_db::repository::users::{
    StoredUserAuthRecord, StoredUserExportRow, StoredUserOAuthLinkSummary, StoredUserSummary,
};
pub(crate) use aether_db::repository::users::{
    StoredUserPreferenceRecord, StoredUserSessionRecord,
};
use aether_db::repository::wallet::{
    AdjustWalletBalanceInput, AdminWalletListQuery, StoredAdminWalletListPage,
    StoredWalletSnapshot, WalletLookupKey,
};
use aether_db::{DataLayerError, DatabaseMaintenanceSummary, PostgresBackend};
use aether_runtime_state::{RuntimeQueueStore, RuntimeState};

#[doc(hidden)]
#[derive(Clone, Default)]
pub struct GatewayDataState {
    config: GatewayDataConfig,
    postgres: Option<PostgresBackend>,
    backend_identity: Option<Arc<()>>,
    #[cfg(test)]
    admission_test_policies: Arc<
        RwLock<
            std::collections::HashMap<
                aether_db::repository::admission::AdmissionPolicyScope,
                aether_db::repository::admission::StoredAdmissionPolicy,
            >,
        >,
    >,
    auth_api_key_reader: Option<Arc<dyn AuthApiKeyReadRepository>>,
    minimal_candidate_selection_reader: Option<Arc<dyn MinimalCandidateSelectionReadRepository>>,
    request_candidate_reader: Option<Arc<dyn RequestCandidateReadRepository>>,
    provider_catalog_reader: Option<Arc<dyn ProviderCatalogReadRepository>>,
    routing_group_reader: Option<Arc<dyn RoutingGroupReadRepository>>,
    usage_worker_queue: Option<Arc<dyn RuntimeQueueStore>>,
    daily_usage_runtime_state: Option<Arc<RuntimeState>>,
    system_config_values: Option<Arc<RwLock<BTreeMap<String, StoredSystemConfigEntry>>>>,
    system_config_value_cache: Arc<SystemConfigValueCacheState>,
    billing_model_context_cache: Arc<BillingModelContextCacheState>,
}

pub(super) struct SystemConfigValueCacheState {
    pub(super) entries: ExpiringMap<String, Option<serde_json::Value>>,
    pub(super) inflight: std::sync::Mutex<HashMap<String, Arc<SystemConfigValueInflightState>>>,
    pub(super) mutation: std::sync::Mutex<()>,
    pub(super) admission: Arc<tokio::sync::Semaphore>,
}

pub(super) struct SystemConfigValueInflightState {
    pub(super) notify: Arc<tokio::sync::Notify>,
    pub(super) completion: OnceLock<SystemConfigValueInflightCompletion>,
}

#[derive(Clone)]
pub(super) enum SystemConfigValueInflightCompletion {
    Loaded,
    Failed(DataLayerError),
    Cancelled,
    Invalidated,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum BillingModelContextCacheKey {
    ByModelId {
        provider_id: String,
        provider_api_key_id: Option<String>,
        model_id: String,
    },
    ByGlobalModelName {
        provider_id: String,
        provider_api_key_id: Option<String>,
        global_model_name: String,
    },
}

pub(super) struct BillingModelContextCacheState {
    pub(super) entries: ExpiringMap<BillingModelContextCacheKey, Option<StoredBillingModelContext>>,
    pub(super) inflight: std::sync::Mutex<
        HashMap<BillingModelContextCacheKey, Arc<BillingModelContextInflightState>>,
    >,
    pub(super) epoch: std::sync::atomic::AtomicU64,
    pub(super) mutation: std::sync::Mutex<()>,
    pub(super) admission: Arc<tokio::sync::Semaphore>,
}

pub(super) struct BillingModelContextInflightState {
    pub(super) epoch: u64,
    pub(super) completion: std::sync::OnceLock<Result<(), DataLayerError>>,
    pub(super) notify: tokio::sync::Notify,
}

impl fmt::Debug for GatewayDataState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GatewayDataState")
            .field("config", &self.config)
            .field("has_postgres", &self.postgres.is_some())
            .field("has_usage_worker_queue", &self.usage_worker_queue.is_some())
            .field(
                "has_system_config_values",
                &self.system_config_values.is_some(),
            )
            .finish()
    }
}

macro_rules! pg_delegate {
    ($(
        $(#[$meta:meta])*
        $fn_name:ident ( $($arg:ident : $ty:ty),* $(,)? ) -> $ret:ty
            => $repo:ident . $target:ident ( $($pass:expr),* $(,)? ) else $fallback:expr ;
    )*) => {
        impl GatewayDataState {
            $(
                $(#[$meta])*
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<$ret, DataLayerError> {
                    match self.pg().map(aether_db::PostgresBackend::$repo) {
                        Some(repo) => repo.$target($($pass),*).await,
                        None => $fallback,
                    }
                }
            )*
        }
    };
}

mod auth;
pub(crate) use admission::{GatewayAuthApiKeyExportRecord, GatewayUserGroup};
pub(crate) use auth::GatewayUserGroupPolicySets;
mod admission;
mod auth_api_key_cache;
mod candidate_cache;
mod catalog;
mod core;
mod integrations;
mod models;
mod provider_catalog_cache;
mod request_candidate_cache;
mod routing_group_cache;
mod routing_profiles;
mod runtime;

#[cfg(test)]
mod testing;
