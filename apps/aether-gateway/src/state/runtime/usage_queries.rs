use crate::{AppState, GatewayError};
use aether_db::repository::{candidates, usage};
use usage::{StoredUsageDailySummary, UsageDailyHeatmapQuery};

impl AppState {
    pub(crate) async fn query_usage_analytics(
        &self,
        query: &usage::UsageAnalyticsQuery,
    ) -> Result<usage::StoredUsageAnalytics, GatewayError> {
        self.data
            .query_usage_analytics(query)
            .await
            .map_err(|err| match err {
                aether_db::DataLayerError::InvalidInput(message)
                    if query.view == usage::UsageAnalyticsView::DashboardCharts =>
                {
                    GatewayError::Client {
                        status: http::StatusCode::UNPROCESSABLE_ENTITY,
                        message,
                    }
                }
                err => GatewayError::Internal(err.to_string()),
            })
    }

    pub(crate) async fn read_request_candidates_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Vec<candidates::StoredRequestCandidate>, GatewayError> {
        self.data
            .list_request_candidates_by_request_id(request_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_request_candidates_by_provider_id(
        &self,
        provider_id: &str,
        limit: usize,
    ) -> Result<Vec<candidates::StoredRequestCandidate>, GatewayError> {
        self.data
            .list_request_candidates_by_provider_id(provider_id, limit)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
