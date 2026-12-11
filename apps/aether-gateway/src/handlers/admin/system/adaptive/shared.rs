use crate::handlers::admin::request::AdminAppState;
use crate::GatewayError;
use aether_db::repository::provider_catalog::StoredProviderCatalogKey;
use axum::{body::Body, response::Response};

pub(super) fn admin_adaptive_key_id_from_path(path: &str) -> Option<String> {
    crate::admin_core::system::admin_adaptive_key_id_from_path(path)
}
