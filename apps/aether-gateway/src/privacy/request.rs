//! Request-side masking for chat, Claude messages and OpenAI responses formats.

use super::*;

#[cfg(test)]
pub(super) fn poll_immediate_for_tests<F: std::future::Future>(future: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut future = std::pin::pin!(future);
    match future.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => {
            panic!("in-memory redaction future should complete immediately")
        }
    }
}

#[cfg(test)]
pub(crate) fn mask_chat_request_json_with_options(
    body: &[u8],
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
) -> MaskedChatRequest {
    try_mask_chat_request_json_with_options(body, config, options)
        .expect("chat redaction masking should be infallible")
}

#[cfg(test)]
pub(crate) fn mask_chat_request_json(
    body: &[u8],
    config: RedactionSessionConfig,
) -> MaskedChatRequest {
    mask_chat_request_json_with_options(body, config, MaskChatRequestOptions::runtime())
}

#[cfg(test)]
pub(crate) fn try_mask_chat_request_json_with_options(
    body: &[u8],
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
) -> Result<MaskedChatRequest, RedactionMaskError> {
    try_mask_chat_pii_request_json_with_options(
        body,
        ChatPiiRedactionRequestFormat::OpenAiChat,
        config,
        options,
    )
}

#[cfg(test)]
pub(crate) async fn try_mask_chat_request_json_with_cache_options(
    body: &[u8],
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<MaskedChatRequest, RedactionMaskError> {
    try_mask_chat_pii_request_json_with_cache_options(
        body,
        ChatPiiRedactionRequestFormat::OpenAiChat,
        config,
        options,
        cache,
    )
    .await
}

#[cfg(test)]
pub(super) async fn try_mask_chat_pii_request_json_with_cache_options(
    body: &[u8],
    format: ChatPiiRedactionRequestFormat,
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<MaskedChatRequest, RedactionMaskError> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        let mut session = RedactionSession::new(config);
        session.apply_mask_options(options);
        return Ok(MaskedChatRequest {
            body: body.to_vec(),
            session,
            redacted: false,
        });
    };
    let masked =
        try_mask_chat_pii_request_value_with_cache_options(&value, format, config, options, cache)
            .await?;
    let body = match masked.body_json {
        Some(value) if masked.redacted => {
            serde_json::to_vec(&value).unwrap_or_else(|_| body.to_vec())
        }
        _ => body.to_vec(),
    };
    Ok(MaskedChatRequest {
        body,
        session: masked.session,
        redacted: masked.redacted,
    })
}

#[cfg(test)]
pub(crate) fn try_mask_chat_pii_request_json_with_options(
    body: &[u8],
    format: ChatPiiRedactionRequestFormat,
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
) -> Result<MaskedChatRequest, RedactionMaskError> {
    poll_immediate_for_tests(try_mask_chat_pii_request_json_with_cache_options(
        body, format, config, options, None,
    ))
}

