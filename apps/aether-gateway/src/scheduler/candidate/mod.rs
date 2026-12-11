use self::selection::{
    collect_selectable_candidates_with_skip_reasons_and_ordering,
    collect_selectable_enumerated_candidates_with_skip_reasons,
};
use super::config::SchedulerOrderingConfig;
use super::state::SchedulerRuntimeState;

mod affinity;
mod enumeration;
mod ranking;
mod resolution;
mod runtime;
mod selection;

use aether_db::repository::candidate_selection::{
    StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_scheduler_core::{
    candidate_model_names, candidate_supports_required_capability, matches_model_mapping,
    normalize_api_format, resolve_provider_model_name, select_provider_model_name,
    ClientSessionAffinity, SchedulerMinimalCandidateSelectionCandidate,
};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(crate) use self::runtime::{
    select_with_auth_concurrency_wait, wait_for_auth_api_key_concurrency_retry,
};
pub(crate) use self::selection::{
    is_auth_api_key_concurrency_limit_skip_reason, SchedulerSkippedCandidate,
    API_KEY_CONCURRENCY_LIMIT_SKIP_REASON, AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
    LEGACY_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
};

use crate::data::auth::GatewayAuthApiKeySnapshot;
use crate::data::candidate_selection::MinimalCandidateSelectionRowSource;
use crate::GatewayError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequiredCapabilityMatchMode {
    Compatible,
    Exclusive,
}

pub(crate) fn is_exact_all_skipped_by_auth_limit(
    selected: &[SchedulerMinimalCandidateSelectionCandidate],
    skipped: &[SchedulerSkippedCandidate],
) -> bool {
    selection::is_exact_all_skipped_by_auth_limit(selected, skipped)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_candidates_with_skip_reasons_for_request_operation(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    request_operation: Option<&str>,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    GatewayError,
> {
    collect_selectable_candidates_with_skip_reasons_and_ordering(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        request_operation,
        ordering_config,
    )
    .await
}
