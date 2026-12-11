//! Response-side restoration for buffered JSON/text bodies and SSE streams.

use super::*;

pub(crate) struct RestoredSyncResponseBody {
    pub(crate) body: Vec<u8>,
    pub(crate) restored: bool,
}

impl fmt::Debug for RestoredSyncResponseBody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RestoredSyncResponseBody")
            .field("body_len", &self.body.len())
            .field("restored", &self.restored)
            .finish()
    }
}

pub(super) struct RestoredText {
    pub(super) text: String,
    pub(super) restored: bool,
}

pub(crate) struct RestoreExpansionBudget {
    pub(super) limit: usize,
    pub(super) used: usize,
}

impl RestoreExpansionBudget {
    /// The caller creates a fresh budget for one sync response, stream
    /// `push_chunk`/`finish`, SSE event, or WebSocket frame.  It intentionally
    /// never accumulates across a long-lived stream.
    pub(crate) fn new(limit: usize) -> Self {
        Self { limit, used: 0 }
    }

    pub(super) fn charge(&mut self, expansion: usize) -> Result<(), GatewayError> {
        let next = self.used.checked_add(expansion).ok_or_else(|| {
            GatewayError::Internal("redaction response restoration expansion overflow".to_string())
        })?;
        if next > self.limit {
            return Err(GatewayError::Internal(format!(
                "redaction response restoration expansion exceeds {}/{} bytes",
                next, self.limit
            )));
        }
        self.used = next;
        Ok(())
    }

    pub(super) fn checkpoint(&self) -> usize {
        self.used
    }

    pub(super) fn available_from(&self, checkpoint: usize) -> usize {
        self.limit.saturating_sub(checkpoint)
    }

    pub(super) fn replace_charge(
        &mut self,
        checkpoint: usize,
        expansion: usize,
    ) -> Result<(), GatewayError> {
        self.used = checkpoint.min(self.used);
        self.charge(expansion)
    }
}

pub(super) struct RestoreScan {
    pub(super) consumed: usize,
    pub(super) output_len: usize,
    pub(super) expansion: usize,
    pub(super) restored: bool,
}

pub(super) fn scan_restore_bytes(
    input: &[u8],
    matcher: &SentinelMatcher<'_>,
) -> Result<RestoreScan, GatewayError> {
    scan_restore_prefix(input, input.len(), matcher)
}

pub(super) fn scan_restore_prefix(
    input: &[u8],
    scan_limit: usize,
    matcher: &SentinelMatcher<'_>,
) -> Result<RestoreScan, GatewayError> {
    let scan_limit = scan_limit.min(input.len());
    let mut output_len = 0usize;
    let mut index = 0usize;
    let mut restored = false;
    while index < scan_limit {
        if let Some(mapping) = matcher.matching_mapping_at(input, index) {
            let next_index = index
                .checked_add(mapping.sentinel.len())
                .filter(|next| *next > index && *next <= input.len())
                .ok_or_else(|| {
                    GatewayError::Internal(
                        "redaction response restoration sentinel length overflow".to_string(),
                    )
                })?;
            output_len = output_len
                .checked_add(mapping.original.len())
                .ok_or_else(|| {
                    GatewayError::Internal(
                        "redaction response restoration output length overflow".to_string(),
                    )
                })?;
            index = next_index;
            restored = true;
        } else {
            output_len = output_len.checked_add(1).ok_or_else(|| {
                GatewayError::Internal(
                    "redaction response restoration output length overflow".to_string(),
                )
            })?;
            index += 1;
        }
    }
    Ok(RestoreScan {
        consumed: index,
        output_len,
        expansion: output_len.saturating_sub(index),
        restored,
    })
}

pub(super) fn build_restored_bytes(
    input: &[u8],
    matcher: &SentinelMatcher<'_>,
    scan: &RestoreScan,
) -> Vec<u8> {
    let mut output = Vec::with_capacity(scan.output_len);
    let mut index = 0usize;
    while index < scan.consumed {
        if let Some(mapping) = matcher.matching_mapping_at(input, index) {
            output.extend_from_slice(mapping.original.as_bytes());
            index += mapping.sentinel.len();
        } else {
            output.push(input[index]);
            index += 1;
        }
    }
    output
}

