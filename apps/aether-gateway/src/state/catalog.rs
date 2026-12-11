//! `AppState` access to the provider catalog and model tables. Data-layer
//! errors become `GatewayError::Internal`; catalog keys are sealed on the way in
//! and opened (credentials decrypted or migrated) on the way out; every write
//! that changes something invalidates the provider routing caches.

use std::collections::HashMap;
use std::sync::MutexGuard;

use aether_db::repository::global_models::{
    CreateAdminGlobalModelRecord, StoredAdminGlobalModel, StoredAdminProviderModel,
    UpdateAdminGlobalModelRecord, UpsertAdminProviderModelRecord,
};
use aether_db::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, ProviderCatalogKeyHealthStateUpdate,
    ProviderCatalogKeyListQuery, StoredProviderCatalogEndpoint as Endpoint,
    StoredProviderCatalogKey as Key, StoredProviderCatalogKeyPage,
    StoredProviderCatalogProvider as Provider,
};
use aether_db::DataLayerError;
use serde_json::Value;

use super::{AppState, GatewayError, LocalProviderDeleteTaskState};

fn internal(error: DataLayerError) -> GatewayError {
    GatewayError::Internal(error.to_string())
}

/// Whether a write result reports an effective change.
trait Changed {
    fn changed(&self) -> bool;
}

impl<T> Changed for Option<T> {
    fn changed(&self) -> bool {
        self.is_some()
    }
}

impl Changed for bool {
    fn changed(&self) -> bool {
        *self
    }
}

macro_rules! reads {
    ($($name:ident => $data:ident($arg:ident: $ty:ty) -> $ret:ty;)*) => {
        impl AppState {$(
            pub(crate) async fn $name(&self, $arg: $ty) -> Result<$ret, GatewayError> {
                self.data.$data($arg).await.map_err(internal)
            }
        )*}
    };
}

reads! {
    list_provider_catalog_providers => list_provider_catalog_providers(active_only: bool) -> Vec<Provider>;
    read_provider_catalog_providers_by_ids => list_provider_catalog_providers_by_ids(ids: &[String]) -> Vec<Provider>;
    list_provider_catalog_endpoints_by_provider_ids => list_provider_catalog_endpoints_by_provider_ids(provider_ids: &[String]) -> Vec<Endpoint>;
    read_provider_catalog_endpoints_by_ids => list_provider_catalog_endpoints_by_ids(ids: &[String]) -> Vec<Endpoint>;
}

macro_rules! key_reads {
    ($($name:ident => $data:ident;)*) => {
        impl AppState {$(
            pub(crate) async fn $name(&self, ids: &[String]) -> Result<Vec<Key>, GatewayError> {
                let keys = self.data.$data(ids).await.map_err(internal)?;
                self.open_provider_catalog_keys(keys).await
            }
        )*}
    };
}

key_reads! {
    list_provider_catalog_keys_by_provider_ids => list_provider_catalog_keys_by_provider_ids;
    list_provider_catalog_keys_by_ids => list_provider_catalog_keys_by_ids;
    read_provider_catalog_keys_by_ids => list_provider_catalog_keys_by_ids;
}

macro_rules! routing_writes {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        impl AppState {$(
            pub(crate) async fn $name(&self, $($arg: $ty),*) -> Result<$ret, GatewayError> {
                let result = self.data.$name($($arg),*).await.map_err(internal)?;
                if result.changed() {
                    self.invalidate_provider_routing_caches();
                }
                Ok(result)
            }
        )*}
    };
}

routing_writes! {
    create_admin_provider_model(record: &UpsertAdminProviderModelRecord) -> Option<StoredAdminProviderModel>;
    update_admin_provider_model(record: &UpsertAdminProviderModelRecord) -> Option<StoredAdminProviderModel>;
    delete_admin_provider_model(provider_id: &str, model_id: &str) -> bool;
    create_admin_global_model(record: &CreateAdminGlobalModelRecord) -> Option<StoredAdminGlobalModel>;
    update_admin_global_model(record: &UpdateAdminGlobalModelRecord) -> Option<StoredAdminGlobalModel>;
    delete_admin_global_model(global_model_id: &str) -> bool;
    create_provider_catalog_provider(provider: &Provider, shift_priorities_from: Option<i32>) -> Option<Provider>;
    update_provider_catalog_provider(provider: &Provider) -> Option<Provider>;
    delete_provider_catalog_provider(provider_id: &str) -> bool;
    create_provider_catalog_endpoint(endpoint: &Endpoint) -> Option<Endpoint>;
    update_provider_catalog_endpoint(endpoint: &Endpoint) -> Option<Endpoint>;
    delete_provider_catalog_endpoint(endpoint_id: &str) -> bool;
    delete_provider_catalog_key(key_id: &str) -> bool;
    update_provider_catalog_key_model_fetch_state(
        key_id: &str,
        allowed_models: Option<&Value>,
        last_models_fetch_at_unix_secs: Option<u64>,
        last_models_fetch_error: Option<&str>,
        updated_at_unix_secs: Option<u64>
    ) -> bool;
    // The admin health API also writes `is_active`, part of the transport snapshot;
    // runtime health updates go through the CAS below and keep transports cached.
    update_provider_catalog_key_health_state(
        key_id: &str,
        is_active: bool,
        health_by_format: Option<&Value>,
        circuit_breaker_by_format: Option<&Value>
    ) -> bool;
}

impl AppState {
    pub fn has_provider_catalog_data_reader(&self) -> bool {
        self.data.has_provider_catalog_reader()
    }

