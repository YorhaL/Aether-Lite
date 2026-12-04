use crate::handlers::shared::query_param_value;
use crate::provider_key_auth::provider_key_configured_api_formats;
use crate::AppState;
use aether_data_contracts::repository::candidates::{
    RequestCandidateStatus, StoredRequestCandidate,
};
use aether_data_contracts::repository::global_models::{
    PublicCatalogModelListQuery, PublicCatalogModelSearchQuery, StoredPublicCatalogModel,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn request_candidate_status_label(status: RequestCandidateStatus) -> &'static str {
    match status {
        RequestCandidateStatus::Available => "available",
        RequestCandidateStatus::Unused => "unused",
        RequestCandidateStatus::Pending => "pending",
        RequestCandidateStatus::Streaming => "streaming",
        RequestCandidateStatus::Success => "success",
        RequestCandidateStatus::Failed => "failed",
        RequestCandidateStatus::Cancelled => "cancelled",
        RequestCandidateStatus::Skipped => "skipped",
    }
}

pub(crate) fn request_candidate_event_unix_ms(candidate: &StoredRequestCandidate) -> u64 {
    candidate
        .finished_at_unix_ms
        .or(candidate.started_at_unix_ms)
        .unwrap_or(candidate.created_at_unix_ms)
}

pub(crate) fn normalize_admin_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err("base_url 不能为空".to_string());
    }
    let mut parsed = url::Url::parse(trimmed).map_err(|_| "base_url 不是有效 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("URL 必须以 http:// 或 https:// 开头".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("base_url 必须包含有效主机".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("base_url 不允许包含用户名或密码".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("base_url 不允许包含查询参数或片段".to_string());
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    let normalized = parsed.to_string();
    Ok(normalized.trim_end_matches('/').to_string())
}

pub(crate) fn sanitize_public_model_config_for_user(
    config: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    let Some(config) = config else {
        return None;
    };
    let object = config.as_object()?;
    let mut public = serde_json::Map::new();

    if let Some(description) = object
        .get("description")
        .and_then(serde_json::Value::as_str)
    {
        public.insert(
            "description".to_string(),
            serde_json::Value::String(description.to_string()),
        );
    }
    for key in [
        "streaming",
        "image_generation",
        "vision",
        "function_calling",
        "extended_thinking",
        "embedding",
        "rerank",
    ] {
        if let Some(value) = object.get(key).and_then(serde_json::Value::as_bool) {
            public.insert(key.to_string(), serde_json::Value::Bool(value));
        }
    }
    for key in ["model_type", "type"] {
        if let Some(value) = object.get(key).and_then(serde_json::Value::as_str) {
            public.insert(
                key.to_string(),
                serde_json::Value::String(value.to_string()),
            );
        }
    }
    for key in ["api_formats", "capabilities", "supported_capabilities"] {
        if let Some(values) = public_string_array(object.get(key)) {
            public.insert(key.to_string(), serde_json::Value::Array(values));
        }
    }

    (!public.is_empty()).then(|| serde_json::Value::Object(public))
}

pub(crate) fn sanitize_public_model_capabilities(
    capabilities: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    public_string_array(capabilities.as_ref()).map(serde_json::Value::Array)
}

pub(crate) fn sanitize_public_tiered_pricing(
    pricing: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    let pricing = pricing?.as_object()?.clone();
    let mut public = serde_json::Map::new();

    if let Some(tiers) = pricing.get("tiers").and_then(serde_json::Value::as_array) {
        let tiers = tiers
            .iter()
            .filter_map(public_pricing_tier)
            .collect::<Vec<_>>();
        if !tiers.is_empty() {
            public.insert("tiers".to_string(), serde_json::Value::Array(tiers));
        }
    }
    copy_public_price(&pricing, &mut public, "image_output_price_default", false);
    copy_public_price_matrix(&pricing, &mut public, "image_output_prices");
    copy_public_price_ranges(&pricing, &mut public, "image_output_price_ranges");

    if let Some(processing_tiers) = pricing
        .get("processing_tiers")
        .and_then(serde_json::Value::as_object)
    {
        let processing_tiers = processing_tiers
            .iter()
            .filter_map(|(name, pricing)| {
                let mut pricing_without_nested_tiers = pricing.as_object()?.clone();
                pricing_without_nested_tiers.remove("processing_tiers");
                let mut sanitized = sanitize_public_tiered_pricing(Some(
                    serde_json::Value::Object(pricing_without_nested_tiers),
                ))
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
                let sanitized = sanitized.as_object_mut()?;
                if let Some(multiplier) = pricing
                    .get("price_multiplier")
                    .and_then(nonnegative_finite_number)
                {
                    sanitized.insert("price_multiplier".to_string(), multiplier);
                }
                (!sanitized.is_empty())
                    .then(|| (name.clone(), serde_json::Value::Object(sanitized.clone())))
            })
            .collect::<serde_json::Map<_, _>>();
        if !processing_tiers.is_empty() {
            public.insert(
                "processing_tiers".to_string(),
                serde_json::Value::Object(processing_tiers),
            );
        }
    }

    (!public.is_empty()).then(|| serde_json::Value::Object(public))
}

