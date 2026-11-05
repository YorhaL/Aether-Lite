use async_trait::async_trait;

const REDACTED_DEBUG_VALUE: &str = "[REDACTED]";

fn redacted_debug_option<T>(value: &Option<T>) -> Option<&'static str> {
    value.as_ref().map(|_| REDACTED_DEBUG_VALUE)
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogUpstreamMetadataNamespaceUpdate {
    pub namespace: String,
    pub value: serde_json::Value,
}

impl std::fmt::Debug for ProviderCatalogUpstreamMetadataNamespaceUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogUpstreamMetadataNamespaceUpdate")
            .field("namespace", &self.namespace)
            .field("value", &REDACTED_DEBUG_VALUE)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyAdaptiveState {
    pub learned_rpm_limit: Option<u32>,
    pub concurrent_429_count: Option<u32>,
    pub rpm_429_count: Option<u32>,
    pub last_429_at_unix_secs: Option<u64>,
    pub last_429_type: Option<String>,
    pub adjustment_history: Option<serde_json::Value>,
    pub utilization_samples: Option<serde_json::Value>,
    pub last_probe_increase_at_unix_secs: Option<u64>,
    pub last_rpm_peak: Option<u32>,
}

impl ProviderCatalogKeyAdaptiveState {
    pub fn canonicalized(&self) -> Self {
        let mut state = self.clone();
        state.concurrent_429_count = Some(state.concurrent_429_count.unwrap_or(0));
        state.rpm_429_count = Some(state.rpm_429_count.unwrap_or(0));
        state
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyAdaptiveStateUpdate {
    pub key_id: String,
    pub expected: ProviderCatalogKeyAdaptiveState,
    pub next: ProviderCatalogKeyAdaptiveState,
    /// Top-level status fields owned by adaptive rate-limit learning.
    pub status_snapshot_patch: serde_json::Value,
    pub updated_at_unix_secs: Option<u64>,
}

impl std::fmt::Debug for ProviderCatalogKeyAdaptiveStateUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogKeyAdaptiveStateUpdate")
            .field("key_id", &self.key_id)
            .field("expected", &self.expected)
            .field("next", &self.next)
            .field("status_snapshot_patch", &REDACTED_DEBUG_VALUE)
            .field("updated_at_unix_secs", &self.updated_at_unix_secs)
            .finish()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyRuntimeMetadataUpdate {
    pub key_id: String,
    pub namespace: String,
    /// Value observed for `namespace` immediately before calculating the update.
    ///
    /// `None` means that the namespace was absent.  The repository must compare
    /// this value atomically with the stored namespace and return `false` when a
    /// concurrent writer changed it.  This makes read/modify/write metadata
    /// producers safe across gateway instances without replacing the whole
    /// `upstream_metadata` document.
    pub expected_upstream_metadata_value: Option<serde_json::Value>,
    pub upstream_metadata_value: serde_json::Value,
    /// Top-level status fields owned by the metadata producer, normally `quota`.
    pub status_snapshot_patch: serde_json::Value,
    pub updated_at_unix_secs: Option<u64>,
}

impl std::fmt::Debug for ProviderCatalogKeyRuntimeMetadataUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogKeyRuntimeMetadataUpdate")
            .field("key_id", &self.key_id)
            .field("namespace", &self.namespace)
            .field(
                "expected_upstream_metadata_value",
                &redacted_debug_option(&self.expected_upstream_metadata_value),
            )
            .field("upstream_metadata_value", &REDACTED_DEBUG_VALUE)
            .field("status_snapshot_patch", &REDACTED_DEBUG_VALUE)
            .field("updated_at_unix_secs", &self.updated_at_unix_secs)
            .finish()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyStatusSnapshotUpdate {
    pub key_id: String,
    /// Top-level status fields owned by the caller.
    pub status_snapshot_patch: serde_json::Value,
    pub updated_at_unix_secs: Option<u64>,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyHealthStateUpdate {
    pub key_id: String,
    pub expected_health_by_format: Option<serde_json::Value>,
    pub expected_circuit_breaker_by_format: Option<serde_json::Value>,
    pub health_by_format: Option<serde_json::Value>,
    pub circuit_breaker_by_format: Option<serde_json::Value>,
}

impl std::fmt::Debug for ProviderCatalogKeyHealthStateUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogKeyHealthStateUpdate")
            .field("key_id", &self.key_id)
            .field("expected_health_by_format", &self.expected_health_by_format)
            .field(
                "expected_circuit_breaker_by_format",
                &self.expected_circuit_breaker_by_format,
            )
            .field("health_by_format", &self.health_by_format)
            .field("circuit_breaker_by_format", &self.circuit_breaker_by_format)
            .finish()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogProviderConfigCasUpdate {
    pub provider_id: String,
    pub expected_config: Option<serde_json::Value>,
    pub config: Option<serde_json::Value>,
}

impl std::fmt::Debug for ProviderCatalogProviderConfigCasUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogProviderConfigCasUpdate")
            .field("provider_id", &self.provider_id)
            .field(
                "expected_config",
                &redacted_debug_option(&self.expected_config),
            )
            .field("config", &redacted_debug_option(&self.config))
            .finish()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogProxyCasUpdate {
    pub record_id: String,
    pub expected_proxy: Option<serde_json::Value>,
    pub proxy: Option<serde_json::Value>,
}

impl std::fmt::Debug for ProviderCatalogProxyCasUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogProxyCasUpdate")
            .field("record_id", &self.record_id)
            .field(
                "expected_proxy",
                &redacted_debug_option(&self.expected_proxy),
            )
            .finish()
    }
}

/// Secret-only migration fenced by the complete catalog-key credential
/// identity. The provider fence prevents a legacy credential from being
/// re-encrypted for an obsolete provider after a concurrent key move.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCatalogKeyCredentialsCasUpdate {
    pub key_id: String,
    pub expected_provider_id: String,
    pub expected_encrypted_api_key: Option<String>,

