//! The public catalog: providers, models, capabilities and the system endpoints
//! (`/`, `/health`, `/v1/health`, `/v1/providers`).

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_db::repository::global_models::{
    PublicCatalogModelListQuery, PublicCatalogModelSearchQuery, PublicGlobalModelQuery,
    StoredPublicCatalogModel,
};
use aether_db::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{PublicContext, PublicRouteSpec as Spec, PublicRoutes};
use crate::api::http::{de, ApiError, ApiResult, Json, Path, Query};
use crate::handlers::public::{
    build_public_support_route_not_found_response, capability_detail_by_name,
    sanitize_public_model_capabilities, sanitize_public_model_config_for_user,
    sanitize_public_tiered_pricing, serialize_public_capability, supported_capability_names,
    PUBLIC_CAPABILITY_DEFINITIONS,
};
use crate::AppState;

pub(super) fn routes(routes: PublicRoutes) -> PublicRoutes {
    let catalog = |kind| Spec::new("public_catalog", kind, "public:catalog");
    let capabilities = |kind| Spec::new("capabilities", kind, "public:capabilities");
    let system = |kind| Spec::new("system_catalog", kind, "public:system_catalog");
    const GET: MethodFilter = MethodFilter::GET;
    routes
        .handle(
            GET,
            "/api/public/site-info",
            catalog("site_info"),
            site_info,
        )
        .handle(
            GET,
            "/api/public/providers",
            catalog("providers"),
            providers,
        )
        .handle(GET, "/api/public/models", catalog("models"), models)
        .handle(
            GET,
            "/api/public/search/models",
            catalog("search_models"),
            search_models,
        )
        .handle(GET, "/api/public/stats", catalog("stats"), stats)
        .handle(
            GET,
            "/api/public/global-models",
            catalog("global_models"),
            global_models,
        )
        .handle(
            GET,
            "/api/capabilities",
            capabilities("list"),
            capability_list,
        )
        .handle(
            GET,
            "/api/capabilities/user-configurable",
            capabilities("user_configurable"),
            user_configurable_capabilities,
        )
        .handle(
            GET,
            "/api/capabilities/model/{*model}",
            capabilities("model"),
            model_capabilities,
        )
        .handle(GET, "/", system("root"), root)
        .handle(GET, "/health", system("health"), health)
        .handle(GET, "/v1/health", system("health"), v1_health)
        .handle(GET, "/v1/providers", system("providers"), v1_providers)
        .handle(
            GET,
            "/v1/providers/{*provider}",
            system("provider_detail"),
            v1_provider,
        )
        .get("/v1/test-connection", system("test_connection"))
        .get("/test-connection", system("test_connection"))
}

#[derive(Deserialize)]
struct CatalogQuery {
    #[serde(default, deserialize_with = "de::lenient")]
    skip: Option<usize>,
    #[serde(default, deserialize_with = "de::lenient")]
    limit: Option<usize>,
    provider_id: Option<String>,
    search: Option<String>,
    q: Option<String>,
    #[serde(default, deserialize_with = "de::flag")]
    include_models: Option<bool>,
    #[serde(default, deserialize_with = "de::flag")]
    include_endpoints: Option<bool>,
}

impl CatalogQuery {
    fn limit(&self, default: usize) -> usize {
        self.limit
            .filter(|limit| (1..=1000).contains(limit))
            .unwrap_or(default)
    }
}

fn not_found(context: &PublicContext) -> Response {
    build_public_support_route_not_found_response(&context.0)
}

async fn config_text(state: &AppState, key: &str, default: &str) -> String {
    state
        .read_system_config_json_value(key)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| default.to_string())
}

async fn site_info(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "site_name": config_text(&state, "site_name", "Aether Lite").await,
        "site_subtitle": config_text(&state, "site_subtitle", "AI Gateway").await,
    }))
}

async fn active_providers(state: &AppState) -> Vec<StoredProviderCatalogProvider> {
    state
        .list_provider_catalog_providers(true)
        .await
        .unwrap_or_default()
}

async fn endpoints_of(state: &AppState, ids: &[String]) -> Vec<StoredProviderCatalogEndpoint> {
    if ids.is_empty() {
        return Vec::new();
    }
    state
        .list_provider_catalog_endpoints_by_provider_ids(ids)
        .await
        .unwrap_or_default()
}

/// The servable candidate rows of the given formats.
async fn candidate_rows(
    state: &AppState,
    formats: &BTreeSet<String>,
) -> Vec<StoredMinimalCandidateSelectionRow> {
    let mut rows = Vec::new();
    if state.has_minimal_candidate_selection_reader() {
        for format in formats {
            rows.extend(
                state
                    .list_minimal_candidate_selection_rows_for_api_format(format)
                    .await
                    .unwrap_or_default(),
            );
        }
    }
    rows
}