fn public_string_array(value: Option<&serde_json::Value>) -> Option<Vec<serde_json::Value>> {
    let values = value?.as_array()?;
    let values = values
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(|value| serde_json::Value::String(value.to_string()))
        .collect::<Vec<_>>();
    (!values.is_empty()).then_some(values)
}

fn public_pricing_tier(value: &serde_json::Value) -> Option<serde_json::Value> {
    let value = value.as_object()?;
    let mut public = serde_json::Map::new();
    match value.get("up_to") {
        Some(serde_json::Value::Null) => {
            public.insert("up_to".to_string(), serde_json::Value::Null);
        }
        Some(value) => {
            public.insert("up_to".to_string(), nonnegative_integer_number(value)?);
        }
        None => return None,
    }
    for key in [
        "input_price_per_1m",
        "output_price_per_1m",
        "cache_creation_price_per_1m",
        "cache_read_price_per_1m",
    ] {
        copy_public_price(value, &mut public, key, false);
    }
    if let Some(cache_ttl_pricing) = value
        .get("cache_ttl_pricing")
        .and_then(serde_json::Value::as_array)
    {
        let cache_ttl_pricing = cache_ttl_pricing
            .iter()
            .filter_map(public_cache_ttl_price)
            .collect::<Vec<_>>();
        if !cache_ttl_pricing.is_empty() {
            public.insert(
                "cache_ttl_pricing".to_string(),
                serde_json::Value::Array(cache_ttl_pricing),
            );
        }
    }
    Some(serde_json::Value::Object(public))
}

fn public_cache_ttl_price(value: &serde_json::Value) -> Option<serde_json::Value> {
    let value = value.as_object()?;
    let mut public = serde_json::Map::new();
    public.insert(
        "ttl_minutes".to_string(),
        nonnegative_integer_number(value.get("ttl_minutes")?)?,
    );
    for key in ["cache_creation_price_per_1m", "cache_read_price_per_1m"] {
        copy_public_price(value, &mut public, key, false);
    }
    Some(serde_json::Value::Object(public))
}

fn copy_public_price(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    allow_null: bool,
) {
    match source.get(key) {
        Some(serde_json::Value::Null) if allow_null => {
            target.insert(key.to_string(), serde_json::Value::Null);
        }
        Some(value) => {
            if let Some(value) = nonnegative_finite_number(value) {
                target.insert(key.to_string(), value);
            }
        }
        None => {}
    }
}

fn copy_public_price_matrix(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) {
    let Some(matrix) = source.get(key).and_then(serde_json::Value::as_object) else {
        return;
    };
    let matrix = matrix
        .iter()
        .filter_map(|(size, prices)| {
            let prices = prices.as_object()?;
            let prices = prices
                .iter()
                .filter_map(|(quality, price)| {
                    nonnegative_finite_number(price).map(|price| (quality.clone(), price))
                })
                .collect::<serde_json::Map<_, _>>();
            (!prices.is_empty()).then(|| (size.clone(), serde_json::Value::Object(prices)))
        })
        .collect::<serde_json::Map<_, _>>();
    if !matrix.is_empty() {
        target.insert(key.to_string(), serde_json::Value::Object(matrix));
    }
}

