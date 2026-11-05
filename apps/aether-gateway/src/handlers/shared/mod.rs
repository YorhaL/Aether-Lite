mod admin_proxy;
mod api_keys;
mod auth_api_key_secret;
mod catalog;
mod email_templates;
mod external_models;
pub(crate) mod health_monitor;
mod identity_oauth_provider_secret;
mod module_status;
mod multipart;
mod normalize;
mod payloads;
mod request_utils;
mod runtime_secret;
mod system_config_values;
mod usage_stats;

pub(crate) use self::admin_proxy::{
    attach_admin_audit_response, build_admin_proxy_auth_required_response,
    build_admin_route_not_found_response,
};
pub(crate) use self::api_keys::{
    api_key_placeholder_display, configured_api_key_prefix, generate_gateway_api_key_plaintext,
    generate_gateway_secret_plaintext, masked_gateway_api_key_display, masked_secret_display,
    normalize_optional_api_key_concurrent_limit,
};
pub(crate) use self::auth_api_key_secret::{
    decrypt_or_migrate_auth_api_key_secret, open_auth_api_key_secret, seal_auth_api_key_secret,
};
pub(crate) use self::catalog::{
    build_admin_provider_key_response, decrypt_catalog_secret_with_fallbacks,
    default_provider_key_status_snapshot, effective_catalog_encryption_key,
    encrypt_catalog_secret_with_fallbacks, masked_catalog_api_key,
    masked_catalog_api_key_for_provider, provider_catalog_key_supports_format,
    provider_key_health_summary, provider_key_health_summary_at,
    provider_key_status_snapshot_payload, take_secret_prefix, take_secret_suffix,
};
pub(crate) use self::email_templates::{
    admin_email_template_definition, admin_email_template_html_key,
    admin_email_template_subject_key, escape_admin_email_template_html,
    read_admin_email_template_payload, render_admin_email_template_html,
};
pub(crate) use self::external_models::OFFICIAL_EXTERNAL_MODEL_PROVIDERS;
pub(crate) use self::identity_oauth_provider_secret::{
    decrypt_or_migrate_identity_oauth_provider_client_secret,
    identity_oauth_provider_secret_binding_matches, seal_identity_oauth_provider_client_secret,
};
pub(crate) use self::module_status::{
    module_enabled_config_key, read_module_enabled, REFERRAL_ENABLED_CONFIG_KEY,
};
pub(crate) use self::multipart::{
    find_multipart_boundary, find_multipart_boundary_after_crlf, parse_multipart_boundary,
    MAX_MULTIPART_PARTS, MAX_MULTIPART_PART_HEADER_BYTES,
};
pub(crate) use self::normalize::{
    deserialize_optional_f64_patch, deserialize_optional_json_patch,
    deserialize_optional_string_list_patch, ip_rule_pattern_matches, ip_rules_allow,
    json_ip_rules_allow, normalize_feature_settings, normalize_ip_rules, normalize_json_array,
    normalize_json_object, normalize_string_list, parse_json_ip_rules,
};
pub(crate) use self::payloads::{
    InternalGatewayAuthContextRequest, InternalGatewayExecuteRequest, InternalGatewayResolveRequest,
};
pub(crate) use self::provider_catalog_credential::{
    open_provider_catalog_credential, seal_provider_catalog_credential,
    ProviderCatalogCredentialField, ProviderCatalogCredentialProjection,
};

pub(crate) use self::request_utils::{
    admin_proxy_local_requires_buffered_body, internal_proxy_local_requires_buffered_body,
    json_string_list, local_proxy_route_requires_buffered_body,
    mark_external_models_official_providers, public_support_local_requires_buffered_body,
    query_param_bool, query_param_optional_bool, query_param_value,
    request_enables_control_execute, rust_auth_terminates_provider_credentials,
    sanitize_upstream_path_and_query, security_log_url_origin,
    should_strip_forwarded_provider_credential_header, should_strip_forwarded_trusted_admin_header,
    strip_query_param, unix_ms_to_rfc3339, unix_secs_to_rfc3339,
};
pub(crate) use self::runtime_secret::{
    open_runtime_secret_payload, open_runtime_secret_payload_with_encryption_key,
    runtime_secret_payload_is_sealed, seal_runtime_secret_payload,
    seal_runtime_secret_payload_with_encryption_key,
};
pub(crate) use self::system_config_values::{
    decrypt_or_migrate_ldap_bind_password, decrypt_or_migrate_smtp_password,
    decrypt_or_migrate_system_config_secret, decrypt_system_config_secret,
    encrypt_ldap_bind_password, encrypt_smtp_password, encrypt_system_config_secret,
    ldap_attribute_description_is_valid, ldap_bind_password_binding_matches,
    ldap_distinguished_name_is_valid, ldap_module_config_is_valid, ldap_search_filter_is_valid,
    module_available_from_env, normalize_ldap_transport_server_url, smtp_password_binding,
    system_config_bool, system_config_string, SmtpPasswordBinding,
};
pub(crate) use self::usage_stats::{
    admin_stats_bad_request_response, parse_bounded_u32, round_to, sample_interval_timeline,
    AdminStatsTimeRange, AdminStatsUsageFilter,
};

mod provider_catalog_credential;

pub(crate) use admin_proxy::mark_sensitive_admin_response_no_store;
