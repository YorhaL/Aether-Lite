//! The provider catalog admin API: providers, endpoints, provider keys,
//! provider models, global models, the model catalog and upstream model queries.

mod endpoints;
mod external_cache;
mod global_models;
mod keys;
mod models;
mod providers;
mod query;
pub(crate) mod redaction;
pub(crate) mod write;

use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use chrono::{SecondsFormat, TimeZone, Utc};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use self::write::{
    AdminGlobalModelCreateRequest, AdminProviderCreateRequest, AdminProviderEndpointCreateRequest,
    AdminProviderKeyCreateRequest, AdminProviderModelCreateRequest,
};
use super::shared::AdminTypedObjectPatch;
use super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{de, ApiError, ApiResult, JsonBody};
use crate::AppState;

const INVALID_OBJECT: &str = "请求体必须是合法的 JSON 对象";

impl<T: DeserializeOwned> JsonBody for AdminTypedObjectPatch<T> {
    const INVALID: &'static str = INVALID_OBJECT;
}

macro_rules! object_bodies {
    ($($ty:ty),*) => {$(impl JsonBody for $ty { const INVALID: &'static str = INVALID_OBJECT; })*};
}
object_bodies!(
    AdminProviderCreateRequest,
    AdminProviderKeyCreateRequest,
    AdminProviderEndpointCreateRequest,
    AdminProviderModelCreateRequest,
    AdminGlobalModelCreateRequest
);

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    let providers = |kind| AdminRouteSpec::new("providers_manage", kind, "admin:providers");
    let models = |kind| AdminRouteSpec::new("provider_models_manage", kind, "admin:providers");
    let endpoints = |kind| AdminRouteSpec::new("endpoints_manage", kind, "admin:endpoints_manage");
    let global = |kind| AdminRouteSpec::new("global_models_manage", kind, "admin:models");
    const PROVIDER: &str = "/api/admin/providers/{provider_id}";
    const PROVIDER_MODEL: &str = "/api/admin/providers/{provider_id}/models/{model_id}";
    const ENDPOINT: &str = "/api/admin/endpoints/{endpoint_id}/";
    const KEY: &str = "/api/admin/endpoints/keys/{key_id}";
    const PROVIDER_KEYS: &str = "/api/admin/endpoints/providers/{provider_id}/keys";
    const PROVIDER_ENDPOINTS: &str = "/api/admin/endpoints/providers/{provider_id}/endpoints";
    const GLOBAL_MODELS: &str = "/api/admin/models/global";
    const GLOBAL_MODEL: &str = "/api/admin/models/global/{global_model_id}";
    routes
        .get(
            "/api/admin/providers/",
            providers("list_providers"),
            providers::list,
        )
        .post(
            "/api/admin/providers/",
            providers("create_provider"),
            providers::create,
        )
        .get(
            "/api/admin/providers/summary",
            providers("summary_list"),
            providers::summaries,
        )
        .patch(PROVIDER, providers("update_provider"), providers::update)
        .delete(PROVIDER, providers("delete_provider"), providers::delete)
        .get(
            "/api/admin/providers/{provider_id}/summary",
            providers("provider_summary"),
            providers::summary,
        )
        .get(
            "/api/admin/providers/{provider_id}/mapping-preview",
            providers("mapping_preview"),
            providers::mapping_preview,
        )
        .get(
            "/api/admin/providers/{provider_id}/delete-task/{task_id}/",
            providers("delete_provider_task"),
            providers::delete_task,
        )
        .get(
            "/api/admin/providers/{provider_id}/models",
            models("list_provider_models"),
            models::list,
        )
        .post(
            "/api/admin/providers/{provider_id}/models",
            models("create_provider_model"),
            models::create,
        )
        .get(PROVIDER_MODEL, models("get_provider_model"), models::detail)
        .patch(
            PROVIDER_MODEL,
            models("update_provider_model"),
            models::update,
        )
        .delete(
            PROVIDER_MODEL,
            models("delete_provider_model"),
            models::delete,
        )
        .post(
            "/api/admin/providers/{provider_id}/models/batch",
            models("batch_create_provider_models"),
            models::batch_create,
        )
        .get(
            "/api/admin/providers/{provider_id}/available-source-models",
            models("available_source_models"),
            models::available_source,
        )
        .post(
            "/api/admin/providers/{provider_id}/assign-global-models",
            models("assign_global_models"),
            models::assign_global,
        )
        .post(
            "/api/admin/providers/{provider_id}/import-from-upstream",
            models("import_from_upstream"),
            models::import_from_upstream,
        )
        .post(
            "/api/admin/provider-query/models/",
            AdminRouteSpec::new(
                "provider_query_manage",
                "query_models",
                "admin:provider_query",
            ),
            query::query_models,
        )
        .get(
            "/api/admin/endpoints/keys/grouped-by-format",
            endpoints("keys_grouped_by_format"),
            keys::grouped_by_format,
        )
        .get(
            "/api/admin/endpoints/keys/{key_id}/reveal",
            endpoints("reveal_key"),
            keys::reveal,
        )
        .put(KEY, endpoints("update_key"), keys::update)
        .delete(KEY, endpoints("delete_key"), keys::delete)
        .post(
            "/api/admin/endpoints/keys/batch-delete",
            endpoints("batch_delete_keys"),
            keys::batch_delete,
        )
        .post(
            PROVIDER_KEYS,
            endpoints("create_provider_key"),
            keys::create,
        )
        .get(PROVIDER_KEYS, endpoints("list_provider_keys"), keys::list)
        .get(
            PROVIDER_ENDPOINTS,
            endpoints("list_provider_endpoints"),
            endpoints::list,
        )
        .post(
            PROVIDER_ENDPOINTS,
            endpoints("create_endpoint"),
            endpoints::create,
        )
        .get(ENDPOINT, endpoints("get_endpoint"), endpoints::detail)
        .put(ENDPOINT, endpoints("update_endpoint"), endpoints::update)
        .delete(ENDPOINT, endpoints("delete_endpoint"), endpoints::delete)
        .get(
            "/api/admin/endpoints/{endpoint_id}/rules/reveal",
            endpoints("reveal_endpoint_rules"),
            endpoints::reveal_rules,
        )
        .get(
            "/api/admin/endpoints/defaults/{api_format}/body-rules",
            endpoints("default_body_rules"),
            endpoints::default_body_rules,
        )
        .get(
            GLOBAL_MODELS,
            global("list_global_models"),
            global_models::list,
        )
        .post(
            GLOBAL_MODELS,
            global("create_global_model"),
            global_models::create,
        )
        .post(
            "/api/admin/models/global/batch-delete",
            global("batch_delete_global_models"),
            global_models::batch_delete,
        )
        .get(
            GLOBAL_MODEL,
            global("get_global_model"),
            global_models::detail,
        )
        .patch(
            GLOBAL_MODEL,
            global("update_global_model"),
            global_models::update,
        )
        .delete(
            GLOBAL_MODEL,
            global("delete_global_model"),
            global_models::delete,
        )
        .post(
            "/api/admin/models/global/{global_model_id}/assign-to-providers",
            global("assign_to_providers"),
            global_models::assign_to_providers,
        )
        .get(
            "/api/admin/models/global/{global_model_id}/providers",
            global("global_model_providers"),
            global_models::providers,
        )
        .get(
            "/api/admin/models/global/{global_model_id}/routing",
            global("routing_preview"),
            global_models::routing,
        )
        .get(
            "/api/admin/models/catalog",
            AdminRouteSpec::new("model_catalog_manage", "catalog", "admin:models"),
            global_models::catalog,
        )
        .get(
            "/api/admin/models/external",
            AdminRouteSpec::new("model_external_manage", "external", "admin:models"),
            external_cache::external_models,
        )
        .delete(
            "/api/admin/models/external/cache",
            AdminRouteSpec::new(
                "model_external_manage",
                "clear_external_cache",
                "admin:models",
            ),
            external_cache::clear_external_cache,
        )
}

/// Rejects with `503` when the gateway runs without a database.
struct Db;

impl FromRequestParts<AppState> for Db {
    type Rejection = ApiError;

    async fn from_request_parts(_parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        state.db().map(|_| Db)
    }
}

/// `skip`/`limit` paging with the lenient parsing of the legacy handlers.
#[derive(Deserialize)]
struct Paging {
    #[serde(default, deserialize_with = "de::lenient")]
    skip: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    limit: Option<usize>,
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
    search: Option<String>,
}

impl Paging {
    fn skip(&self) -> usize {
        self.skip.unwrap_or(0)
    }

    /// The requested limit when within `1..=max`, else 100.
    fn limit(&self, max: usize) -> usize {
        self.limit
            .filter(|limit| (1..=max).contains(limit))
            .unwrap_or(100)
    }
}

async fn find_provider(state: &AppState, id: &str) -> ApiResult<StoredProviderCatalogProvider> {
    state
        .read_provider_catalog_providers_by_ids(&[id.to_string()])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found(format!("Provider {id} 不存在")))
}

async fn find_endpoint(state: &AppState, id: &str) -> ApiResult<StoredProviderCatalogEndpoint> {
    state
        .read_provider_catalog_endpoints_by_ids(&[id.to_string()])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found(format!("Endpoint {id} 不存在")))
}

async fn find_key(state: &AppState, id: &str) -> ApiResult<StoredProviderCatalogKey> {
    state
        .read_provider_catalog_keys_by_ids(&[id.to_string()])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found(format!("Key {id} 不存在")))
}

/// `500 {"detail"}` for a write the database declined without an error.
fn write_failed(detail: &'static str) -> ApiError {
    ApiError::Detail(axum::http::StatusCode::INTERNAL_SERVER_ERROR, detail.into())
}

/// `2024-01-01T00:00:00Z` for `value`, or for now when it is unknown.
fn rfc3339_or_now<T: TryInto<i64>>(value: Option<T>, now: u64) -> Value {
    value
        .map_or_else(|| i64::try_from(now).ok(), |secs| secs.try_into().ok())
        .and_then(|secs| Utc.timestamp_opt(secs, 0).single())
        .map(|time| Value::String(time.to_rfc3339_opts(SecondsFormat::Secs, true)))
        .unwrap_or(Value::Null)
}

fn first_tier_price(tiered_pricing: Option<&Value>, field: &str) -> Option<f64> {
    tiered_pricing?
        .get("tiers")?
        .as_array()?
        .first()?
        .get(field)?
        .as_f64()
}