pub(super) fn restore_bytes_with_budget(
    input: &[u8],
    matcher: &SentinelMatcher<'_>,
    budget: &mut RestoreExpansionBudget,
) -> Result<(Vec<u8>, bool), GatewayError> {
    let scan = scan_restore_bytes(input, matcher)?;
    if !scan.restored {
        return Ok((input.to_vec(), false));
    }
    // Charge before allocating the replacement buffer.  A provider can repeat
    // a short sentinel many times, so checking after `Vec` construction is too
    // late to protect the process from an amplification attack.
    budget.charge(scan.expansion)?;
    Ok((build_restored_bytes(input, matcher, &scan), true))
}

pub(super) fn measure_json_restore(
    value: &Value,
    matcher: &SentinelMatcher<'_>,
) -> Result<(usize, bool), GatewayError> {
    match value {
        Value::String(text) => {
            let scan = scan_restore_bytes(text.as_bytes(), matcher)?;
            Ok((scan.expansion, scan.restored))
        }
        Value::Array(values) => {
            let mut expansion = 0usize;
            let mut restored = false;
            for value in values {
                let (value_expansion, value_restored) = measure_json_restore(value, matcher)?;
                expansion = expansion.checked_add(value_expansion).ok_or_else(|| {
                    GatewayError::Internal(
                        "redaction response restoration expansion overflow".to_string(),
                    )
                })?;
                restored |= value_restored;
            }
            Ok((expansion, restored))
        }
        Value::Object(values) => {
            let mut expansion = 0usize;
            let mut restored = false;
            for value in values.values() {
                let (value_expansion, value_restored) = measure_json_restore(value, matcher)?;
                expansion = expansion.checked_add(value_expansion).ok_or_else(|| {
                    GatewayError::Internal(
                        "redaction response restoration expansion overflow".to_string(),
                    )
                })?;
                restored |= value_restored;
            }
            Ok((expansion, restored))
        }
        _ => Ok((0, false)),
    }
}

pub(super) fn restore_json_strings_inner(
    value: &mut Value,
    matcher: &SentinelMatcher<'_>,
    preserve_opaque_reasoning_state: bool,
) -> Result<bool, GatewayError> {
    match value {
        Value::String(text) => {
            let scan = scan_restore_bytes(text.as_bytes(), matcher)?;
            if !scan.restored {
                return Ok(false);
            }
            let bytes = build_restored_bytes(text.as_bytes(), matcher, &scan);
            *text = String::from_utf8(bytes).map_err(|_| {
                GatewayError::Internal(
                    "redaction response restoration produced invalid UTF-8".to_string(),
                )
            })?;
            Ok(true)
        }
        Value::Array(values) => {
            let mut restored = false;
            for value in values {
                restored |=
                    restore_json_strings_inner(value, matcher, preserve_opaque_reasoning_state)?;
            }
            Ok(restored)
        }
        Value::Object(values) => {
            if preserve_opaque_reasoning_state
                && openai_responses_object_is_opaque_reasoning_state(values)
            {
                return Ok(false);
            }
            let mut restored = false;
            for value in values.values_mut() {
                restored |=
                    restore_json_strings_inner(value, matcher, preserve_opaque_reasoning_state)?;
            }
            Ok(restored)
        }
        _ => Ok(false),
    }
}

pub(crate) fn restore_json_strings_with_budget(
    value: &mut Value,
    session: &RedactionSession,
    budget: &mut RestoreExpansionBudget,
) -> Result<bool, GatewayError> {
    let matcher = SentinelMatcher::new(session);
    let (expansion, restored) = measure_json_restore(value, &matcher)?;
    if !restored {
        return Ok(false);
    }
    budget.charge(expansion)?;
    restore_json_strings_inner(
        value,
        &matcher,
        session.preserves_deepseek_opaque_reasoning_state(),
    )
}

/// Compatibility wrapper for crate-local callers that only need the historical
/// boolean result.  The bounded implementation remains the source of truth;
/// failures are treated as "not restored" so callers cannot accidentally emit
/// a partially restored value.
pub(crate) fn restore_json_strings(value: &mut Value, session: &RedactionSession) -> bool {
    let mut budget = RestoreExpansionBudget::new(MAX_SYNC_RESTORE_EXPANSION_BYTES);
    restore_json_strings_with_budget(value, session, &mut budget).unwrap_or(false)
}