fn copy_public_price_ranges(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) {
    let Some(ranges) = source.get(key).and_then(serde_json::Value::as_array) else {
        return;
    };
    let ranges = ranges
        .iter()
        .filter_map(|range| {
            let range = range.as_object()?;
            let mut public = serde_json::Map::new();
            match range.get("up_to_pixels") {
                Some(serde_json::Value::Null) => {
                    public.insert("up_to_pixels".to_string(), serde_json::Value::Null);
                }
                Some(value) => {
                    public.insert(
                        "up_to_pixels".to_string(),
                        nonnegative_integer_number(value)?,
                    );
                }
                None => return None,
            }
            if let Some(label) = range.get("label").and_then(serde_json::Value::as_str) {
                public.insert(
                    "label".to_string(),
                    serde_json::Value::String(label.to_string()),
                );
            }
            let prices = range.get("prices")?.as_object()?;
            let prices = prices
                .iter()
                .filter_map(|(quality, price)| {
                    nonnegative_finite_number(price).map(|price| (quality.clone(), price))
                })
                .collect::<serde_json::Map<_, _>>();
            if prices.is_empty() {
                return None;
            }
            public.insert("prices".to_string(), serde_json::Value::Object(prices));
            Some(serde_json::Value::Object(public))
        })
        .collect::<Vec<_>>();
    if !ranges.is_empty() {
        target.insert(key.to_string(), serde_json::Value::Array(ranges));
    }
}

fn nonnegative_integer_number(value: &serde_json::Value) -> Option<serde_json::Value> {
    value
        .as_u64()
        .map(serde_json::Number::from)
        .map(serde_json::Value::Number)
}

fn nonnegative_finite_number(value: &serde_json::Value) -> Option<serde_json::Value> {
    value
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .and_then(serde_json::Number::from_f64)
        .map(serde_json::Value::Number)
}

pub(crate) fn provider_key_api_formats(key: &StoredProviderCatalogKey) -> Vec<String> {
    provider_key_configured_api_formats(key)
}

pub(crate) async fn build_public_providers_payload(
    state: &AppState,
    query: Option<&str>,
) -> Option<serde_json::Value> {
    if !state.has_provider_catalog_data_reader() {
        return None;
    }

    let skip = query_param_value(query, "skip")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let limit = query_param_value(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0 && *value <= 1000)
        .unwrap_or(100);

    let mut providers = state
        .list_provider_catalog_providers(true)
        .await
        .ok()
        .unwrap_or_default();
    providers.sort_by(|left, right| {
        left.provider_priority
            .cmp(&right.provider_priority)
            .then_with(|| left.name.cmp(&right.name))
    });
    let providers = providers
        .into_iter()
        .skip(skip)
        .take(limit)
        .collect::<Vec<_>>();
    let provider_ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let provider_ids_set = provider_ids
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let endpoints = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };

    let mut endpoints_count_by_provider = BTreeMap::<String, usize>::new();
    let mut active_endpoints_count_by_provider = BTreeMap::<String, usize>::new();
    let mut api_formats = BTreeSet::<String>::new();
    for endpoint in endpoints.iter().filter(|endpoint| endpoint.is_active) {
        *endpoints_count_by_provider
            .entry(endpoint.provider_id.clone())
            .or_default() += 1;
        *active_endpoints_count_by_provider
            .entry(endpoint.provider_id.clone())
            .or_default() += 1;
        api_formats.insert(endpoint.api_format.clone());
    }

    let mut models_by_provider = BTreeMap::<String, BTreeSet<String>>::new();
    if state.has_minimal_candidate_selection_reader() {
        for api_format in api_formats {
            let rows = state
                .list_minimal_candidate_selection_rows_for_api_format(&api_format)
                .await
                .ok()
                .unwrap_or_default();
            for row in rows {
                if provider_ids_set.contains(row.provider_id.as_str()) {
                    models_by_provider
                        .entry(row.provider_id.clone())
                        .or_default()
                        .insert(row.global_model_id.clone());
                }
            }
        }
    }

    let providers = providers
        .into_iter()
        .map(|provider| {
            let provider_id = provider.id.clone();
            let model_count = models_by_provider
                .get(&provider_id)
                .map(BTreeSet::len)
                .unwrap_or(0);
            json!({
                "id": provider_id.clone(),
                "is_active": provider.is_active,
                "provider_priority": provider.provider_priority,
                "models_count": model_count,
                "active_models_count": model_count,
                "endpoints_count": endpoints_count_by_provider.get(&provider_id).copied().unwrap_or(0),
                "active_endpoints_count": active_endpoints_count_by_provider.get(&provider_id).copied().unwrap_or(0),
            })
        })
        .collect::<Vec<_>>();

    Some(serde_json::Value::Array(providers))
}

