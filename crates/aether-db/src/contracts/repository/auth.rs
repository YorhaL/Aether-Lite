fn redacted_optional_secret<T>(value: &Option<T>) -> Option<&'static str> {
    value.as_ref().map(|_| "[REDACTED]")
}

use async_trait::async_trait;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredAuthApiKeySnapshot {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub user_role: String,
    pub user_auth_source: String,
    pub user_is_active: bool,
    pub user_is_deleted: bool,
    pub user_allowed_providers: Option<Vec<String>>,
    pub user_allowed_api_formats: Option<Vec<String>>,
    pub user_allowed_models: Option<Vec<String>>,
    pub api_key_id: String,
    pub api_key_name: Option<String>,
    pub api_key_is_active: bool,
    pub api_key_is_locked: bool,
    pub api_key_is_standalone: bool,
    pub api_key_expires_at_unix_secs: Option<u64>,
    pub api_key_allowed_providers: Option<Vec<String>>,
    pub api_key_allowed_api_formats: Option<Vec<String>>,
    pub api_key_allowed_models: Option<Vec<String>>,
    pub api_key_ip_rules: Option<Vec<String>>,
}

impl StoredAuthApiKeySnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        user_id: String,
        username: String,
        email: Option<String>,
        user_role: String,
        user_auth_source: String,
        user_is_active: bool,
        user_is_deleted: bool,
        user_allowed_providers: Option<serde_json::Value>,
        user_allowed_api_formats: Option<serde_json::Value>,
        user_allowed_models: Option<serde_json::Value>,
        api_key_id: String,
        api_key_name: Option<String>,
        api_key_is_active: bool,
        api_key_is_locked: bool,
        api_key_is_standalone: bool,
        api_key_expires_at_unix_secs: Option<i64>,
        api_key_allowed_providers: Option<serde_json::Value>,
        api_key_allowed_api_formats: Option<serde_json::Value>,
        api_key_allowed_models: Option<serde_json::Value>,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        Ok(Self {
            user_id,
            username,
            email,
            user_role,
            user_auth_source,
            user_is_active,
            user_is_deleted,
            user_allowed_providers: parse_string_list(
                user_allowed_providers,
                "users.allowed_providers",
            )?,
            user_allowed_api_formats: parse_string_list(
                user_allowed_api_formats,
                "users.allowed_api_formats",
            )?,
            user_allowed_models: parse_string_list(user_allowed_models, "users.allowed_models")?,
            api_key_id,
            api_key_name,
            api_key_is_active,
            api_key_is_locked,
            api_key_is_standalone,
            api_key_expires_at_unix_secs: api_key_expires_at_unix_secs
                .map(|value| {
                    u64::try_from(value).map_err(|_| {
                        crate::contracts::DataLayerError::UnexpectedValue(format!(
                            "invalid api_keys.expires_at_unix_secs: {value}"
                        ))
                    })
                })
                .transpose()?,
            api_key_allowed_providers: parse_string_list(
                api_key_allowed_providers,
                "api_keys.allowed_providers",
            )?,
            api_key_allowed_api_formats: parse_string_list(
                api_key_allowed_api_formats,
                "api_keys.allowed_api_formats",
            )?,
            api_key_allowed_models: parse_string_list(
                api_key_allowed_models,
                "api_keys.allowed_models",
            )?,
            api_key_ip_rules: None,
        })
    }

    pub fn with_api_key_ip_rules(
        mut self,
        api_key_ip_rules: Option<serde_json::Value>,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        self.api_key_ip_rules = parse_string_list(api_key_ip_rules, "api_keys.ip_rules")?;
        Ok(self)
    }

    pub fn is_currently_usable(&self, now_unix_secs: u64) -> bool {
        if !self.user_is_active || self.user_is_deleted {
            return false;
        }
        if !self.api_key_is_active {
            return false;
        }
        if self.api_key_is_locked && !self.api_key_is_standalone {
            return false;
        }
        if let Some(expires_at_unix_secs) = self.api_key_expires_at_unix_secs {
            if expires_at_unix_secs <= now_unix_secs {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedAuthApiKeySnapshot {
    pub user_id: String,
    pub username: String,
    pub email: Option<String>,
    pub user_role: String,
    pub user_auth_source: String,
    pub user_is_active: bool,
    pub user_is_deleted: bool,
    pub user_allowed_providers: Option<Vec<String>>,
    pub user_allowed_api_formats: Option<Vec<String>>,
    pub user_allowed_models: Option<Vec<String>>,
    pub api_key_id: String,
    pub api_key_name: Option<String>,
    pub api_key_is_active: bool,
    pub api_key_is_locked: bool,
    pub api_key_is_standalone: bool,
    pub api_key_expires_at_unix_secs: Option<u64>,
    pub api_key_allowed_providers: Option<Vec<String>>,
    pub api_key_allowed_api_formats: Option<Vec<String>>,
    pub api_key_allowed_models: Option<Vec<String>>,
    pub api_key_ip_rules: Option<Vec<String>>,
    pub admission_policy: crate::contracts::repository::admission::ResolvedAdmissionPolicy,
    pub currently_usable: bool,
}

impl ResolvedAuthApiKeySnapshot {
    pub fn from_stored(snapshot: StoredAuthApiKeySnapshot, now_unix_secs: u64) -> Self {
        let currently_usable = snapshot.is_currently_usable(now_unix_secs);
        let mut resolved = Self {
            user_id: snapshot.user_id,
            username: snapshot.username,
            email: snapshot.email,
            user_role: snapshot.user_role,
            user_auth_source: snapshot.user_auth_source,
            user_is_active: snapshot.user_is_active,
            user_is_deleted: snapshot.user_is_deleted,
            user_allowed_providers: snapshot.user_allowed_providers,
            user_allowed_api_formats: snapshot.user_allowed_api_formats,
            user_allowed_models: snapshot.user_allowed_models,
            api_key_id: snapshot.api_key_id,
            api_key_name: snapshot.api_key_name,
            api_key_is_active: snapshot.api_key_is_active,
            api_key_is_locked: snapshot.api_key_is_locked,
            api_key_is_standalone: snapshot.api_key_is_standalone,
            api_key_expires_at_unix_secs: snapshot.api_key_expires_at_unix_secs,
            api_key_allowed_providers: snapshot.api_key_allowed_providers,
            api_key_allowed_api_formats: snapshot.api_key_allowed_api_formats,
            api_key_allowed_models: snapshot.api_key_allowed_models,
            api_key_ip_rules: snapshot.api_key_ip_rules,
            admission_policy: Default::default(),
            currently_usable,
        };
        resolved.constrain_non_standalone_api_key_policy_to_user_policy();
        resolved
    }

    pub fn effective_allowed_providers(&self) -> Option<&[String]> {
        if self.api_key_is_standalone {
            return non_empty_allowed_list(self.api_key_allowed_providers.as_deref());
        }

        self.api_key_allowed_providers
            .as_deref()
            .or(self.user_allowed_providers.as_deref())
    }

    pub fn effective_allowed_api_formats(&self) -> Option<&[String]> {
        if self.api_key_is_standalone {
            return non_empty_allowed_list(self.api_key_allowed_api_formats.as_deref());
        }

        self.api_key_allowed_api_formats
            .as_deref()
            .or(self.user_allowed_api_formats.as_deref())
    }

    pub fn effective_allowed_models(&self) -> Option<&[String]> {
        if self.api_key_is_standalone {
            return non_empty_allowed_list(self.api_key_allowed_models.as_deref());
        }

        self.api_key_allowed_models
            .as_deref()
            .or(self.user_allowed_models.as_deref())
    }

    pub fn apply_admission_policy(
        &mut self,
        policy: crate::contracts::repository::admission::ResolvedAdmissionPolicy,
    ) {
        self.admission_policy = policy;
    }

    fn constrain_non_standalone_api_key_policy_to_user_policy(&mut self) {
        if self.api_key_is_standalone {
            return;
        }
        constrain_api_key_list_policy_to_user_policy(
            &mut self.user_allowed_providers,
            &mut self.api_key_allowed_providers,
        );
        constrain_api_key_api_format_policy_to_user_policy(
            &mut self.user_allowed_api_formats,
            &mut self.api_key_allowed_api_formats,
        );
        constrain_api_key_list_policy_to_user_policy(
            &mut self.user_allowed_models,
            &mut self.api_key_allowed_models,
        );
    }
}

fn non_empty_allowed_list(values: Option<&[String]>) -> Option<&[String]> {
    values.filter(|items| !items.is_empty())
}

fn constrain_api_key_list_policy_to_user_policy(
    user_policy: &mut Option<Vec<String>>,
    api_key_policy: &mut Option<Vec<String>>,
) {
    let Some(api_key_values) = api_key_policy.as_ref() else {
        return;
    };
    let Some(user_values) = user_policy.clone() else {
        return;
    };
    let effective = intersect_allowed_lists(api_key_values, &user_values);
    *user_policy = Some(effective.clone());
    *api_key_policy = Some(effective);
}

fn constrain_api_key_api_format_policy_to_user_policy(
    user_policy: &mut Option<Vec<String>>,
    api_key_policy: &mut Option<Vec<String>>,
) {
    let Some(api_key_values) = api_key_policy.as_ref() else {
        return;
    };
    let Some(user_values) = user_policy.as_ref() else {
        return;
    };
    let effective = aether_common::api_metadata::intersect_api_format_allowed_lists(
        api_key_values,
        user_values,
    );
    *user_policy = Some(effective.clone());
    *api_key_policy = Some(effective);
}

fn intersect_allowed_lists(left: &[String], right: &[String]) -> Vec<String> {
    let right_values = right.iter().collect::<std::collections::BTreeSet<_>>();
    left.iter()
        .filter(|value| right_values.contains(*value))
        .cloned()
        .collect()
}

#[async_trait]
pub trait ResolvedAuthApiKeySnapshotReader: Send + Sync {
    async fn find_stored_auth_api_key_snapshot(
        &self,
        key: AuthApiKeyLookupKey<'_>,
    ) -> Result<Option<StoredAuthApiKeySnapshot>, crate::contracts::DataLayerError>;
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredAuthApiKeyExportRecord {
    pub user_id: String,
    pub api_key_id: String,
    pub key_hash: String,
    pub key_encrypted: Option<String>,
    pub name: Option<String>,
    pub allowed_providers: Option<Vec<String>>,
    pub allowed_api_formats: Option<Vec<String>>,
    pub allowed_models: Option<Vec<String>>,
    pub ip_rules: Option<Vec<String>>,
    pub rate_limit: Option<i32>,
    pub concurrent_limit: Option<i32>,
    pub force_capabilities: Option<serde_json::Value>,
    pub feature_settings: Option<serde_json::Value>,
    pub is_active: bool,
    pub expires_at_unix_secs: Option<u64>,
    pub auto_delete_on_expiry: bool,
    pub total_requests: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
    pub last_used_at_unix_secs: Option<u64>,
    pub created_at_unix_secs: Option<u64>,
    pub updated_at_unix_secs: Option<u64>,
    pub is_standalone: bool,
}

impl std::fmt::Debug for StoredAuthApiKeyExportRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredAuthApiKeyExportRecord")
            .field("user_id", &self.user_id)
            .field("api_key_id", &self.api_key_id)
            .field("key_hash", &self.key_hash)
            .field(
                "key_encrypted",
                &redacted_optional_secret(&self.key_encrypted),
            )
            .field("is_standalone", &self.is_standalone)
            .finish_non_exhaustive()
    }
}

impl StoredAuthApiKeyExportRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        user_id: String,
        api_key_id: String,
        key_hash: String,
        key_encrypted: Option<String>,
        name: Option<String>,
        allowed_providers: Option<serde_json::Value>,
        allowed_api_formats: Option<serde_json::Value>,
        allowed_models: Option<serde_json::Value>,
        rate_limit: Option<i32>,
        concurrent_limit: Option<i32>,
        force_capabilities: Option<serde_json::Value>,
        is_active: bool,
        expires_at_unix_secs: Option<i64>,
        auto_delete_on_expiry: bool,
        total_requests: i64,
        total_tokens: i64,
        total_cost_usd: f64,
        is_standalone: bool,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        if user_id.trim().is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "api_keys.user_id is empty".to_string(),
            ));
        }
        if api_key_id.trim().is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "api_keys.id is empty".to_string(),
            ));
        }
        if key_hash.trim().is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "api_keys.key_hash is empty".to_string(),
            ));
        }
        if !total_cost_usd.is_finite() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(
                "api_keys.total_cost_usd is not finite".to_string(),
            ));
        }

        Ok(Self {
            user_id,
            api_key_id,
            key_hash,
            key_encrypted,
            name,
            allowed_providers: parse_string_list(allowed_providers, "api_keys.allowed_providers")?,
            allowed_api_formats: parse_string_list(
                allowed_api_formats,
                "api_keys.allowed_api_formats",
            )?,
            allowed_models: parse_string_list(allowed_models, "api_keys.allowed_models")?,
            ip_rules: None,
            rate_limit,
            concurrent_limit,
            force_capabilities,
            feature_settings: None,
            is_active,
            expires_at_unix_secs: expires_at_unix_secs
                .map(|value| parse_u64_i64(value, "api_keys.expires_at_unix_secs"))
                .transpose()?,
            auto_delete_on_expiry,
            total_requests: parse_u64_i64(total_requests, "api_keys.total_requests")?,
            total_tokens: parse_u64_i64(total_tokens, "api_keys.total_tokens")?,
            total_cost_usd,
            last_used_at_unix_secs: None,
            created_at_unix_secs: None,
            updated_at_unix_secs: None,
            is_standalone,
        })
    }

    pub fn with_activity_timestamps(
        mut self,
        last_used_at_unix_secs: Option<i64>,
        created_at_unix_secs: Option<i64>,
        updated_at_unix_secs: Option<i64>,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        self.last_used_at_unix_secs = last_used_at_unix_secs
            .map(|value| parse_u64_i64(value, "api_keys.last_used_at_unix_secs"))
            .transpose()?;
        self.created_at_unix_secs = created_at_unix_secs
            .map(|value| parse_u64_i64(value, "api_keys.created_at_unix_secs"))
            .transpose()?;
        self.updated_at_unix_secs = updated_at_unix_secs
            .map(|value| parse_u64_i64(value, "api_keys.updated_at_unix_secs"))
            .transpose()?;
        Ok(self)
    }

    pub fn with_feature_settings(mut self, feature_settings: Option<serde_json::Value>) -> Self {
        self.feature_settings = normalize_optional_json(feature_settings);
        self
    }

    pub fn with_ip_rules(
        mut self,
        ip_rules: Option<serde_json::Value>,
    ) -> Result<Self, crate::contracts::DataLayerError> {
        self.ip_rules = parse_string_list(ip_rules, "api_keys.ip_rules")?;
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct AuthApiKeyExportSummary {
    pub total: u64,
    pub active: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StandaloneApiKeyExportListQuery {
    pub skip: usize,
    pub limit: usize,
    pub is_active: Option<bool>,
}

#[derive(Clone, PartialEq)]
pub struct CreateUserApiKeyRecord {
    pub user_id: String,
    pub api_key_id: String,
    pub key_hash: String,
    pub key_encrypted: Option<String>,
    pub name: Option<String>,
    pub allowed_providers: Option<Vec<String>>,
    pub allowed_api_formats: Option<Vec<String>>,
    pub allowed_models: Option<Vec<String>>,
    pub ip_rules: Option<Vec<String>>,
    pub rate_limit: i32,
    pub concurrent_limit: Option<i32>,
    pub force_capabilities: Option<serde_json::Value>,
    pub feature_settings: Option<serde_json::Value>,
    pub is_active: bool,
    pub expires_at_unix_secs: Option<u64>,
    pub auto_delete_on_expiry: bool,
    pub total_requests: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
}

#[derive(Clone, PartialEq)]
pub struct UpdateUserApiKeyBasicRecord {
    pub user_id: String,
    pub api_key_id: String,
    pub key_encrypted: Option<String>,
    /// Whether `key_encrypted` is an explicit replacement, including an explicit `NULL`.
    /// Ordinary callers should leave this false to retain the existing value.
    pub key_encrypted_present: bool,
    pub name: Option<String>,
    /// Whether `name` is an explicit replacement, including an explicit `NULL`.
    pub name_present: bool,
    pub rate_limit: Option<i32>,
    /// Whether `rate_limit` is an explicit replacement, including an explicit `NULL`.
    pub rate_limit_present: bool,
    pub concurrent_limit: Option<i32>,
    /// Whether `concurrent_limit` is an explicit replacement, including an explicit `NULL`.
    pub concurrent_limit_present: bool,
    pub ip_rules: Option<Option<Vec<String>>>,
    /// `Some(Some(value))` replaces the settings; `Some(None)` clears them; `None` leaves them
    /// unchanged. Keeping this patch in the basic mutation record lets repositories apply the
    /// complete user-key update in one atomic write.
    pub feature_settings: Option<Option<serde_json::Value>>,
    /// Self-service updates merge routing selection separately against the
    /// current stored settings. `None` retains administrative replacement semantics.
    pub routing_group_selection: Option<UpdateApiKeyRoutingGroupSelection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateApiKeyRoutingGroupSelection {
    /// `None` preserves the latest stored group; `Some(None)` follows the
    /// default; `Some(Some(id))` selects the validated public group.
    pub group_id: Option<Option<String>>,
}

impl UpdateApiKeyRoutingGroupSelection {
    /// Repositories must call this while holding the same write lock as the
    /// surrounding API key mutation, so unrelated edits cannot restore a stale
    /// group choice or a stale feature-settings object.
    pub fn merge_feature_settings(
        &self,
        current: Option<&serde_json::Value>,
        replacement: Option<Option<serde_json::Value>>,
    ) -> Option<serde_json::Value> {
        let group_id = match &self.group_id {
            None => current
                .and_then(|value| value.get("routing_group_id"))
                .and_then(serde_json::Value::as_str)
                .map(|id| serde_json::Value::String(id.to_string())),
            Some(group_id) => group_id.clone().map(serde_json::Value::String),
        };
        let mut settings = replacement
            .unwrap_or_else(|| current.cloned())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        settings.remove("routing_group_id");
        settings.remove("routing_group_name");
        if let Some(group_id) = group_id {
            settings.insert("routing_group_id".to_string(), group_id);
        }
        (!settings.is_empty()).then_some(serde_json::Value::Object(settings))
    }
}

impl std::fmt::Debug for UpdateUserApiKeyBasicRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UpdateUserApiKeyBasicRecord")
            .field("user_id", &self.user_id)
            .field("api_key_id", &self.api_key_id)
            .field(
                "key_encrypted",
                &redacted_optional_secret(&self.key_encrypted),
            )
            .field("key_encrypted_present", &self.key_encrypted_present)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq)]
pub struct CreateStandaloneApiKeyRecord {
    pub user_id: String,
    pub api_key_id: String,
    pub key_hash: String,
    pub key_encrypted: Option<String>,
    pub name: Option<String>,
    pub allowed_providers: Option<Vec<String>>,
    pub allowed_api_formats: Option<Vec<String>>,
    pub allowed_models: Option<Vec<String>>,
    pub ip_rules: Option<Vec<String>>,
    pub rate_limit: Option<i32>,
    pub concurrent_limit: Option<i32>,
    pub force_capabilities: Option<serde_json::Value>,
    pub is_active: bool,
    pub expires_at_unix_secs: Option<u64>,
    pub auto_delete_on_expiry: bool,
    pub total_requests: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
}

#[derive(Clone, PartialEq)]
pub struct UpdateStandaloneApiKeyBasicRecord {
    pub api_key_id: String,
    pub key_encrypted: Option<String>,
    /// Whether `key_encrypted` is an explicit replacement, including an explicit `NULL`.
    /// Ordinary callers should leave this false to retain the existing value.
    pub key_encrypted_present: bool,
    pub name: Option<String>,
    /// Whether `name` is an explicit replacement, including an explicit `NULL`.
    /// Ordinary callers should leave this false to retain the existing value.
    pub name_present: bool,
    /// `Some(Some(value))` sets the capability map; `Some(None)` clears it; `None` leaves it
    /// unchanged.
    pub force_capabilities: Option<Option<serde_json::Value>>,
    pub rate_limit_present: bool,
    pub rate_limit: Option<i32>,
    pub concurrent_limit_present: bool,
    pub concurrent_limit: Option<i32>,
    pub allowed_providers: Option<Option<Vec<String>>>,
    pub allowed_api_formats: Option<Option<Vec<String>>>,
    pub allowed_models: Option<Option<Vec<String>>>,
    pub ip_rules: Option<Option<Vec<String>>>,
    pub expires_at_present: bool,
    pub expires_at_unix_secs: Option<u64>,
    pub auto_delete_on_expiry_present: bool,
    pub auto_delete_on_expiry: bool,
}

impl std::fmt::Debug for UpdateStandaloneApiKeyBasicRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UpdateStandaloneApiKeyBasicRecord")
            .field("api_key_id", &self.api_key_id)
            .field(
                "key_encrypted",
                &redacted_optional_secret(&self.key_encrypted),
            )
            .field("key_encrypted_present", &self.key_encrypted_present)
            .finish_non_exhaustive()
    }
}

