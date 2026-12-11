//! Redaction sessions: sentinel mapping, masking and restoration state.

use super::*;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) struct MappingKey {
    pub(super) rule_label: String,
    pub(super) original: String,
}

#[derive(Clone)]
pub(crate) struct RedactionSession {
    pub(super) config: RedactionSessionConfig,
    pub(super) mappings: HashMap<MappingKey, RedactionMapping>,
    pub(super) sentinel_index: HashMap<String, MappingKey>,
    pub(super) collision_corpus: Vec<String>,
    pub(super) preserve_deepseek_opaque_reasoning_state: bool,
}

impl RedactionSession {
    pub(crate) fn new(config: RedactionSessionConfig) -> Self {
        Self {
            config,
            mappings: HashMap::new(),
            sentinel_index: HashMap::new(),
            collision_corpus: Vec::new(),
            preserve_deepseek_opaque_reasoning_state: false,
        }
    }

    pub(super) fn apply_mask_options(&mut self, options: MaskChatRequestOptions) {
        self.preserve_deepseek_opaque_reasoning_state =
            options.preserve_deepseek_opaque_reasoning_state;
    }

    pub(super) fn preserves_deepseek_opaque_reasoning_state(&self) -> bool {
        self.preserve_deepseek_opaque_reasoning_state
    }

    pub(super) fn set_collision_corpus(&mut self, collision_corpus: Vec<String>) {
        self.collision_corpus = collision_corpus;
    }

    pub(super) fn text_has_redaction_candidate(&self, input: &str) -> bool {
        !select_non_overlapping(detect_candidates_for_session_config(
            input,
            &self.config,
            None,
        ))
        .is_empty()
    }

    #[cfg(test)]
    pub(crate) fn redact_text(&mut self, input: &str) -> RedactedText {
        let mut scan_state = RedactionScanState;
        poll_immediate_for_tests(self.redact_text_with_cache(input, &mut scan_state, None))
            .expect("unlimited redaction scan should not fail")
    }

    pub(super) async fn redact_text_with_cache(
        &mut self,
        input: &str,
        scan_state: &mut RedactionScanState,
        cache: Option<&RedisRedactionMappingCache<'_>>,
    ) -> Result<RedactedText, RedactionMaskError> {
        scan_state.record_scan(input)?;
        let candidates = select_non_overlapping(detect_candidates_for_session_config(
            input,
            &self.config,
            None,
        ));
        scan_state.record_detections(candidates.len())?;
        if candidates.is_empty() {
            return Ok(RedactedText {
                text: input.to_string(),
                matches: Vec::new(),
            });
        }

        let mut redacted = String::with_capacity(input.len());
        let mut cursor = 0;
        let mut matches = Vec::with_capacity(candidates.len());

        for candidate in candidates {
            redacted.push_str(&input[cursor..candidate.start]);
            let sentinel = self
                .sentinel_for_candidate_with_cache(input, &candidate, cache)
                .await;
            redacted.push_str(&sentinel);
            matches.push(RedactionMatch {
                rule_label: candidate.rule_label,
                kind: candidate.kind,
                start: candidate.start,
                end: candidate.end,
                original: candidate.value,
                sentinel,
            });
            cursor = candidate.end;
        }
        redacted.push_str(&input[cursor..]);

        Ok(RedactedText {
            text: redacted,
            matches,
        })
    }

    pub(crate) fn mapping_count(&self) -> usize {
        self.mappings.len()
    }

    pub(crate) fn sentinel_for_original(&self, original: &str) -> Option<&str> {
        self.mappings
            .values()
            .find(|mapping| mapping.original == original)
            .map(|mapping| mapping.sentinel.as_str())
    }

    pub(crate) fn mappings(&self) -> impl Iterator<Item = &RedactionMapping> {
        self.mappings.values()
    }

