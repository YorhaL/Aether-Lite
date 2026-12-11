//! Native route table for the observability domain.
//!
//! Each route declares the same audit family/kind as the retired string
//! classifier; the dispatcher selects its builder from that kind.

use axum::body::Bytes;

use super::observability;
use crate::api::admin::{admin_handler, AdminContext, AdminRouteSpec, AdminRoutes};
use crate::{AppState, GatewayError};

type DomainResult = Result<Option<axum::response::Response>, GatewayError>;

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    observability_routes(routes)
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
