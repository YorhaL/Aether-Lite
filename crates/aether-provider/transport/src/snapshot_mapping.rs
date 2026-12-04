use aether_crypto::{decrypt_fernet_ciphertext, looks_like_fernet_ciphertext};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::DataLayerError;

use super::{
    GatewayProviderTransportEndpoint, GatewayProviderTransportKey, GatewayProviderTransportProvider,
};

const PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_FAMILY: &str = "aether-provider-catalog-credential-";
const PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_V2: &str = "aether-provider-catalog-credential-v2:";
const PROVIDER_CATALOG_CREDENTIAL_PURPOSE_V2: &str = "provider-catalog-credential-bound-v2";
const RUNTIME_SECRET_ENVELOPE_PREFIX: &str = "aether-runtime-secret-v1:";

pub(super) fn map_provider(
    provider: StoredProviderCatalogProvider,
) -> GatewayProviderTransportProvider {
    GatewayProviderTransportProvider {
        id: provider.id,
        name: provider.name,
        is_active: provider.is_active,
        concurrent_limit: provider.concurrent_limit,
        max_retries: provider.max_retries,
        request_timeout_secs: provider.request_timeout_secs,
        stream_first_byte_timeout_secs: provider.stream_first_byte_timeout_secs,
        config: normalize_provider_config(provider.config),
    }
}

pub(super) fn map_endpoint(
    endpoint: StoredProviderCatalogEndpoint,
) -> GatewayProviderTransportEndpoint {
    GatewayProviderTransportEndpoint {
        id: endpoint.id,
        provider_id: endpoint.provider_id,
        api_format: endpoint.api_format,
        is_active: endpoint.is_active,
        base_url: endpoint.base_url,
        header_rules: normalize_optional_json(endpoint.header_rules),
        body_rules: normalize_optional_json(endpoint.body_rules),
        max_retries: endpoint.max_retries,
        custom_path: endpoint.custom_path,
        config: normalize_optional_json(endpoint.config),
    }
}

pub(super) fn map_key(
    key: StoredProviderCatalogKey,
    encryption_key: &str,
    fallback_encryption_keys: &[String],
) -> Result<GatewayProviderTransportKey, DataLayerError> {
    let decrypted_api_key = key
        .encrypted_api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|ciphertext| {
            decrypt_secret(
                encryption_key,
                fallback_encryption_keys,
                ciphertext,
                &key.provider_id,
                &key.id,
                "api-key",
                "provider_api_keys.api_key",
            )
        })
        .transpose()?
        .unwrap_or_default();

    Ok(GatewayProviderTransportKey {
        id: key.id,
        provider_id: key.provider_id,
        name: key.name,
        auth_type: key.auth_type,
        is_active: key.is_active,
        api_formats: normalize_string_list(
            normalize_optional_json(key.api_formats),
            "provider_api_keys.api_formats",
        )?,
        allowed_models: normalize_string_list(
            normalize_optional_json(key.allowed_models),
            "provider_api_keys.allowed_models",
        )?,
        capabilities: normalize_optional_json(key.capabilities),
        rate_multipliers: normalize_optional_json(key.rate_multipliers),
        global_priority_by_format: normalize_optional_json(key.global_priority_by_format),
        expires_at_unix_secs: key.expires_at_unix_secs,
        fingerprint: normalize_optional_json(key.fingerprint),
        decrypted_api_key,
    })
}

fn normalize_optional_json(value: Option<serde_json::Value>) -> Option<serde_json::Value> {
    match value {
        Some(serde_json::Value::Null) | None => None,
        Some(value) => Some(value),
    }
}

fn normalize_provider_config(value: Option<serde_json::Value>) -> Option<serde_json::Value> {
    let mut config = normalize_optional_json(value)?.as_object()?.clone();
    config.retain(|key, _| {
        matches!(
            key.as_str(),
            "chat_pii_redaction" | "failover_rules" | "responses_websocket"
        )
    });
    (!config.is_empty()).then_some(serde_json::Value::Object(config))
}

