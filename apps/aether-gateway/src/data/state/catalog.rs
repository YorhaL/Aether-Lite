use super::{
    ApiKeyLastUsedDelta, DataLayerError, GatewayDataState, ProviderCatalogKeyAdaptiveStateUpdate,
    ProviderCatalogKeyHealthStateUpdate, ProviderCatalogKeyListQuery,
    ProviderCatalogKeyRuntimeMetadataUpdate, StoredProviderCatalogEndpoint,
    StoredProviderCatalogKey, StoredProviderCatalogKeyMaintenanceSummary,
    StoredProviderCatalogKeyPage, StoredProviderCatalogKeyStats, StoredProviderCatalogProvider,
    StoredRequestCandidate, UpsertRequestCandidateRecord,
};
use aether_db::repository::provider_catalog::ProviderCatalogKeyCredentialsCasUpdate;

fn sanitize_request_candidate_rows(
    mut candidates: Vec<StoredRequestCandidate>,
) -> Vec<StoredRequestCandidate> {
    for candidate in &mut candidates {
        candidate.sanitize_for_persistence();
    }
    candidates
}

fn sanitize_request_candidate_row(mut candidate: StoredRequestCandidate) -> StoredRequestCandidate {
    candidate.sanitize_for_persistence();
    candidate
}

impl GatewayDataState {
    pub(crate) async fn list_request_candidates_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Vec<StoredRequestCandidate>, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => repository
                .list_by_request_id(request_id)
                .await
                .map(sanitize_request_candidate_rows),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_attempted_request_candidates_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Vec<StoredRequestCandidate>, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => repository
                .list_attempted_by_request_id(request_id)
                .await
                .map(sanitize_request_candidate_rows),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_request_candidates_by_provider_id(
        &self,
        provider_id: &str,
        limit: usize,
    ) -> Result<Vec<StoredRequestCandidate>, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => repository
                .list_by_provider_id(provider_id, limit)
                .await
                .map(sanitize_request_candidate_rows),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_recent_request_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<StoredRequestCandidate>, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => repository
                .list_recent(limit)
                .await
                .map(sanitize_request_candidate_rows),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_recent_runtime_request_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<StoredRequestCandidate>, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => repository
                .list_recent_runtime(limit)
                .await
                .map(sanitize_request_candidate_rows),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn count_active_request_candidates_for_user_since(
        &self,
        user_id: &str,
        active_since_unix_secs: u64,
    ) -> Result<u64, DataLayerError> {
        match &self.request_candidate_reader {
            Some(repository) => {
                repository
                    .count_active_for_user_since(user_id, active_since_unix_secs)
                    .await
            }
            None => Ok(0),
        }
    }

    pub(crate) async fn upsert_request_candidate(
        &self,
        mut candidate: UpsertRequestCandidateRecord,
    ) -> Result<Option<StoredRequestCandidate>, DataLayerError> {
        candidate.sanitize_for_persistence();
        crate::request_diagnostics::observe_db_operation(
            "request_candidate_upsert",
            self.database_pool_summary(),
            async {
                match self
                    .pg()
                    .map(aether_db::PostgresBackend::request_candidates)
                {
                    Some(repository) => repository
                        .upsert(candidate)
                        .await
                        .map(sanitize_request_candidate_row)
                        .map(Some),
                    None => Ok(None),
                }
            },
        )
        .await
    }

    pub(crate) async fn touch_auth_api_key_last_used(
        &self,
        api_key_id: &str,
    ) -> Result<bool, DataLayerError> {
        if let Some(repository) = self.pg().map(aether_db::PostgresBackend::usage) {
            let enqueued = repository
                .enqueue_api_key_last_used_delta(ApiKeyLastUsedDelta {
                    api_key_id: api_key_id.to_string(),
                    last_used_at_unix_secs: chrono::Utc::now().timestamp().max(0) as u64,
                })
                .await?;
            if enqueued {
                return Ok(true);
            }
        }

        match self.pg().map(aether_db::PostgresBackend::auth_api_keys) {
            Some(repository) => repository.touch_last_used_at(api_key_id).await,
            None => Ok(false),
        }
    }

