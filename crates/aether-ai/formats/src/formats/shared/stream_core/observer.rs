use aether_contracts::{ExecutionStreamTerminalSummary, StandardizedUsage};
use serde_json::Value;

use crate::formats::shared::sse::{SseRecord, SseRecordReader, SseRecordTooLarge};

const OBSERVATION_RECORD_LIMIT: usize = 1024 * 1024;

pub struct StreamingStandardTerminalObserver {
    reader: SseRecordReader,
    latest_summary: Option<ExecutionStreamTerminalSummary>,
    pending_event: Option<String>,
    observation_error: Option<String>,
    claude_usage: serde_json::Map<String, Value>,
    claude_usage_observed: bool,
}

impl Default for StreamingStandardTerminalObserver {
    fn default() -> Self {
        Self {
            reader: SseRecordReader::new(OBSERVATION_RECORD_LIMIT),
            latest_summary: None,
            pending_event: None,
            observation_error: None,
            claude_usage: serde_json::Map::new(),
            claude_usage_observed: false,
        }
    }
}

impl StreamingStandardTerminalObserver {
    pub fn push_bytes(&mut self, report_context: &Value, chunk: &[u8]) {
        if chunk.is_empty() {
            return;
        }
        let mut remaining = chunk;
        while let Some(record) = self.reader.next_record(&mut remaining) {
            match record {
                Ok(record) => self.observe_record(report_context, record),
                Err(SseRecordTooLarge) => {
                    self.record_observation_error(format!(
                        "stream usage event exceeded {OBSERVATION_RECORD_LIMIT} bytes"
                    ));
                }
            }
        }
    }

    pub fn push_line(&mut self, _report_context: &Value, line: Vec<u8>) {
        let Ok(text) = std::str::from_utf8(&line) else {
            return;
        };
        let trimmed = text.trim();
        if let Some(event) = trimmed.strip_prefix("event:").map(str::trim) {
            self.pending_event = (!event.is_empty()).then(|| event.to_string());
            return;
        }
        if trimmed.is_empty() || trimmed.starts_with(':') {
            return;
        }

        let data = trimmed
            .strip_prefix("data:")
            .map(str::trim)
            .unwrap_or(trimmed);
        if data == "[DONE]" {
            self.summary_mut().observed_finish = true;
            return;
        }
        let Ok(mut payload) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if payload.get("type").is_none() {
            if let Some(event) = self.pending_event.take() {
                if let Some(object) = payload.as_object_mut() {
                    object.insert("type".to_string(), Value::String(event));
                }
            }
        }
        self.observe_payload(&payload);
    }

    pub fn finish(&mut self, report_context: &Value) -> Option<ExecutionStreamTerminalSummary> {
        self.finish_with_confirmed_end(report_context, false)
    }

    pub fn finish_with_confirmed_end(
        &mut self,
        report_context: &Value,
        confirmed_end: bool,
    ) -> Option<ExecutionStreamTerminalSummary> {
        if let Some(record) = self.reader.finish() {
            self.observe_record(report_context, record);
        }
        if let Some(error) = self.observation_error.as_ref() {
            let summary = self
                .latest_summary
                .get_or_insert_with(ExecutionStreamTerminalSummary::default);
            summary
                .observation_error
                .get_or_insert_with(|| error.clone());
            if confirmed_end {
                summary.observed_finish = true;
            }
        }
        self.latest_summary.clone()
    }

    pub fn disable_with_error(&mut self, parser_error: impl Into<String>) {
        let summary = self.summary_mut();
        if summary.parser_error.is_none() {
            summary.parser_error = Some(parser_error.into());
        }
    }

    pub fn latest_summary(&self) -> Option<&ExecutionStreamTerminalSummary> {
        self.latest_summary.as_ref()
    }

    fn record_observation_error(&mut self, error: String) {
        if self.observation_error.is_none() {
            self.observation_error = Some(error.clone());
        }
        let summary = self.summary_mut();
        if summary.observation_error.is_none() {
            summary.observation_error = Some(error);
        }
    }

    fn observe_record(&mut self, report_context: &Value, record: SseRecord) {
        if let Some(line) = record.into_data_line() {
            self.push_line(report_context, line);
        }
    }