    pub encrypted_api_key: Option<String>,
}

impl std::fmt::Debug for ProviderCatalogKeyCredentialsCasUpdate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCatalogKeyCredentialsCasUpdate")
            .field("key_id", &self.key_id)
            .field("expected_provider_id", &self.expected_provider_id)
            .field(
                "expected_encrypted_api_key",
                &redacted_debug_option(&self.expected_encrypted_api_key),
            )
            .field(
                "encrypted_api_key",
                &redacted_debug_option(&self.encrypted_api_key),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredProviderCatalogProvider {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub website: Option<String>,
    pub provider_priority: i32,
    pub is_active: bool,
    pub concurrent_limit: Option<i32>,
    pub max_retries: Option<i32>,
    pub request_timeout_secs: Option<f64>,
    pub stream_first_byte_timeout_secs: Option<f64>,
    pub config: Option<serde_json::Value>,
    pub created_at_unix_ms: Option<u64>,
    pub updated_at_unix_secs: Option<u64>,
}

impl std::fmt::Debug for StoredProviderCatalogProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredProviderCatalogProvider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("is_active", &self.is_active)
            .field("config", &redacted_debug_option(&self.config))
            .field("created_at_unix_ms", &self.created_at_unix_ms)
            .field("updated_at_unix_secs", &self.updated_at_unix_secs)
            .finish_non_exhaustive()
    }
}