pub(super) fn openai_responses_object_is_opaque_reasoning_state(
    object: &serde_json::Map<String, Value>,
) -> bool {
    let Some(item_type) = object.get("type").and_then(Value::as_str) else {
        return false;
    };
    // A provider-owned reasoning item is replayed byte-for-byte.  The
    // encrypted continuation token is only considered opaque when it is
    // paired with the reasoning text item shape; ordinary reasoning text must
    // still participate in PII masking/restoration.
    let id_is_absent_or_empty = object
        .get("id")
        .is_none_or(|id| id.is_null() || id.as_str().is_some_and(|value| value.trim().is_empty()));
    item_type == "reasoning"
        && id_is_absent_or_empty
        && object
            .get("encrypted_content")
            .and_then(Value::as_str)
            .is_some_and(|state| !state.trim().is_empty())
        && object
            .get("content")
            .and_then(Value::as_array)
            .is_some_and(|content| {
                content.iter().any(|part| {
                    part.get("type").and_then(Value::as_str) == Some("reasoning_text")
                        && part.get("text").is_some_and(Value::is_string)
                })
            })
}

pub(super) fn effective_sync_restore_expansion_limit(configured_limit: u64) -> usize {
    usize::try_from(configured_limit)
        .unwrap_or(usize::MAX)
        .min(MAX_SYNC_RESTORE_EXPANSION_BYTES)
}

pub(super) fn sync_restore_expansion_limit() -> usize {
    effective_sync_restore_expansion_limit(crate::headers::max_redacted_sync_response_body_bytes())
}

pub(super) struct LimitedJsonWriter {
    pub(super) bytes: Vec<u8>,
    pub(super) limit: usize,
    pub(super) exceeded: bool,
}

impl LimitedJsonWriter {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(limit.min(16 * 1024)),
            limit,
            exceeded: false,
        }
    }
}

impl Write for LimitedJsonWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "redaction response exceeds output limit",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn serialize_json_value_with_limit(
    value: &Value,
    limit: usize,
) -> Result<String, GatewayError> {
    let mut writer = LimitedJsonWriter::new(limit);
    match serde_json::to_writer(&mut writer, value) {
        Ok(()) => String::from_utf8(writer.bytes).map_err(|_| {
            GatewayError::Internal(
                "redaction response serialization produced invalid UTF-8".to_string(),
            )
        }),
        Err(_) if writer.exceeded => Err(GatewayError::Internal(format!(
            "redaction response serialized body exceeds {limit} bytes"
        ))),
        Err(error) => Err(GatewayError::Internal(error.to_string())),
    }
}

pub(crate) fn restore_sync_response_body(
    headers: &mut BTreeMap<String, String>,
    body: &[u8],
    session: &RedactionSession,
) -> Result<RestoredSyncResponseBody, GatewayError> {
    restore_sync_response_body_with_limit(headers, body, session, sync_restore_expansion_limit())
}

pub(super) fn restore_sync_response_body_with_limit(
    headers: &mut BTreeMap<String, String>,
    body: &[u8],
    session: &RedactionSession,
    expansion_limit: usize,
) -> Result<RestoredSyncResponseBody, GatewayError> {
    if session.mapping_count() == 0 {
        return Ok(RestoredSyncResponseBody {
            body: body.to_vec(),
            restored: false,
        });
    }

    ensure_identity_response_encoding(headers)?;

    let restored = if response_body_is_json(headers, body) {
        restore_json_response_body(body, session, expansion_limit)?
    } else {
        restore_text_response_body(body, session, expansion_limit)?
    };
    if restored.restored {
        set_content_length(headers, restored.body.len());
    }
    Ok(restored)
}

