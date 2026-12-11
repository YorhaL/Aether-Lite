use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use crate::formats::ApiOperation;
use regex::Regex;
use serde_json::Value;
use url::{form_urlencoded, Url};

use crate::transport::snapshot::GatewayProviderTransportSnapshot;
use crate::transport::url::{
    build_claude_count_tokens_url, build_claude_messages_url, build_gemini_content_url,
    build_openai_chat_url, build_openai_responses_url, build_openai_search_url,
    build_passthrough_path_url, encode_url_path_segment, normalize_gemini_content_action_path,
    strip_gateway_credential_query_parameters, GATEWAY_CREDENTIAL_QUERY_KEYS,
};

#[derive(Clone, Copy)]
pub struct TransportRequestUrlParams<'a> {
    pub provider_api_format: &'a str,
    pub mapped_model: Option<&'a str>,
    pub upstream_is_stream: bool,
    pub request_query: Option<&'a str>,
    pub api_operation: Option<ApiOperation>,
}

impl fmt::Debug for TransportRequestUrlParams<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TransportRequestUrlParams")
            .field("provider_api_format", &self.provider_api_format)
            .field("mapped_model", &self.mapped_model)
            .field("upstream_is_stream", &self.upstream_is_stream)
            .field("has_request_query", &self.request_query.is_some())
            .field("request_query_len", &self.request_query.map(str::len))
            .field("api_operation", &self.api_operation)
            .finish()
    }
}

pub fn build_transport_request_url(
    transport: &GatewayProviderTransportSnapshot,
    params: TransportRequestUrlParams<'_>,
) -> Option<String> {
    build_transport_request_url_inner(transport, params, false)
}

pub fn build_transport_request_url_for_request_body(
    transport: &GatewayProviderTransportSnapshot,
    params: TransportRequestUrlParams<'_>,
    provider_request_body: Option<&Value>,
) -> Option<String> {
    let gemini_embedding_batch =
        gemini_embedding_request_body_uses_batch(params.provider_api_format, provider_request_body);
    build_transport_request_url_inner(transport, params, gemini_embedding_batch)
}

fn gemini_embedding_request_body_uses_batch(
    provider_api_format: &str,
    provider_request_body: Option<&Value>,
) -> bool {
    crate::formats::normalize_api_format_alias(provider_api_format) == "gemini:embedding"
        && provider_request_body
            .and_then(|body| body.get("requests"))
            .and_then(Value::as_array)
            .is_some_and(|requests| !requests.is_empty())
}

fn build_transport_request_url_inner(
    transport: &GatewayProviderTransportSnapshot,
    params: TransportRequestUrlParams<'_>,
    gemini_embedding_batch: bool,
) -> Option<String> {
    let provider_api_format =
        crate::formats::normalize_api_format_alias(params.provider_api_format);
    if !transport_supports_api_operation(&provider_api_format, params.api_operation) {
        return None;
    }

    let sanitized_query = if matches!(
        provider_api_format.as_str(),
        "claude:messages" | "openai:realtime"
    ) {
        strip_gateway_credential_query_parameters(params.request_query)
    } else {
        params.request_query.map(ToOwned::to_owned)
    };
    let params = TransportRequestUrlParams {
        request_query: sanitized_query.as_deref(),
        ..params
    };

    if let Some(path) = transport
        .endpoint
        .custom_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        return build_custom_path_url(
            transport,
            params,
            &provider_api_format,
            path,
            gemini_embedding_batch,
        );
    }

    let request_base_url = &transport.endpoint.base_url;
    let url = match provider_api_format.as_str() {
        "openai:chat" => Some(build_openai_chat_url(
            request_base_url,
            params.request_query,
        )),
        "openai:responses" => Some(build_openai_responses_url(
            request_base_url,
            params.request_query,
            false,
        )),
        "openai:responses:compact" => Some(build_openai_responses_url(
            request_base_url,
            params.request_query,
            true,
        )),
        "openai:search" => Some(build_openai_search_url(
            request_base_url,
            params.request_query,
        )),
        "openai:realtime" => build_passthrough_path_url(
            request_base_url,
            "/v1/realtime",
            params.request_query,
            GATEWAY_CREDENTIAL_QUERY_KEYS,
        )
        .and_then(|url| replace_realtime_model_query(url, params.mapped_model?)),
        "openai:embedding" => build_provider_api_root_url(
            &transport.endpoint.base_url,
            "/embeddings",
            params.request_query,
        ),
        "openai:rerank" => build_provider_api_root_url(
            &transport.endpoint.base_url,
            "/rerank",
            params.request_query,
        ),
        "claude:messages" => Some(
            if params.api_operation == Some(ApiOperation::ClaudeCountTokens) {
                build_claude_count_tokens_url(&transport.endpoint.base_url, params.request_query)
            } else {
                build_claude_messages_url(&transport.endpoint.base_url, params.request_query)
            },
        ),
        "gemini:generate_content" => build_gemini_content_url(
            request_base_url,
            params.mapped_model?,
            params.upstream_is_stream,
            params.request_query,
        ),
        "gemini:embedding" => build_gemini_embedding_url(
            request_base_url,
            params.mapped_model?,
            params.request_query,
            gemini_embedding_batch,
        ),
        "gemini:interactions" => build_passthrough_path_url(
            &transport.endpoint.base_url,
            "/v1/interactions",
            params.request_query,
            &["key"],
        ),
        _ => None,
    }?;

    Some(add_gemini_stream_query(
        url,
        &provider_api_format,
        params.upstream_is_stream,
    ))
}