async fn providers(
    State(state): State<AppState>,
    context: PublicContext,
    Query(query): Query<CatalogQuery>,
) -> Response {
    if !state.has_provider_catalog_data_reader() {
        return not_found(&context);
    }
    let mut providers = active_providers(&state).await;
    providers.sort_by(|a, b| (a.provider_priority, &a.name).cmp(&(b.provider_priority, &b.name)));
    let providers = providers
        .into_iter()
        .skip(query.skip.unwrap_or(0))
        .take(query.limit(100))
        .collect::<Vec<_>>();
    let ids = providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    let endpoints = endpoints_of(&state, &ids).await;
    let mut endpoint_counts = BTreeMap::<&str, usize>::new();
    let mut formats = BTreeSet::new();
    for endpoint in endpoints.iter().filter(|endpoint| endpoint.is_active) {
        *endpoint_counts.entry(&endpoint.provider_id).or_default() += 1;
        formats.insert(endpoint.api_format.clone());
    }
    let mut models = BTreeMap::<String, BTreeSet<String>>::new();
    for row in candidate_rows(&state, &formats).await {
        models
            .entry(row.provider_id)
            .or_default()
            .insert(row.global_model_id);
    }
    let items = providers
        .iter()
        .map(|provider| {
            let model_count = models.get(&provider.id).map_or(0, BTreeSet::len);
            let endpoint_count = endpoint_counts
                .get(provider.id.as_str())
                .copied()
                .unwrap_or(0);
            json!({
                "id": provider.id,
                "is_active": provider.is_active,
                "provider_priority": provider.provider_priority,
                "models_count": model_count,
                "active_models_count": model_count,
                "endpoints_count": endpoint_count,
                "active_endpoints_count": endpoint_count,
            })
        })
        .collect();
    Json(Value::Array(items)).into_response()
}

fn catalog_model(model: StoredPublicCatalogModel) -> Value {
    json!({
        "id": model.id,
        "name": model.name,
        "display_name": model.display_name,
        "description": model.description,
        "tags": null,
        "icon_url": model.icon_url,
        "input_price_per_1m": model.input_price_per_1m,
        "output_price_per_1m": model.output_price_per_1m,
        "cache_creation_price_per_1m": model.cache_creation_price_per_1m,
        "cache_read_price_per_1m": model.cache_read_price_per_1m,
        "supports_vision": model.supports_vision,
        "supports_function_calling": model.supports_function_calling,
        "supports_streaming": model.supports_streaming,
        "supports_embedding": model.supports_embedding,
        "is_active": model.is_active,
    })
}

fn catalog_models(models: Vec<StoredPublicCatalogModel>) -> Response {
    Json(Value::Array(
        models.into_iter().map(catalog_model).collect(),
    ))
    .into_response()
}

async fn models(
    State(state): State<AppState>,
    context: PublicContext,
    Query(query): Query<CatalogQuery>,
) -> Response {
    let list = PublicCatalogModelListQuery {
        provider_id: query.provider_id.clone(),
        offset: query.skip.unwrap_or(0),
        limit: query.limit(100),
    };
    match state.list_public_catalog_models(&list).await {
        Ok(models) if state.has_global_model_data_reader() => catalog_models(models),
        _ => not_found(&context),
    }
}

async fn search_models(
    State(state): State<AppState>,
    context: PublicContext,
    Query(query): Query<CatalogQuery>,
) -> Response {
    let Some(search) = query
        .q
        .clone()
        .filter(|_| state.has_global_model_data_reader())
    else {
        return not_found(&context);
    };
    let search = PublicCatalogModelSearchQuery {
        search,
        provider_id: query.provider_id.clone(),
        limit: query.limit(20),
    };
    match state.search_public_catalog_models(&search).await {
        Ok(models) => catalog_models(models),
        Err(_) => not_found(&context),
    }
}

async fn stats(State(state): State<AppState>) -> Json<Value> {
    let providers = active_providers(&state).await;
    let ids = providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    let formats = endpoints_of(&state, &ids)
        .await
        .into_iter()
        .filter(|endpoint| endpoint.is_active)
        .map(|endpoint| endpoint.api_format)
        .collect::<BTreeSet<_>>();
    let models = candidate_rows(&state, &formats)
        .await
        .into_iter()
        .map(|row| row.model_id)
        .collect::<BTreeSet<_>>();
    Json(json!({
        "total_providers": providers.len(),
        "active_providers": providers.len(),
        "total_models": models.len(),
        "active_models": models.len(),
        "supported_formats": formats,
    }))
}