pub(super) fn ensure_identity_response_encoding(
    headers: &BTreeMap<String, String>,
) -> Result<(), GatewayError> {
    for encoding in headers
        .iter()
        .filter(|(header_name, _)| header_name.eq_ignore_ascii_case("content-encoding"))
        .map(|(_, value)| value)
    {
        if encoding.trim().is_empty() || encoding.trim().eq_ignore_ascii_case("identity") {
            continue;
        }
        return Err(GatewayError::Internal(
            "redaction response restoration does not support encoded response bodies".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn response_body_is_json(headers: &BTreeMap<String, String>, body: &[u8]) -> bool {
    if header_value(headers, "content-type").is_some_and(content_type_is_json) {
        return true;
    }
    body.iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| matches!(byte, b'{' | b'['))
}

pub(super) fn content_type_is_json(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .is_some_and(|mime| mime == "application/json" || mime.ends_with("+json"))
}

pub(super) fn restore_json_response_body(
    body: &[u8],
    session: &RedactionSession,
    expansion_limit: usize,
) -> Result<RestoredSyncResponseBody, GatewayError> {
    let Ok(mut value) = serde_json::from_slice::<Value>(body) else {
        return restore_text_response_body(body, session, expansion_limit);
    };
    let mut budget = RestoreExpansionBudget::new(expansion_limit);
    if !restore_json_strings_with_budget(&mut value, session, &mut budget)? {
        return Ok(RestoredSyncResponseBody {
            body: body.to_vec(),
            restored: false,
        });
    }
    let output_limit = body.len().checked_add(expansion_limit).ok_or_else(|| {
        GatewayError::Internal("redaction response output length overflow".to_string())
    })?;
    let body = serialize_json_value_with_limit(&value, output_limit)?.into_bytes();
    Ok(RestoredSyncResponseBody {
        body,
        restored: true,
    })
}

/// 递归把 JSON 里的占位符换回真实值，只认本 `session` 记录过的映射。
///
/// 同步响应体（[`restore_sync_response_body`]）和 Responses WebSocket 的
/// provider 事件帧（`handlers::proxy::websocket::responses::redaction`）共用它，
/// 两边因此保持同一套还原语义：未映射的占位符原样保留，`type` / `model` / `id`
/// 这类协议字段虽然也被遍历，但它们不可能包含本 session 派生出的 sentinel，
/// 所以不会被改写。
pub(super) fn restore_text_response_body(
    body: &[u8],
    session: &RedactionSession,
    expansion_limit: usize,
) -> Result<RestoredSyncResponseBody, GatewayError> {
    let Ok(text) = std::str::from_utf8(body) else {
        return Ok(RestoredSyncResponseBody {
            body: body.to_vec(),
            restored: false,
        });
    };
    let matcher = SentinelMatcher::new(session);
    let mut budget = RestoreExpansionBudget::new(expansion_limit);
    let (body, restored) = restore_bytes_with_budget(text.as_bytes(), &matcher, &mut budget)?;
    Ok(RestoredSyncResponseBody { body, restored })
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum StreamRestoreMode {
    Sse,
    Text,
}

pub(crate) struct StreamingResponseRestorer<'a> {
    pub(super) session: &'a RedactionSession,
    pub(super) matcher: SentinelMatcher<'a>,
    pub(super) mode: StreamRestoreMode,
    pub(super) max_sentinel_len: usize,
    pub(super) text_carry: Vec<u8>,
    pub(super) sse_line_buffer: Vec<u8>,
    pub(super) sse_json_event_lines: Vec<Vec<u8>>,
    pub(super) sse_json_event_bytes: usize,
    pub(super) max_expansion_bytes: usize,
}

// A provider-controlled SSE line/event must not be allowed to grow forever
// while the stream restorer waits for a newline or blank-record separator.
// This bounds parser carry state only; complete response bodies and ordinary
// streaming chunks are still passed through without a body/concurrency cap.
pub(super) const MAX_STREAM_RESTORE_BUFFER_BYTES: usize = 16 * 1024 * 1024;
// This is an expansion budget, not a body or duration limit.  A normal
// pass-through chunk can be any size; only bytes introduced by replacing a
// sentinel with its original value consume this budget.
pub(crate) const MAX_STREAM_RESTORE_EXPANSION_BYTES: usize = 16 * 1024 * 1024;

impl<'a> StreamingResponseRestorer<'a> {
    pub(crate) fn new(
        headers: &BTreeMap<String, String>,
        session: &'a RedactionSession,
    ) -> Result<Self, GatewayError> {
        if session.mapping_count() > 0 {
            ensure_identity_response_encoding(headers)?;
        }
        let mode = if header_value(headers, "content-type").is_some_and(content_type_is_sse) {
            StreamRestoreMode::Sse
        } else {
            StreamRestoreMode::Text
        };
        Ok(Self::with_mode(session, mode))
    }

    #[cfg(test)]
    pub(super) fn for_sse(session: &'a RedactionSession) -> Self {
        Self::with_mode(session, StreamRestoreMode::Sse)
    }

    #[cfg(test)]
    pub(super) fn for_text(session: &'a RedactionSession) -> Self {
        Self::with_mode(session, StreamRestoreMode::Text)
    }

    #[cfg(test)]
    pub(super) fn for_text_with_expansion_limit(
        session: &'a RedactionSession,
        max_expansion_bytes: usize,
    ) -> Self {
        let mut restorer = Self::with_mode(session, StreamRestoreMode::Text);
        restorer.max_expansion_bytes = max_expansion_bytes;
        restorer
    }

    #[cfg(test)]
    pub(super) fn for_sse_with_expansion_limit(
        session: &'a RedactionSession,
        max_expansion_bytes: usize,
    ) -> Self {
        let mut restorer = Self::with_mode(session, StreamRestoreMode::Sse);
        restorer.max_expansion_bytes = max_expansion_bytes;
        restorer
    }

    pub(super) fn with_mode(session: &'a RedactionSession, mode: StreamRestoreMode) -> Self {
        let max_sentinel_len = session
            .mappings()
            .map(|mapping| mapping.sentinel.len())
            .max()
            .unwrap_or_default();
        Self {
            session,
            matcher: SentinelMatcher::new(session),
            mode,
            max_sentinel_len,
            text_carry: Vec::new(),
            sse_line_buffer: Vec::new(),
            sse_json_event_lines: Vec::new(),
            sse_json_event_bytes: 0,
            max_expansion_bytes: MAX_STREAM_RESTORE_EXPANSION_BYTES,
        }
    }

    pub(crate) fn push_chunk(&mut self, chunk: &[u8]) -> Result<Vec<u8>, GatewayError> {
        if self.max_sentinel_len == 0 {
            return Ok(chunk.to_vec());
        }
        // Per-call expansion protection only: do not turn this into a total
        // stream byte or duration limit.
        let mut budget = RestoreExpansionBudget::new(self.max_expansion_bytes);
        match self.mode {
            StreamRestoreMode::Sse => self.push_sse_chunk(chunk, &mut budget),
            StreamRestoreMode::Text => self.push_text_chunk(chunk, &mut budget),
        }
    }

    pub(crate) fn finish(&mut self) -> Result<Vec<u8>, GatewayError> {
        if self.max_sentinel_len == 0 {
            return Ok(Vec::new());
        }
        // `finish` is a separate bounded flush, not a cumulative stream cap.
        let mut budget = RestoreExpansionBudget::new(self.max_expansion_bytes);
        match self.mode {
            StreamRestoreMode::Sse => self.finish_sse(&mut budget),
            StreamRestoreMode::Text => self.flush_text_carry(&mut budget),
        }
    }

    #[cfg(test)]
    pub(super) fn max_text_carry_len(&self) -> usize {
        self.max_sentinel_len.saturating_sub(1)
    }

    #[cfg(test)]
    pub(super) fn pending_text_carry_len(&self) -> usize {
        self.text_carry.len()
    }

    pub(super) fn push_text_chunk(
        &mut self,
        chunk: &[u8],
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        self.text_carry.extend_from_slice(chunk);
        self.restore_available_text(false, budget)
    }

    pub(super) fn flush_text_carry(
        &mut self,
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        self.restore_available_text(true, budget)
    }

    pub(super) fn restore_available_text(
        &mut self,
        flush: bool,
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        let scan_limit = if flush {
            self.text_carry.len()
        } else {
            self.text_carry
                .len()
                .saturating_sub(self.max_sentinel_len.saturating_sub(1))
        };
        let scan = scan_restore_prefix(&self.text_carry, scan_limit, &self.matcher)?;
        budget.charge(scan.expansion)?;
        let output = build_restored_bytes(&self.text_carry, &self.matcher, &scan);
        self.text_carry.drain(..scan.consumed);
        Ok(output)
    }

    pub(super) fn push_sse_chunk(
        &mut self,
        chunk: &[u8],
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        let mut output = Vec::new();
        let mut remaining = chunk;
        while !remaining.is_empty() {
            let Some(line_end) = remaining.iter().position(|byte| *byte == b'\n') else {
                append_bounded_stream_restore_bytes(&mut self.sse_line_buffer, remaining)?;
                break;
            };
            let line_len = line_end + 1;
            append_bounded_stream_restore_bytes(&mut self.sse_line_buffer, &remaining[..line_len])?;
            remaining = &remaining[line_len..];
            let line = std::mem::take(&mut self.sse_line_buffer);
            self.push_sse_line(line, &mut output, budget)?;
        }
        Ok(output)
    }

    pub(super) fn finish_sse(
        &mut self,
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        let mut output = Vec::new();
        if !self.sse_line_buffer.is_empty() {
            let line = std::mem::take(&mut self.sse_line_buffer);
            self.push_sse_line(line, &mut output, budget)?;
        }
        self.flush_sse_json_event(&mut output, budget)?;
        Ok(output)
    }

    pub(super) fn push_sse_line(
        &mut self,
        line: Vec<u8>,
        output: &mut Vec<u8>,
        budget: &mut RestoreExpansionBudget,
    ) -> Result<(), GatewayError> {
        if !self.sse_json_event_lines.is_empty() {
            if sse_line_is_blank(&line) {
                self.flush_sse_json_event(output, budget)?;
                output.extend_from_slice(&line);
            } else {
                self.push_sse_json_event_line(line)?;
            }
            return Ok(());
        }

        if sse_line_is_blank(&line) {
            output.extend_from_slice(&line);
            return Ok(());
        }

        let Some(value) = sse_data_line_value(&line) else {
            output.extend_from_slice(&line);
            return Ok(());
        };
        if sse_data_value_is_done(value) {
            output.extend_from_slice(&line);
            return Ok(());
        }
        if sse_data_value_may_be_json(value) {
            self.push_sse_json_event_line(line)?;
            return Ok(());
        }
        output.extend(self.restore_sse_text_data_line(&line, budget)?);
        Ok(())
    }

    pub(super) fn flush_sse_json_event(
        &mut self,
        output: &mut Vec<u8>,
        budget: &mut RestoreExpansionBudget,
    ) -> Result<(), GatewayError> {
        if self.sse_json_event_lines.is_empty() {
            return Ok(());
        }

        let event_lines = std::mem::take(&mut self.sse_json_event_lines);
        self.sse_json_event_bytes = 0;
        let event_budget_checkpoint = budget.checkpoint();
        let Some(payload) = sse_event_data_payload(&event_lines) else {
            output.extend(event_lines.into_iter().flatten());
            return Ok(());
        };
        if payload.trim() == "[DONE]" {
            output.extend(event_lines.into_iter().flatten());
            return Ok(());
        }

        let Ok(mut value) = serde_json::from_str::<Value>(&payload) else {
            for line in event_lines {
                if sse_data_line_value(&line).is_some() {
                    output.extend(self.restore_sse_text_data_line(&line, budget)?);
                } else {
                    output.extend_from_slice(&line);
                }
            }
            return Ok(());
        };

        if !restore_json_strings_with_budget(&mut value, self.session, budget)? {
            output.extend(event_lines.into_iter().flatten());
            return Ok(());
        }

        let event_input_bytes = event_lines
            .iter()
            .map(Vec::len)
            .try_fold(0usize, |sum, len| {
                sum.checked_add(len).ok_or_else(|| {
                    GatewayError::Internal("stream redaction SSE event length overflow".to_string())
                })
            })?;
        let event_output_limit = event_input_bytes
            .checked_add(budget.available_from(event_budget_checkpoint))
            .ok_or_else(|| {
                GatewayError::Internal(
                    "stream redaction SSE restored output length overflow".to_string(),
                )
            })?;
        let restored_payload =
            serialize_json_value_with_limit(&value, event_output_limit)?.into_bytes();
        let mut wrote_data_line = false;
        let mut output_len = 0usize;
        for line in event_lines {
            if sse_data_line_value(&line).is_some() {
                if !wrote_data_line {
                    let replaced = replace_sse_data_line_value(&line, &restored_payload);
                    output_len = output_len.checked_add(replaced.len()).ok_or_else(|| {
                        GatewayError::Internal(
                            "stream redaction SSE restored output length overflow".to_string(),
                        )
                    })?;
                    if output_len > event_output_limit {
                        return Err(GatewayError::Internal(format!(
                            "stream redaction SSE restored event exceeds {event_output_limit} bytes"
                        )));
                    }
                    output.extend(replaced);
                    wrote_data_line = true;
                }
            } else {
                output_len = output_len.checked_add(line.len()).ok_or_else(|| {
                    GatewayError::Internal(
                        "stream redaction SSE restored output length overflow".to_string(),
                    )
                })?;
                if output_len > event_output_limit {
                    return Err(GatewayError::Internal(format!(
                        "stream redaction SSE restored event exceeds {event_output_limit} bytes"
                    )));
                }
                output.extend_from_slice(&line);
            }
        }
        let actual_expansion = output_len.saturating_sub(event_input_bytes);
        budget.replace_charge(event_budget_checkpoint, actual_expansion)?;
        Ok(())
    }

    pub(super) fn push_sse_json_event_line(&mut self, line: Vec<u8>) -> Result<(), GatewayError> {
        let next_len = self
            .sse_json_event_bytes
            .checked_add(line.len())
            .ok_or_else(|| {
                GatewayError::Internal("stream redaction SSE event length overflow".to_string())
            })?;
        if next_len > MAX_STREAM_RESTORE_BUFFER_BYTES {
            return Err(GatewayError::Internal(format!(
                "stream redaction SSE event exceeds {MAX_STREAM_RESTORE_BUFFER_BYTES} bytes"
            )));
        }
        self.sse_json_event_lines.push(line);
        self.sse_json_event_bytes = next_len;
        Ok(())
    }

    pub(super) fn restore_sse_text_data_line(
        &self,
        line: &[u8],
        budget: &mut RestoreExpansionBudget,
    ) -> Result<Vec<u8>, GatewayError> {
        let Some(range) = sse_data_line_value_range(line) else {
            return Ok(line.to_vec());
        };
        let (body, ending) = split_sse_line_ending(line);
        let (restored, _) = restore_bytes_with_budget(&body[range.clone()], &self.matcher, budget)?;
        let output_len = body
            .len()
            .saturating_sub(range.len())
            .checked_add(restored.len())
            .and_then(|len| len.checked_add(ending.len()))
            .ok_or_else(|| {
                GatewayError::Internal(
                    "stream redaction SSE restored output length overflow".to_string(),
                )
            })?;
        let mut output = Vec::with_capacity(output_len);
        output.extend_from_slice(&body[..range.start]);
        output.extend(restored);
        output.extend_from_slice(ending);
        Ok(output)
    }
}

pub(super) fn append_bounded_stream_restore_bytes(
    buffered: &mut Vec<u8>,
    chunk: &[u8],
) -> Result<(), GatewayError> {
    let next_len = buffered.len().checked_add(chunk.len()).ok_or_else(|| {
        GatewayError::Internal("stream redaction buffer length overflow".to_string())
    })?;
    if next_len > MAX_STREAM_RESTORE_BUFFER_BYTES {
        return Err(GatewayError::Internal(format!(
            "stream redaction buffer exceeds {MAX_STREAM_RESTORE_BUFFER_BYTES} bytes"
        )));
    }
    buffered.extend_from_slice(chunk);
    Ok(())
}

pub(super) enum SentinelMatcher<'a> {
    Direct(Vec<&'a RedactionMapping>),
    Trie(SentinelTrie<'a>),
}

impl<'a> SentinelMatcher<'a> {
    pub(super) fn new(session: &'a RedactionSession) -> Self {
        let mut mappings = session.mappings().collect::<Vec<_>>();
        mappings.sort_by_key(|mapping| std::cmp::Reverse(mapping.sentinel.len()));
        if mappings.len() <= DIRECT_RESTORE_SENTINEL_LIMIT {
            Self::Direct(mappings)
        } else {
            Self::Trie(SentinelTrie::new(mappings))
        }
    }

    pub(super) fn matching_mapping_at(
        &self,
        input: &[u8],
        index: usize,
    ) -> Option<&'a RedactionMapping> {
        match self {
            Self::Direct(mappings) => mappings.iter().copied().find(|mapping| {
                input
                    .get(index..)
                    .is_some_and(|remaining| remaining.starts_with(mapping.sentinel.as_bytes()))
            }),
            Self::Trie(trie) => trie.matching_mapping_at(input, index),
        }
    }
}

pub(super) struct SentinelTrie<'a> {
    pub(super) nodes: Vec<SentinelTrieNode<'a>>,
}

pub(super) struct SentinelTrieNode<'a> {
    pub(super) children: HashMap<u8, usize>,
    pub(super) mapping: Option<&'a RedactionMapping>,
}

impl<'a> SentinelTrie<'a> {
    pub(super) fn new(mappings: Vec<&'a RedactionMapping>) -> Self {
        let mut trie = Self {
            nodes: vec![SentinelTrieNode {
                children: HashMap::new(),
                mapping: None,
            }],
        };
        for mapping in mappings {
            trie.insert(mapping);
        }
        trie
    }

    pub(super) fn insert(&mut self, mapping: &'a RedactionMapping) {
        let mut node_index = 0;
        for byte in mapping.sentinel.bytes() {
            let next_index = if let Some(next_index) = self.nodes[node_index].children.get(&byte) {
                *next_index
            } else {
                self.nodes.push(SentinelTrieNode {
                    children: HashMap::new(),
                    mapping: None,
                });
                let next_index = self.nodes.len() - 1;
                self.nodes[node_index].children.insert(byte, next_index);
                next_index
            };
            node_index = next_index;
        }
        self.nodes[node_index].mapping = Some(mapping);
    }

    pub(super) fn matching_mapping_at(
        &self,
        input: &[u8],
        index: usize,
    ) -> Option<&'a RedactionMapping> {
        let mut node_index = 0;
        let mut best = None;
        for byte in input.get(index..).unwrap_or_default() {
            let Some(next_index) = self.nodes[node_index].children.get(byte).copied() else {
                break;
            };
            node_index = next_index;
            if let Some(mapping) = self.nodes[node_index].mapping {
                best = Some(mapping);
            }
        }
        best
    }
}

