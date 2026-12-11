//! Native route tables for the provider, endpoint and observability domains.
//!
//! Each route declares the same audit family/kind as the retired string
//! classifier; the domain dispatchers select their builder from that kind.

use axum::body::Bytes;

use super::{observability, provider};
use crate::api::admin::{admin_handler, AdminContext, AdminRouteSpec, AdminRoutes};
use crate::{AppState, GatewayError};

type DomainResult = Result<Option<axum::response::Response>, GatewayError>;

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    observability_routes(endpoint_routes(provider_routes(routes)))
}

async fn provider_dispatch(
    state: &AppState,
    admin: &AdminContext,
    body: Option<&Bytes>,
) -> DomainResult {
    if let Some(response) =
        provider::models::maybe_build_local_admin_provider_models_response(state, admin, body)
            .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        provider::crud::maybe_build_local_admin_providers_response(state, admin, body).await?
    {
        return Ok(Some(response));
    }
    provider::query::maybe_build_local_admin_provider_query_response(state, admin, body).await
}

async fn endpoint_dispatch(
    state: &AppState,
    admin: &AdminContext,
    body: Option<&Bytes>,
) -> DomainResult {
    if let Some(response) =
        provider::endpoint_keys::maybe_build_local_admin_endpoints_keys_response(state, admin, body)
            .await?
    {
        return Ok(Some(response));
    }
    provider::endpoints_admin::maybe_build_local_admin_endpoints_routes_response(state, admin, body)
        .await
}

async fn observability_dispatch(
    state: &AppState,
    admin: &AdminContext,
    body: Option<&Bytes>,
) -> DomainResult {
    if let Some(response) =
        observability::overview::maybe_build_overview_response(state, admin).await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        observability::maybe_build_local_admin_stats_response(state, admin).await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        observability::monitoring::maybe_build_local_admin_monitoring_response(state, admin).await?
    {
        return Ok(Some(response));
    }
    observability::maybe_build_local_admin_usage_response(state, admin, body).await
}

/// `(method, path, family, kind, scope)` registrations sharing one dispatcher.
type RouteRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

macro_rules! register {
    ($routes:expr, $rows:expr, $dispatch:ident) => {
        $rows
            .iter()
            .fold($routes, |routes, &(method, path, family, kind, scope)| {
                let spec = AdminRouteSpec::new(family, kind, scope);
                let handler = admin_handler!(|state, admin, body| $dispatch(state, admin, body));
                match method {
                    "GET" => routes.get(path, spec, handler),
                    "POST" => routes.post(path, spec, handler),
                    "PUT" => routes.put(path, spec, handler),
                    "PATCH" => routes.patch(path, spec, handler),
                    _ => routes.delete(path, spec, handler),
                }
            })
    };
}

const PROVIDER_ROUTES: &[RouteRow] = &[
    (
        "GET",
        "/api/admin/providers/",
        "providers_manage",
        "list_providers",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/providers/",
        "providers_manage",
        "create_provider",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/summary",
        "providers_manage",
        "summary_list",
        "admin:providers",
    ),
    (
        "PATCH",
        "/api/admin/providers/{provider_id}",
        "providers_manage",
        "update_provider",
        "admin:providers",
    ),
    (
        "DELETE",
        "/api/admin/providers/{provider_id}",
        "providers_manage",
        "delete_provider",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/summary",
        "providers_manage",
        "provider_summary",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/mapping-preview",
        "providers_manage",
        "mapping_preview",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/delete-task/{task_id}/",
        "providers_manage",
        "delete_provider_task",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/models",
        "provider_models_manage",
        "list_provider_models",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/providers/{provider_id}/models",
        "provider_models_manage",
        "create_provider_model",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/models/{model_id}",
        "provider_models_manage",
        "get_provider_model",
        "admin:providers",
    ),
    (
        "PATCH",
        "/api/admin/providers/{provider_id}/models/{model_id}",
        "provider_models_manage",
        "update_provider_model",
        "admin:providers",
    ),
    (
        "DELETE",
        "/api/admin/providers/{provider_id}/models/{model_id}",
        "provider_models_manage",
        "delete_provider_model",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/providers/{provider_id}/models/batch",
        "provider_models_manage",
        "batch_create_provider_models",
        "admin:providers",
    ),
    (
        "GET",
        "/api/admin/providers/{provider_id}/available-source-models",
        "provider_models_manage",
        "available_source_models",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/providers/{provider_id}/assign-global-models",
        "provider_models_manage",
        "assign_global_models",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/providers/{provider_id}/import-from-upstream",
        "provider_models_manage",
        "import_from_upstream",
        "admin:providers",
    ),
    (
        "POST",
        "/api/admin/provider-query/models/",
        "provider_query_manage",
        "query_models",
        "admin:provider_query",
    ),
];

