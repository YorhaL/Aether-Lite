//! `/api/admin/models/external`: the models.dev catalog, fetched directly
//! (no proxy, no redirects, public addresses only) and cached in runtime KV.

use std::net::{IpAddr, SocketAddr};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::warn;

use crate::api::http::{ApiError, ApiResult, Json};
use crate::handlers::shared::mark_external_models_official_providers;
use crate::{AppState, GatewayError};

const LEGACY_CACHE_KEY: &str = "aether:external:models_dev";
const CACHE_KEY: &str = "aether:external:models_dev:v2";
const CACHE_VERSION: u8 = 2;
const CACHE_TTL_SECS: u64 = 15 * 60;
const CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
const RESPONSE_LIMIT_BYTES: usize = 8 * 1024 * 1024;
const SOURCE_URL_ENV: &str = "AETHER_GATEWAY_EXTERNAL_MODELS_URL";
const OFFICIAL_URL: &str = "https://models.dev/api.json";

#[derive(Serialize, Deserialize)]
struct CacheEnvelope {
    schema_version: u8,
    payload: Value,
}

fn internal(message: &str) -> GatewayError {
    GatewayError::Internal(message.to_string())
}

fn is_official_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("models.dev"))
        && url.port_or_known_default() == Some(443)
        && url.path() == "/api.json"
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

/// Resolves the source to a URL whose every address is public (the official
/// catalog may resolve to benchmarking "fake IP" ranges used by local DNS).
async fn resolve_source(
    raw_url: &str,
    allow_insecure: bool,
) -> Result<(url::Url, String, Vec<SocketAddr>), GatewayError> {
    let url =
        url::Url::parse(raw_url).map_err(|_| internal("external models source URL is invalid"))?;
    if !(url.scheme() == "https" || (allow_insecure && url.scheme() == "http"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(internal(
            "external models source must be an HTTPS URL without credentials, query, or fragment",
        ));
    }
    let host = url
        .host_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| internal("external models source is missing a host"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| internal("external models source is missing a port"))?;
    let addresses = match host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => aether_common::http::lookup_host_with_limits(
            &host,
            port,
            aether_common::http::DEFAULT_DNS_LOOKUP_TIMEOUT,
        )
        .await
        .map_err(|_| internal("external models source DNS resolution failed"))?,
    };
    if addresses.is_empty() {
        return Err(internal(
            "external models source DNS resolution returned no addresses",
        ));
    }
    let blocked = |ip: IpAddr| {
        aether_common::http::is_private_or_reserved_ip(ip)
            && !(is_official_url(&url) && aether_common::http::is_ipv4_benchmarking_fake_ip(ip))
    };
    if !allow_insecure && addresses.iter().any(|address| blocked(address.ip())) {
        return Err(internal(
            "external models source resolves to a private or reserved address",
        ));
    }
    Ok((url, host, addresses))
}