    pub(super) fn restore_text(&self, input: &str) -> Result<RestoredText, GatewayError> {
        let matcher = SentinelMatcher::new(self);
        let mut budget = RestoreExpansionBudget::new(MAX_SYNC_RESTORE_EXPANSION_BYTES);
        let (bytes, restored) = restore_bytes_with_budget(input.as_bytes(), &matcher, &mut budget)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            GatewayError::Internal(
                "redaction response restoration produced invalid UTF-8".to_string(),
            )
        })?;
        Ok(RestoredText { text, restored })
    }

    pub(super) fn sentinel_for_candidate(
        &mut self,
        source_text: &str,
        candidate: &Candidate,
    ) -> String {
        let key = MappingKey {
            rule_label: candidate.rule_label.clone(),
            original: normalize_redaction_value(candidate.kind, &candidate.value),
        };
        if let Some(mapping) = self.mappings.get(&key) {
            return mapping.sentinel.clone();
        }

        let bucket = self.config.bucket();
        let mut collision_counter = 0u32;
        let sentinel = loop {
            let candidate_sentinel = self.build_sentinel(
                &candidate.rule_label,
                &key.original,
                bucket,
                collision_counter,
            );
            let collides_with_input =
                self.sentinel_collides_with_original_text(source_text, &candidate_sentinel);
            let collides_with_mapping = self
                .sentinel_index
                .get(&candidate_sentinel)
                .is_some_and(|existing_key| existing_key != &key);
            if !collides_with_input && !collides_with_mapping {
                break candidate_sentinel;
            }
            collision_counter = collision_counter.saturating_add(1);
        };

        let mapping = RedactionMapping {
            rule_label: candidate.rule_label.clone(),
            kind: candidate.kind,
            original: candidate.value.clone(),
            normalized_value: key.original.clone(),
            sentinel: sentinel.clone(),
            bucket,
            created_at_unix_secs: self.config.now_unix_secs,
            expires_at_unix_secs: self.config.expires_at_unix_secs(),
        };
        self.sentinel_index.insert(sentinel.clone(), key.clone());
        self.mappings.insert(key, mapping);
        sentinel
    }

    pub(super) async fn sentinel_for_candidate_with_cache(
        &mut self,
        source_text: &str,
        candidate: &Candidate,
        cache: Option<&RedisRedactionMappingCache<'_>>,
    ) -> String {
        let key = MappingKey {
            rule_label: candidate.rule_label.clone(),
            original: normalize_redaction_value(candidate.kind, &candidate.value),
        };
        if let Some(mapping) = self.mappings.get(&key) {
            return mapping.sentinel.clone();
        }

        let bucket = self.config.bucket();
        if let Some(cache) = cache {
            if let Ok(Some(sentinel)) = cache
                .lookup_sentinel(
                    &candidate.rule_label,
                    &key.original,
                    bucket,
                    &self.config.sentinel_namespace,
                )
                .await
            {
                if sentinel.len() <= MAX_CACHE_SENTINEL_BYTES
                    && self.cached_sentinel_usable(source_text, &key, &sentinel)
                {
                    self.insert_mapping_for_sentinel(key, candidate, sentinel.clone(), bucket);
                    return sentinel;
                }
            }
        }

        let sentinel = self.sentinel_for_candidate(source_text, candidate);
        if let Some(cache) = cache {
            if let Some(mapping) = self.mappings.get(&key) {
                let ttl_seconds = self
                    .config
                    .expires_at_unix_secs()
                    .saturating_sub(self.config.now_unix_secs)
                    .max(1);
                let _ = cache
                    .store(
                        &RedactionCacheRecord::from_mapping(mapping),
                        &mapping.normalized_value,
                        ttl_seconds,
                    )
                    .await;
            }
        }
        sentinel
    }

    pub(super) fn cached_sentinel_usable(
        &self,
        source_text: &str,
        key: &MappingKey,
        sentinel: &str,
    ) -> bool {
        if self.sentinel_collides_with_original_text(source_text, sentinel) {
            return false;
        }
        !self
            .sentinel_index
            .get(sentinel)
            .is_some_and(|existing_key| existing_key != key)
    }

    pub(super) fn sentinel_collides_with_original_text(
        &self,
        source_text: &str,
        sentinel: &str,
    ) -> bool {
        source_text.contains(sentinel)
            || self
                .collision_corpus
                .iter()
                .any(|original_text| original_text.contains(sentinel))
    }

    pub(super) fn insert_mapping_for_sentinel(
        &mut self,
        key: MappingKey,
        candidate: &Candidate,
        sentinel: String,
        bucket: u64,
    ) {
        let mapping = RedactionMapping {
            rule_label: candidate.rule_label.clone(),
            kind: candidate.kind,
            original: candidate.value.clone(),
            normalized_value: key.original.clone(),
            sentinel: sentinel.clone(),
            bucket,
            created_at_unix_secs: self.config.now_unix_secs,
            expires_at_unix_secs: self.config.expires_at_unix_secs(),
        };
        self.sentinel_index.insert(sentinel, key.clone());
        self.mappings.insert(key, mapping);
    }

    pub(super) fn build_sentinel(
        &self,
        rule_label: &str,
        normalized_value: &str,
        bucket: u64,
        collision_counter: u32,
    ) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.config.hmac_key)
            .expect("HMAC accepts keys of any size");
        mac.update(b"aether-redaction-v1\0");
        mac.update(rule_label.as_bytes());
        mac.update(b"\0");
        mac.update(bucket.to_string().as_bytes());
        mac.update(b"\0");
        mac.update(collision_counter.to_string().as_bytes());
        mac.update(b"\0");
        mac.update(normalized_value.as_bytes());
        let digest = mac.finalize().into_bytes();
        format!(
            "<{}:{}:{}>",
            self.config.sentinel_namespace,
            rule_label,
            base32_no_pad(&digest[..HMAC96_BYTES])
        )
    }
}

impl fmt::Debug for RedactionSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for mapping in self.mappings.values() {
            *counts.entry(mapping.rule_label.as_str()).or_default() += 1;
        }
        formatter
            .debug_struct("RedactionSession")
            .field("ttl_seconds", &self.config.ttl_seconds)
            .field("bucket", &self.config.bucket())
            .field("mapping_count", &self.mappings.len())
            .field("type_counts", &counts)
            .field(
                "preserve_deepseek_opaque_reasoning_state",
                &self.preserve_deepseek_opaque_reasoning_state,
            )
            .finish()
    }
}