    pub(crate) async fn list_provider_catalog_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_providers_by_ids(provider_ids).await,
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_providers(
        &self,
        active_only: bool,
    ) -> Result<Vec<StoredProviderCatalogProvider>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_providers(active_only).await,
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_endpoints_by_ids(
        &self,
        endpoint_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_endpoints_by_ids(endpoint_ids).await,
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_endpoints_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => {
                repository
                    .list_endpoints_by_provider_ids(provider_ids)
                    .await
            }
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_keys_by_ids(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_keys_by_ids(key_ids).await,
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_keys_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_keys_by_provider_ids(provider_ids).await,
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_key_summaries_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => {
                repository
                    .list_key_summaries_by_provider_ids(provider_ids)
                    .await
            }
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list_provider_catalog_key_page(
        &self,
        query: &ProviderCatalogKeyListQuery,
    ) -> Result<StoredProviderCatalogKeyPage, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_keys_page(query).await,
            None => Ok(StoredProviderCatalogKeyPage {
                items: Vec::new(),
                total: 0,
            }),
        }
    }

    pub(crate) async fn list_provider_catalog_key_stats_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKeyStats>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => {
                repository
                    .list_key_stats_by_provider_ids(provider_ids)
                    .await
            }
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn create_provider_catalog_provider_in_routing_group(
        &self,
        provider: &StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
        routing_group_id: &str,
    ) -> Result<Option<StoredProviderCatalogProvider>, DataLayerError> {
        let created = match self.pg().map(aether_db::PostgresBackend::provider_catalog) {
            Some(repository) => repository
                .create_provider_in_routing_group(
                    provider,
                    shift_existing_priorities_from,
                    routing_group_id,
                )
                .await
                .map(Some),
            None => Ok(None),
        }?;
        if created.is_some() {
            self.clear_provider_catalog_cache();
            self.clear_routing_group_cache();
        }
        Ok(created)
    }

    pub(crate) async fn cleanup_deleted_provider_catalog_refs(
        &self,
        provider_id: &str,
        provider_deleted: bool,
        endpoint_ids: &[String],
        key_ids: &[String],
    ) -> Result<(), DataLayerError> {
        let cleaned = match self.pg().map(aether_db::PostgresBackend::provider_catalog) {
            Some(repository) => {
                repository
                    .cleanup_deleted_provider_refs(
                        provider_id,
                        provider_deleted,
                        endpoint_ids,
                        key_ids,
                    )
                    .await
            }
            None => Ok(()),
        };
        if provider_deleted || !endpoint_ids.is_empty() || !key_ids.is_empty() {
            self.clear_provider_catalog_cache();
        }
        cleaned
    }
}

macro_rules! catalog_pg_mutation {
    (some $( $fn_name:ident ( $($arg:ident : $ty:ty),* ) -> Option<$ret:ty> => $target:ident );* $(;)?) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<Option<$ret>, DataLayerError> {
                    let result = match self.pg().map(aether_db::PostgresBackend::provider_catalog) {
                        Some(repo) => repo.$target($($arg),*).await.map(Some),
                        None => Ok(None),
                    }?;
                    if result.is_some() {
                        self.clear_provider_catalog_cache();
                    }
                    Ok(result)
                }
            )*
        }
    };
    (bool $( $fn_name:ident ( $($arg:ident : $ty:ty),* ) => $target:ident );* $(;)?) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<bool, DataLayerError> {
                    let changed = match self.pg().map(aether_db::PostgresBackend::provider_catalog) {
                        Some(repo) => repo.$target($($arg),*).await,
                        None => Ok(false),
                    }?;
                    if changed {
                        self.clear_provider_catalog_cache();
                    }
                    Ok(changed)
                }
            )*
        }
    };
    (cas $( $fn_name:ident ( $($arg:ident : $ty:ty),* ) => $target:ident );* $(;)?) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<bool, DataLayerError> {
                    let Some(repo) = self.pg().map(aether_db::PostgresBackend::provider_catalog) else {
                        return Ok(false);
                    };
                    let updated = repo.$target($($arg),*).await?;
                    // Clear on both outcomes so retries observe the winning record after a CAS miss.
                    self.clear_provider_catalog_cache();
                    Ok(updated)
                }
            )*
        }
    };
}

catalog_pg_mutation! {
    some
    create_provider_catalog_key(key: &StoredProviderCatalogKey) -> Option<StoredProviderCatalogKey> => create_key;
    create_provider_catalog_provider(provider: &StoredProviderCatalogProvider, shift_existing_priorities_from: Option<i32>) -> Option<StoredProviderCatalogProvider> => create_provider;
    update_provider_catalog_provider(provider: &StoredProviderCatalogProvider) -> Option<StoredProviderCatalogProvider> => update_provider;
    create_provider_catalog_endpoint(endpoint: &StoredProviderCatalogEndpoint) -> Option<StoredProviderCatalogEndpoint> => create_endpoint;
    update_provider_catalog_endpoint(endpoint: &StoredProviderCatalogEndpoint) -> Option<StoredProviderCatalogEndpoint> => update_endpoint;
    update_provider_catalog_key(key: &StoredProviderCatalogKey) -> Option<StoredProviderCatalogKey> => update_key;
}

