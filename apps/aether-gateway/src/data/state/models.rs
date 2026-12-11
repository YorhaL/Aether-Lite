use super::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, CreateAdminGlobalModelRecord,
    DataLayerError, GatewayDataState, PublicCatalogModelListQuery, PublicCatalogModelSearchQuery,
    PublicGlobalModelQuery, StoredAdminGlobalModel, StoredAdminGlobalModelPage,
    StoredAdminProviderModel, StoredApiFormatCandidateRowsQuery,
    StoredMinimalCandidateSelectionRow, StoredProviderActiveGlobalModel, StoredProviderModelStats,
    StoredPublicCatalogModel, StoredPublicGlobalModel, StoredPublicGlobalModelPage,
    StoredRequestedModelCandidateRowsQuery, UpdateAdminGlobalModelRecord,
    UpsertAdminProviderModelRecord,
};

impl GatewayDataState {
    pub(crate) async fn list_minimal_candidate_selection_rows(
        &self,
        api_format: &str,
        global_model_name: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "candidate_selection",
            self.database_pool_summary(),
            async {
                match &self.minimal_candidate_selection_reader {
                    Some(repository) => {
                        repository
                            .list_for_exact_api_format_and_global_model(
                                api_format,
                                global_model_name,
                            )
                            .await
                    }
                    None => Ok(Vec::new()),
                }
            },
        )
        .await
    }

    pub(crate) async fn list_minimal_candidate_selection_rows_for_requested_model_page(
        &self,
        query: &StoredRequestedModelCandidateRowsQuery,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "candidate_selection",
            self.database_pool_summary(),
            async {
                match &self.minimal_candidate_selection_reader {
                    Some(repository) => {
                        repository
                            .list_for_exact_api_format_and_requested_model_page(query)
                            .await
                    }
                    None => Ok(Vec::new()),
                }
            },
        )
        .await
    }

    pub(crate) async fn list_minimal_candidate_selection_rows_for_api_format(
        &self,
        api_format: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        crate::request_diagnostics::observe_db_operation(
            "candidate_selection",
            self.database_pool_summary(),
            async {
                match &self.minimal_candidate_selection_reader {
                    Some(repository) => repository.list_for_exact_api_format(api_format).await,
                    None => Ok(Vec::new()),
                }
            },
        )
        .await
    }
}

macro_rules! pg_model_mutation {
    (opt $( $fn_name:ident ( $($arg:ident : $ty:ty),* ) -> Option<$ret:ty> );* $(;)?) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<Option<$ret>, DataLayerError> {
                    let result = match self.pg().map(aether_db::PostgresBackend::global_models) {
                        Some(repo) => repo.$fn_name($($arg),*).await,
                        None => Ok(None),
                    };
                    if result.as_ref().is_ok_and(Option::is_some) {
                        self.clear_billing_model_context_cache();
                    }
                    result
                }
            )*
        }
    };
    (bool $( $fn_name:ident ( $($arg:ident : $ty:ty),* ) );* $(;)?) => {
        impl GatewayDataState {
            $(
                pub(crate) async fn $fn_name(&self, $($arg: $ty),*) -> Result<bool, DataLayerError> {
                    let result = match self.pg().map(aether_db::PostgresBackend::global_models) {
                        Some(repo) => repo.$fn_name($($arg),*).await,
                        None => Ok(false),
                    };
                    if result.as_ref().is_ok_and(|changed| *changed) {
                        self.clear_billing_model_context_cache();
                    }
                    result
                }
            )*
        }
    };
}

pg_model_mutation! {
    opt
    create_admin_provider_model(record: &UpsertAdminProviderModelRecord) -> Option<StoredAdminProviderModel>;
    update_admin_provider_model(record: &UpsertAdminProviderModelRecord) -> Option<StoredAdminProviderModel>;
    create_admin_global_model(record: &CreateAdminGlobalModelRecord) -> Option<StoredAdminGlobalModel>;
    update_admin_global_model(record: &UpdateAdminGlobalModelRecord) -> Option<StoredAdminGlobalModel>;
}

pg_model_mutation! {
    bool
    delete_admin_provider_model(provider_id: &str, model_id: &str);
    delete_admin_global_model(global_model_id: &str);
}

pg_delegate! {
    list_public_global_models(query: &PublicGlobalModelQuery) -> StoredPublicGlobalModelPage => global_models.list_public_models(query) else Ok(StoredPublicGlobalModelPage { items: Vec::new(), total: 0, });
    get_public_global_model_by_name(model_name: &str) -> Option<StoredPublicGlobalModel> => global_models.get_public_model_by_name(model_name) else Ok(None);
    list_public_catalog_models(query: &PublicCatalogModelListQuery) -> Vec<StoredPublicCatalogModel> => global_models.list_public_catalog_models(query) else Ok(Vec::new());
    search_public_catalog_models(query: &PublicCatalogModelSearchQuery) -> Vec<StoredPublicCatalogModel> => global_models.search_public_catalog_models(query) else Ok(Vec::new());
    list_admin_provider_models(query: &AdminProviderModelListQuery) -> Vec<StoredAdminProviderModel> => global_models.list_admin_provider_models(query) else Ok(Vec::new());
    list_admin_global_models(query: &AdminGlobalModelListQuery) -> StoredAdminGlobalModelPage => global_models.list_admin_global_models(query) else Ok(StoredAdminGlobalModelPage { items: Vec::new(), total: 0, });
    get_admin_provider_model(provider_id: &str, model_id: &str) -> Option<StoredAdminProviderModel> => global_models.get_admin_provider_model(provider_id, model_id) else Ok(None);
    list_admin_provider_available_source_models(provider_id: &str) -> Vec<StoredAdminProviderModel> => global_models.list_admin_provider_available_source_models(provider_id) else Ok(Vec::new());
    get_admin_global_model_by_id(global_model_id: &str) -> Option<StoredAdminGlobalModel> => global_models.get_admin_global_model_by_id(global_model_id) else Ok(None);
    get_admin_global_model_by_name(model_name: &str) -> Option<StoredAdminGlobalModel> => global_models.get_admin_global_model_by_name(model_name) else Ok(None);
    list_admin_provider_models_by_global_model_id(global_model_id: &str) -> Vec<StoredAdminProviderModel> => global_models.list_admin_provider_models_by_global_model_id(global_model_id) else Ok(Vec::new());
    list_provider_model_stats(provider_ids: &[String]) -> Vec<StoredProviderModelStats> => global_models.list_provider_model_stats(provider_ids) else Ok(Vec::new());
    list_active_global_model_ids_by_provider_ids(provider_ids: &[String]) -> Vec<StoredProviderActiveGlobalModel> => global_models.list_active_global_model_ids_by_provider_ids(provider_ids) else Ok(Vec::new());
}