impl StoredProviderCatalogProvider {
    pub fn new(
        id: String,
        name: String,
        website: Option<String>,
    ) -> Result<Self, crate::DataLayerError> {
        if name.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "providers.name is empty".to_string(),
            ));
        }
        Ok(Self {
            id,
            name,
            description: None,
            website,
            provider_priority: 0,
            is_active: true,
            concurrent_limit: None,
            max_retries: None,
            request_timeout_secs: None,
            stream_first_byte_timeout_secs: None,
            config: None,
            created_at_unix_ms: None,
            updated_at_unix_secs: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transport_fields(
        mut self,
        is_active: bool,
        concurrent_limit: Option<i32>,
        max_retries: Option<i32>,
        request_timeout_secs: Option<f64>,
        stream_first_byte_timeout_secs: Option<f64>,
        config: Option<serde_json::Value>,
    ) -> Self {
        self.is_active = is_active;
        self.concurrent_limit = concurrent_limit;
        self.max_retries = max_retries;
        self.request_timeout_secs = request_timeout_secs;
        self.stream_first_byte_timeout_secs = stream_first_byte_timeout_secs;
        self.config = config;
        self
    }

    pub fn with_description(mut self, description: Option<String>) -> Self {
        self.description = description;
        self
    }

    pub fn with_routing_fields(mut self, provider_priority: i32) -> Self {
        self.provider_priority = provider_priority;
        self
    }

    pub fn with_timestamps(
        mut self,
        created_at_unix_ms: Option<u64>,
        updated_at_unix_secs: Option<u64>,
    ) -> Self {
        self.created_at_unix_ms = created_at_unix_ms;
        self.updated_at_unix_secs = updated_at_unix_secs;
        self
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredProviderCatalogEndpoint {
    pub id: String,
    pub provider_id: String,
    pub api_format: String,
    pub api_family: Option<String>,
    pub endpoint_kind: Option<String>,
    pub is_active: bool,
    pub health_score: f64,
    pub base_url: String,
    pub header_rules: Option<serde_json::Value>,
    pub body_rules: Option<serde_json::Value>,
    pub max_retries: Option<i32>,
    pub custom_path: Option<String>,
    pub config: Option<serde_json::Value>,
    pub created_at_unix_ms: Option<u64>,
    pub updated_at_unix_secs: Option<u64>,
}

impl std::fmt::Debug for StoredProviderCatalogEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredProviderCatalogEndpoint")
            .field("id", &self.id)
            .field("provider_id", &self.provider_id)
            .field("api_format", &self.api_format)
            .field("api_family", &self.api_family)
            .field("endpoint_kind", &self.endpoint_kind)
            .field("is_active", &self.is_active)
            .field("base_url", &REDACTED_DEBUG_VALUE)
            .field("header_rules", &redacted_debug_option(&self.header_rules))
            .field("body_rules", &redacted_debug_option(&self.body_rules))
            .field("config", &redacted_debug_option(&self.config))
            .field("created_at_unix_ms", &self.created_at_unix_ms)
            .field("updated_at_unix_secs", &self.updated_at_unix_secs)
            .finish_non_exhaustive()
    }
}

impl StoredProviderCatalogEndpoint {
    pub fn new(
        id: String,
        provider_id: String,
        api_format: String,
        api_family: Option<String>,
        endpoint_kind: Option<String>,
        is_active: bool,
    ) -> Result<Self, crate::DataLayerError> {
        if api_format.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider_endpoints.api_format is empty".to_string(),
            ));
        }

        Ok(Self {
            id,
            provider_id,
            api_format,
            api_family,
            endpoint_kind,
            is_active,
            health_score: 1.0,
            base_url: String::new(),
            header_rules: None,
            body_rules: None,
            max_retries: None,
            custom_path: None,
            config: None,
            created_at_unix_ms: None,
            updated_at_unix_secs: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transport_fields(
        mut self,
        base_url: String,
        header_rules: Option<serde_json::Value>,
        body_rules: Option<serde_json::Value>,
        max_retries: Option<i32>,
        custom_path: Option<String>,
        config: Option<serde_json::Value>,
    ) -> Result<Self, crate::DataLayerError> {
        if base_url.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider_endpoints.base_url is empty".to_string(),
            ));
        }

        self.base_url = base_url;
        self.header_rules = header_rules;
        self.body_rules = body_rules;
        self.max_retries = max_retries;
        self.custom_path = custom_path;
        self.config = config;
        Ok(self)
    }

    pub fn with_health_score(mut self, health_score: f64) -> Self {
        self.health_score = health_score;
        self
    }

    pub fn with_timestamps(
        mut self,
        created_at_unix_ms: Option<u64>,
        updated_at_unix_secs: Option<u64>,
    ) -> Self {
        self.created_at_unix_ms = created_at_unix_ms;
        self.updated_at_unix_secs = updated_at_unix_secs;
        self
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredProviderCatalogKey {
    pub id: String,
    pub provider_id: String,
    pub name: String,
    pub auth_type: String,
    pub capabilities: Option<serde_json::Value>,
    pub is_active: bool,
    pub api_formats: Option<serde_json::Value>,
    pub encrypted_api_key: Option<String>,
    pub note: Option<String>,
    pub internal_priority: i32,
    pub rate_multipliers: Option<serde_json::Value>,
    pub global_priority_by_format: Option<serde_json::Value>,
    pub allowed_models: Option<serde_json::Value>,
    pub expires_at_unix_secs: Option<u64>,
    pub cache_ttl_minutes: i32,
    pub max_probe_interval_minutes: i32,
    pub fingerprint: Option<serde_json::Value>,
    pub rpm_limit: Option<u32>,
    pub concurrent_limit: Option<i32>,
    pub learned_rpm_limit: Option<u32>,
    pub concurrent_429_count: Option<u32>,
    pub rpm_429_count: Option<u32>,
    pub last_429_at_unix_secs: Option<u64>,
    pub last_429_type: Option<String>,
    pub adjustment_history: Option<serde_json::Value>,
    pub utilization_samples: Option<serde_json::Value>,
    pub last_probe_increase_at_unix_secs: Option<u64>,
    pub last_rpm_peak: Option<u32>,
    pub request_count: Option<u32>,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
    pub success_count: Option<u32>,
    pub error_count: Option<u32>,
    pub total_response_time_ms: Option<u64>,
    pub last_used_at_unix_secs: Option<u64>,
    pub auto_fetch_models: bool,
    pub last_models_fetch_at_unix_secs: Option<u64>,
    pub last_models_fetch_error: Option<String>,
    pub locked_models: Option<serde_json::Value>,
    pub model_include_patterns: Option<serde_json::Value>,
    pub model_exclude_patterns: Option<serde_json::Value>,
    pub upstream_metadata: Option<serde_json::Value>,
    pub status_snapshot: Option<serde_json::Value>,
    pub created_at_unix_ms: Option<u64>,
    pub updated_at_unix_secs: Option<u64>,
    pub health_by_format: Option<serde_json::Value>,
    pub circuit_breaker_by_format: Option<serde_json::Value>,
}

impl std::fmt::Debug for StoredProviderCatalogKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredProviderCatalogKey")
            .field("id", &self.id)
            .field("provider_id", &self.provider_id)
            .field("name", &self.name)
            .field("auth_type", &self.auth_type)
            .field("is_active", &self.is_active)
            .field(
                "encrypted_api_key",
                &redacted_debug_option(&self.encrypted_api_key),
            )
            .field("fingerprint", &redacted_debug_option(&self.fingerprint))
            .field(
                "upstream_metadata",
                &redacted_debug_option(&self.upstream_metadata),
            )
            .field(
                "status_snapshot",
                &redacted_debug_option(&self.status_snapshot),
            )
            .field("created_at_unix_ms", &self.created_at_unix_ms)
            .field("updated_at_unix_secs", &self.updated_at_unix_secs)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq)]
