//! Runtime PII redaction configuration: rule parsing, compilation and caching.

use super::*;

#[derive(Clone, Debug)]
pub(crate) struct ChatPiiRedactionRuntimeConfig {
    pub(crate) enabled: bool,
    pub(super) rules: Vec<CompiledRedactionRule>,
    pub(crate) ttl_seconds: u64,
    pub(super) placeholder_prefix: String,
}

impl Default for ChatPiiRedactionRuntimeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            rules: default_chat_pii_redaction_rules(),
            ttl_seconds: DEFAULT_REDACTION_TTL_SECONDS,
            placeholder_prefix: DEFAULT_SENTINEL_NAMESPACE.to_string(),
        }
    }
}

impl ChatPiiRedactionRuntimeConfig {
    pub(super) fn disabled() -> Self {
        Self {
            enabled: false,
            rules: Vec::new(),
            ttl_seconds: DEFAULT_REDACTION_TTL_SECONDS,
            placeholder_prefix: DEFAULT_SENTINEL_NAMESPACE.to_string(),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ChatPiiRedactionRuntimeConfigCache {
    pub(super) value: Mutex<Option<(Instant, ChatPiiRedactionRuntimeConfig)>>,
    pub(super) loading_generation: Mutex<Option<u64>>,
    pub(super) generation: AtomicU64,
    pub(super) notify: tokio::sync::Notify,
}

pub(super) enum ChatPiiRedactionRuntimeConfigLoadRegistration {
    Leader(ChatPiiRedactionRuntimeConfigLoadGuard),
    Follower,
    Bypass,
}

pub(super) struct ChatPiiRedactionRuntimeConfigLoadGuard {
    pub(super) cache: ChatPiiRedactionRuntimeConfigCacheHandle,
    pub(super) generation: u64,
    pub(super) active: bool,
}

impl ChatPiiRedactionRuntimeConfigLoadGuard {
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

impl Drop for ChatPiiRedactionRuntimeConfigLoadGuard {
    fn drop(&mut self) {
        if self.active {
            self.cache.finish_load(self.generation);
        }
    }
}

impl ChatPiiRedactionRuntimeConfigCache {
    pub(super) fn get(&self) -> Option<ChatPiiRedactionRuntimeConfig> {
        self.value.lock().ok().and_then(|guard| {
            guard.as_ref().and_then(|(loaded_at, value)| {
                (loaded_at.elapsed() <= CHAT_PII_REDACTION_RUNTIME_CONFIG_CACHE_TTL)
                    .then(|| value.clone())
            })
        })
    }

    pub(super) fn get_stale(&self) -> Option<ChatPiiRedactionRuntimeConfig> {
        self.value
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|(_, value)| value.clone()))
    }

    pub(super) fn insert(&self, value: ChatPiiRedactionRuntimeConfig) {
        if let Ok(mut guard) = self.value.lock() {
            *guard = Some((Instant::now(), value));
        }
    }

    pub(super) fn insert_if_generation(
        &self,
        generation: u64,
        value: ChatPiiRedactionRuntimeConfig,
    ) {
        if self.generation.load(Ordering::Acquire) == generation {
            self.insert(value);
        }
    }

    pub(super) fn register_load(self: &Arc<Self>) -> ChatPiiRedactionRuntimeConfigLoadRegistration {
        let generation = self.generation.load(Ordering::Acquire);
        match self.loading_generation.lock() {
            Ok(mut loading_generation) => {
                if loading_generation.is_some() {
                    ChatPiiRedactionRuntimeConfigLoadRegistration::Follower
                } else {
                    *loading_generation = Some(generation);
                    ChatPiiRedactionRuntimeConfigLoadRegistration::Leader(
                        ChatPiiRedactionRuntimeConfigLoadGuard {
                            cache: Arc::clone(self),
                            generation,
                            active: true,
                        },
                    )
                }
            }
            Err(_) => ChatPiiRedactionRuntimeConfigLoadRegistration::Bypass,
        }
    }

    pub(super) fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }

    pub(super) fn finish_load(&self, generation: u64) {
        let finished = self
            .loading_generation
            .lock()
            .map(|mut loading_generation| {
                if *loading_generation == Some(generation) {
                    *loading_generation = None;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if finished {
            self.notify.notify_waiters();
        }
    }
}

pub(crate) type ChatPiiRedactionRuntimeConfigCacheHandle = Arc<ChatPiiRedactionRuntimeConfigCache>;

pub(crate) fn new_chat_pii_redaction_runtime_config_cache(
) -> ChatPiiRedactionRuntimeConfigCacheHandle {
    Arc::new(ChatPiiRedactionRuntimeConfigCache::default())
}

pub(crate) fn clear_chat_pii_redaction_runtime_config_cache(
    cache: &ChatPiiRedactionRuntimeConfigCacheHandle,
) {
    cache.clear();
}

impl ChatPiiRedactionRuntimeConfigCache {
    pub(super) fn clear(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut value) = self.value.lock() {
            *value = None;
        }
        if let Ok(mut loading_generation) = self.loading_generation.lock() {
            *loading_generation = None;
        }
        self.notify.notify_waiters();
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct MaskChatRequestOptions {
    /// This bit is derived from the selected provider configuration, never
    /// from request JSON. It permits byte-identical handling only for the
    /// provider-owned, id-less continuation state used by DeepSeek's
    /// Responses contract.
    pub(super) preserve_deepseek_opaque_reasoning_state: bool,
}

impl MaskChatRequestOptions {
    pub(crate) fn runtime() -> Self {
        Self::default()
    }

    pub(crate) fn with_reasoning_replay_policy(
        mut self,
        policy: crate::ai_serving::OpenAiResponsesReasoningReplayPolicy,
    ) -> Self {
        self.preserve_deepseek_opaque_reasoning_state = matches!(
            policy,
            crate::ai_serving::OpenAiResponsesReasoningReplayPolicy::DeepSeekOpaque
        );
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChatPiiRedactionRequestFormat {
    OpenAiChat,
    OpenAiResponses,
    OpenAiSearch,
    ClaudeMessages,
}

impl ChatPiiRedactionRequestFormat {
    pub(crate) fn from_api_format(api_format: &str) -> Option<Self> {
        match api_format.trim().to_ascii_lowercase().as_str() {
            "openai:chat" => Some(Self::OpenAiChat),
            "openai:responses" | "openai:responses:compact" => Some(Self::OpenAiResponses),
            "openai:search" => Some(Self::OpenAiSearch),
            "claude:messages" => Some(Self::ClaudeMessages),
            _ => None,
        }
    }
}

pub(super) fn sanitize_redaction_rule_label(raw: &str) -> String {
    let label = raw
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let label = label.trim_matches('_').to_string();
    if label.is_empty() {
        "CUSTOM_RULE".to_string()
    } else {
        label
    }
}

pub(super) fn normalize_sentinel_namespace(raw: &str) -> Option<String> {
    let namespace = raw.trim();
    if namespace.is_empty() || namespace.len() > MAX_SENTINEL_NAMESPACE_LEN {
        return None;
    }
    if !namespace
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return None;
    }
    Some(namespace.to_ascii_uppercase())
}

pub(super) fn normalize_sentinel_namespace_or_default(raw: impl AsRef<str>) -> String {
    normalize_sentinel_namespace(raw.as_ref())
        .unwrap_or_else(|| DEFAULT_SENTINEL_NAMESPACE.to_string())
}

pub(super) fn default_chat_pii_redaction_rule_configs() -> Vec<ChatPiiRedactionRuleConfig> {
    vec![
        ChatPiiRedactionRuleConfig {
            id: "email".to_string(),
            name: "邮箱".to_string(),
            pattern: r"(?i)[A-Z0-9._%+-]{1,64}@[A-Z0-9.-]{1,253}\.[A-Z]{2,63}".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("email".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "cn_phone".to_string(),
            name: "手机号".to_string(),
            pattern: r"(?:\+?86[- ]?)?(?:1[3-9]\d[- ]?\d{4}[- ]?\d{4}|0\d{2,3}[- ]\d{7,8}(?:-\d{1,6})?)"
                .to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("cn_phone".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "global_phone".to_string(),
            name: "国际号码".to_string(),
            pattern: r"\+[1-9]\d(?:[ -]?\d){6,13}\d".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("global_phone".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "cn_id".to_string(),
            name: "身份证号".to_string(),
            pattern: r"(?i)\b\d{17}[\dX]\b".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("cn_id".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "payment_card".to_string(),
            name: "银行卡号".to_string(),
            pattern: r"\b(?:\d[ -]?){12,18}\d\b".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("payment_card".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "ipv4".to_string(),
            name: "IPv4".to_string(),
            pattern: r"\b(?:\d{1,3}\.){3}\d{1,3}\b".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("ipv4".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "ipv6".to_string(),
            name: "IPv6".to_string(),
            pattern: r"\b(?:[0-9A-Fa-f]{1,4}:){2,7}[0-9A-Fa-f:.]{1,39}\b".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("ipv6".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "api_key".to_string(),
            name: "API Key".to_string(),
            pattern:
                r"\b(?:sk-(?:proj-)?[A-Za-z0-9_-]{20,}|sk-ant-[A-Za-z0-9_-]{20,}|(?:gh[pousr]_[A-Za-z0-9_]{30,}|github_pat_[A-Za-z0-9_]{30,})|xox[baprs]-[A-Za-z0-9-]{20,}|(?:AKIA|ASIA)[0-9A-Z]{16}|[A-Za-z0-9_-]{32,})\b"
                    .to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("api_key".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "access_token".to_string(),
            name: "Access Token".to_string(),
            pattern: r#"(?i)\baccess[_-]?token\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#
                .to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("access_token".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "secret_key".to_string(),
            name: "Secret Key".to_string(),
            pattern: r#"(?i)\bsecret[_-]?key\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#
                .to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("secret_key".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "bearer_token".to_string(),
            name: "Bearer Token".to_string(),
            pattern: r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{20,}".to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("bearer_token".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
        ChatPiiRedactionRuleConfig {
            id: "jwt".to_string(),
            name: "JWT".to_string(),
            pattern: r"\b[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b"
                .to_string(),
            enabled: true,
            features: ChatPiiRedactionRuleFeatures {
                validator: Some("jwt".to_string()),
                ..Default::default()
            },
            kind: None,
            system: true,
        },
    ]
}

pub(super) fn default_chat_pii_redaction_rules() -> Vec<CompiledRedactionRule> {
    compile_chat_pii_redaction_rules(&default_chat_pii_redaction_rule_configs())
        .expect("default chat pii redaction rules should compile")
}

pub(super) fn compile_chat_pii_redaction_rules(
    rules: &[ChatPiiRedactionRuleConfig],
) -> Result<Vec<CompiledRedactionRule>, GatewayError> {
    let mut compiled = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        if !rule.enabled {
            continue;
        }
        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            return Err(GatewayError::Internal(
                "chat pii redaction rule pattern is empty".to_string(),
            ));
        }
        let regex = Regex::new(pattern).map_err(|err| {
            GatewayError::Internal(format!("chat pii redaction rule regex failed: {err}"))
        })?;
        let kinds = match rule.validator() {
            Some(validator) => {
                let kinds = redaction_kinds_for_entity(validator).collect::<Vec<_>>();
                if kinds.is_empty() {
                    return Err(GatewayError::Internal(format!(
                        "unsupported chat pii redaction rule validator: {validator}"
                    )));
                }
                kinds
            }
            None => Vec::new(),
        };
        compiled.push(CompiledRedactionRule {
            rule_label: sanitize_redaction_rule_label(&rule.id),
            regex,
            kinds,
            custom_priority: (1000u16).saturating_add(index as u16),
        });
    }
    Ok(compiled)
}

pub(super) fn parse_chat_pii_redaction_rules(
    value: Option<&Value>,
) -> Result<Vec<CompiledRedactionRule>, GatewayError> {
    let Some(value) = value else {
        return Ok(default_chat_pii_redaction_rules());
    };
    let Some(items) = value.as_array() else {
        return Err(GatewayError::Internal(
            "chat pii redaction rules must be an array".to_string(),
        ));
    };
    let parsed = items
        .iter()
        .cloned()
        .map(serde_json::from_value::<ChatPiiRedactionRuleConfig>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| {
            GatewayError::Internal(format!("chat pii redaction rules invalid: {err}"))
        })?;
    compile_chat_pii_redaction_rules(&parsed)
}

pub(crate) async fn read_chat_pii_redaction_runtime_config(
    state: &crate::AppState,
) -> Result<ChatPiiRedactionRuntimeConfig, GatewayError> {
    let cache = Arc::clone(&state.chat_pii_redaction_runtime_config_cache);
    if let Some(value) = cache.get() {
        return Ok(value);
    }
    if let Some(value) = cache.get_stale() {
        if let ChatPiiRedactionRuntimeConfigLoadRegistration::Leader(guard) = cache.register_load()
        {
            spawn_chat_pii_redaction_runtime_config_refresh(state.clone(), cache, guard);
        }
        return Ok(value);
    }

    loop {
        let notified = cache.notified();
        match cache.register_load() {
            ChatPiiRedactionRuntimeConfigLoadRegistration::Bypass => {
                let value = load_chat_pii_redaction_runtime_config(state).await?;
                cache.insert(value.clone());
                return Ok(value);
            }
            ChatPiiRedactionRuntimeConfigLoadRegistration::Follower => {
                notified.await;
                if let Some(value) = cache.get() {
                    return Ok(value);
                }
            }
            ChatPiiRedactionRuntimeConfigLoadRegistration::Leader(_guard) => {
                let generation = _guard.generation();
                let value = load_chat_pii_redaction_runtime_config(state).await?;
                cache.insert_if_generation(generation, value.clone());
                return Ok(value);
            }
        }
    }
}

pub(super) fn spawn_chat_pii_redaction_runtime_config_refresh(
    state: crate::AppState,
    cache: ChatPiiRedactionRuntimeConfigCacheHandle,
    guard: ChatPiiRedactionRuntimeConfigLoadGuard,
) {
    tokio::spawn(async move {
        let generation = guard.generation();
        match load_chat_pii_redaction_runtime_config(&state).await {
            Ok(value) => cache.insert_if_generation(generation, value),
            Err(err) => {
                tracing::warn!(
                    error = ?err,
                    "gateway failed to refresh chat pii redaction runtime config"
                );
            }
        }
        drop(guard);
    });
}

pub(super) async fn load_chat_pii_redaction_runtime_config(
    state: &crate::AppState,
) -> Result<ChatPiiRedactionRuntimeConfig, GatewayError> {
    let enabled = state
        .read_system_config_json_value("module.chat_pii_redaction.enabled")
        .await?
        .as_ref()
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return Ok(ChatPiiRedactionRuntimeConfig::disabled());
    }
    let mut config = ChatPiiRedactionRuntimeConfig::default();
    config.enabled = true;
    config.rules = parse_chat_pii_redaction_rules(
        state
            .read_system_config_json_value("module.chat_pii_redaction.rules")
            .await?
            .as_ref(),
    )?;
    config.ttl_seconds = state
        .read_system_config_json_value("module.chat_pii_redaction.cache_ttl_seconds")
        .await?
        .as_ref()
        .and_then(Value::as_u64)
        .unwrap_or(config.ttl_seconds)
        .max(1);
    config.placeholder_prefix = state
        .read_system_config_json_value("module.chat_pii_redaction.placeholder_prefix")
        .await?
        .as_ref()
        .and_then(Value::as_str)
        .and_then(normalize_sentinel_namespace)
        .unwrap_or(config.placeholder_prefix);
    Ok(config)
}

pub(crate) fn build_redaction_session_config(
    hmac_key: impl Into<Vec<u8>>,
    runtime_config: &ChatPiiRedactionRuntimeConfig,
    now_unix_secs: u64,
) -> RedactionSessionConfig {
    RedactionSessionConfig::new(hmac_key, runtime_config.ttl_seconds, now_unix_secs)
        .with_sentinel_namespace(&runtime_config.placeholder_prefix)
        .with_rules(runtime_config.rules.clone())
}