    fn observe_payload(&mut self, payload: &Value) {
        let response = payload.get("response").unwrap_or(payload);
        let event_type = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();

        let claude_usage_update = match event_type {
            "message_start" => {
                self.claude_usage.clear();
                self.claude_usage_observed = false;
                payload
                    .pointer("/message/usage")
                    .and_then(Value::as_object)
                    .map(|incoming| {
                        self.claude_usage_observed |= !incoming.is_empty();
                        merge_claude_usage(&mut self.claude_usage, incoming);
                        build_standardized_usage(&self.claude_usage)
                    })
            }
            "message_delta" => payload
                .get("usage")
                .and_then(Value::as_object)
                .map(|incoming| {
                    self.claude_usage_observed |= !incoming.is_empty();
                    merge_claude_usage(&mut self.claude_usage, incoming);
                    build_standardized_usage(&self.claude_usage)
                }),
            _ => None,
        };

        let claude_usage_observed = self.claude_usage_observed;
        let summary = self.summary_mut();

        if summary.response_id.is_none() {
            summary.response_id = string_field(response, &["id", "response_id"])
                .or_else(|| string_field(payload, &["id", "response_id"]));
        }
        if summary.model.is_none() {
            summary.model =
                string_field(response, &["model"]).or_else(|| string_field(payload, &["model"]));
        }
        if summary.provider_actual_service_tier.is_none() {
            summary.provider_actual_service_tier =
                string_field(response, &["service_tier", "serviceTier"])
                    .or_else(|| string_field(payload, &["service_tier", "serviceTier"]));
        }

        if let Some(usage) = claude_usage_update {
            if usage.has_token_signal() || claude_usage_observed {
                summary.standardized_usage = Some(usage);
            }
        } else if let Some(usage) = extract_usage(payload) {
            if should_update_stream_usage(summary.standardized_usage.as_ref(), &usage) {
                summary.standardized_usage = Some(usage);
            }
        }
        if let Some(reason) = extract_finish_reason(payload) {
            summary.finish_reason = Some(reason);
            summary.observed_finish = true;
        }

        if matches!(
            event_type,
            "response.completed"
                | "response.failed"
                | "response.incomplete"
                | "message_stop"
                | "error"
        ) {
            summary.observed_finish = true;
        }
        if payload.get("error").is_some_and(|value| !value.is_null())
            || response.get("error").is_some_and(|value| !value.is_null())
            || matches!(event_type, "response.failed" | "error")
        {
            summary.finish_reason = Some("error".to_string());
            summary.parser_error = extract_error_message(payload);
        }
    }

    fn summary_mut(&mut self) -> &mut ExecutionStreamTerminalSummary {
        self.latest_summary
            .get_or_insert_with(ExecutionStreamTerminalSummary::default)
    }
}

