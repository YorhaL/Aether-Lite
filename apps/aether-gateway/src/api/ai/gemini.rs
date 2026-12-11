pub(crate) fn normalized_signature(api_format: &str) -> Option<&'static str> {
    match crate::ai_serving::normalize_api_format_alias(api_format).as_str() {
        "gemini:generate_content" => Some("gemini:generate_content"),
        "gemini:interactions" => Some("gemini:interactions"),
        "gemini:embedding" => Some("gemini:embedding"),
        _ => None,
    }
}
