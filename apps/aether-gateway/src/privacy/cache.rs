//! Redacted values, mappings and the Redis-backed mapping cache.

use super::*;

pub(crate) struct RedactedText {
    pub(crate) text: String,
    pub(crate) matches: Vec<RedactionMatch>,
}

impl fmt::Debug for RedactedText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactedText")
            .field("text_len", &self.text.len())
            .field("match_count", &self.matches.len())
            .finish()
    }
}

pub(crate) struct RedactionMatch {
    pub(crate) rule_label: String,
    pub(crate) kind: Option<RedactionKind>,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) original: String,
    pub(crate) sentinel: String,
}

impl fmt::Debug for RedactionMatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactionMatch")
            .field("rule_label", &self.rule_label)
            .field("kind", &self.kind)
            .field("start", &self.start)
            .field("end", &self.end)
            .field("original_len", &self.original.len())
            .field("sentinel", &redacted_sentinel_debug(&self.sentinel))
            .finish()
    }
}

#[derive(Clone)]
pub(crate) struct RedactionMapping {
    pub(crate) rule_label: String,
    pub(crate) kind: Option<RedactionKind>,
    pub(crate) original: String,
    pub(crate) normalized_value: String,
    pub(crate) sentinel: String,
    pub(crate) bucket: u64,
    pub(crate) created_at_unix_secs: u64,
    pub(crate) expires_at_unix_secs: u64,
}

impl fmt::Debug for RedactionMapping {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactionMapping")
            .field("rule_label", &self.rule_label)
            .field("kind", &self.kind)
            .field("original_len", &self.original.len())
            .field("normalized_value_len", &self.normalized_value.len())
            .field("sentinel", &redacted_sentinel_debug(&self.sentinel))
            .field("bucket", &self.bucket)
            .field("created_at_unix_secs", &self.created_at_unix_secs)
            .field("expires_at_unix_secs", &self.expires_at_unix_secs)
            .finish()
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct RedactionCacheRecord {
    pub(crate) rule_label: String,
    pub(crate) kind: Option<RedactionKind>,
    pub(crate) sentinel: String,
    pub(crate) bucket: u64,
    pub(crate) expires_at_unix_secs: u64,
}

impl RedactionCacheRecord {
    pub(crate) fn from_mapping(mapping: &RedactionMapping) -> Self {
        Self {
            rule_label: mapping.rule_label.clone(),
            kind: mapping.kind,
            sentinel: mapping.sentinel.clone(),
            bucket: mapping.bucket,
            expires_at_unix_secs: mapping.expires_at_unix_secs,
        }
    }
}

impl fmt::Debug for RedactionCacheRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RedactionCacheRecord")
            .field("rule_label", &self.rule_label)
            .field("kind", &self.kind)
            .field("sentinel", &redacted_sentinel_debug(&self.sentinel))
            .field("bucket", &self.bucket)
            .field("expires_at_unix_secs", &self.expires_at_unix_secs)
            .finish()
    }
}

pub(crate) struct RedisRedactionMappingCache<'a> {
    pub(super) runtime_state: &'a RuntimeState,
    pub(super) key_prefix: String,
}

impl<'a> RedisRedactionMappingCache<'a> {
    pub(crate) fn new(runtime_state: &'a RuntimeState) -> Self {
        Self {
            runtime_state,
            key_prefix: "privacy:redaction:mapping".to_string(),
        }
    }

    pub(crate) async fn store(
        &self,
        record: &RedactionCacheRecord,
        normalized_value: &str,
        ttl_seconds: u64,
    ) -> Result<(), DataLayerError> {
        if record.sentinel.len() > MAX_CACHE_SENTINEL_BYTES {
            return Err(DataLayerError::InvalidInput(
                "redaction cache sentinel is too large".to_string(),
            ));
        }
        let value = serde_json::to_string(record)
            .map_err(|err| DataLayerError::InvalidInput(err.to_string()))?;
        if value.len() > MAX_CACHE_RECORD_BYTES {
            return Err(DataLayerError::InvalidInput(
                "redaction cache record is too large".to_string(),
            ));
        }
        let ttl_seconds = ttl_seconds.max(1);
        self.runtime_state
            .kv_set(
                &self.forward_cache_key(&record.rule_label, normalized_value, record.bucket),
                record.sentinel.clone(),
                Some(Duration::from_secs(ttl_seconds)),
            )
            .await?;
        self.runtime_state
            .kv_set(
                &self.reverse_cache_key(&record.sentinel),
                value,
                Some(Duration::from_secs(ttl_seconds)),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn lookup_sentinel(
        &self,
        rule_label: &str,
        normalized_value: &str,
        bucket: u64,
        namespace: &str,
    ) -> Result<Option<String>, DataLayerError> {
        let sentinel = self
            .get_string(&self.forward_cache_key(rule_label, normalized_value, bucket))
            .await?;
        Ok(sentinel.filter(|value| {
            value.len() <= MAX_CACHE_SENTINEL_BYTES
                && sentinel_matches_rule_label(namespace, rule_label, value)
        }))
    }

    pub(crate) async fn load(
        &self,
        sentinel: &str,
    ) -> Result<Option<RedactionCacheRecord>, DataLayerError> {
        let raw = self.get_string(&self.reverse_cache_key(sentinel)).await?;
        raw.map(|value| {
            serde_json::from_str::<RedactionCacheRecord>(&value)
                .map_err(|err| DataLayerError::UnexpectedValue(err.to_string()))
        })
        .transpose()
    }

    pub(super) async fn get_string(&self, key: &str) -> Result<Option<String>, DataLayerError> {
        self.runtime_state.kv_get(key).await
    }

    pub(super) fn forward_cache_key(
        &self,
        rule_label: &str,
        normalized_value: &str,
        bucket: u64,
    ) -> String {
        format!(
            "{}:forward:{}:{}:{}",
            self.key_prefix,
            rule_label,
            bucket,
            normalized_value_cache_digest(normalized_value)
        )
    }

    pub(super) fn reverse_cache_key(&self, sentinel: &str) -> String {
        format!("{}:reverse:{}", self.key_prefix, sentinel)
    }
}