fn provider_routes(routes: AdminRoutes) -> AdminRoutes {
    register!(routes, PROVIDER_ROUTES, provider_dispatch)
}

const ENDPOINT_ROUTES: &[RouteRow] = &[
    (
        "GET",
        "/api/admin/endpoints/keys/grouped-by-format",
        "endpoints_manage",
        "keys_grouped_by_format",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/keys/{key_id}/reveal",
        "endpoints_manage",
        "reveal_key",
        "admin:endpoints_manage",
    ),
    (
        "PUT",
        "/api/admin/endpoints/keys/{key_id}",
        "endpoints_manage",
        "update_key",
        "admin:endpoints_manage",
    ),
    (
        "DELETE",
        "/api/admin/endpoints/keys/{key_id}",
        "endpoints_manage",
        "delete_key",
        "admin:endpoints_manage",
    ),
    (
        "POST",
        "/api/admin/endpoints/keys/batch-delete",
        "endpoints_manage",
        "batch_delete_keys",
        "admin:endpoints_manage",
    ),
    (
        "POST",
        "/api/admin/endpoints/providers/{provider_id}/keys",
        "endpoints_manage",
        "create_provider_key",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/providers/{provider_id}/keys",
        "endpoints_manage",
        "list_provider_keys",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/providers/{provider_id}/endpoints",
        "endpoints_manage",
        "list_provider_endpoints",
        "admin:endpoints_manage",
    ),
    (
        "POST",
        "/api/admin/endpoints/providers/{provider_id}/endpoints",
        "endpoints_manage",
        "create_endpoint",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/{endpoint_id}/",
        "endpoints_manage",
        "get_endpoint",
        "admin:endpoints_manage",
    ),
    (
        "PUT",
        "/api/admin/endpoints/{endpoint_id}/",
        "endpoints_manage",
        "update_endpoint",
        "admin:endpoints_manage",
    ),
    (
        "DELETE",
        "/api/admin/endpoints/{endpoint_id}/",
        "endpoints_manage",
        "delete_endpoint",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/{endpoint_id}/rules/reveal",
        "endpoints_manage",
        "reveal_endpoint_rules",
        "admin:endpoints_manage",
    ),
    (
        "GET",
        "/api/admin/endpoints/defaults/{api_format}/body-rules",
        "endpoints_manage",
        "default_body_rules",
        "admin:endpoints_manage",
    ),
];

fn endpoint_routes(routes: AdminRoutes) -> AdminRoutes {
    register!(routes, ENDPOINT_ROUTES, endpoint_dispatch)
}