fn build_custom_path_url(
    transport: &GatewayProviderTransportSnapshot,
    params: TransportRequestUrlParams<'_>,
    provider_api_format: &str,
    path_template: &str,
    gemini_embedding_batch: bool,
) -> Option<String> {
    let handles_operation = path_template.contains("{operation}");
    let expanded = expand_custom_path_template(
        path_template,
        build_path_params(params, provider_api_format, gemini_embedding_batch),
    )?;
    let path = if provider_api_format == "gemini:generate_content" {
        normalize_gemini_content_action_path(&expanded, params.upstream_is_stream)
    } else if provider_api_format == "gemini:embedding" {
        normalize_gemini_embedding_action_path(&expanded, gemini_embedding_batch)
    } else {
        expanded
    };
    let blocked_query_keys = if provider_api_format.starts_with("gemini:")
        || matches!(provider_api_format, "claude:messages" | "openai:realtime")
    {
        GATEWAY_CREDENTIAL_QUERY_KEYS
    } else {
        &[]
    };
    let mut url = build_passthrough_path_url(
        &transport.endpoint.base_url,
        &path,
        params.request_query,
        blocked_query_keys,
    )?;
    if params.api_operation == Some(ApiOperation::ClaudeCountTokens) && !handles_operation {
        url = build_claude_count_tokens_url(&url, None);
    }
    if provider_api_format == "openai:realtime" {
        url = replace_realtime_model_query(url, params.mapped_model?)?;
    }
    Some(add_gemini_stream_query(
        url,
        provider_api_format,
        params.upstream_is_stream,
    ))
}

fn replace_realtime_model_query(raw_url: String, mapped_model: &str) -> Option<String> {
    let mapped_model = mapped_model.trim();
    if mapped_model.is_empty() {
        return None;
    }
    let mut url = Url::parse(raw_url.as_str()).ok()?;
    let retained = url
        .query_pairs()
        .filter(|(name, _)| !name.eq_ignore_ascii_case("model"))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    url.set_query(None);
    {
        let mut query = url.query_pairs_mut();
        for (name, value) in retained {
            query.append_pair(name.as_str(), value.as_str());
        }
        query.append_pair("model", mapped_model);
    }
    Some(url.to_string())
}

fn build_path_params<'a>(
    params: TransportRequestUrlParams<'a>,
    provider_api_format: &str,
    gemini_embedding_batch: bool,
) -> BTreeMap<&'static str, &'a str> {
    let mut path_params = BTreeMap::new();
    if let Some(model) = params
        .mapped_model
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        path_params.insert("model", model);
    }
    if let Some(operation) = params.api_operation {
        path_params.insert("operation", operation.as_str());
    }
    if provider_api_format == "gemini:generate_content" || provider_api_format == "gemini:embedding"
    {
        let action = if provider_api_format == "gemini:embedding" {
            if gemini_embedding_batch {
                "batchEmbedContents"
            } else {
                "embedContent"
            }
        } else if params.upstream_is_stream {
            "streamGenerateContent"
        } else {
            "generateContent"
        };
        path_params.insert("action", action);
    }
    path_params
}