fn decrypt_secret(
    encryption_key: &str,
    fallback_encryption_keys: &[String],
    ciphertext: &str,
    provider_id: &str,
    key_id: &str,
    field: &str,
    field_name: &str,
) -> Result<String, DataLayerError> {
    if let Some(runtime_envelope) = ciphertext.strip_prefix(PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_V2)
    {
        let inner_ciphertext = runtime_envelope
            .strip_prefix(RUNTIME_SECRET_ENVELOPE_PREFIX)
            .ok_or_else(|| {
                DataLayerError::UnexpectedValue(format!(
                    "{field_name} has an invalid provider catalog credential envelope"
                ))
            })?;
        let protected = decrypt_fernet_with_fallbacks(
            encryption_key,
            fallback_encryption_keys,
            inner_ciphertext,
            field_name,
        )?;
        let purpose = provider_catalog_credential_purpose(provider_id, key_id, field);
        return protected
            .strip_prefix(&purpose)
            .and_then(|value| value.strip_prefix('\0'))
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                DataLayerError::UnexpectedValue(format!(
                    "{field_name} provider catalog credential authentication failed"
                ))
            });
    }
    if ciphertext.starts_with(PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_FAMILY)
        || ciphertext.starts_with("aether-")
    {
        return Err(DataLayerError::UnexpectedValue(format!(
            "{field_name} has an unsupported or incorrectly bound Aether secret envelope"
        )));
    }
    if !looks_like_fernet_ciphertext(ciphertext) {
        return Err(DataLayerError::UnexpectedValue(format!(
            "{field_name} is not an authenticated ciphertext"
        )));
    }

    let plaintext = decrypt_fernet_with_fallbacks(
        encryption_key,
        fallback_encryption_keys,
        ciphertext,
        field_name,
    )?;
    if plaintext.contains('\0') {
        return Err(DataLayerError::UnexpectedValue(format!(
            "{field_name} legacy ciphertext contains reserved framing"
        )));
    }
    Ok(plaintext)
}

pub(super) fn fallback_encryption_keys(primary_encryption_key: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for env_key in ["AETHER_GATEWAY_DATA_ENCRYPTION_KEY", "ENCRYPTION_KEY"] {
        let Ok(value) = std::env::var(env_key) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty()
            || value == primary_encryption_key
            || keys.iter().any(|existing| existing == value)
        {
            continue;
        }
        keys.push(value.to_string());
    }
    keys
}

fn normalize_string_list(
    raw: Option<serde_json::Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, DataLayerError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    normalize_string_list_value(&raw, field_name)
}

fn normalize_string_list_value(
    raw: &serde_json::Value,
    field_name: &str,
) -> Result<Option<Vec<String>>, DataLayerError> {
    match raw {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Array(items) => normalize_string_list_array(items, field_name).map(Some),
        serde_json::Value::String(raw) => normalize_embedded_string_list(raw, field_name),
        _ => Err(DataLayerError::UnexpectedValue(format!(
            "{field_name} is not a JSON array"
        ))),
    }
}

fn normalize_embedded_string_list(
    raw: &str,
    field_name: &str,
) -> Result<Option<Vec<String>>, DataLayerError> {
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("null") {
        return Ok(None);
    }
    if let Ok(decoded) = serde_json::from_str::<serde_json::Value>(raw) {
        return normalize_string_list_value(&decoded, field_name);
    }
    Ok(Some(vec![raw.to_string()]))
}

fn normalize_string_list_array(
    items: &[serde_json::Value],
    field_name: &str,
) -> Result<Vec<String>, DataLayerError> {
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        let Some(value) = item.as_str() else {
            return Err(DataLayerError::UnexpectedValue(format!(
                "{field_name} contains a non-string item"
            )));
        };
        let value = value.trim();
        if !value.is_empty() {
            values.push(value.to_string());
        }
    }
    Ok(values)
}

fn provider_catalog_credential_purpose(provider_id: &str, key_id: &str, field: &str) -> String {
    format!(
        "{PROVIDER_CATALOG_CREDENTIAL_PURPOSE_V2}\0provider-id-bytes={}\0{provider_id}\0key-id-bytes={}\0{key_id}\0field={field}",
        provider_id.len(),
        key_id.len(),
    )
}