async fn fetch_from_source() -> Result<Value, GatewayError> {
    let raw_url = std::env::var(SOURCE_URL_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OFFICIAL_URL.to_string());
    let (url, host, addresses) = resolve_source(&raw_url, cfg!(test)).await?;
    let mut builder = aether_common::http::apply_http_client_config(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none()),
        &aether_common::http::HttpClientConfig {
            connect_timeout_ms: Some(10_000),
            request_timeout_ms: Some(30_000),
            http2_adaptive_window: true,
            ..aether_common::http::HttpClientConfig::default()
        },
    );
    if host.parse::<IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(&host, &addresses);
    }
    let client = builder
        .build()
        .map_err(|_| internal("external models HTTP client initialization failed"))?;
    let response = client.get(url).send().await.map_err(|err| {
        let transport_error_kind = classify_transport_error(&err.to_string());
        warn!(
            transport_error_kind,
            "external models direct request failed"
        );
        internal("external models source request failed")
    })?;
    if !response.status().is_success() {
        return Err(GatewayError::Internal(format!(
            "external models source returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let body = aether_common::http::read_response_bytes_with_limit(response, RESPONSE_LIMIT_BYTES)
        .await
        .map_err(|_| internal("external models source response read failed"))?;
    let payload = serde_json::from_slice::<Value>(&body)
        .map_err(|_| internal("external models source returned invalid JSON"))?;
    Ok(mark_external_models_official_providers(&payload).unwrap_or(payload))
}

async fn read_cached(state: &AppState) -> Result<Option<Value>, GatewayError> {
    let Some(raw) = state.runtime_kv_get(CACHE_KEY).await? else {
        return Ok(None);
    };
    if raw.len() > CACHE_MAX_BYTES {
        warn!(
            cached_bytes = raw.len(),
            max_bytes = CACHE_MAX_BYTES,
            "discarding oversized cached external models payload"
        );
        return Ok(None);
    }
    Ok(match serde_json::from_str::<CacheEnvelope>(&raw) {
        Ok(envelope) if envelope.schema_version == CACHE_VERSION => Some(
            mark_external_models_official_providers(&envelope.payload).unwrap_or(envelope.payload),
        ),
        Ok(_) => None,
        Err(_) => {
            warn!("failed to parse cached external models payload");
            None
        }
    })
}

async fn store_cached(state: &AppState, payload: &Value) -> Result<(), GatewayError> {
    let envelope = CacheEnvelope {
        schema_version: CACHE_VERSION,
        payload: payload.clone(),
    };
    let serialized =
        serde_json::to_string(&envelope).map_err(|err| GatewayError::Internal(err.to_string()))?;
    if serialized.len() > CACHE_MAX_BYTES {
        return Err(internal(
            "external models cache envelope exceeds the allowed size",
        ));
    }
    state
        .runtime_kv_setex(CACHE_KEY, &serialized, CACHE_TTL_SECS)
        .await?;
    Ok(())
}

pub(super) async fn external_models(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    if let Some(payload) = read_cached(&state).await? {
        return Ok(Json(payload));
    }
    match fetch_from_source().await {
        Ok(payload) => {
            if let Err(err) = store_cached(&state, &payload).await {
                warn!(error = ?err, "failed to store fetched external models cache");
            }
            Ok(Json(payload))
        }
        Err(error) => {
            // Keep the response generic but leave a low-cardinality diagnostic; the
            // error itself is not logged as transports may embed URLs or credentials.
            let transport_error_kind = classify_transport_error(&error.into_message());
            warn!(
                transport_error_kind,
                "failed to fetch external models catalog"
            );
            Err(ApiError::unavailable("External models catalog unavailable"))
        }
    }
}

pub(super) async fn clear_external_cache(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let current = state.runtime_kv_del(CACHE_KEY).await?;
    let legacy = state.runtime_kv_del(LEGACY_CACHE_KEY).await?;
    let cleared = current || legacy;
    Ok(Json(json!({
        "cleared": cleared,
        "message": if cleared { "缓存已清除" } else { "缓存不存在" },
    })))
}

fn classify_transport_error(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    let has = |needle: &str| message.contains(needle);
    if has("dns resolution") || has("dns lookup") || (has("resolve") && has("host")) {
        "dns_resolution"
    } else if has("private or reserved") || has("ssrf") || has("address policy") {
        "ssrf_blocked"
    } else if has("invalid") && has("url") {
        "invalid_url"
    } else if has("timed out") || has("timeout") {
        "timeout"
    } else if has("relay") || has("tunnel") {
        "relay"
    } else if has("proxy") {
        "proxy_config"
    } else if has("too large") || has("exceeds") {
        "response_too_large"
    } else if has("json") {
        "invalid_json"
    } else if has("decode") || has("content-encoding") {
        "response_decode"
    } else if has("connect") || has("dns") || has("tcp") {
        "connect"
    } else if has("source returned http") || has("status ") {
        "upstream_http"
    } else if has("header") || has("method") || has("build") {
        "request_build"
    } else {
        "unknown_transport"
    }
}