fn string_field(value: &Value, fields: &[&str]) -> Option<String> {
    fields.iter().find_map(|field| {
        value
            .get(*field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
    })
}

fn merge_claude_usage(
    target: &mut serde_json::Map<String, Value>,
    incoming: &serde_json::Map<String, Value>,
) {
    for key in [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "total_tokens",
    ] {
        if let Some(value) = incoming.get(key) {
            target.insert(
                key.to_string(),
                value.as_i64().map(Value::from).unwrap_or(Value::Null),
            );
        }
    }
    if let Some(value) = incoming.get("cache_creation") {
        let projected = value.as_object().map(|object| {
            ["ephemeral_5m_input_tokens", "ephemeral_1h_input_tokens"]
                .into_iter()
                .filter_map(|key| {
                    object.get(key).map(|v| {
                        (
                            key.to_string(),
                            v.as_i64().map(Value::from).unwrap_or(Value::Null),
                        )
                    })
                })
                .collect::<serde_json::Map<_, _>>()
        });
        target.insert(
            "cache_creation".to_string(),
            projected.map(Value::Object).unwrap_or(Value::Null),
        );
    }
}

fn should_update_stream_usage(
    current: Option<&StandardizedUsage>,
    incoming: &StandardizedUsage,
) -> bool {
    let Some(current) = current else {
        return true;
    };
    if incoming.signal_score() >= current.signal_score() {
        return true;
    }
    incoming.input_tokens > current.input_tokens
        || incoming.output_tokens > current.output_tokens
        || incoming.cache_read_tokens > current.cache_read_tokens
        || incoming.cache_creation_tokens > current.cache_creation_tokens
        || incoming.reasoning_tokens > current.reasoning_tokens
}

fn extract_usage(payload: &Value) -> Option<StandardizedUsage> {
    let usage = payload
        .get("usage")
        .or_else(|| payload.pointer("/response/usage"))
        .or_else(|| payload.pointer("/message/usage"))
        .or_else(|| payload.get("usageMetadata"))
        .or_else(|| payload.pointer("/candidates/0/usageMetadata"))?
        .as_object()?;

    let standardized = build_standardized_usage(usage);
    standardized.has_token_signal().then_some(standardized)
}

fn build_standardized_usage(usage: &serde_json::Map<String, Value>) -> StandardizedUsage {
    let mut standardized = StandardizedUsage::new();
    standardized.input_tokens = integer_field(
        usage,
        &[
            "input_tokens",
            "prompt_tokens",
            "promptTokenCount",
            "inputTokens",
        ],
    );
    standardized.output_tokens = integer_field(
        usage,
        &[
            "output_tokens",
            "completion_tokens",
            "candidatesTokenCount",
            "outputTokens",
        ],
    );
    let ephemeral_5m = nested_integer_field(usage, "cache_creation", "ephemeral_5m_input_tokens");
    let ephemeral_1h = nested_integer_field(usage, "cache_creation", "ephemeral_1h_input_tokens");
    if ephemeral_5m > 0 {
        standardized.dimensions.insert(
            "cache_creation_ephemeral_5m_tokens".to_string(),
            Value::from(ephemeral_5m),
        );
    }
    if ephemeral_1h > 0 {
        standardized.dimensions.insert(
            "cache_creation_ephemeral_1h_tokens".to_string(),
            Value::from(ephemeral_1h),
        );
    }
    standardized.cache_creation_tokens = integer_field(
        usage,
        &["cache_creation_input_tokens", "cache_creation_tokens"],
    );
    if standardized.cache_creation_tokens == 0 {
        standardized.cache_creation_tokens = first_positive(&[
            nested_integer_field(usage, "prompt_tokens_details", "cached_creation_tokens"),
            nested_integer_field(usage, "prompt_tokens_details", "cache_write_tokens"),
            nested_integer_field(usage, "input_tokens_details", "cached_creation_tokens"),
            nested_integer_field(usage, "input_tokens_details", "cache_write_tokens"),
            ephemeral_5m.saturating_add(ephemeral_1h),
        ]);
    }
    standardized.cache_read_tokens = first_positive(&[
        integer_field(
            usage,
            &[
                "cache_read_input_tokens",
                "cached_tokens",
                "cachedContentTokenCount",
            ],
        ),
        nested_integer_field(usage, "prompt_tokens_details", "cached_tokens"),
        nested_integer_field(usage, "input_tokens_details", "cached_tokens"),
    ]);
    standardized.reasoning_tokens = first_positive(&[
        integer_field(usage, &["reasoning_tokens", "thoughtsTokenCount"]),
        nested_integer_field(usage, "completion_tokens_details", "reasoning_tokens"),
        nested_integer_field(usage, "output_tokens_details", "reasoning_tokens"),
    ]);
    let total_tokens = integer_field(usage, &["total_tokens", "totalTokenCount", "totalTokens"]);
    if total_tokens > 0 {
        standardized
            .dimensions
            .insert("total_tokens".to_string(), Value::from(total_tokens));
    }
    standardized
}

fn first_positive(values: &[i64]) -> i64 {
    values.iter().copied().find(|value| *value > 0).unwrap_or(0)
}

fn nested_integer_field(object: &serde_json::Map<String, Value>, parent: &str, field: &str) -> i64 {
    object
        .get(parent)
        .and_then(Value::as_object)
        .and_then(|nested| nested.get(field))
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_u64().and_then(|v| i64::try_from(v).ok()))
        })
        .unwrap_or(0)
}

fn integer_field(object: &serde_json::Map<String, Value>, fields: &[&str]) -> i64 {
    fields
        .iter()
        .find_map(|field| {
            object.get(*field).and_then(|value| {
                value
                    .as_i64()
                    .or_else(|| value.as_u64().and_then(|v| i64::try_from(v).ok()))
            })
        })
        .unwrap_or(0)
}