catalog_pg_mutation! {
    bool
    delete_provider_catalog_provider(provider_id: &str) => delete_provider;
    delete_provider_catalog_endpoint(endpoint_id: &str) => delete_endpoint;
    update_provider_catalog_key_model_fetch_state(key_id: &str, allowed_models: Option<&serde_json::Value>, last_models_fetch_at_unix_secs: Option<u64>, last_models_fetch_error: Option<&str>, updated_at_unix_secs: Option<u64>) => update_key_model_fetch_state;
    delete_provider_catalog_key(key_id: &str) => delete_key;
    update_provider_catalog_key_health_state(key_id: &str, is_active: bool, health_by_format: Option<&serde_json::Value>, circuit_breaker_by_format: Option<&serde_json::Value>) => update_key_health_state;
}

catalog_pg_mutation! {
    cas
    compare_and_update_provider_catalog_key_adaptive_state(update: &ProviderCatalogKeyAdaptiveStateUpdate) => compare_and_update_key_adaptive_state;
    compare_and_update_provider_catalog_key_health_state(update: &ProviderCatalogKeyHealthStateUpdate) => compare_and_update_key_health_state;
    compare_and_swap_provider_catalog_key_credentials(update: &ProviderCatalogKeyCredentialsCasUpdate) => compare_and_swap_key_credentials;
}

impl GatewayDataState {
    pub(crate) async fn list_provider_catalog_keys_by_ids_strong(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
        match &self.provider_catalog_reader {
            Some(repository) => repository.list_keys_by_ids_strong(key_ids).await,
            None => Ok(Vec::new()),
        }
    }
}

#[cfg(test)]
mod request_candidate_security_tests {
    use serde_json::json;

    use super::{
        sanitize_request_candidate_row, sanitize_request_candidate_rows, StoredRequestCandidate,
    };
    use aether_db::repository::candidates::RequestCandidateStatus;

    fn untrusted_candidate() -> StoredRequestCandidate {
        let mut candidate = StoredRequestCandidate::new(
            "candidate-untrusted".to_string(),
            "request-1".to_string(),
            None,
            None,
            None,
            None,
            0,
            0,
            Some("provider-1".to_string()),
            Some("endpoint-1".to_string()),
            Some("key-1".to_string()),
            RequestCandidateStatus::Failed,
            None,
            false,
            Some(500),
            None,
            None,
            None,
            None,
            None,
            None,
            1,
            None,
            Some(2),
        )
        .expect("candidate should build");
        candidate.skip_reason = Some("Bearer candidate-secret".to_string());
        candidate.error_type = Some("candidate-secret".to_string());
        candidate.error_message = Some("Bearer candidate-secret".to_string());
        candidate.extra_data = Some(json!({
            "gateway_execution_runtime": true,
            "request_body": {"token": "candidate-secret"}
        }));
        candidate.required_capabilities = Some(json!({
            "vision": 1,
            "tenant_secret": "candidate-secret"
        }));
        candidate
    }

    fn assert_candidate_is_sanitized(candidate: &StoredRequestCandidate) {
        assert_eq!(candidate.skip_reason.as_deref(), Some("unclassified_skip"));
        assert_eq!(candidate.error_type.as_deref(), Some("unclassified_error"));
        assert_eq!(
            candidate.error_message.as_deref(),
            Some("Bearer candidate-secret")
        );
        assert_eq!(
            candidate.extra_data,
            Some(json!({"gateway_execution_runtime": true}))
        );
        assert_eq!(
            candidate.required_capabilities,
            Some(json!({"vision": true}))
        );
        let mut public_candidate = candidate.clone();
        public_candidate.sanitize_sensitive_diagnostics();
        assert!(!serde_json::to_string(&public_candidate)
            .expect("candidate should serialize")
            .contains("candidate-secret"));
    }

    #[test]
    fn gateway_candidate_boundary_preserves_admin_errors_and_removes_request_payloads() {
        let candidate = sanitize_request_candidate_row(untrusted_candidate());
        assert_candidate_is_sanitized(&candidate);

        let candidates = sanitize_request_candidate_rows(vec![untrusted_candidate()]);
        assert_candidate_is_sanitized(&candidates[0]);
    }
}

pg_delegate! {
    delete_request_candidates_created_before(created_before_unix_secs: u64, limit: usize) -> usize => request_candidates.delete_created_before(created_before_unix_secs, limit) else Ok(0);
}
