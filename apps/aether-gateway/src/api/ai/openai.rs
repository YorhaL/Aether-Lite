pub(crate) fn normalized_signature(api_format: &str) -> Option<&'static str> {
    match crate::ai_serving::normalize_api_format_alias(api_format).as_str() {
        "openai:chat" => Some("openai:chat"),
        "openai:embedding" => Some("openai:embedding"),
        "openai:rerank" => Some("openai:rerank"),
        "openai:responses" => Some("openai:responses"),
        "openai:responses:compact" => Some("openai:responses:compact"),
        "openai:realtime" => Some("openai:realtime"),
        "openai:search" => Some("openai:search"),
        "openai:image" => Some("openai:image"),
        _ => None,
    }
}