fn serialize_public_catalog_model(model: StoredPublicCatalogModel) -> serde_json::Value {
    json!({
        "id": model.id,
        "name": model.name,
        "display_name": model.display_name,
        "description": model.description,
        "tags": serde_json::Value::Null,
        "icon_url": model.icon_url,
        "input_price_per_1m": model.input_price_per_1m,
        "output_price_per_1m": model.output_price_per_1m,
        "cache_creation_price_per_1m": model.cache_creation_price_per_1m,
        "cache_read_price_per_1m": model.cache_read_price_per_1m,
        "supports_vision": model.supports_vision,
        "supports_function_calling": model.supports_function_calling,
        "supports_streaming": model.supports_streaming,
        "supports_embedding": model.supports_embedding,
        "is_active": model.is_active,
    })
}

pub(crate) async fn build_public_catalog_models_payload(
    state: &AppState,
    query: Option<&str>,
) -> Option<serde_json::Value> {
    if !state.has_global_model_data_reader() {
        return None;
    }

    let provider_id = query_param_value(query, "provider_id")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let skip = query_param_value(query, "skip")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let limit = query_param_value(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0 && *value <= 1000)
        .unwrap_or(100);

    let items = state
        .list_public_catalog_models(&PublicCatalogModelListQuery {
            provider_id,
            offset: skip,
            limit,
        })
        .await
        .ok()?;

    Some(serde_json::Value::Array(
        items
            .into_iter()
            .map(serialize_public_catalog_model)
            .collect(),
    ))
}

pub(crate) async fn build_public_catalog_search_models_payload(
    state: &AppState,
    query: Option<&str>,
) -> Option<serde_json::Value> {
    if !state.has_global_model_data_reader() {
        return None;
    }

    let search = query_param_value(query, "q")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())?;
    let provider_id = query_param_value(query, "provider_id")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let limit = query_param_value(query, "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0 && *value <= 1000)
        .unwrap_or(20);

    let items = state
        .search_public_catalog_models(&PublicCatalogModelSearchQuery {
            search,
            provider_id,
            limit,
        })
        .await
        .ok()?;

    Some(serde_json::Value::Array(
        items
            .into_iter()
            .map(serialize_public_catalog_model)
            .collect(),
    ))
}

pub(crate) fn api_format_display_name(api_format: &str) -> String {
    let raw = api_format.trim();
    let normalized = raw.to_ascii_lowercase();
    let Some((family, kind)) = normalized.split_once(':') else {
        return if raw.is_empty() {
            api_format.to_string()
        } else {
            raw.to_string()
        };
    };

    let family_label = match family {
        "claude" => "Claude",
        "openai" => "OpenAI",
        "gemini" => "Gemini",
        other => other,
    };
    let kind_label = match kind {
        "chat" => "Chat",
        "messages" => "Messages",
        "generate_content" => "Generate Content",
        "responses" => "Responses",
        "responses:compact" => "Responses Compact",
        "compact" => "Compact",
        "image" => "Image",
        "files" => "Files",
        other => other,
    };
    format!("{family_label} {kind_label}")
}

#[cfg(test)]
mod tests {
    use super::{
        request_candidate_event_unix_ms, sanitize_public_model_capabilities,
        sanitize_public_model_config_for_user, sanitize_public_tiered_pricing,
    };
    use crate::handlers::shared::unix_ms_to_rfc3339;
    use aether_data_contracts::repository::candidates::{
        RequestCandidateStatus, StoredRequestCandidate,
    };

    #[test]
    fn request_candidate_event_timestamp_uses_millisecond_precision() {
        let candidate = StoredRequestCandidate::new(
            "cand-1".to_string(),
            "req-1".to_string(),
            None,
            None,
            None,
            None,
            0,
            0,
            Some("provider-1".to_string()),
            Some("endpoint-1".to_string()),
            Some("key-1".to_string()),
            RequestCandidateStatus::Success,
            None,
            false,
            Some(200),
            None,
            None,
            Some(42),
            Some(1),
            None,
            None,
            1_700_000_000_000,
            Some(1_700_000_000_111),
            Some(1_700_000_000_123),
        )
        .expect("candidate should build");

        let event_unix_ms = request_candidate_event_unix_ms(&candidate);
        assert_eq!(event_unix_ms, 1_700_000_000_123);
        assert_eq!(
            unix_ms_to_rfc3339(event_unix_ms).as_deref(),
            Some("2023-11-14T22:13:20.123Z")
        );
    }