const OBSERVABILITY_ROUTES: &[RouteRow] = &[
    (
        "GET",
        "/api/admin/overview/dashboard/",
        "overview_manage",
        "dashboard",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/dashboard/summary/",
        "overview_manage",
        "dashboard_summary",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/dashboard/total/",
        "overview_manage",
        "dashboard_total",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/dashboard/charts/",
        "overview_manage",
        "dashboard_charts",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/summary/",
        "overview_manage",
        "summary",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/timeseries/",
        "overview_manage",
        "timeseries",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/breakdown/",
        "overview_manage",
        "breakdown",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/users/",
        "overview_manage",
        "users",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/consumption/",
        "overview_manage",
        "consumption",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/costs/",
        "overview_manage",
        "costs",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/operations/live/",
        "overview_manage",
        "operations_live",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/operations/performance/",
        "overview_manage",
        "operations_performance",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/operations/resources/",
        "overview_manage",
        "operations_resources",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/overview/users/{user_id}/",
        "overview_manage",
        "user_detail",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/usage/aggregation/stats/",
        "usage_manage",
        "aggregation_stats",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/stats/",
        "usage_manage",
        "stats",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/heatmap/",
        "usage_manage",
        "heatmap",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/records/",
        "usage_manage",
        "records",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/active/",
        "usage_manage",
        "active",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/cache-affinity/hit-analysis/",
        "usage_manage",
        "cache_affinity_hit_analysis",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/cache-affinity/interval-timeline/",
        "usage_manage",
        "cache_affinity_interval_timeline",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/cache-affinity/ttl-analysis/",
        "usage_manage",
        "cache_affinity_ttl_analysis",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/{usage_id}/curl",
        "usage_manage",
        "curl",
        "admin:usage",
    ),
    (
        "POST",
        "/api/admin/usage/{usage_id}/replay",
        "usage_manage",
        "replay",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/usage/{usage_id}",
        "usage_manage",
        "detail",
        "admin:usage",
    ),
    (
        "GET",
        "/api/admin/stats/comparison/",
        "stats_manage",
        "comparison",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/errors/distribution/",
        "stats_manage",
        "error_distribution",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/performance/percentiles/",
        "stats_manage",
        "performance_percentiles",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/performance/providers/",
        "stats_manage",
        "provider_performance",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/cost/forecast/",
        "stats_manage",
        "cost_forecast",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/cost/savings/",
        "stats_manage",
        "cost_savings",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/leaderboard/api-keys/",
        "stats_manage",
        "leaderboard_api_keys",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/leaderboard/models/",
        "stats_manage",
        "leaderboard_models",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/leaderboard/user-groups/",
        "stats_manage",
        "leaderboard_user_groups",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/leaderboard/users/",
        "stats_manage",
        "leaderboard_users",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/stats/time-series/",
        "stats_manage",
        "time_series",
        "admin:stats",
    ),
    (
        "GET",
        "/api/admin/monitoring/system-status/",
        "monitoring",
        "system_status",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/resilience-status/",
        "monitoring",
        "monitoring_resilience",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/resilience/circuit-history/",
        "monitoring",
        "monitoring_resilience",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/resilience/error-stats",
        "monitoring",
        "monitoring_resilience",
        "admin:monitoring",
    ),
    (
        "DELETE",
        "/api/admin/monitoring/resilience/error-stats",
        "monitoring",
        "monitoring_resilience",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/cache/",
        "monitoring",
        "monitoring_cache",
        "admin:monitoring",
    ),
    (
        "DELETE",
        "/api/admin/monitoring/cache/",
        "monitoring",
        "monitoring_cache",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/cache/{*rest}",
        "monitoring",
        "monitoring_cache",
        "admin:monitoring",
    ),
    (
        "DELETE",
        "/api/admin/monitoring/cache/{*rest}",
        "monitoring",
        "monitoring_cache",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/trace/stats/provider/{*rest}",
        "monitoring",
        "trace_provider_stats",
        "admin:monitoring",
    ),
    (
        "GET",
        "/api/admin/monitoring/trace/{*rest}",
        "monitoring",
        "trace_request",
        "admin:monitoring",
    ),
];

fn observability_routes(routes: AdminRoutes) -> AdminRoutes {
    register!(routes, OBSERVABILITY_ROUTES, observability_dispatch)
}