pub(super) fn content_type_is_sse(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .map(str::trim)
        .is_some_and(|mime| mime.eq_ignore_ascii_case("text/event-stream"))
}

pub(super) fn split_sse_line_ending(line: &[u8]) -> (&[u8], &[u8]) {
    if line.ends_with(b"\r\n") {
        (&line[..line.len() - 2], &line[line.len() - 2..])
    } else if line.ends_with(b"\n") {
        (&line[..line.len() - 1], &line[line.len() - 1..])
    } else {
        (line, &[])
    }
}

pub(super) fn sse_line_is_blank(line: &[u8]) -> bool {
    split_sse_line_ending(line).0.is_empty()
}

pub(super) fn sse_data_line_value_range(line: &[u8]) -> Option<std::ops::Range<usize>> {
    let (body, _) = split_sse_line_ending(line);
    if !body.starts_with(b"data:") {
        return None;
    }
    let start = if body.get(5) == Some(&b' ') { 6 } else { 5 };
    Some(start..body.len())
}

pub(super) fn sse_data_line_value(line: &[u8]) -> Option<&[u8]> {
    let (body, _) = split_sse_line_ending(line);
    sse_data_line_value_range(line).map(|range| &body[range])
}

pub(super) fn sse_data_value_is_done(value: &[u8]) -> bool {
    std::str::from_utf8(value)
        .map(str::trim)
        .is_ok_and(|value| value == "[DONE]")
}