fn extract_finish_reason(payload: &Value) -> Option<String> {
    string_field(payload, &["finish_reason", "stop_reason"])
        .or_else(|| string_field(payload.get("delta")?, &["stop_reason"]))
        .or_else(|| {
            payload
                .pointer("/choices/0/finish_reason")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .or_else(|| {
            payload
                .pointer("/candidates/0/finishReason")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .or_else(|| {
            payload
                .pointer("/response/status")
                .and_then(Value::as_str)
                .filter(|status| matches!(*status, "completed" | "failed" | "incomplete"))
                .map(ToOwned::to_owned)
        })
}

fn extract_error_message(payload: &Value) -> Option<String> {
    payload
        .pointer("/error/message")
        .or_else(|| payload.pointer("/response/error/message"))
        .or_else(|| payload.get("message"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{StreamingStandardTerminalObserver, OBSERVATION_RECORD_LIMIT};

    #[test]
    fn skipped_oversized_record_sets_observation_error_and_resumes_for_terminal_events() {
        let context = json!({"provider_api_format": "openai:chat"});
        let wire = format!(
            "data: {}\n\ndata: {{\"id\":\"after-oversize\",\"object\":\"chat.completion.chunk\",\"model\":\"example\",\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n",
            "x".repeat(OBSERVATION_RECORD_LIMIT)
        );
        let mut observer = StreamingStandardTerminalObserver::default();
        observer.push_bytes(&context, wire.as_bytes());
        let summary = observer.finish(&context).unwrap();
        assert!(summary
            .observation_error
            .as_deref()
            .unwrap()
            .contains("exceeded"));
        assert!(summary.parser_error.is_none());
        assert!(summary.observed_finish);
        assert_eq!(summary.finish_reason.as_deref(), Some("stop"));
        assert_eq!(summary.response_id.as_deref(), Some("after-oversize"));
    }

    #[test]
    fn skipped_record_still_captures_multiline_provider_failure_and_confirmed_end() {
        let context = json!({"provider_api_format": "openai:responses"});
        let truncated = format!("data: {}\n\n", "x".repeat(OBSERVATION_RECORD_LIMIT));
        let mut confirmed = StreamingStandardTerminalObserver::default();
        confirmed.push_bytes(&context, truncated.as_bytes());
        let confirmed_summary = confirmed.finish_with_confirmed_end(&context, true).unwrap();
        assert!(confirmed_summary.observed_finish);
        assert!(confirmed_summary.parser_error.is_none());
        assert!(confirmed_summary.observation_error.is_some());

        let mut failed = StreamingStandardTerminalObserver::default();
        failed.push_bytes(&context, truncated.as_bytes());
        failed.push_bytes(
            &context,
            b"event: response.failed\r\ndata: {\"response\":\r\ndata: {\"status\":\"failed\",\"error\":{\"message\":\"generation failed\"}}}",
        );
        let failed_summary = failed.finish_with_confirmed_end(&context, true).unwrap();
        assert!(failed_summary.observed_finish);
        assert_eq!(
            failed_summary.parser_error.as_deref(),
            Some("generation failed")
        );
    }

    #[test]
    fn claude_stream_merges_message_start_and_message_delta_usage() {
        let context = json!({"provider_api_format": "claude:messages"});
        let wire = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{\"input_tokens\":1000,\"output_tokens\":1,\"cache_creation_input_tokens\":250,\"cache_read_input_tokens\":120,\"cache_creation\":{\"ephemeral_5m_input_tokens\":200,\"ephemeral_1h_input_tokens\":50}}}}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":400}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let mut observer = StreamingStandardTerminalObserver::default();
        observer.push_bytes(&context, wire.as_bytes());
        let summary = observer.finish(&context).unwrap();
        let usage = summary.standardized_usage.expect("usage should exist");
        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.output_tokens, 400);
        assert_eq!(usage.cache_creation_tokens, 250);
        assert_eq!(usage.cache_read_tokens, 120);
        assert_eq!(
            usage.dimensions.get("cache_creation_ephemeral_5m_tokens"),
            Some(&json!(200))
        );
        assert_eq!(
            usage.dimensions.get("cache_creation_ephemeral_1h_tokens"),
            Some(&json!(50))
        );
    }

    #[test]
    fn gemini_stream_updates_cumulative_usage_across_chunks_with_thoughts_and_cache() {
        let context = json!({"provider_api_format": "gemini:generate_content"});
        let wire = concat!(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hi\"}]}}],\"usageMetadata\":{\"promptTokenCount\":100,\"candidatesTokenCount\":5,\"totalTokenCount\":105}}\n\n",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\" there\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":100,\"candidatesTokenCount\":500,\"cachedContentTokenCount\":40,\"thoughtsTokenCount\":80,\"totalTokenCount\":680}}\n\n"
        );
        let mut observer = StreamingStandardTerminalObserver::default();
        observer.push_bytes(&context, wire.as_bytes());
        let summary = observer.finish(&context).unwrap();
        let usage = summary.standardized_usage.expect("usage should exist");
        assert_eq!(usage.input_tokens, 100);
        assert_eq!(usage.output_tokens, 500);
        assert_eq!(usage.cache_read_tokens, 40);
        assert_eq!(usage.reasoning_tokens, 80);
        assert_eq!(usage.dimensions.get("total_tokens"), Some(&json!(680)));
    }

    #[test]
    fn openai_responses_stream_extracts_nested_cache_and_reasoning_details() {
        let context = json!({"provider_api_format": "openai:responses"});
        let wire = "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"completed\",\"usage\":{\"input_tokens\":300,\"input_tokens_details\":{\"cached_tokens\":120,\"cached_creation_tokens\":30},\"output_tokens\":90,\"output_tokens_details\":{\"reasoning_tokens\":25},\"total_tokens\":390}}}\n\n";
        let mut observer = StreamingStandardTerminalObserver::default();
        observer.push_bytes(&context, wire.as_bytes());
        let summary = observer.finish(&context).unwrap();
        let usage = summary.standardized_usage.expect("usage should exist");
        assert_eq!(usage.input_tokens, 300);
        assert_eq!(usage.output_tokens, 90);
        assert_eq!(usage.cache_read_tokens, 120);
        assert_eq!(usage.cache_creation_tokens, 30);
        assert_eq!(usage.reasoning_tokens, 25);
        assert_eq!(usage.dimensions.get("total_tokens"), Some(&json!(390)));
    }
}