fn transport_supports_api_operation(
    provider_api_format: &str,
    operation: Option<ApiOperation>,
) -> bool {
    operation != Some(ApiOperation::ClaudeCountTokens) || provider_api_format == "claude:messages"
}

fn build_provider_api_root_url(
    upstream_base_url: &str,
    path: &str,
    query: Option<&str>,
) -> Option<String> {
    build_passthrough_path_url(upstream_base_url, path, query, &[])
}

fn build_gemini_embedding_url(
    upstream_base_url: &str,
    model: &str,
    query: Option<&str>,
    batch: bool,
) -> Option<String> {
    let trimmed_base_url = upstream_base_url
        .trim()
        .split_once('?')
        .map(|(base, _)| base)
        .unwrap_or_else(|| upstream_base_url.trim())
        .trim_end_matches('/');
    let model = model.trim();
    if trimmed_base_url.is_empty() || model.is_empty() {
        return None;
    }
    let action = if batch {
        "batchEmbedContents"
    } else {
        "embedContent"
    };
    let model = encode_url_path_segment(model);
    let path = if trimmed_base_url.ends_with("/v1beta") {
        format!("/models/{model}:{action}")
    } else if trimmed_base_url.contains("/v1beta/models/") {
        format!(":{action}")
    } else {
        format!("/v1beta/models/{model}:{action}")
    };
    build_passthrough_path_url(upstream_base_url, &path, query, &["key"])
}

fn normalize_gemini_embedding_action_path(path: &str, batch: bool) -> String {
    if batch {
        path.replace(":embedContent", ":batchEmbedContents")
    } else {
        path.replace(":batchEmbedContents", ":embedContent")
    }
}

fn expand_custom_path_template(path: &str, params: BTreeMap<&'static str, &str>) -> Option<String> {
    if params.is_empty() {
        return Some(path.to_string());
    }

    let regex = custom_path_template_regex();
    let query_start = path.find('?');
    let mut missing_key = false;
    let replaced = regex.replace_all(path, |captures: &regex::Captures<'_>| {
        let key = captures
            .get(1)
            .map(|value| value.as_str())
            .unwrap_or_default();
        match params.get(key).copied() {
            Some(value) => {
                let capture_start = captures.get(0).map_or(0, |value| value.start());
                if query_start.is_some_and(|query_start| capture_start > query_start) {
                    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
                } else {
                    encode_url_path_segment(value)
                }
            }
            None => {
                missing_key = true;
                captures
                    .get(0)
                    .map(|value| value.as_str().to_string())
                    .unwrap_or_default()
            }
        }
    });

    if missing_key {
        Some(path.to_string())
    } else {
        let replaced = replaced.into_owned();
        if dynamic_template_value_created_dot_path_segment(path, &replaced, regex) {
            None
        } else {
            Some(replaced)
        }
    }
}

fn add_gemini_stream_query(
    upstream_url: String,
    provider_api_format: &str,
    upstream_is_stream: bool,
) -> String {
    if provider_api_format != "gemini:generate_content" || !upstream_is_stream {
        return upstream_url;
    }
    let has_alt = upstream_url
        .split_once('?')
        .map(|(_, query)| {
            form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key.eq_ignore_ascii_case("alt"))
        })
        .unwrap_or(false);
    if has_alt {
        upstream_url
    } else if upstream_url.contains('?') {
        format!("{upstream_url}&alt=sse")
    } else {
        format!("{upstream_url}?alt=sse")
    }
}

fn custom_path_template_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}")
            .expect("custom path template regex must compile")
    })
}