pub(super) fn sse_data_value_may_be_json(value: &[u8]) -> bool {
    value
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| matches!(byte, b'{' | b'['))
}

pub(super) fn sse_event_data_payload(lines: &[Vec<u8>]) -> Option<String> {
    let mut payload = String::new();
    let mut saw_data = false;
    for line in lines {
        let Some(value) = sse_data_line_value(line) else {
            continue;
        };
        if saw_data {
            payload.push('\n');
        }
        payload.push_str(std::str::from_utf8(value).ok()?);
        saw_data = true;
    }
    saw_data.then_some(payload)
}

pub(super) fn replace_sse_data_line_value(line: &[u8], value: &[u8]) -> Vec<u8> {
    let Some(range) = sse_data_line_value_range(line) else {
        return line.to_vec();
    };
    let (body, ending) = split_sse_line_ending(line);
    let mut output = Vec::with_capacity(body.len() - range.len() + value.len() + ending.len());
    output.extend_from_slice(&body[..range.start]);
    output.extend_from_slice(value);
    output.extend_from_slice(ending);
    output
}

pub(super) fn header_value<'a>(
    headers: &'a BTreeMap<String, String>,
    name: &str,
) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header_name, _)| header_name.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

pub(super) fn set_content_length(headers: &mut BTreeMap<String, String>, body_len: usize) {
    headers.retain(|name, _| !name.eq_ignore_ascii_case("content-length"));
    headers.insert("content-length".to_string(), body_len.to_string());
}