fn decrypt_fernet_with_fallbacks(
    encryption_key: &str,
    fallback_encryption_keys: &[String],
    ciphertext: &str,
    field_name: &str,
) -> Result<String, DataLayerError> {
    match decrypt_fernet_ciphertext(encryption_key, ciphertext) {
        Ok(value) => Ok(value),
        Err(error) => {
            for fallback_encryption_key in fallback_encryption_keys {
                if let Ok(value) = decrypt_fernet_ciphertext(fallback_encryption_key, ciphertext) {
                    return Ok(value);
                }
            }
            Err(DataLayerError::UnexpectedValue(format!(
                "failed to decrypt {field_name}: {error}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use aether_crypto::{encrypt_fernet_plaintext, DEVELOPMENT_ENCRYPTION_KEY};
    use aether_data_contracts::repository::provider_catalog::{
        StoredProviderCatalogKey, StoredProviderCatalogProvider,
    };
    use serde_json::json;

    use super::{
        map_key, map_provider, provider_catalog_credential_purpose,
        PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_V2, RUNTIME_SECRET_ENVELOPE_PREFIX,
    };

    #[test]
    fn map_provider_preserves_responses_websocket_config() {
        let provider = StoredProviderCatalogProvider::new(
            "provider-ws".to_string(),
            "WS Provider".to_string(),
            None,
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            None,
            None,
            None,
            None,
            Some(json!({
                "responses_websocket": { "enabled": true },
                "failover_rules": { "enabled": true },
                "chat_pii_redaction": { "enabled": false },
                "unexpected_key": true
            })),
        );

        let mapped = map_provider(provider);
        let config = mapped.config.expect("provider config should be retained");
        assert_eq!(
            config.get("responses_websocket"),
            Some(&json!({ "enabled": true }))
        );
        assert_eq!(
            config.get("failover_rules"),
            Some(&json!({ "enabled": true }))
        );
        assert_eq!(
            config.get("chat_pii_redaction"),
            Some(&json!({ "enabled": false }))
        );
        assert!(config.get("unexpected_key").is_none());
    }

    #[test]
    fn map_key_decrypts_bound_v2_api_key_envelope() {
        let provider_id = "provider-cmc";
        let key_id = "key-cmc-jp";
        let purpose = provider_catalog_credential_purpose(provider_id, key_id, "api-key");
        let ciphertext =
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, &format!("{purpose}\0sk-secret"))
                .expect("v2 payload should encrypt");
        let sealed = format!(
            "{PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_V2}{RUNTIME_SECRET_ENVELOPE_PREFIX}{ciphertext}"
        );
        let stored = StoredProviderCatalogKey::new(
            key_id.to_string(),
            provider_id.to_string(),
            "JP".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(None, sealed, None, None, None, None, None)
        .expect("key transport should build");

        let mapped = map_key(stored, DEVELOPMENT_ENCRYPTION_KEY, &[])
            .expect("bound v2 api-key envelope must decrypt");
        assert_eq!(mapped.decrypted_api_key, "sk-secret");
    }

    #[test]
    fn map_key_rejects_bound_v2_envelope_for_different_key_id() {
        let purpose = provider_catalog_credential_purpose("provider-cmc", "key-other", "api-key");
        let ciphertext =
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, &format!("{purpose}\0sk-secret"))
                .expect("v2 payload should encrypt");
        let sealed = format!(
            "{PROVIDER_CATALOG_CREDENTIAL_ENVELOPE_V2}{RUNTIME_SECRET_ENVELOPE_PREFIX}{ciphertext}"
        );
        let stored = StoredProviderCatalogKey::new(
            "key-cmc-jp".to_string(),
            "provider-cmc".to_string(),
            "JP".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(None, sealed, None, None, None, None, None)
        .expect("key transport should build");

        let err = map_key(stored, DEVELOPMENT_ENCRYPTION_KEY, &[])
            .expect_err("rebound v2 envelope must fail authentication");
        assert!(err
            .to_string()
            .contains("provider catalog credential authentication failed"));
    }
}