    pub(crate) fn has_provider_catalog_data_writer(&self) -> bool {
        self.data.has_provider_catalog_writer()
    }

    pub(crate) fn has_global_model_data_reader(&self) -> bool {
        self.data.has_global_model_reader()
    }

    pub(crate) fn has_global_model_data_writer(&self) -> bool {
        self.data.has_global_model_writer()
    }

    pub(crate) async fn list_provider_catalog_key_page(
        &self,
        query: &ProviderCatalogKeyListQuery,
    ) -> Result<StoredProviderCatalogKeyPage, GatewayError> {
        let mut page = self
            .data
            .list_provider_catalog_key_page(query)
            .await
            .map_err(internal)?;
        page.items = self.open_provider_catalog_keys(page.items).await?;
        Ok(page)
    }

    pub(crate) async fn create_provider_catalog_key(
        &self,
        key: &Key,
    ) -> Result<Option<Key>, GatewayError> {
        let sealed = self.protect_provider_catalog_key_credentials(key)?;
        let created = self
            .data
            .create_provider_catalog_key(&sealed)
            .await
            .map_err(internal)?;
        self.opened_written_key(created).await
    }

    pub(crate) async fn update_provider_catalog_key(
        &self,
        key: &Key,
    ) -> Result<Option<Key>, GatewayError> {
        let sealed = self.protect_provider_catalog_key_credentials(key)?;
        let updated = self
            .data
            .update_provider_catalog_key(&sealed)
            .await
            .map_err(internal)?;
        self.opened_written_key(updated).await
    }

    async fn opened_written_key(&self, key: Option<Key>) -> Result<Option<Key>, GatewayError> {
        let Some(key) = key else {
            return Ok(None);
        };
        self.invalidate_provider_routing_caches();
        self.open_provider_catalog_key(key).await.map(Some)
    }

    pub(crate) async fn create_provider_catalog_provider_in_routing_group(
        &self,
        provider: &Provider,
        shift_priorities_from: Option<i32>,
        routing_group_id: &str,
    ) -> Result<Option<Provider>, GatewayError> {
        let created = self
            .data
            .create_provider_catalog_provider_in_routing_group(
                provider,
                shift_priorities_from,
                routing_group_id,
            )
            .await
            .map_err(|err| match err {
                DataLayerError::InvalidInput(ref message)
                    if message == "routing_group_not_found" =>
                {
                    GatewayError::Client {
                        status: axum::http::StatusCode::NOT_FOUND,
                        message: "策略分组不存在，请刷新后重试".to_string(),
                    }
                }
                other => internal(other),
            })?;
        if created.is_some() {
            self.invalidate_provider_routing_caches();
        }
        Ok(created)
    }

    pub(crate) async fn cleanup_deleted_provider_catalog_refs(
        &self,
        provider_id: &str,
        provider_deleted: bool,
        endpoint_ids: &[String],
        key_ids: &[String],
    ) -> Result<(), GatewayError> {
        self.data
            .cleanup_deleted_provider_catalog_refs(
                provider_id,
                provider_deleted,
                endpoint_ids,
                key_ids,
            )
            .await
            .map_err(internal)?;
        if !endpoint_ids.is_empty() || !key_ids.is_empty() {
            self.invalidate_provider_routing_caches();
        }
        Ok(())
    }

    pub(crate) async fn compare_and_update_provider_catalog_key_adaptive_state(
        &self,
        update: &ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> Result<bool, GatewayError> {
        let updated = self
            .data
            .compare_and_update_provider_catalog_key_adaptive_state(update)
            .await
            .map_err(internal)?;
        // A CAS conflict means a remote writer changed state, so local runtime reads
        // must be refreshed even though this instance did not update the row.
        self.invalidate_provider_runtime_state_caches();
        Ok(updated)
    }

    pub(crate) async fn compare_and_update_provider_catalog_key_health_state(
        &self,
        update: &ProviderCatalogKeyHealthStateUpdate,
    ) -> Result<bool, GatewayError> {
        let updated = self
            .data
            .compare_and_update_provider_catalog_key_health_state(update)
            .await
            .map_err(internal)?;
        // On conflict another gateway changed the health snapshot; invalidate all
        // health-sensitive caches before the retry reads it back.
        self.invalidate_provider_health_routing_caches();
        Ok(updated)
    }

    fn provider_delete_tasks(
        &self,
    ) -> MutexGuard<'_, HashMap<String, LocalProviderDeleteTaskState>> {
        self.provider_delete_tasks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn put_provider_delete_task(&self, task: LocalProviderDeleteTaskState) {
        self.provider_delete_tasks()
            .insert(task.task_id.clone(), task);
    }

    /// Registers `task` unless the provider already has an active delete task, which is returned instead.
    pub(crate) fn reserve_provider_delete_task(
        &self,
        task: LocalProviderDeleteTaskState,
    ) -> LocalProviderDeleteTaskState {
        let mut tasks = self.provider_delete_tasks();
        if let Some(existing) = tasks
            .values()
            .find(|existing| existing.provider_id == task.provider_id && existing.is_active())
        {
            return existing.clone();
        }
        tasks.insert(task.task_id.clone(), task.clone());
        task
    }

    pub(crate) fn get_provider_delete_task(
        &self,
        task_id: &str,
    ) -> Option<LocalProviderDeleteTaskState> {
        self.provider_delete_tasks().get(task_id).cloned()
    }
}