pub(crate) async fn try_mask_chat_pii_request_value_with_cache_options(
    body_json: &Value,
    format: ChatPiiRedactionRequestFormat,
    config: RedactionSessionConfig,
    options: MaskChatRequestOptions,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<MaskedChatRequestValue, RedactionMaskError> {
    let mut session = RedactionSession::new(config);
    session.apply_mask_options(options);
    let mut value = body_json.clone();

    session.set_collision_corpus(request_collision_corpus(format, &value));
    reject_sensitive_opaque_reasoning_state(format, &value, &session)?;
    let mut scan_state = RedactionScanState;
    let redacted = mask_request_value_async(
        format,
        &mut value,
        &mut session,
        &mut scan_state,
        options,
        cache,
    )
    .await?;

    Ok(MaskedChatRequestValue {
        body_json: redacted.then_some(value),
        session,
        redacted,
    })
}

pub(super) fn request_collision_corpus(
    format: ChatPiiRedactionRequestFormat,
    value: &Value,
) -> Vec<String> {
    match format {
        ChatPiiRedactionRequestFormat::OpenAiChat => value
            .get("messages")
            .and_then(Value::as_array)
            .map(|messages| chat_message_collision_corpus(messages))
            .unwrap_or_default(),
        ChatPiiRedactionRequestFormat::OpenAiResponses => openai_responses_collision_corpus(value),
        ChatPiiRedactionRequestFormat::OpenAiSearch => openai_search_collision_corpus(value),
        ChatPiiRedactionRequestFormat::ClaudeMessages => claude_messages_collision_corpus(value),
    }
}

pub(super) fn reject_sensitive_opaque_reasoning_state(
    format: ChatPiiRedactionRequestFormat,
    value: &Value,
    session: &RedactionSession,
) -> Result<(), RedactionMaskError> {
    if !session.preserves_deepseek_opaque_reasoning_state() {
        return Ok(());
    }
    if !matches!(
        format,
        ChatPiiRedactionRequestFormat::OpenAiResponses
            | ChatPiiRedactionRequestFormat::OpenAiSearch
    ) {
        return Ok(());
    }
    let Some(items) = value.get("input").and_then(Value::as_array) else {
        return Ok(());
    };
    if items.iter().any(|item| {
        item.as_object().is_some_and(|object| {
            openai_responses_object_is_opaque_reasoning_state(object)
                && opaque_reasoning_state_has_sensitive_text(item, session)
        })
    }) {
        return Err(RedactionMaskError::SensitiveOpaqueReasoningState);
    }
    Ok(())
}

pub(super) fn opaque_reasoning_state_has_sensitive_text(
    value: &Value,
    session: &RedactionSession,
) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.iter().any(|(key, value)| {
        // The provider token is ciphertext/high-entropy state. Scanning it as
        // user text would reject essentially every valid continuation (the
        // generic API-key detector intentionally matches high-entropy data).
        // Only this exact top-level protocol field is excluded; every other
        // known or future string in the opaque item is scanned fail-closed.
        key != "encrypted_content" && json_value_has_redaction_candidate(value, session)
    })
}

pub(super) fn json_value_has_redaction_candidate(
    value: &Value,
    session: &RedactionSession,
) -> bool {
    match value {
        Value::String(text) => session.text_has_redaction_candidate(text),
        Value::Array(values) => values
            .iter()
            .any(|value| json_value_has_redaction_candidate(value, session)),
        Value::Object(values) => values
            .values()
            .any(|value| json_value_has_redaction_candidate(value, session)),
        _ => false,
    }
}

pub(super) async fn mask_request_value_async(
    format: ChatPiiRedactionRequestFormat,
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    options: MaskChatRequestOptions,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match format {
        ChatPiiRedactionRequestFormat::OpenAiChat => {
            mask_openai_chat_request_value_async(value, session, scan_state, options, cache).await
        }
        ChatPiiRedactionRequestFormat::OpenAiResponses => {
            mask_openai_responses_request_value_async(value, session, scan_state, cache).await
        }
        ChatPiiRedactionRequestFormat::OpenAiSearch => {
            mask_openai_search_request_value_async(value, session, scan_state, cache).await
        }
        ChatPiiRedactionRequestFormat::ClaudeMessages => {
            mask_claude_messages_request_value_async(value, session, scan_state, cache).await
        }
    }
}

pub(super) async fn mask_openai_chat_request_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    options: MaskChatRequestOptions,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) else {
        return Ok(false);
    };

    let mut redacted = false;
    let mut index = 0;
    while index < messages.len() {
        let message_redacted =
            mask_chat_message_value_async(&mut messages[index], session, scan_state, cache).await?;
        redacted |= message_redacted;
        index += 1;
    }
    Ok(redacted)
}

pub(super) fn chat_message_collision_corpus(messages: &[Value]) -> Vec<String> {
    let mut corpus = Vec::new();
    for message in messages {
        collect_chat_message_collision_text(message, &mut corpus);
    }
    corpus
}

pub(super) fn collect_chat_message_collision_text(message: &Value, corpus: &mut Vec<String>) {
    let Some(message) = message.as_object() else {
        return;
    };
    if let Some(content) = message.get("content") {
        collect_chat_content_collision_text(content, corpus);
    }
    if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for tool_call in tool_calls {
            collect_tool_call_argument_collision_text(tool_call, corpus);
        }
    }
}

