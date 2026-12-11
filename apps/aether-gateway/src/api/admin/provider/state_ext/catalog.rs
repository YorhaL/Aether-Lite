use super::*;
use crate::AppState;

impl AppState {
    pub(crate) async fn set_provider_catalog_key_learned_rpm_limit(
        &self,
        key_id: &str,
        learned_rpm_limit: Option<u32>,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<
        Option<aether_db::repository::provider_catalog::StoredProviderCatalogKey>,
        GatewayError,
    > {
        use aether_db::repository::provider_catalog::{
            ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
        };

        for _ in 0..4 {
            let Some(current) = self
                .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                .await?
                .into_iter()
                .next()
            else {
                return Ok(None);
            };
            let expected = ProviderCatalogKeyAdaptiveState::from(&current);
            if expected.learned_rpm_limit == learned_rpm_limit {
                return Ok(Some(current));
            }
            let mut next = expected.clone();
            next.learned_rpm_limit = learned_rpm_limit;
            if self
                .compare_and_update_provider_catalog_key_adaptive_state(
                    &ProviderCatalogKeyAdaptiveStateUpdate {
                        key_id: key_id.to_string(),
                        expected,
                        next,
                        status_snapshot_patch: serde_json::json!({
                            "learning_confidence": 0.0,
                            "enforcement_active": false
                        }),
                        updated_at_unix_secs,
                    },
                )
                .await?
            {
                return Ok(self
                    .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                    .await?
                    .into_iter()
                    .next());
            }
        }

        Err(GatewayError::Internal(format!(
            "provider key {key_id} adaptive state changed repeatedly while updating"
        )))
    }
}
