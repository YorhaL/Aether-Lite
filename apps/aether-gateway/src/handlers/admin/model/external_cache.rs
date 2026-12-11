use crate::handlers::admin::request::AdminAppState;
use crate::handlers::shared::mark_external_models_official_providers;
use crate::GatewayError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::net::SocketAddr;
use tracing::warn;

const ADMIN_EXTERNAL_MODELS_LEGACY_CACHE_KEY: &str = "aether:external:models_dev";
const ADMIN_EXTERNAL_MODELS_CACHE_KEY: &str = "aether:external:models_dev:v2";
const ADMIN_EXTERNAL_MODELS_CACHE_VERSION: u8 = 2;
const ADMIN_EXTERNAL_MODELS_CACHE_TTL_SECS: u64 = 15 * 60;
const ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV: &str = "AETHER_GATEWAY_EXTERNAL_MODELS_URL";
const ADMIN_EXTERNAL_MODELS_SOURCE_URL_DEFAULT: &str = "https://models.dev/api.json";
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AdminExternalModelsCacheEnvelope {
    schema_version: u8,
    payload: Value,
}

#[derive(Debug)]
struct ResolvedAdminExternalModelsSource {
    url: url::Url,
    host: String,
    addresses: Vec<SocketAddr>,
}

#[cfg(test)]
pub(crate) struct AdminExternalModelsSourceUrlEnvGuard {
    previous: Option<String>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for AdminExternalModelsSourceUrlEnvGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.as_deref() {
            std::env::set_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV, previous);
        } else {
            std::env::remove_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV);
        }
    }
}

#[cfg(test)]
pub(crate) fn set_admin_external_models_source_url_for_tests(
    value: &str,
) -> AdminExternalModelsSourceUrlEnvGuard {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let lock = LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let previous = std::env::var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV).ok();
    std::env::set_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV, value);
    AdminExternalModelsSourceUrlEnvGuard {
        previous,
        _lock: lock,
    }
}

fn admin_external_models_source_url() -> String {
    std::env::var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ADMIN_EXTERNAL_MODELS_SOURCE_URL_DEFAULT.to_string())
}

fn parse_admin_external_models_source_url(
    raw_url: &str,
    allow_insecure_test_target: bool,
) -> Result<(url::Url, String, u16), GatewayError> {
    let url = url::Url::parse(raw_url)
        .map_err(|_| GatewayError::Internal("external models source URL is invalid".to_string()))?;
    let allowed_scheme =
        url.scheme() == "https" || (allow_insecure_test_target && url.scheme() == "http");
    if !allowed_scheme
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(GatewayError::Internal(
            "external models source must be an HTTPS URL without credentials, query, or fragment"
                .to_string(),
        ));
    }
    let host = url.host_str().map(ToOwned::to_owned).ok_or_else(|| {
        GatewayError::Internal("external models source is missing a host".to_string())
    })?;
    let port = url.port_or_known_default().ok_or_else(|| {
        GatewayError::Internal("external models source is missing a port".to_string())
    })?;
    Ok((url, host, port))
}

fn validate_admin_external_models_source_addresses(
    url: &url::Url,
    addresses: &[SocketAddr],
    allow_insecure_test_target: bool,
) -> Result<(), GatewayError> {
    if addresses.is_empty() {
        return Err(GatewayError::Internal(
            "external models source DNS resolution returned no addresses".to_string(),
        ));
    }
    if !allow_insecure_test_target
        && addresses.iter().any(|address| {
            aether_common::http::is_private_or_reserved_ip(address.ip())
                && !(is_official_external_models_catalog_url(url)
                    && aether_common::http::is_ipv4_benchmarking_fake_ip(address.ip()))
        })
    {
        return Err(GatewayError::Internal(
            "external models source resolves to a private or reserved address".to_string(),
        ));
    }
    Ok(())
}

fn is_official_external_models_catalog_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case(ADMIN_EXTERNAL_MODELS_OFFICIAL_HOST))
        && url.port_or_known_default() == Some(443)
        && url.path() == ADMIN_EXTERNAL_MODELS_OFFICIAL_PATH
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

