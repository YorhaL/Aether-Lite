use crate::api::admin::core::provider::redaction::{
    admin_secret_safe_body_rules, admin_secret_safe_header_rules, admin_secret_safe_json,
    admin_secret_safe_url,
};
use crate::api::admin::system::settings::configs::is_sensitive_admin_system_config_key;
use crate::api::admin::system::transfer::SystemExportMode;
pub(crate) use crate::api::admin::system::transfer::ADMIN_SYSTEM_CONFIG_EXPORT_VERSION;
use crate::api::ai::admin_endpoint_signature_parts;
use crate::handlers::shared::decrypt_catalog_secret_with_fallbacks;
use aether_db::repository::provider_catalog::StoredProviderCatalogEndpoint;

pub(crate) const ADMIN_SYSTEM_EXPORT_PAGE_LIMIT: usize = 10_000;

pub(super) fn resolve_admin_system_export_key_api_formats(
    raw_formats: Option<&serde_json::Value>,
    provider_endpoint_formats: &[String],
) -> Vec<String> {
    crate::api::admin::system::transfer::resolve_admin_system_export_key_api_formats(
        raw_formats,
        provider_endpoint_formats,
        |value| {
            admin_endpoint_signature_parts(value).map(|(signature, _, _)| signature.to_string())
        },
    )
}

pub(super) fn collect_admin_system_export_provider_endpoint_formats(
    endpoints: &[StoredProviderCatalogEndpoint],
) -> Vec<String> {
    crate::api::admin::system::transfer::collect_admin_system_export_provider_endpoint_formats(
        endpoints,
        |value| {
            admin_endpoint_signature_parts(value).map(|(signature, _, _)| signature.to_string())
        },
    )
}

pub(crate) fn project_admin_system_export_json(
    mode: SystemExportMode,
    value: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    value.map(|value| {
        if mode.credentials_are_exported() {
            value.clone()
        } else {
            admin_secret_safe_json(Some(value))
        }
    })
}

pub(super) fn project_admin_system_export_header_rules(
    mode: SystemExportMode,
    value: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    value.map(|value| {
        if mode.credentials_are_exported() {
            value.clone()
        } else {
            admin_secret_safe_header_rules(Some(value))
        }
    })
}

pub(super) fn project_admin_system_export_body_rules(
    mode: SystemExportMode,
    value: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    value.map(|value| {
        if mode.credentials_are_exported() {
            value.clone()
        } else {
            admin_secret_safe_body_rules(Some(value))
        }
    })
}

pub(crate) fn project_admin_system_export_optional_url(
    mode: SystemExportMode,
    value: Option<&str>,
) -> Option<String> {
    value.and_then(|value| {
        if mode.credentials_are_exported() {
            Some(value.to_string())
        } else {
            admin_secret_safe_url(Some(value))
                .as_str()
                .map(ToOwned::to_owned)
        }
    })
}

pub(crate) fn project_admin_system_export_url(mode: SystemExportMode, value: &str) -> String {
    project_admin_system_export_optional_url(mode, Some(value)).unwrap_or_default()
}
