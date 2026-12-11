//! Redaction kinds, compiled rules and per-session configuration.

use super::*;

#[derive(Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum RedactionKind {
    Email,
    ChinaMobile,
    ChinaLandline,
    Phone,
    ChinaResidentId,
    PaymentCard,
    Ipv4,
    Ipv6,
    OpenAiKey,
    AnthropicKey,
    GitHubToken,
    SlackToken,
    AwsKey,
    BearerToken,
    Jwt,
    AccessToken,
    SecretKey,
    ApiKey,
}

impl RedactionKind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Email => "EMAIL",
            Self::ChinaMobile | Self::ChinaLandline => "CN_PHONE",
            Self::Phone => "PHONE",
            Self::ChinaResidentId => "CN_ID",
            Self::PaymentCard => "PAYMENT_CARD",
            Self::Ipv4 => "IPV4",
            Self::Ipv6 => "IPV6",
            Self::OpenAiKey => "OPENAI_KEY",
            Self::AnthropicKey => "ANTHROPIC_KEY",
            Self::GitHubToken => "GITHUB_TOKEN",
            Self::SlackToken => "SLACK_TOKEN",
            Self::AwsKey => "AWS_KEY",
            Self::BearerToken => "BEARER_TOKEN",
            Self::Jwt => "JWT",
            Self::AccessToken => "ACCESS_TOKEN",
            Self::SecretKey => "SECRET_KEY",
            Self::ApiKey => "API_KEY",
        }
    }
}

impl fmt::Debug for RedactionKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

#[derive(Clone, Debug)]
pub(super) struct CompiledRedactionRule {
    pub(super) rule_label: String,
    pub(super) regex: Regex,
    pub(super) kinds: Vec<RedactionKind>,
    pub(super) custom_priority: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct ChatPiiRedactionRuleConfig {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) pattern: String,
    #[serde(default)]
    pub(super) enabled: bool,
    #[serde(default)]
    pub(super) features: ChatPiiRedactionRuleFeatures,
    #[serde(default)]
    pub(super) kind: Option<String>,
    #[serde(default)]
    pub(super) system: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct ChatPiiRedactionRuleFeatures {
    #[serde(default)]
    pub(super) validator: Option<String>,
    #[serde(flatten)]
    pub(super) extra: BTreeMap<String, Value>,
}

impl ChatPiiRedactionRuleConfig {
    pub(super) fn validator(&self) -> Option<&str> {
        self.features
            .validator
            .as_deref()
            .or(self.kind.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }
}

#[derive(Clone)]
pub(crate) struct RedactionSessionConfig {
    pub(super) hmac_key: Vec<u8>,
    pub(super) ttl_seconds: u64,
    pub(super) now_unix_secs: u64,
    pub(super) sentinel_namespace: String,
    pub(super) enabled_kinds: Option<HashSet<RedactionKind>>,
    pub(super) rules: Option<Arc<Vec<CompiledRedactionRule>>>,
}

impl RedactionSessionConfig {
    pub(crate) fn new(hmac_key: impl Into<Vec<u8>>, ttl_seconds: u64, now_unix_secs: u64) -> Self {
        Self {
            hmac_key: hmac_key.into(),
            ttl_seconds: ttl_seconds.max(1),
            now_unix_secs,
            sentinel_namespace: DEFAULT_SENTINEL_NAMESPACE.to_string(),
            enabled_kinds: None,
            rules: None,
        }
    }

    pub(super) fn bucket(&self) -> u64 {
        self.now_unix_secs / self.ttl_seconds
    }

    pub(super) fn expires_at_unix_secs(&self) -> u64 {
        self.bucket()
            .saturating_add(1)
            .saturating_mul(self.ttl_seconds)
    }

    pub(super) fn with_sentinel_namespace(mut self, namespace: impl Into<String>) -> Self {
        self.sentinel_namespace = normalize_sentinel_namespace_or_default(namespace.into());
        self
    }

    pub(super) fn with_rules(mut self, rules: Vec<CompiledRedactionRule>) -> Self {
        self.rules = Some(Arc::new(rules));
        self
    }

    pub(super) fn kind_enabled(&self, kind: RedactionKind) -> bool {
        self.enabled_kinds
            .as_ref()
            .is_none_or(|enabled_kinds| enabled_kinds.contains(&kind))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RedactionMaskError {
    /// Provider-owned reasoning text cannot be rewritten independently from
    /// its encrypted continuation state. Reject the request instead of either
    /// leaking detected sensitive text or corrupting the provider binding.
    SensitiveOpaqueReasoningState,
}

impl From<Infallible> for RedactionMaskError {
    fn from(value: Infallible) -> Self {
        match value {}
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RedactionScanState;

impl RedactionScanState {
    pub(super) fn record_scan(&mut self, _text: &str) -> Result<(), Infallible> {
        Ok(())
    }

    pub(super) fn record_detections(&mut self, _count: usize) -> Result<(), Infallible> {
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct DetectorProbe {
    pub(super) validator_calls: HashMap<RedactionKind, usize>,
}

impl DetectorProbe {
    pub(super) fn record_validator_call(&mut self, kind: RedactionKind) {
        *self.validator_calls.entry(kind).or_default() += 1;
    }

    #[cfg(test)]
    pub(super) fn validator_calls(&self, kind: RedactionKind) -> usize {
        self.validator_calls.get(&kind).copied().unwrap_or_default()
    }
}

impl fmt::Debug for RedactionSessionConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactionSessionConfig")
            .field("hmac_key", &"<redacted>")
            .field("ttl_seconds", &self.ttl_seconds)
            .field("now_unix_secs", &self.now_unix_secs)
            .field("sentinel_namespace", &self.sentinel_namespace)
            .field(
                "enabled_kind_count",
                &self.enabled_kinds.as_ref().map(HashSet::len),
            )
            .field(
                "enabled_rule_count",
                &self.rules.as_ref().map(|rules| rules.len()),
            )
            .finish()
    }
}