pub struct StoredProviderCatalogKeyMaintenanceSummary {
    pub id: String,
    pub provider_id: String,
    pub is_active: bool,
    pub upstream_metadata: Option<serde_json::Value>,
}

impl std::fmt::Debug for StoredProviderCatalogKeyMaintenanceSummary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredProviderCatalogKeyMaintenanceSummary")
            .field("id", &self.id)
            .field("provider_id", &self.provider_id)
            .field("is_active", &self.is_active)
            .field(
                "upstream_metadata",
                &redacted_debug_option(&self.upstream_metadata),
            )
            .finish()
    }
}

impl StoredProviderCatalogKey {
    pub fn new(
        id: String,
        provider_id: String,
        name: String,
        auth_type: String,
        capabilities: Option<serde_json::Value>,
        is_active: bool,
    ) -> Result<Self, crate::DataLayerError> {
        if name.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider_api_keys.name is empty".to_string(),
            ));
        }
        if auth_type.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider_api_keys.auth_type is empty".to_string(),
            ));
        }

        Ok(Self {
            id,
            provider_id,
            name,
            auth_type,
            capabilities,
            is_active,
            api_formats: None,
            encrypted_api_key: None,
            note: None,
            internal_priority: 50,
            rate_multipliers: None,
            global_priority_by_format: None,
            allowed_models: None,
            expires_at_unix_secs: None,
            cache_ttl_minutes: 5,
            max_probe_interval_minutes: 32,
            fingerprint: None,
            rpm_limit: None,
            concurrent_limit: None,
            learned_rpm_limit: None,
            concurrent_429_count: None,
            rpm_429_count: None,
            last_429_at_unix_secs: None,
            last_429_type: None,
            adjustment_history: None,
            utilization_samples: None,
            last_probe_increase_at_unix_secs: None,
            last_rpm_peak: None,
            request_count: None,
            total_tokens: 0,
            total_cost_usd: 0.0,
            success_count: None,
            error_count: None,
            total_response_time_ms: None,
            last_used_at_unix_secs: None,
            auto_fetch_models: false,
            last_models_fetch_at_unix_secs: None,
            last_models_fetch_error: None,
            locked_models: None,
            model_include_patterns: None,
            model_exclude_patterns: None,
            upstream_metadata: None,
            status_snapshot: None,
            created_at_unix_ms: None,
            updated_at_unix_secs: None,
            health_by_format: None,
            circuit_breaker_by_format: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transport_fields(
        mut self,
        api_formats: Option<serde_json::Value>,
        encrypted_api_key: impl Into<Option<String>>,
        rate_multipliers: Option<serde_json::Value>,
        global_priority_by_format: Option<serde_json::Value>,
        allowed_models: Option<serde_json::Value>,
        expires_at_unix_secs: Option<u64>,
        fingerprint: Option<serde_json::Value>,
    ) -> Result<Self, crate::DataLayerError> {
        let encrypted_api_key = encrypted_api_key.into();
        if encrypted_api_key
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider_api_keys.api_key is empty".to_string(),
            ));
        }

        self.api_formats = api_formats;
        self.encrypted_api_key = encrypted_api_key;
        self.rate_multipliers = rate_multipliers;
        self.global_priority_by_format = global_priority_by_format;
        self.allowed_models = allowed_models;
        self.expires_at_unix_secs = expires_at_unix_secs;
        self.fingerprint = fingerprint;
        Ok(self)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_rate_limit_fields(
        mut self,
        rpm_limit: Option<u32>,
        concurrent_limit: Option<i32>,
        learned_rpm_limit: Option<u32>,
        concurrent_429_count: Option<u32>,
        rpm_429_count: Option<u32>,
        last_429_at_unix_secs: Option<u64>,
        adjustment_history: Option<serde_json::Value>,
        request_count: Option<u32>,
        success_count: Option<u32>,
    ) -> Self {
        self.rpm_limit = rpm_limit;
        self.concurrent_limit = concurrent_limit;
        self.learned_rpm_limit = learned_rpm_limit;
        self.concurrent_429_count = concurrent_429_count;
        self.rpm_429_count = rpm_429_count;
        self.last_429_at_unix_secs = last_429_at_unix_secs;
        self.adjustment_history = adjustment_history;
        self.request_count = request_count;
        self.success_count = success_count;
        self
    }

    pub fn with_usage_fields(
        mut self,
        error_count: Option<u32>,
        total_response_time_ms: Option<u64>,
    ) -> Self {
        self.error_count = error_count;
        self.total_response_time_ms = total_response_time_ms;
        self
    }

    pub fn with_usage_totals(mut self, total_tokens: u64, total_cost_usd: f64) -> Self {
        self.total_tokens = total_tokens;
        self.total_cost_usd = if total_cost_usd.is_finite() {
            total_cost_usd
        } else {
            0.0
        };
        self
    }

    pub fn with_health_fields(
        mut self,
        health_by_format: Option<serde_json::Value>,
        circuit_breaker_by_format: Option<serde_json::Value>,
    ) -> Self {
        self.health_by_format = health_by_format;
        self.circuit_breaker_by_format = circuit_breaker_by_format;
        self
    }
}