async fn resolve_admin_external_models_source(
    raw_url: &str,
    allow_insecure_test_target: bool,
) -> Result<ResolvedAdminExternalModelsSource, GatewayError> {
    let (url, host, port) =
        parse_admin_external_models_source_url(raw_url, allow_insecure_test_target)?;
    let addresses = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else {
        aether_common::http::lookup_host_with_limits(
            host.as_str(),
            port,
            aether_common::http::DEFAULT_DNS_LOOKUP_TIMEOUT,
        )
        .await
        .map_err(|_| {
            GatewayError::Internal("external models source DNS resolution failed".to_string())
        })?
    };
    validate_admin_external_models_source_addresses(&url, &addresses, allow_insecure_test_target)?;
    Ok(ResolvedAdminExternalModelsSource {
        url,
        host,
        addresses,
    })
}

fn build_admin_external_models_direct_client(
    source: &ResolvedAdminExternalModelsSource,
) -> Result<reqwest::Client, GatewayError> {
    let mut builder = aether_common::http::apply_http_client_config(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none()),
        &aether_common::http::HttpClientConfig {
            connect_timeout_ms: Some(ADMIN_EXTERNAL_MODELS_CONNECT_TIMEOUT_MS),
            request_timeout_ms: Some(ADMIN_EXTERNAL_MODELS_TOTAL_TIMEOUT_MS),
            http2_adaptive_window: true,
            ..aether_common::http::HttpClientConfig::default()
        },
    );
    if source.host.parse::<IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(&source.host, &source.addresses);
    }
    builder.build().map_err(|_| {
        GatewayError::Internal("external models HTTP client initialization failed".to_string())
    })
}

fn normalize_admin_external_models_payload(payload: serde_json::Value) -> serde_json::Value {
    mark_external_models_official_providers(&payload).unwrap_or(payload)
}

async fn store_admin_external_models_cache(
    state: &AdminAppState<'_>,
    payload: &serde_json::Value,
) -> Result<(), GatewayError> {
    let envelope = AdminExternalModelsCacheEnvelope {
        schema_version: ADMIN_EXTERNAL_MODELS_CACHE_VERSION,
        payload: payload.clone(),
    };
    let serialized =
        serde_json::to_string(&envelope).map_err(|err| GatewayError::Internal(err.to_string()))?;
    if serialized.len() > ADMIN_EXTERNAL_MODELS_CACHE_MAX_BYTES {
        return Err(GatewayError::Internal(
            "external models cache envelope exceeds the allowed size".to_string(),
        ));
    }
    state
        .as_ref()
        .runtime_kv_setex(
            ADMIN_EXTERNAL_MODELS_CACHE_KEY,
            &serialized,
            ADMIN_EXTERNAL_MODELS_CACHE_TTL_SECS,
        )
        .await?;
    Ok(())
}

async fn clear_admin_external_models_cache_entries(
    state: &AdminAppState<'_>,
) -> Result<bool, GatewayError> {
    let cleared_current = state
        .as_ref()
        .runtime_kv_del(ADMIN_EXTERNAL_MODELS_CACHE_KEY)
        .await?;
    let cleared_legacy = state
        .as_ref()
        .runtime_kv_del(ADMIN_EXTERNAL_MODELS_LEGACY_CACHE_KEY)
        .await?;
    Ok(cleared_current || cleared_legacy)
}