pub(crate) struct MaskedChatRequest {
    pub(crate) body: Vec<u8>,
    pub(crate) session: RedactionSession,
    pub(crate) redacted: bool,
}

impl fmt::Debug for MaskedChatRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MaskedChatRequest")
            .field("body_len", &self.body.len())
            .field("session", &self.session)
            .field("redacted", &self.redacted)
            .finish()
    }
}

pub(crate) struct MaskedChatRequestValue {
    pub(crate) body_json: Option<Value>,
    pub(crate) session: RedactionSession,
    pub(crate) redacted: bool,
}

impl fmt::Debug for MaskedChatRequestValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MaskedChatRequestValue")
            .field("body_json_owned", &self.body_json.is_some())
            .field("session", &self.session)
            .field("redacted", &self.redacted)
            .finish()
    }
}

#[derive(Clone)]
pub(crate) struct CachedRequestRedaction {
    pub(crate) body_json: Option<Value>,
    pub(crate) session: Option<RedactionSession>,
    pub(crate) redacted: bool,
}

impl CachedRequestRedaction {
    pub(crate) fn unredacted() -> Self {
        Self {
            body_json: None,
            session: None,
            redacted: false,
        }
    }

    pub(crate) fn redacted(body_json: Value, session: RedactionSession) -> Self {
        Self {
            body_json: Some(body_json),
            session: Some(session),
            redacted: true,
        }
    }
}

/// 标记：本轮客户端事件在进入 planner 之前就已经完成 PII 脱敏。
///
/// Responses WebSocket 路径会在规划前先把 `response.create` 脱敏（见
/// `handlers::proxy::websocket::responses::redaction`），planner 拿到的事件已是
/// 占位符态，无法再从 `request_redacted` 推出“这一轮真的替换过内容”。这个标记由
/// WS 路径写入 planning parts 的 extensions，planner 用它给使用记录打标
/// （`chat_pii_redaction = true`）。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ChatPiiRedactionTurnMarker;

#[derive(Default, Clone)]
pub(crate) struct RedactionSessionSlot {
    pub(super) session: Arc<Mutex<Option<RedactionSession>>>,
    pub(super) sessions_by_candidate: Arc<Mutex<HashMap<String, RedactionSession>>>,
    pub(super) request_redactions: Arc<Mutex<HashMap<String, CachedRequestRedaction>>>,
}

impl RedactionSessionSlot {
    pub(crate) fn put(&self, session: RedactionSession) {
        *self
            .session
            .lock()
            .expect("redaction session slot should lock") = Some(session);
    }

    pub(crate) fn put_for_candidate(&self, candidate_id: &str, session: RedactionSession) {
        self.sessions_by_candidate
            .lock()
            .expect("redaction session candidate slot should lock")
            .insert(candidate_id.to_string(), session);
    }

    pub(crate) fn clear(&self) {
        *self
            .session
            .lock()
            .expect("redaction session slot should lock") = None;
        self.sessions_by_candidate
            .lock()
            .expect("redaction session candidate slot should lock")
            .clear();
        self.request_redactions
            .lock()
            .expect("redaction request cache slot should lock")
            .clear();
    }

    pub(crate) fn take(&self) -> Option<RedactionSession> {
        self.session
            .lock()
            .expect("redaction session slot should lock")
            .take()
    }

    pub(crate) fn take_for_candidate(
        &self,
        candidate_id: Option<&str>,
    ) -> Option<RedactionSession> {
        let Some(candidate_id) = candidate_id else {
            return self.take_without_candidate_id();
        };
        let mut sessions_by_candidate = self
            .sessions_by_candidate
            .lock()
            .expect("redaction session candidate slot should lock");
        if let Some(session) = sessions_by_candidate.remove(candidate_id) {
            return Some(session);
        }
        if !sessions_by_candidate.is_empty() {
            return None;
        }
        drop(sessions_by_candidate);
        self.take()
    }

    pub(super) fn take_without_candidate_id(&self) -> Option<RedactionSession> {
        let mut sessions_by_candidate = self
            .sessions_by_candidate
            .lock()
            .expect("redaction session candidate slot should lock");
        match sessions_by_candidate.len() {
            0 => {
                drop(sessions_by_candidate);
                self.take()
            }
            1 => sessions_by_candidate
                .drain()
                .next()
                .map(|(_, session)| session),
            _ => None,
        }
    }

    pub(crate) fn cached_request_redaction(&self, key: &str) -> Option<CachedRequestRedaction> {
        self.request_redactions
            .lock()
            .expect("redaction request cache slot should lock")
            .get(key)
            .cloned()
    }

    pub(crate) fn put_cached_request_redaction(
        &self,
        key: impl Into<String>,
        redaction: CachedRequestRedaction,
    ) {
        self.request_redactions
            .lock()
            .expect("redaction request cache slot should lock")
            .insert(key.into(), redaction);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RedactionExecutionCandidateId(String);

impl RedactionExecutionCandidateId {
    pub(crate) fn new(candidate_id: impl Into<String>) -> Self {
        Self(candidate_id.into())
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }
}