impl From<&StoredProviderCatalogKey> for ProviderCatalogKeyAdaptiveState {
    fn from(key: &StoredProviderCatalogKey) -> Self {
        Self {
            learned_rpm_limit: key.learned_rpm_limit,
            concurrent_429_count: Some(key.concurrent_429_count.unwrap_or(0)),
            rpm_429_count: Some(key.rpm_429_count.unwrap_or(0)),
            last_429_at_unix_secs: key.last_429_at_unix_secs,
            last_429_type: key.last_429_type.clone(),
            adjustment_history: key.adjustment_history.clone(),
            utilization_samples: key.utilization_samples.clone(),
            last_probe_increase_at_unix_secs: key.last_probe_increase_at_unix_secs,
            last_rpm_peak: key.last_rpm_peak,
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::{
        ProviderCatalogKeyCredentialsCasUpdate, StoredProviderCatalogEndpoint,
        StoredProviderCatalogKey, StoredProviderCatalogProvider,
    };

    fn assert_debug_redacts<T: std::fmt::Debug>(value: &T, secrets: &[&str]) {
        let debug = format!("{value:?}");
        assert!(debug.contains("[REDACTED]"), "debug output: {debug}");
        for secret in secrets {
            assert!(
                !debug.contains(secret),
                "debug output leaked {secret}: {debug}"
            );
        }
    }

    fn sample_key() -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            "key-policy".to_string(),
            "provider-policy".to_string(),
            "policy".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
    }

    #[test]
    fn provider_catalog_key_defaults_concurrent_limit_to_none() {
        let key = StoredProviderCatalogKey::new(
            "key-1".to_string(),
            "provider-1".to_string(),
            "default".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build");

        assert_eq!(key.concurrent_limit, None);
    }

    #[test]
    fn provider_catalog_key_rate_limit_builder_sets_concurrent_limit() {
        let key = StoredProviderCatalogKey::new(
            "key-1".to_string(),
            "provider-1".to_string(),
            "default".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_rate_limit_fields(
            Some(120),
            Some(3),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        assert_eq!(key.rpm_limit, Some(120));
        assert_eq!(key.concurrent_limit, Some(3));
    }

    #[test]
    fn provider_catalog_debug_output_redacts_credentials_and_transport_metadata() {
        let mut key = sample_key();
        key.encrypted_api_key = Some("catalog-api-key-ciphertext-canary".to_string());

        key.fingerprint = Some(serde_json::json!({"device": "catalog-device-canary"}));
        key.upstream_metadata = Some(serde_json::json!({"token": "catalog-metadata-canary"}));

        key.status_snapshot = Some(serde_json::json!({"raw": "catalog-status-canary"}));
        assert_debug_redacts(
            &key,
            &[
                "catalog-api-key-ciphertext-canary",
                "catalog-auth-config-ciphertext-canary",
                "catalog-proxy-canary",
                "catalog-device-canary",
                "catalog-metadata-canary",
                "catalog-oauth-reason-canary",
                "catalog-status-canary",
            ],
        );

        let mut provider =
            StoredProviderCatalogProvider::new("provider-debug".into(), "debug".into(), None)
                .unwrap();
        provider.config = Some(serde_json::json!({"secret":"provider-config-canary"}));
        assert_debug_redacts(&provider, &["provider-config-canary"]);
        let mut endpoint = StoredProviderCatalogEndpoint::new(
            "endpoint-debug".into(),
            "provider-debug".into(),
            "openai:chat".into(),
            None,
            None,
            true,
        )
        .unwrap();
        endpoint.base_url = "https://user:endpoint-password-canary@example.com/secret".into();
        endpoint.header_rules = Some(serde_json::json!({"Authorization":"endpoint-header-canary"}));
        assert_debug_redacts(
            &endpoint,
            &["endpoint-password-canary", "endpoint-header-canary"],
        );
    }

    #[test]
    fn provider_catalog_cas_debug_output_redacts_credential_fences() {
        let credentials = ProviderCatalogKeyCredentialsCasUpdate {
            key_id: "key-debug".into(),
            expected_provider_id: "provider-debug".into(),
            expected_encrypted_api_key: Some("expected-secret-canary".into()),
            encrypted_api_key: Some("replacement-secret-canary".into()),
        };
        assert_debug_redacts(
            &credentials,
            &["expected-secret-canary", "replacement-secret-canary"],
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProviderCatalogKeyListOrder {
    #[default]
    Name,
    CreatedAt,
    CreatedAtAsc,
    CreatedAtDesc,
    LastUsedAtAsc,
    LastUsedAtDesc,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderCatalogKeyListQuery {
    pub provider_id: String,
    pub search: Option<String>,
    pub is_active: Option<bool>,
    pub offset: usize,
    pub limit: usize,
    pub order: ProviderCatalogKeyListOrder,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredProviderCatalogKeyPage {
    pub items: Vec<StoredProviderCatalogKey>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredProviderCatalogKeyStats {
    pub provider_id: String,
    pub total_keys: u64,
    pub active_keys: u64,
}

impl StoredProviderCatalogKeyStats {
    pub fn new(
        provider_id: String,
        total_keys: i64,
        active_keys: i64,
    ) -> Result<Self, crate::DataLayerError> {
        if provider_id.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider key stats provider_id is empty".to_string(),
            ));
        }
        if total_keys < 0 || active_keys < 0 {
            return Err(crate::DataLayerError::UnexpectedValue(
                "provider key stats count is negative".to_string(),
            ));
        }

        Ok(Self {
            provider_id,
            total_keys: total_keys as u64,
            active_keys: active_keys as u64,
        })
    }
}

#[async_trait]
pub trait ProviderCatalogReadRepository: Send + Sync {
    fn clear_local_cache(&self) {}

    async fn list_providers(
        &self,
        active_only: bool,
    ) -> Result<Vec<StoredProviderCatalogProvider>, crate::DataLayerError>;

    async fn list_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, crate::DataLayerError>;

    async fn list_endpoints_by_ids(
        &self,
        endpoint_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, crate::DataLayerError>;

    async fn list_endpoints_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, crate::DataLayerError>;

    async fn list_keys_by_ids(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, crate::DataLayerError>;

    async fn list_keys_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, crate::DataLayerError>;

    async fn list_key_summaries_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, crate::DataLayerError>;

    async fn list_key_maintenance_summaries_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKeyMaintenanceSummary>, crate::DataLayerError>;

    async fn list_keys_page(
        &self,
        query: &ProviderCatalogKeyListQuery,
    ) -> Result<StoredProviderCatalogKeyPage, crate::DataLayerError>;

    async fn list_key_stats_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKeyStats>, crate::DataLayerError>;
    async fn list_keys_by_ids_strong(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, crate::DataLayerError> {
        self.list_keys_by_ids(key_ids).await
    }
}

#[async_trait]
pub trait ProviderCatalogWriteRepository: Send + Sync {
    async fn compare_and_swap_key_credentials(
        &self,
        update: &ProviderCatalogKeyCredentialsCasUpdate,
    ) -> Result<bool, crate::DataLayerError>;

    /// Create a provider and exclude it from every other existing routing group
    /// in one transaction. Implementations must fail closed if unsupported.
    async fn create_provider_in_routing_group(
        &self,
        _provider: &StoredProviderCatalogProvider,
        _shift_existing_priorities_from: Option<i32>,
        _routing_group_id: &str,
    ) -> Result<StoredProviderCatalogProvider, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "atomic provider creation in a routing group is not supported".to_string(),
        ))
    }

    async fn create_provider(
        &self,
        provider: &StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
    ) -> Result<StoredProviderCatalogProvider, crate::DataLayerError>;

    async fn update_provider(
        &self,
        provider: &StoredProviderCatalogProvider,
    ) -> Result<StoredProviderCatalogProvider, crate::DataLayerError>;

    async fn compare_and_swap_provider_config(
        &self,
        _update: &ProviderCatalogProviderConfigCasUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog config compare-and-swap is not supported by this repository"
                .to_string(),
        ))
    }

    async fn compare_and_swap_provider_proxy(
        &self,
        _update: &ProviderCatalogProxyCasUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog provider proxy compare-and-swap is not supported by this repository"
                .to_string(),
        ))
    }

    async fn delete_provider(&self, provider_id: &str) -> Result<bool, crate::DataLayerError>;

    async fn cleanup_deleted_provider_refs(
        &self,
        provider_id: &str,
        provider_deleted: bool,
        endpoint_ids: &[String],
        key_ids: &[String],
    ) -> Result<(), crate::DataLayerError>;

    async fn create_endpoint(
        &self,
        endpoint: &StoredProviderCatalogEndpoint,
    ) -> Result<StoredProviderCatalogEndpoint, crate::DataLayerError>;

    async fn update_endpoint(
        &self,
        endpoint: &StoredProviderCatalogEndpoint,
    ) -> Result<StoredProviderCatalogEndpoint, crate::DataLayerError>;

    async fn compare_and_swap_endpoint_proxy(
        &self,
        _update: &ProviderCatalogProxyCasUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog endpoint proxy compare-and-swap is not supported by this repository"
                .to_string(),
        ))
    }

    async fn delete_endpoint(&self, endpoint_id: &str) -> Result<bool, crate::DataLayerError>;

    async fn create_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Result<StoredProviderCatalogKey, crate::DataLayerError>;

    async fn update_key(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Result<StoredProviderCatalogKey, crate::DataLayerError>;

    async fn update_keys(
        &self,
        keys: &[StoredProviderCatalogKey],
    ) -> Result<Vec<StoredProviderCatalogKey>, crate::DataLayerError>;

    async fn update_key_upstream_metadata(
        &self,
        key_id: &str,
        upstream_metadata: Option<&serde_json::Value>,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<bool, crate::DataLayerError>;

    async fn upsert_key_upstream_metadata_namespace(
        &self,
        key_id: &str,
        namespace: &str,
        value: &serde_json::Value,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<bool, crate::DataLayerError>;

    async fn update_key_model_fetch_state(
        &self,
        key_id: &str,
        allowed_models: Option<&serde_json::Value>,
        last_models_fetch_at_unix_secs: Option<u64>,
        last_models_fetch_error: Option<&str>,
        updated_at_unix_secs: Option<u64>,
    ) -> Result<bool, crate::DataLayerError>;

    async fn update_key_model_fetch_success(
        &self,
        key_id: &str,
        allowed_models: Option<&serde_json::Value>,
        last_models_fetch_at_unix_secs: u64,
        upstream_metadata_updates: &[ProviderCatalogUpstreamMetadataNamespaceUpdate],
        updated_at_unix_secs: Option<u64>,
    ) -> Result<bool, crate::DataLayerError>;

    async fn delete_key(&self, key_id: &str) -> Result<bool, crate::DataLayerError>;

    async fn update_key_health_state(
        &self,
        key_id: &str,
        is_active: bool,
        health_by_format: Option<&serde_json::Value>,
        circuit_breaker_by_format: Option<&serde_json::Value>,
    ) -> Result<bool, crate::DataLayerError>;

    /// Explicit administrator recovery action; does not replace other usage counters.
    async fn reset_key_error_count(&self, key_id: &str) -> Result<bool, crate::DataLayerError>;

    /// Compare-and-swap adaptive fields without replacing unrelated key columns.
    async fn compare_and_update_key_adaptive_state(
        &self,
        _update: &ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog adaptive state updates are not supported by this repository"
                .to_string(),
        ))
    }

    /// Atomically replaces one upstream metadata namespace and merges owned status fields.
    async fn update_key_runtime_metadata(
        &self,
        _update: &ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog runtime metadata updates are not supported by this repository"
                .to_string(),
        ))
    }

    /// Atomically merges caller-owned top-level status fields.
    async fn update_key_status_snapshot(
        &self,
        _update: &ProviderCatalogKeyStatusSnapshotUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog status snapshot patches are not supported by this repository"
                .to_string(),
        ))
    }

    /// Compare-and-swap health JSON without changing administrator-owned activation state.
    async fn compare_and_update_key_health_state(
        &self,
        _update: &ProviderCatalogKeyHealthStateUpdate,
    ) -> Result<bool, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidConfiguration(
            "provider catalog runtime health updates are not supported by this repository"
                .to_string(),
        ))
    }
}