/// Replace only the recoverable API-key ciphertext when the complete immutable identity and the
/// exact ciphertext observed by the caller still match. This is intentionally narrower than the
/// ordinary admin update records so lazy envelope migration cannot overwrite a concurrent secret
/// restore or move ciphertext between owners, scopes, hashes, or key IDs.
#[derive(Clone, PartialEq, Eq)]
pub struct CompareAndSwapAuthApiKeyCiphertext {
    pub user_id: String,
    pub api_key_id: String,
    pub key_hash: String,
    pub is_standalone: bool,
    pub expected_key_encrypted: String,
    pub key_encrypted: String,
}

impl std::fmt::Debug for CompareAndSwapAuthApiKeyCiphertext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompareAndSwapAuthApiKeyCiphertext")
            .field("user_id", &self.user_id)
            .field("api_key_id", &self.api_key_id)
            .field("key_hash", &self.key_hash)
            .field("is_standalone", &self.is_standalone)
            .field("expected_key_encrypted", &"[REDACTED]")
            .field("key_encrypted", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthApiKeyLookupKey<'a> {
    KeyHash(&'a str),
    ApiKeyId(&'a str),
    UserApiKeyIds {
        user_id: &'a str,
        api_key_id: &'a str,
    },
}

#[async_trait]
pub trait AuthApiKeyReadRepository: Send + Sync {
    /// Clears any local read-through cache maintained by a repository wrapper.
    /// Concrete database readers normally use the default no-op implementation.
    fn clear_cache(&self) {}

    async fn find_api_key_snapshot(
        &self,
        key: AuthApiKeyLookupKey<'_>,
    ) -> Result<Option<StoredAuthApiKeySnapshot>, crate::contracts::DataLayerError>;

    async fn list_api_key_snapshots_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredAuthApiKeySnapshot>, crate::contracts::DataLayerError>;

    async fn list_export_api_keys_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;

    async fn list_export_api_keys_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;

    async fn list_export_api_keys_by_name_search(
        &self,
        name_search: &str,
    ) -> Result<Vec<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;

    async fn list_export_standalone_api_keys_page(
        &self,
        query: &StandaloneApiKeyExportListQuery,
    ) -> Result<Vec<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;

    async fn count_export_standalone_api_keys(
        &self,
        is_active: Option<bool>,
    ) -> Result<u64, crate::contracts::DataLayerError>;

    async fn summarize_export_api_keys_by_user_ids(
        &self,
        user_ids: &[String],
        now_unix_secs: u64,
    ) -> Result<AuthApiKeyExportSummary, crate::contracts::DataLayerError>;

    async fn summarize_export_non_standalone_api_keys(
        &self,
        now_unix_secs: u64,
    ) -> Result<AuthApiKeyExportSummary, crate::contracts::DataLayerError>;

    async fn summarize_export_standalone_api_keys(
        &self,
        now_unix_secs: u64,
    ) -> Result<AuthApiKeyExportSummary, crate::contracts::DataLayerError>;

    async fn find_export_standalone_api_key_by_id(
        &self,
        api_key_id: &str,
    ) -> Result<Option<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;

    async fn list_export_standalone_api_keys(
        &self,
    ) -> Result<Vec<StoredAuthApiKeyExportRecord>, crate::contracts::DataLayerError>;
}

fn parse_string_list(
    value: Option<serde_json::Value>,
    field_name: &str,
) -> Result<Option<Vec<String>>, crate::contracts::DataLayerError> {
    let Some(value) = value else {
        return Ok(None);
    };
    parse_string_list_value(&value, field_name)
}

fn parse_string_list_value(
    value: &serde_json::Value,
    field_name: &str,
) -> Result<Option<Vec<String>>, crate::contracts::DataLayerError> {
    match value {
        serde_json::Value::Null => Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
            "{field_name} contains JSON null; use SQL NULL for an unset policy"
        ))),
        serde_json::Value::Array(array) => parse_string_list_array(array, field_name).map(Some),
        serde_json::Value::String(raw) => parse_embedded_string_list(raw, field_name),
        _ => Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
            "{field_name} is not a JSON array"
        ))),
    }
}