    #[test]
    fn public_model_metadata_uses_typed_allowlists() {
        let config = sanitize_public_model_config_for_user(Some(serde_json::json!({
            "description": "Public model",
            "streaming": true,
            "api_formats": ["openai:responses", {"secret": "nested"}],
            "client_secret": "hidden",
            "billing": {
                "video": {
                    "price_per_second_by_resolution": {
                        "720p": 0.12,
                        "internal": "hidden"
                    },
                    "private_key": "hidden"
                }
            }
        })))
        .expect("public config should remain");
        assert_eq!(config["description"], "Public model");
        assert_eq!(config["streaming"], true);
        assert_eq!(
            config["api_formats"],
            serde_json::json!(["openai:responses"])
        );
        assert!(config.get("billing").is_none());
        assert!(config.get("client_secret").is_none());

        assert_eq!(
            sanitize_public_model_capabilities(Some(serde_json::json!([
                "vision",
                {"secret": "hidden"}
            ]))),
            Some(serde_json::json!(["vision"]))
        );

        let pricing = sanitize_public_tiered_pricing(Some(serde_json::json!({
            "tiers": [{
                "up_to": null,
                "input_price_per_1m": 3.0,
                "output_price_per_1m": 15.0,
                "internal_note": "hidden",
                "cache_ttl_pricing": [{
                    "ttl_minutes": 60,
                    "cache_creation_price_per_1m": 4.0,
                    "secret": "hidden"
                }]
            }],
            "processing_tiers": {
                "priority": {
                    "price_multiplier": 1.5,
                    "private_note": "hidden"
                }
            },
            "internal_pricing": {"secret": "hidden"}
        })))
        .expect("public pricing should remain");
        assert_eq!(pricing["tiers"][0]["input_price_per_1m"], 3.0);
        assert!(pricing.get("internal_pricing").is_none());
        assert!(pricing["tiers"][0].get("internal_note").is_none());
        assert!(pricing["tiers"][0]["cache_ttl_pricing"][0]
            .get("secret")
            .is_none());
        assert_eq!(
            pricing["processing_tiers"]["priority"],
            serde_json::json!({"price_multiplier": 1.5})
        );
    }
}

#[cfg(test)]
mod normalize_admin_base_url_tests {
    use super::normalize_admin_base_url;

    #[test]
    fn endpoint_base_url_rejects_embedded_credentials_and_hidden_suffixes() {
        for value in [
            "https://user:password@api.example.test/v1",
            "https://api.example.test/v1?key=secret",
            "https://api.example.test/v1#secret",
            "http://user:password@api.example.test/v1",
            "http://api.example.test/v1?key=secret",
            "http://api.example.test/v1#secret",
            "ftp://api.example.test/v1",
            "file:///v1",
            "api.example.test/v1",
            "",
            "https://",
            "http://",
            "https://api.example.test:invalid/v1",
        ] {
            assert!(normalize_admin_base_url(value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn endpoint_base_url_accepts_remote_http_hosts() {
        for (raw_url, expected) in [
            (
                " HTTP://API.EXAMPLE.TEST:8080/v1/ ",
                "http://api.example.test:8080/v1",
            ),
            ("http://8.8.8.8:8080/v1/", "http://8.8.8.8:8080/v1"),
            ("http://10.0.0.1:8080/v1/", "http://10.0.0.1:8080/v1"),
            (
                "http://[2606:4700:4700::1111]:8080/v1/",
                "http://[2606:4700:4700::1111]:8080/v1",
            ),
        ] {
            assert_eq!(
                normalize_admin_base_url(raw_url).expect("HTTP base URL should be accepted"),
                expected,
            );
        }
    }

    #[test]
    fn endpoint_base_url_is_parsed_and_normalized() {
        assert_eq!(
            normalize_admin_base_url(" HTTPS://API.EXAMPLE.TEST/v1/ ").expect("valid base URL"),
            "https://api.example.test/v1"
        );
        assert_eq!(
            normalize_admin_base_url("http://127.0.0.1:18181/v1/")
                .expect("literal loopback HTTP should remain available"),
            "http://127.0.0.1:18181/v1"
        );
        assert_eq!(
            normalize_admin_base_url("http://[::1]:18181/v1/")
                .expect("IPv6 loopback HTTP should remain available"),
            "http://[::1]:18181/v1"
        );
    }
}