async fn fetch_admin_external_models_from_source(
    _state: &AdminAppState<'_>,
) -> Result<serde_json::Value, GatewayError> {
    let url = admin_external_models_source_url();
    let allow_insecure_test_target = cfg!(test);
    let source = resolve_admin_external_models_source(&url, allow_insecure_test_target).await?;
    let client = build_admin_external_models_direct_client(&source)?;
    let response = client.get(source.url).send().await.map_err(|err| {
        let error_message = err.to_string();
        let transport_error_kind = classify_admin_external_models_transport_error(&error_message);
        warn!(
            transport_error_kind,
            "external models direct request failed"
        );
        GatewayError::Internal("external models source request failed".to_string())
    })?;
    if !response.status().is_success() {
        return Err(GatewayError::Internal(format!(
            "external models source returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let body = aether_common::http::read_response_bytes_with_limit(
        response,
        ADMIN_EXTERNAL_MODELS_RESPONSE_LIMIT_BYTES,
    )
    .await
    .map_err(|_| {
        GatewayError::Internal("external models source response read failed".to_string())
    })?;
    let payload = serde_json::from_slice::<serde_json::Value>(&body).map_err(|_| {
        GatewayError::Internal("external models source returned invalid JSON".to_string())
    })?;
    Ok(normalize_admin_external_models_payload(payload))
}

pub(crate) async fn read_admin_external_models_cache(
    state: &AdminAppState<'_>,
    _request_id: &str,
) -> Result<Option<serde_json::Value>, GatewayError> {
    if let Some(raw) = state
        .as_ref()
        .runtime_kv_get(ADMIN_EXTERNAL_MODELS_CACHE_KEY)
        .await?
    {
        if raw.len() > ADMIN_EXTERNAL_MODELS_CACHE_MAX_BYTES {
            warn!(
                cached_bytes = raw.len(),
                max_bytes = ADMIN_EXTERNAL_MODELS_CACHE_MAX_BYTES,
                "discarding oversized cached external models payload"
            );
        } else {
            match serde_json::from_str::<AdminExternalModelsCacheEnvelope>(&raw) {
                Ok(envelope) if envelope.schema_version == ADMIN_EXTERNAL_MODELS_CACHE_VERSION => {
                    return Ok(Some(normalize_admin_external_models_payload(
                        envelope.payload,
                    )));
                }
                Ok(_) => {}
                Err(_) => warn!("failed to parse cached external models payload"),
            }
        }
    }

    match fetch_admin_external_models_from_source(state).await {
        Ok(payload) => {
            if let Err(err) = store_admin_external_models_cache(state, &payload).await {
                warn!(error = ?err, "failed to store fetched external models cache");
            }
            Ok(Some(payload))
        }
        Err(error) => {
            // Keep the client-facing response generic, but leave an actionable,
            // low-cardinality diagnostic for operators.  The underlying error
            // is intentionally not logged here because a future transport
            // implementation could include URL, proxy, or credential details.
            let error_message = error.into_message();
            let transport_error_kind =
                classify_admin_external_models_transport_error(&error_message);
            warn!(
                transport_error_kind,
                "failed to fetch external models catalog"
            );
            Ok(None)
        }
    }
}

pub(crate) async fn clear_admin_external_models_cache(
    state: &AdminAppState<'_>,
) -> Result<serde_json::Value, GatewayError> {
    let deleted = clear_admin_external_models_cache_entries(state).await?;
    Ok(json!({
        "cleared": deleted,
        "message": if deleted { "缓存已清除" } else { "缓存不存在" },
    }))
}

fn classify_admin_external_models_transport_error(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    if message.contains("dns resolution")
        || message.contains("dns lookup")
        || (message.contains("resolve") && message.contains("host"))
    {
        "dns_resolution"
    } else if message.contains("private or reserved")
        || message.contains("ssrf")
        || message.contains("address policy")
    {
        "ssrf_blocked"
    } else if message.contains("invalid") && message.contains("url") {
        "invalid_url"
    } else if message.contains("timed out") || message.contains("timeout") {
        "timeout"
    } else if message.contains("relay") || message.contains("tunnel") {
        "relay"
    } else if message.contains("proxy") {
        "proxy_config"
    } else if message.contains("too large") || message.contains("exceeds") {
        "response_too_large"
    } else if message.contains("json") {
        "invalid_json"
    } else if message.contains("decode") || message.contains("content-encoding") {
        "response_decode"
    } else if message.contains("connect") || message.contains("dns") || message.contains("tcp") {
        "connect"
    } else if message.contains("source returned http") || message.contains("status ") {
        "upstream_http"
    } else if message.contains("header") || message.contains("method") || message.contains("build")
    {
        "request_build"
    } else {
        "unknown_transport"
    }
}

const ADMIN_EXTERNAL_MODELS_OFFICIAL_HOST: &str = "models.dev";

const ADMIN_EXTERNAL_MODELS_OFFICIAL_PATH: &str = "/api.json";

const ADMIN_EXTERNAL_MODELS_TOTAL_TIMEOUT_MS: u64 = 30_000;

const ADMIN_EXTERNAL_MODELS_CONNECT_TIMEOUT_MS: u64 = 10_000;

const ADMIN_EXTERNAL_MODELS_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

const ADMIN_EXTERNAL_MODELS_RESPONSE_LIMIT_BYTES: usize = 8 * 1024 * 1024;