fn parse_embedded_string_list(
    raw: &str,
    field_name: &str,
) -> Result<Option<Vec<String>>, crate::contracts::DataLayerError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
            "{field_name} contains an empty string"
        )));
    }
    if raw.eq_ignore_ascii_case("null") {
        return Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
            "{field_name} contains stringified JSON null; use SQL NULL for an unset policy"
        )));
    }

    if let Ok(decoded) = serde_json::from_str::<serde_json::Value>(raw) {
        return parse_string_list_value(&decoded, field_name);
    }

    Ok(Some(vec![raw.to_string()]))
}

fn parse_string_list_array(
    array: &[serde_json::Value],
    field_name: &str,
) -> Result<Vec<String>, crate::contracts::DataLayerError> {
    let mut items = Vec::with_capacity(array.len());
    for item in array {
        let Some(item) = item.as_str() else {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
                "{field_name} contains a non-string item"
            )));
        };
        let item = item.trim();
        if item.is_empty() {
            return Err(crate::contracts::DataLayerError::UnexpectedValue(format!(
                "{field_name} contains an empty item"
            )));
        }
        items.push(item.to_string());
    }
    Ok(items)
}

fn parse_u64_i64(value: i64, field_name: &str) -> Result<u64, crate::contracts::DataLayerError> {
    u64::try_from(value).map_err(|_| {
        crate::contracts::DataLayerError::UnexpectedValue(format!("invalid {field_name}: {value}"))
    })
}

