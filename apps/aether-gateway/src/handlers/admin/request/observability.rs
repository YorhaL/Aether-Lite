use super::AdminAppState;
use crate::GatewayError;

impl<'a> AdminAppState<'a> {
    pub(crate) async fn find_request_usage_by_id(
        &self,
        usage_id: &str,
    ) -> Result<Option<aether_db::repository::usage::StoredRequestUsageAudit>, GatewayError> {
        self.app
            .data
            .find_request_usage_by_id(usage_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn resolve_request_usage_body_ref(
        &self,
        body_ref: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        self.app
            .data
            .resolve_request_usage_body_ref(body_ref)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_request_usage_body_payload(
        &self,
        body_ref: &str,
    ) -> Result<Option<aether_db::repository::usage::StoredUsageBodyPayload>, GatewayError> {
        self.app
            .data
            .read_request_usage_body_payload(body_ref)
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))
    }
}