pub(super) fn collect_chat_content_collision_text(content: &Value, corpus: &mut Vec<String>) {
    match content {
        Value::String(text) => corpus.push(text.clone()),
        Value::Array(parts) => {
            for part in parts {
                collect_chat_content_part_collision_text(part, corpus);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_chat_content_part_collision_text(part: &Value, corpus: &mut Vec<String>) {
    let Some(part) = part.as_object() else {
        return;
    };
    if part.get("type").and_then(Value::as_str) != Some("text") {
        return;
    }
    if let Some(text) = part.get("text").and_then(Value::as_str) {
        corpus.push(text.to_string());
    }
}

pub(super) fn collect_tool_call_argument_collision_text(
    tool_call: &Value,
    corpus: &mut Vec<String>,
) {
    if let Some(arguments) = tool_call
        .get("function")
        .and_then(Value::as_object)
        .and_then(|function| function.get("arguments"))
        .and_then(Value::as_str)
    {
        corpus.push(arguments.to_string());
    }
}

pub(super) fn claude_messages_collision_corpus(value: &Value) -> Vec<String> {
    let mut corpus = Vec::new();
    if let Some(system) = value.get("system") {
        collect_claude_text_content_collision_text(system, &mut corpus);
    }
    if let Some(messages) = value.get("messages").and_then(Value::as_array) {
        for message in messages {
            if let Some(content) = message.get("content") {
                collect_claude_text_content_collision_text(content, &mut corpus);
            }
        }
    }
    corpus
}

pub(super) fn collect_claude_text_content_collision_text(value: &Value, corpus: &mut Vec<String>) {
    match value {
        Value::String(text) => corpus.push(text.clone()),
        Value::Array(parts) => {
            for part in parts {
                collect_claude_content_part_collision_text(part, corpus);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_claude_content_part_collision_text(part: &Value, corpus: &mut Vec<String>) {
    let Some(part) = part.as_object() else {
        return;
    };
    match part.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                corpus.push(text.to_string());
            }
        }
        Some("tool_result") => {
            if let Some(content) = part.get("content") {
                collect_claude_text_content_collision_text(content, corpus);
            }
        }
        Some("tool_use") => {
            if let Some(input) = part.get("input").and_then(Value::as_str) {
                corpus.push(input.to_string());
            }
        }
        _ => {}
    }
}

pub(super) fn openai_responses_collision_corpus(value: &Value) -> Vec<String> {
    let mut corpus = Vec::new();
    if let Some(instructions) = value.get("instructions").and_then(Value::as_str) {
        corpus.push(instructions.to_string());
    }
    if let Some(input) = value.get("input") {
        collect_openai_responses_input_collision_text(input, &mut corpus);
    }
    corpus
}

pub(super) const OPENAI_SEARCH_COMMAND_TEXT_FIELDS: [(&str, &str); 4] = [
    ("search_query", "q"),
    ("image_query", "q"),
    ("find", "pattern"),
    ("weather", "location"),
];

pub(super) fn openai_search_collision_corpus(value: &Value) -> Vec<String> {
    let mut corpus = openai_responses_collision_corpus(value);
    let Some(commands) = value.get("commands").and_then(Value::as_object) else {
        return corpus;
    };
    for (command, field) in OPENAI_SEARCH_COMMAND_TEXT_FIELDS {
        let Some(entries) = commands.get(command).and_then(Value::as_array) else {
            continue;
        };
        for entry in entries {
            if let Some(text) = entry.get(field).and_then(Value::as_str) {
                corpus.push(text.to_string());
            }
        }
    }
    corpus
}

pub(super) fn collect_openai_responses_input_collision_text(
    value: &Value,
    corpus: &mut Vec<String>,
) {
    match value {
        Value::String(text) => corpus.push(text.clone()),
        Value::Array(items) => {
            for item in items {
                collect_openai_responses_input_item_collision_text(item, corpus);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_openai_responses_input_item_collision_text(
    item: &Value,
    corpus: &mut Vec<String>,
) {
    let Some(item) = item.as_object() else {
        return;
    };
    if let Some(content) = item.get("content") {
        collect_openai_responses_content_collision_text(content, corpus);
    }
    if response_textish_type(item.get("type").and_then(Value::as_str)) {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            corpus.push(text.to_string());
        }
    }
    if item.get("type").and_then(Value::as_str) == Some("function_call") {
        if let Some(arguments) = item.get("arguments").and_then(Value::as_str) {
            corpus.push(arguments.to_string());
        }
    }
}

pub(super) fn collect_openai_responses_content_collision_text(
    content: &Value,
    corpus: &mut Vec<String>,
) {
    match content {
        Value::String(text) => corpus.push(text.clone()),
        Value::Array(parts) => {
            for part in parts {
                collect_openai_responses_content_part_collision_text(part, corpus);
            }
        }
        _ => {}
    }
}

pub(super) fn collect_openai_responses_content_part_collision_text(
    part: &Value,
    corpus: &mut Vec<String>,
) {
    let Some(part) = part.as_object() else {
        return;
    };
    if !response_textish_type(part.get("type").and_then(Value::as_str)) {
        return;
    }
    if let Some(text) = part.get("text").and_then(Value::as_str) {
        corpus.push(text.to_string());
    }
}

pub(super) fn response_textish_type(raw_type: Option<&str>) -> bool {
    matches!(
        raw_type,
        Some("text" | "input_text" | "output_text" | "summary_text" | "reasoning_text")
    )
}

pub(super) async fn mask_chat_message_value_async(
    message: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(message) = message.as_object_mut() else {
        return Ok(false);
    };

    let mut redacted = false;
    if let Some(content) = message.get_mut("content") {
        redacted |= mask_chat_content_value_async(content, session, scan_state, cache).await?;
    }
    if let Some(tool_calls) = message.get_mut("tool_calls").and_then(Value::as_array_mut) {
        for tool_call in tool_calls {
            redacted |=
                mask_tool_call_arguments_async(tool_call, session, scan_state, cache).await?;
        }
    }
    Ok(redacted)
}

pub(super) async fn mask_chat_content_value_async(
    content: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match content {
        Value::String(text) => mask_json_string_async(text, session, scan_state, cache).await,
        Value::Array(parts) => {
            let mut redacted = false;
            for part in parts {
                redacted |= mask_chat_content_part_async(part, session, scan_state, cache).await?;
            }
            Ok(redacted)
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_chat_content_part_async(
    part: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(part) = part.as_object_mut() else {
        return Ok(false);
    };
    if part.get("type").and_then(Value::as_str) != Some("text") {
        return Ok(false);
    }
    let Some(Value::String(text)) = part.get_mut("text") else {
        return Ok(false);
    };
    mask_json_string_async(text, session, scan_state, cache).await
}

pub(super) async fn mask_tool_call_arguments_async(
    tool_call: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(function) = tool_call.get_mut("function").and_then(Value::as_object_mut) else {
        return Ok(false);
    };
    let Some(Value::String(arguments)) = function.get_mut("arguments") else {
        return Ok(false);
    };
    mask_json_string_async(arguments, session, scan_state, cache).await
}

pub(super) async fn mask_claude_messages_request_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let mut redacted = false;
    if let Some(system) = value.get_mut("system") {
        redacted |=
            mask_claude_text_content_value_async(system, session, scan_state, cache).await?;
    }
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        for message in messages {
            if let Some(content) = message.get_mut("content") {
                redacted |=
                    mask_claude_text_content_value_async(content, session, scan_state, cache)
                        .await?;
            }
        }
    }
    Ok(redacted)
}

pub(super) async fn mask_claude_text_content_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match value {
        Value::String(text) => mask_json_string_async(text, session, scan_state, cache).await,
        Value::Array(parts) => {
            let mut redacted = false;
            for part in parts {
                redacted |=
                    mask_claude_content_part_async(part, session, scan_state, cache).await?;
            }
            Ok(redacted)
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_claude_content_part_async(
    part: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(part) = part.as_object_mut() else {
        return Ok(false);
    };
    match part.get("type").and_then(Value::as_str) {
        Some("text") => {
            let Some(Value::String(text)) = part.get_mut("text") else {
                return Ok(false);
            };
            mask_json_string_async(text, session, scan_state, cache).await
        }
        Some("tool_result") => {
            let Some(content) = part.get_mut("content") else {
                return Ok(false);
            };
            mask_claude_tool_result_content_value_async(content, session, scan_state, cache).await
        }
        Some("tool_use") => {
            let Some(Value::String(input)) = part.get_mut("input") else {
                return Ok(false);
            };
            mask_json_string_async(input, session, scan_state, cache).await
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_claude_tool_result_content_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match value {
        Value::String(text) => mask_json_string_async(text, session, scan_state, cache).await,
        Value::Array(parts) => {
            let mut redacted = false;
            for part in parts {
                let Some(part) = part.as_object_mut() else {
                    continue;
                };
                if part.get("type").and_then(Value::as_str) != Some("text") {
                    continue;
                }
                if let Some(Value::String(text)) = part.get_mut("text") {
                    redacted |= mask_json_string_async(text, session, scan_state, cache).await?;
                }
            }
            Ok(redacted)
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_openai_responses_request_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let mut redacted = false;
    if let Some(Value::String(instructions)) = value.get_mut("instructions") {
        redacted |= mask_json_string_async(instructions, session, scan_state, cache).await?;
    }
    if let Some(input) = value.get_mut("input") {
        redacted |=
            mask_openai_responses_input_value_async(input, session, scan_state, cache).await?;
    }
    Ok(redacted)
}

pub(super) async fn mask_openai_search_request_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let mut redacted = false;
    if let Some(input) = value.get_mut("input") {
        redacted |=
            mask_openai_responses_input_value_async(input, session, scan_state, cache).await?;
    }
    let Some(commands) = value.get_mut("commands").and_then(Value::as_object_mut) else {
        return Ok(redacted);
    };
    for (command, field) in OPENAI_SEARCH_COMMAND_TEXT_FIELDS {
        let Some(entries) = commands.get_mut(command).and_then(Value::as_array_mut) else {
            continue;
        };
        for entry in entries {
            if let Some(Value::String(text)) = entry.get_mut(field) {
                redacted |= mask_json_string_async(text, session, scan_state, cache).await?;
            }
        }
    }
    Ok(redacted)
}

pub(super) async fn mask_openai_responses_input_value_async(
    value: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match value {
        Value::String(text) => mask_json_string_async(text, session, scan_state, cache).await,
        Value::Array(items) => {
            let mut redacted = false;
            for item in items {
                redacted |=
                    mask_openai_responses_input_item_async(item, session, scan_state, cache)
                        .await?;
            }
            Ok(redacted)
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_openai_responses_input_item_async(
    item: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(item) = item.as_object_mut() else {
        return Ok(false);
    };
    if session.preserves_deepseek_opaque_reasoning_state()
        && openai_responses_object_is_opaque_reasoning_state(item)
    {
        return Ok(false);
    }
    let mut redacted = false;
    if let Some(content) = item.get_mut("content") {
        redacted |=
            mask_openai_responses_content_value_async(content, session, scan_state, cache).await?;
    }
    if response_textish_type(item.get("type").and_then(Value::as_str)) {
        if let Some(Value::String(text)) = item.get_mut("text") {
            redacted |= mask_json_string_async(text, session, scan_state, cache).await?;
        }
    }
    if item.get("type").and_then(Value::as_str) == Some("function_call") {
        if let Some(Value::String(arguments)) = item.get_mut("arguments") {
            redacted |= mask_json_string_async(arguments, session, scan_state, cache).await?;
        }
    }
    Ok(redacted)
}

pub(super) async fn mask_openai_responses_content_value_async(
    content: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    match content {
        Value::String(text) => mask_json_string_async(text, session, scan_state, cache).await,
        Value::Array(parts) => {
            let mut redacted = false;
            for part in parts {
                redacted |=
                    mask_openai_responses_content_part_async(part, session, scan_state, cache)
                        .await?;
            }
            Ok(redacted)
        }
        _ => Ok(false),
    }
}

pub(super) async fn mask_openai_responses_content_part_async(
    part: &mut Value,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let Some(part) = part.as_object_mut() else {
        return Ok(false);
    };
    if !response_textish_type(part.get("type").and_then(Value::as_str)) {
        return Ok(false);
    }
    let Some(Value::String(text)) = part.get_mut("text") else {
        return Ok(false);
    };
    mask_json_string_async(text, session, scan_state, cache).await
}

pub(super) async fn mask_json_string_async(
    text: &mut String,
    session: &mut RedactionSession,
    scan_state: &mut RedactionScanState,
    cache: Option<&RedisRedactionMappingCache<'_>>,
) -> Result<bool, RedactionMaskError> {
    let redacted = session
        .redact_text_with_cache(text, scan_state, cache)
        .await?;
    if redacted.matches.is_empty() {
        return Ok(false);
    }
    *text = redacted.text;
    Ok(true)
}