fn dynamic_template_value_created_dot_path_segment(
    template: &str,
    expanded: &str,
    regex: &Regex,
) -> bool {
    let template_path = template.split_once('?').map_or(template, |(path, _)| path);
    let expanded_path = expanded.split_once('?').map_or(expanded, |(path, _)| path);
    template_path.split('/').zip(expanded_path.split('/')).any(
        |(template_segment, expanded_segment)| {
            matches!(expanded_segment, "." | "..") && regex.is_match(template_segment)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::snapshot::{
        GatewayProviderTransportEndpoint, GatewayProviderTransportKey,
        GatewayProviderTransportProvider,
    };
    fn sample_transport(
        _provider_type: &str,
        api_format: &str,
        base_url: &str,
        custom_path: Option<&str>,
    ) -> GatewayProviderTransportSnapshot {
        GatewayProviderTransportSnapshot {
            provider: GatewayProviderTransportProvider {
                id: "provider-1".to_string(),
                name: "provider".to_string(),

                is_active: true,

                concurrent_limit: None,
                max_retries: None,

                request_timeout_secs: None,
                stream_first_byte_timeout_secs: None,
                config: None,
            },
            endpoint: GatewayProviderTransportEndpoint {
                id: "endpoint-1".to_string(),
                provider_id: "provider-1".to_string(),
                api_format: api_format.to_string(),

                is_active: true,
                base_url: base_url.to_string(),
                header_rules: None,
                body_rules: None,
                max_retries: None,
                custom_path: custom_path.map(ToOwned::to_owned),
                config: None,
            },
            key: GatewayProviderTransportKey {
                id: "key-1".to_string(),
                provider_id: "provider-1".to_string(),
                name: "key".to_string(),
                auth_type: "api_key".to_string(),
                is_active: true,
                api_formats: None,

                allowed_models: None,
                capabilities: None,
                rate_multipliers: None,
                global_priority_by_format: None,
                expires_at_unix_secs: None,

                fingerprint: None,

                decrypted_api_key: "vertex-secret".to_string(),
            },
        }
    }

    #[test]
    fn realtime_query_replaces_client_model_and_keeps_safe_hints() {
        let url = replace_realtime_model_query(
            "https://api.example.test/v1/realtime?trace=1&model=client-alias".to_string(),
            "provider-model",
        )
        .expect("Realtime URL should build");
        assert_eq!(
            url,
            "https://api.example.test/v1/realtime?trace=1&model=provider-model"
        );
    }

    #[test]
    fn custom_path_template_encodes_dynamic_model_as_one_path_segment() {
        let transport = sample_transport(
            "custom",
            "gemini:generate_content",
            "https://generativelanguage.googleapis.com",
            Some("/v1beta/models/{model}:{action}"),
        );

        let url = build_transport_request_url(
            &transport,
            TransportRequestUrlParams {
                provider_api_format: "gemini:generate_content",
                mapped_model: Some("model/../../admin?key=attacker#fragment"),
                upstream_is_stream: false,
                request_query: None,

                api_operation: None,
            },
        )
        .expect("custom path should remain on the configured origin");

        assert_eq!(
            url,
            "https://generativelanguage.googleapis.com/v1beta/models/model%2F..%2F..%2Fadmin%3Fkey=attacker%23fragment:generateContent"
        );
    }

    #[test]
    fn custom_path_template_rejects_dot_only_dynamic_path_segments() {
        let transport = sample_transport(
            "custom",
            "claude:messages",
            "https://api.example.com",
            Some("/v1/messages/{model}/invoke"),
        );

        assert_eq!(
            build_transport_request_url(
                &transport,
                TransportRequestUrlParams {
                    provider_api_format: "claude:messages",
                    mapped_model: Some(".."),
                    upstream_is_stream: false,
                    request_query: None,

                    api_operation: None,
                },
            ),
            None
        );
    }

    #[test]
    fn custom_path_template_query_values_cannot_inject_parameters() {
        let transport = sample_transport(
            "custom",
            "claude:messages",
            "https://api.example.com",
            Some("/v1/messages?model={model}"),
        );

        let url = build_transport_request_url(
            &transport,
            TransportRequestUrlParams {
                provider_api_format: "claude:messages",
                mapped_model: Some("claude&admin=true#fragment"),
                upstream_is_stream: false,
                request_query: None,

                api_operation: None,
            },
        )
        .expect("query template should build");

        assert_eq!(
            url,
            "https://api.example.com/v1/messages?model=claude%26admin%3Dtrue%23fragment"
        );
    }
}