async fn global_models(
    State(state): State<AppState>,
    context: PublicContext,
    Query(query): Query<CatalogQuery>,
) -> Response {
    let page_query = PublicGlobalModelQuery {
        offset: query.skip.unwrap_or(0),
        limit: query.limit(100),
        is_active: Some(true),
        search: query.search.clone(),
    };
    let page = match state.list_public_global_models(&page_query).await {
        Ok(page) if state.has_global_model_data_reader() => page,
        _ => return not_found(&context),
    };
    let models = page
        .items
        .into_iter()
        .map(|model| {
            json!({
                "id": model.id,
                "name": model.name,
                "display_name": model.display_name,
                "is_active": model.is_active,
                "default_price_per_request": model.default_price_per_request,
                "default_tiered_pricing": sanitize_public_tiered_pricing(model.default_tiered_pricing),
                "supported_capabilities": sanitize_public_model_capabilities(model.supported_capabilities),
                "config": sanitize_public_model_config_for_user(model.config),
                "usage_count": model.usage_count,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({ "models": models, "total": page.total })).into_response()
}

fn capabilities_where(keep: impl Fn(&str) -> bool) -> Json<Value> {
    let capabilities = PUBLIC_CAPABILITY_DEFINITIONS
        .iter()
        .copied()
        .filter(|capability| keep(capability.config_mode))
        .map(serialize_public_capability)
        .collect::<Vec<_>>();
    Json(json!({ "capabilities": capabilities }))
}

async fn capability_list() -> Json<Value> {
    capabilities_where(|_| true)
}

async fn user_configurable_capabilities() -> Json<Value> {
    capabilities_where(|mode| mode == "user_configurable")
}

async fn model_capabilities(
    State(state): State<AppState>,
    Path(model): Path<String>,
) -> Json<Value> {
    let name = model.trim();
    let found = match name {
        "" => None,
        _ => state
            .get_public_global_model_by_name(name)
            .await
            .ok()
            .flatten(),
    };
    let Some(model) = found else {
        return Json(json!({
            "model": name,
            "supported_capabilities": [],
            "capability_details": [],
            "error": "模型不存在",
        }));
    };
    let supported = supported_capability_names(model.supported_capabilities.as_ref());
    let details = supported
        .iter()
        .filter_map(|capability| capability_detail_by_name(capability))
        .collect::<Vec<_>>();
    Json(json!({
        "model": name,
        "global_model_id": model.id,
        "global_model_name": model.name,
        "supported_capabilities": supported,
        "capability_details": details,
    }))
}

fn timestamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

async fn root(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "message": "AI Proxy with Modular Architecture v4.0.0",
        "status": "running",
        "current_provider": null,
        "available_providers": active_providers(&state).await.len(),
        "config": {},
        "endpoints": {
            "messages": "/v1/messages",
            "count_tokens": "/v1/messages/count_tokens",
            "health": "/v1/health",
            "providers": "/v1/providers",
            "test_connection": "/v1/test-connection",
        },
    }))
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "healthy",
        "timestamp": timestamp(),
        "database_pool": {
            "checked_out": 0,
            "pool_size": 0,
            "overflow": 0,
            "max_capacity": 0,
            "usage_rate": "0.0%",
            "source": "rust_frontdoor",
        },
    }))
}

async fn v1_health(State(state): State<AppState>) -> Json<Value> {
    let status = |ok: bool| if ok { "ok" } else { "degraded" };
    Json(json!({
        "status": "ok",
        "timestamp": timestamp(),
        "stats": {
            "active_providers": active_providers(&state).await.len(),
            "active_models": 0,
        },
        "dependencies": {
            "database": { "status": status(state.has_data_backends()) },
            "redis": { "status": status(state.has_redis_data_backend()) },
        },
    }))
}

fn system_provider(
    provider: &StoredProviderCatalogProvider,
    endpoints: Option<&[StoredProviderCatalogEndpoint]>,
) -> Value {
    let mut view = json!({
        "id": provider.id,
        "is_active": provider.is_active,
        "provider_priority": provider.provider_priority,
    });
    if let Some(endpoints) = endpoints {
        view["endpoints"] = endpoints
            .iter()
            .filter(|endpoint| endpoint.provider_id == provider.id && endpoint.is_active)
            .map(|endpoint| {
                json!({ "id": endpoint.id, "api_format": endpoint.api_format, "is_active": true })
            })
            .collect();
    }
    view
}

async fn v1_providers(
    State(state): State<AppState>,
    context: PublicContext,
    Query(query): Query<CatalogQuery>,
) -> Response {
    if !state.has_provider_catalog_data_reader() || query.include_models == Some(true) {
        return not_found(&context);
    }
    let providers = active_providers(&state).await;
    let endpoints = match query.include_endpoints == Some(true) {
        true => Some(
            endpoints_of(
                &state,
                &providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
            )
            .await,
        ),
        false => None,
    };
    let views = providers
        .iter()
        .map(|provider| system_provider(provider, endpoints.as_deref()))
        .collect::<Vec<_>>();
    Json(json!({ "providers": views })).into_response()
}

async fn v1_provider(
    State(state): State<AppState>,
    context: PublicContext,
    Path(provider_id): Path<String>,
    Query(query): Query<CatalogQuery>,
) -> ApiResult<Response> {
    let provider_id = provider_id.trim();
    if query.include_models == Some(true) || provider_id.is_empty() {
        return Ok(not_found(&context));
    }
    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()
        .and_then(|mut providers| providers.pop())
        .filter(|provider| provider.is_active)
        .ok_or_else(|| ApiError::not_found("Provider not found"))?;
    let endpoints = match query.include_endpoints == Some(true) {
        true => Some(endpoints_of(&state, std::slice::from_ref(&provider.id)).await),
        false => None,
    };
    Ok(Json(system_provider(&provider, endpoints.as_deref())).into_response())
}