fn normalize_optional_json(value: Option<serde_json::Value>) -> Option<serde_json::Value> {
    match value {
        Some(serde_json::Value::Null) | None => None,
        Some(value) => Some(value),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    fn snapshot(
        standalone: bool,
        user: [Option<Value>; 3],
        key: [Option<Value>; 3],
    ) -> StoredAuthApiKeySnapshot {
        let [up, uf, um] = user;
        let [kp, kf, km] = key;
        StoredAuthApiKeySnapshot::new(
            "user-1".into(),
            "alice".into(),
            None,
            "user".into(),
            "local".into(),
            true,
            false,
            up,
            uf,
            um,
            "key-1".into(),
            None,
            true,
            false,
            standalone,
            Some(200),
            kp,
            kf,
            km,
        )
        .expect("snapshot should build")
    }

    fn list(values: &[&str]) -> Option<Value> {
        Some(json!(values))
    }

    #[test]
    fn effective_allowed_lists_follow_key_scope() {
        let user = [
            list(&["openai"]),
            list(&["openai:chat"]),
            list(&["gpt-4.1"]),
        ];
        let s = |v: &[&str]| Some(v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        // (standalone, key lists, expected effective providers/formats/models)
        let cases = [
            (
                false,
                [None, None, None],
                [s(&["openai"]), s(&["openai:chat"]), s(&["gpt-4.1"])],
            ),
            (
                false,
                [
                    list(&["anthropic", "openai"]),
                    list(&["claude:messages"]),
                    list(&["gpt-5"]),
                ],
                [s(&["openai"]), s(&[]), s(&[])],
            ),
            (
                false,
                [list(&[]), list(&[]), list(&[])],
                [s(&[]), s(&[]), s(&[])],
            ),
            (true, [None, None, None], [None, None, None]),
            (true, [list(&[]), list(&[]), list(&[])], [None, None, None]),
            (
                true,
                [
                    list(&["anthropic"]),
                    list(&["claude:messages"]),
                    list(&["claude-sonnet-4-5"]),
                ],
                [
                    s(&["anthropic"]),
                    s(&["claude:messages"]),
                    s(&["claude-sonnet-4-5"]),
                ],
            ),
        ];
        for (standalone, key, expected) in cases {
            let resolved = ResolvedAuthApiKeySnapshot::from_stored(
                snapshot(standalone, user.clone(), key.clone()),
                150,
            );
            let effective = [
                resolved
                    .effective_allowed_providers()
                    .map(<[String]>::to_vec),
                resolved
                    .effective_allowed_api_formats()
                    .map(<[String]>::to_vec),
                resolved.effective_allowed_models().map(<[String]>::to_vec),
            ];
            assert_eq!(effective, expected, "standalone={standalone} key={key:?}");
        }
    }

    #[test]
    fn keys_stop_being_usable_at_expiry() {
        let stored = snapshot(false, [None, None, None], [None, None, None]);
        assert!(stored.is_currently_usable(199));
        assert!(!stored.is_currently_usable(200));
    }

    #[test]
    fn stored_policy_lists_parse_legacy_encodings_and_reject_malformed_ones() {
        let parse = |value: Option<Value>| parse_string_list(value, "api_keys.allowed_providers");
        assert_eq!(parse(None).ok(), Some(None));
        assert_eq!(parse(list(&[])).ok(), Some(Some(Vec::new())));
        assert_eq!(
            parse(Some(json!("openai"))).ok(),
            Some(Some(vec!["openai".to_string()]))
        );
        assert_eq!(
            parse(Some(json!("[\"openai\", \" gemini \"]"))).ok(),
            Some(Some(vec!["openai".to_string(), "gemini".to_string()]))
        );
        for malformed in [
            Value::Null,
            json!("null"),
            json!([" "]),
            json!({ "bad": true }),
        ] {
            assert!(parse(Some(malformed.clone())).is_err(), "{malformed}");
        }
    }

    #[test]
    fn api_format_intersection_keeps_companion_scopes() {
        let intersect = |a: &str, b: &str| {
            aether_common::api_metadata::intersect_api_format_allowed_lists(
                &[a.into()],
                &[b.into()],
            )
        };
        assert_eq!(
            intersect("openai:search", "openai:responses"),
            ["openai:search"]
        );
        assert_eq!(
            intersect("openai:responses", "openai:search"),
            ["openai:search"]
        );
        assert_eq!(
            intersect("openai:responses", "openai:responses:compact"),
            ["openai:responses:compact"]
        );
        assert!(intersect("openai:search", "openai:chat").is_empty());
    }

    #[test]
    fn secrets_are_redacted_and_totals_validated() {
        let record = |requests| {
            StoredAuthApiKeyExportRecord::new(
                "user-1".into(),
                "key-1".into(),
                "hash".into(),
                Some("ciphertext-secret".into()),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
                false,
                requests,
                0,
                0.0,
                false,
            )
        };
        assert!(record(-1).is_err());
        let mutation = CompareAndSwapAuthApiKeyCiphertext {
            user_id: "user-1".into(),
            api_key_id: "key-1".into(),
            key_hash: "hash".into(),
            is_standalone: false,
            expected_key_encrypted: "ciphertext-secret".into(),
            key_encrypted: "replacement-secret".into(),
        };
        let record = record(0).expect("record");
        for rendered in [format!("{record:?}"), format!("{mutation:?}")] {
            assert!(!rendered.contains("secret") && rendered.contains("[REDACTED]"));
        }
    }
}
