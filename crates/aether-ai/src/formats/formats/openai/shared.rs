use serde_json::{Map, Value};

use crate::formats::formats::shared::model_directives::ReasoningEffort;

macro_rules! define_openai_reasoning_effort {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            None,
            Minimal,
            Low,
            Medium,
            High,
            XHigh,
            Max,
        }

        impl $name {
            pub fn parse(value: &str) -> Option<Self> {
                match value.trim().to_ascii_lowercase().as_str() {
                    "none" => Some(Self::None),
                    "minimal" => Some(Self::Minimal),
                    "low" => Some(Self::Low),
                    "medium" => Some(Self::Medium),
                    "high" => Some(Self::High),
                    "xhigh" => Some(Self::XHigh),
                    "max" => Some(Self::Max),
                    _ => None,
                }
            }

            pub fn as_str(self) -> &'static str {
                match self {
                    Self::None => "none",
                    Self::Minimal => "minimal",
                    Self::Low => "low",
                    Self::Medium => "medium",
                    Self::High => "high",
                    Self::XHigh => "xhigh",
                    Self::Max => "max",
                }
            }
        }
    };
}

define_openai_reasoning_effort!(OpenAiChatReasoningEffort);
define_openai_reasoning_effort!(OpenAiResponsesReasoningEffort);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAiPromptCacheRetention {
    InMemory,
    TwentyFourHours,
}

impl OpenAiPromptCacheRetention {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "in_memory" => Some(Self::InMemory),
            "24h" => Some(Self::TwentyFourHours),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InMemory => "in_memory",
            Self::TwentyFourHours => "24h",
        }
    }
}

#[deprecated(note = "use OpenAiChatReasoningEffort or OpenAiResponsesReasoningEffort")]
pub type OpenAiReasoningEffort = OpenAiChatReasoningEffort;

pub fn value_as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
}

pub fn copy_request_number_field_as(
    request: &Map<String, Value>,
    target: &mut Map<String, Value>,
    source_key: &str,
    target_key: &str,
) {
    if let Some(value) = request.get(source_key).cloned() {
        if value.is_number() {
            target.insert(target_key.to_string(), value);
        }
    }
}

pub fn map_openai_reasoning_effort_to_thinking_budget(value: &str) -> Option<u64> {
    ReasoningEffort::parse(value).map(ReasoningEffort::thinking_budget_tokens)
}

pub use aether_common::api_metadata::map_thinking_budget_to_openai_reasoning_effort;

#[cfg(test)]
mod tests {
    use super::{
        OpenAiChatReasoningEffort, OpenAiPromptCacheRetention, OpenAiResponsesReasoningEffort,
    };

    #[test]
    fn openai_reasoning_effort_contract_includes_gpt_5_6_max() {
        assert_eq!(
            OpenAiChatReasoningEffort::parse("max").map(OpenAiChatReasoningEffort::as_str),
            Some("max")
        );
        assert_eq!(
            OpenAiResponsesReasoningEffort::parse("max")
                .map(OpenAiResponsesReasoningEffort::as_str),
            Some("max")
        );
    }

    #[test]
    fn prompt_cache_retention_uses_the_openai_wire_enum() {
        assert_eq!(
            OpenAiPromptCacheRetention::parse("in_memory").map(OpenAiPromptCacheRetention::as_str),
            Some("in_memory")
        );
        assert_eq!(
            OpenAiPromptCacheRetention::parse("24h").map(OpenAiPromptCacheRetention::as_str),
            Some("24h")
        );
        assert_eq!(OpenAiPromptCacheRetention::parse("in-memory"), None);
    }
}
