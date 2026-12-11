//! `/api/admin/oauth`: identity OAuth provider configuration.
//!
//! Endpoint overrides must be https DNS hosts inside the provider's domain
//! allow-list; the connectivity test resolves them and refuses private or
//! reserved addresses before connecting.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use aether_db::repository::oauth_providers::{
    validate_oauth_frontend_callback_url, validate_oauth_provider_endpoint_config,
    validate_oauth_redirect_uri, EncryptedSecretUpdate, StoredOAuthProviderConfig,
    UpsertOAuthProviderConfigOutcome, UpsertOAuthProviderConfigRecord,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};
use url::{Host, Url};

use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, Path};
use crate::handlers::shared::{
    attach_admin_audit_response, build_proxy_error_response,
    identity_oauth_provider_secret_binding_matches, seal_identity_oauth_provider_client_secret,
};
use crate::AppState;

const NOT_FOUND: &str = "Provider 配置不存在";
const INVALID: &str = "请求数据验证失败";
const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const TEST_MAX_REDIRECTS: usize = 3;
const LINUXDO_ENDPOINTS: (&str, &str) = (
    "https://connect.linux.do/oauth2/authorize",
    "https://connect.linux.do/oauth2/token",
);

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("oauth_manage", kind, "admin:oauth")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const PROVIDER: &str = "/api/admin/oauth/providers/{provider_type}";
    routes
        .get(
            "/api/admin/oauth/supported-types",
            spec("supported_types"),
            supported_types,
        )
        .get("/api/admin/oauth/providers/", spec("list_providers"), list)
        .get(PROVIDER, spec("get_provider"), detail)
        .put(PROVIDER, spec("upsert_provider"), upsert)
        .delete(PROVIDER, spec("delete_provider"), delete)
        .post(
            "/api/admin/oauth/providers/{provider_type}/test",
            spec("test_provider"),
            test,
        )
}

/// `{"error": {"type", "message"}}` client errors, as this API has always used.
fn rejected(
    status: StatusCode,
    kind: &str,
    message: impl Into<String>,
    details: Option<Value>,
) -> ApiError {
    ApiError::Response(build_proxy_error_response(status, kind, message, details))
}

fn invalid(message: impl Into<String>) -> ApiError {
    rejected(StatusCode::BAD_REQUEST, "invalid_request", message, None)
}

fn view(provider: &StoredOAuthProviderConfig) -> Value {
    json!({
        "provider_type": provider.provider_type,
        "display_name": provider.display_name,
        "client_id": provider.client_id,
        "has_secret": provider.client_secret_encrypted.is_some(),
        "authorization_url_override": provider.authorization_url_override,
        "token_url_override": provider.token_url_override,
        "userinfo_url_override": provider.userinfo_url_override,
        "scopes": provider.scopes,
        "redirect_uri": provider.redirect_uri,
        "frontend_callback_url": provider.frontend_callback_url,
        "attribute_mapping": provider.attribute_mapping,
        "extra_config": provider.extra_config,
        "icon_url": provider.icon_url,
        "is_enabled": provider.is_enabled,
    })
}

async fn supported_types() -> Json<Value> {
    Json(json!([
        {
            "provider_type": "linuxdo",
            "display_name": "Linux Do",
            "default_authorization_url": LINUXDO_ENDPOINTS.0,
            "default_token_url": LINUXDO_ENDPOINTS.1,
            "default_userinfo_url": "https://connect.linux.do/api/user",
            "default_scopes": [],
        },
        {
            "provider_type": "custom_oidc",
            "display_name": "Custom OIDC",
            "default_authorization_url": "",
            "default_token_url": "",
            "default_userinfo_url": "",
            "default_scopes": ["openid", "profile", "email"],
        },
    ]))
}

async fn list(State(state): State<AppState>) -> ApiResult<Response> {
    let providers = state.list_oauth_provider_configs().await?;
    let items: Vec<Value> = providers.iter().map(view).collect();
    Ok(attach_admin_audit_response(
        Json(items).into_response(),
        "admin_oauth_provider_configs_viewed",
        "list_oauth_provider_configs",
        "oauth_provider",
        "all",
    ))
}

async fn detail(
    State(state): State<AppState>,
    Path(provider_type): Path<String>,
) -> ApiResult<Response> {
    let provider = state.get_oauth_provider_config(&provider_type).await?;
    let provider = provider.ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    Ok(attach_admin_audit_response(
        Json(view(&provider)).into_response(),
        "admin_oauth_provider_config_viewed",
        "view_oauth_provider_config",
        "oauth_provider",
        &provider_type,
    ))
}

// ---- provider types and endpoint allow-lists ------------------------------------

fn normalized_type(provider_type: &str) -> Option<String> {
    let normalized = provider_type.trim().to_ascii_lowercase();
    let mut chars = normalized.chars();
    let valid = (3..=64).contains(&normalized.len())
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    valid.then_some(normalized)
}

fn is_custom(provider_type: &str) -> bool {
    normalized_type(provider_type).is_some_and(|t| {
        t == "custom_oidc"
            || ["custom_oidc_", "custom_", "oidc_"]
                .iter()
                .any(|p| t.starts_with(p))
    })
}

fn is_supported(provider_type: &str) -> bool {
    normalized_type(provider_type).is_some_and(|t| t == "linuxdo" || is_custom(&t))
}

/// The endpoint domain allow-list: built in for LinuxDo, configured for custom OIDC.
fn allowed_domains(provider_type: &str, extra_config: Option<&Value>) -> Vec<String> {
    if provider_type.eq_ignore_ascii_case("linuxdo") {
        return ["linux.do", "connect.linux.do", "connect.linuxdo.org"]
            .map(String::from)
            .to_vec();
    }
    let object = extra_config.and_then(Value::as_object);
    let domains = object.and_then(|o| {
        o.get("allowed_domains")
            .or_else(|| o.get("oauth_allowed_domains"))
    });
    domains
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|value| value.trim().trim_end_matches('.').to_ascii_lowercase())
                .filter(|value| !value.is_empty() && value.parse::<IpAddr>().is_err())
                .collect()
        })
        .unwrap_or_default()
}

/// An https DNS host within `domains`, without credentials or a fragment; an
/// authorization endpoint may not pre-set OAuth request parameters.
fn check_endpoint(url: &str, domains: &[String], authorization: bool) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|_| "端点覆盖必须是 https 绝对 URL".to_string())?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err("端点覆盖必须是 https 绝对 URL".to_string());
    }
    if matches!(parsed.host(), Some(Host::Ipv4(_) | Host::Ipv6(_))) {
        return Err("端点覆盖必须使用 DNS 主机名，不能使用 IP 字面量".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return Err("端点覆盖不得包含 URL 凭据或 fragment".to_string());
    }
    const AUTHORIZATION_PARAMS: &[&str] = &[
        "response_type",
        "client_id",
        "redirect_uri",
        "state",
        "scope",
        "code_challenge",
        "code_challenge_method",
    ];
    if authorization
        && parsed
            .query_pairs()
            .any(|(name, _)| AUTHORIZATION_PARAMS.contains(&name.to_ascii_lowercase().as_str()))
    {
        return Err("authorization endpoint 不得预置 OAuth authorization 参数".to_string());
    }
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let allowed = domains.iter().any(|domain| {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        host == domain || host.ends_with(&format!(".{domain}"))
    });
    allowed
        .then_some(())
        .ok_or_else(|| "端点覆盖不在允许的域名白名单中".to_string())
}

// ---- upsert ------------------------------------------------------------------------

#[derive(Deserialize)]
struct UpsertBody {
    display_name: String,
    client_id: String,
    client_secret: Option<String>,
    authorization_url_override: Option<String>,
    token_url_override: Option<String>,
    userinfo_url_override: Option<String>,
    scopes: Option<Vec<String>>,
    redirect_uri: String,
    frontend_callback_url: String,
    attribute_mapping: Option<Value>,
    extra_config: Option<Value>,
    icon_url: Option<String>,
    #[serde(default)]
    is_enabled: bool,
    #[serde(default)]
    force: bool,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn upsert_record(
    state: &AppState,
    provider_type: &str,
    body: UpsertBody,
) -> Result<UpsertOAuthProviderConfigRecord, String> {
    let provider_type = normalized_type(provider_type)
        .ok_or_else(|| "provider_type 只能包含小写字母、数字、下划线和中划线".to_string())?;
    if !is_supported(&provider_type) {
        return Err("不支持的 provider_type".to_string());
    }
    let required = |value: &str, detail: &str| match value.trim() {
        "" => Err(detail.to_string()),
        value => Ok(value.to_string()),
    };
    let display_name = required(&body.display_name, "显示名称不能为空")?;
    let client_id = required(&body.client_id, "Client ID 不能为空")?;
    let redirect_uri = required(&body.redirect_uri, "redirect_uri 不能为空")?;
    let frontend_callback_url = required(
        &body.frontend_callback_url,
        "frontend_callback_url 不能为空",
    )?;
    validate_oauth_frontend_callback_url(&frontend_callback_url)?;
    validate_oauth_redirect_uri(&redirect_uri)?;
    let custom = is_custom(&provider_type);
    let domains = allowed_domains(&provider_type, body.extra_config.as_ref());
    if custom && domains.is_empty() {
        return Err(format!(
            "{provider_type} 必须在 extra_config.allowed_domains 配置域名白名单"
        ));
    }
    let endpoints = [
        (
            "authorization_url_override",
            &body.authorization_url_override,
            true,
        ),
        ("token_url_override", &body.token_url_override, false),
        ("userinfo_url_override", &body.userinfo_url_override, false),
    ];
    for (field, value, authorization) in endpoints {
        match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(url) => check_endpoint(url, &domains, authorization)?,
            None if custom => return Err(format!("custom_oidc 必须配置 {field}")),
            None => {}
        }
    }
    if body
        .attribute_mapping
        .as_ref()
        .is_some_and(|v| !v.is_object())
    {
        return Err("attribute_mapping 必须是对象".to_string());
    }
    if body.extra_config.as_ref().is_some_and(|v| !v.is_object()) {
        return Err("extra_config 必须是对象".to_string());
    }
    if body
        .scopes
        .as_ref()
        .is_some_and(|s| s.iter().any(|v| v.trim().is_empty()))
    {
        return Err("scopes 不能为空".to_string());
    }
    validate_oauth_provider_endpoint_config(
        &provider_type,
        body.authorization_url_override.as_deref(),
        body.token_url_override.as_deref(),
        body.userinfo_url_override.as_deref(),
        body.extra_config.as_ref(),
    )?;
    let mut record = UpsertOAuthProviderConfigRecord {
        provider_type,
        display_name,
        client_id,
        client_secret_encrypted: EncryptedSecretUpdate::Preserve,
        authorization_url_override: non_empty(body.authorization_url_override),
        token_url_override: non_empty(body.token_url_override),
        userinfo_url_override: non_empty(body.userinfo_url_override),
        scopes: body
            .scopes
            .map(|s| s.into_iter().filter_map(|v| non_empty(Some(v))).collect()),
        redirect_uri,
        frontend_callback_url,
        attribute_mapping: body.attribute_mapping,
        extra_config: body.extra_config,
        icon_url: non_empty(body.icon_url),
        is_enabled: body.is_enabled,
    };
    record.client_secret_encrypted = match body.client_secret.as_deref().map(str::trim) {
        None | Some("") => EncryptedSecretUpdate::Preserve,
        Some("__CLEAR__") => EncryptedSecretUpdate::Clear,
        Some(secret) => EncryptedSecretUpdate::Set(
            seal_identity_oauth_provider_client_secret(state, &record, secret)
                .map_err(str::to_string)?,
        ),
    };
    Ok(record)
}

/// Changing where users land after login needs `admin:oauth:admin` from a
/// management token (sessions, and legacy full-access tokens, may).
fn may_change_callback(
    admin: &AdminContext,
    existing: Option<&StoredOAuthProviderConfig>,
    requested: &str,
) -> bool {
    let Some(principal) = admin.principal() else {
        return false;
    };
    principal.management_token_id.is_none()
        || existing.is_some_and(|p| p.frontend_callback_url == requested.trim())
        || principal
            .management_token_permissions
            .as_ref()
            .is_none_or(|permissions| permissions.iter().any(|p| p == "admin:oauth:admin"))
}

async fn upsert(
    State(state): State<AppState>,
    admin: AdminContext,
    Path(provider_type): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    let body: UpsertBody = serde_json::from_slice(&body).map_err(|_| invalid(INVALID))?;
    state.db()?;
    let existing = state.get_oauth_provider_config(&provider_type).await?;
    if !may_change_callback(&admin, existing.as_ref(), &body.frontend_callback_url) {
        let actor = admin
            .principal()
            .and_then(|p| p.management_token_id.as_deref());
        let denied = json!({
            "detail": "management token permission denied",
            "required_permission": "admin:oauth:admin",
            "route_family": "oauth_manage",
            "route_kind": "upsert_provider",
            "request_path": admin.path(),
        });
        return Err(ApiError::Response(attach_admin_audit_response(
            (StatusCode::FORBIDDEN, axum::Json(denied)).into_response(),
            "admin_oauth_frontend_callback_permission_denied",
            "permission_denied",
            "oauth_frontend_callback",
            actor.unwrap_or("unknown"),
        )));
    }
    let force = body.force;
    let record = upsert_record(&state, &provider_type, body).map_err(invalid)?;
    let keeps_secret = matches!(
        record.client_secret_encrypted,
        EncryptedSecretUpdate::Preserve
    );
    if let Some(existing) = existing.as_ref().filter(|p| {
        keeps_secret
            && p.client_secret_encrypted
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    }) {
        match identity_oauth_provider_secret_binding_matches(existing, &record) {
            Ok(true) => {}
            Ok(false) => {
                return Err(invalid(
                    "修改 OAuth Provider 的 Client ID、端点或 redirect_uri 时必须重新提供 client_secret",
                ))
            }
            Err(_) => return Err(invalid("OAuth Provider 密钥绑定校验失败，请重新提供 client_secret")),
        }
    }
    let outcome = state
        .upsert_oauth_provider_config_with_force_disable(&record, force)
        .await?
        .ok_or_else(|| ApiError::unavailable("Database unavailable"))?;
    match outcome {
        UpsertOAuthProviderConfigOutcome::Upserted(provider) => {
            Ok(Json(view(&provider)).into_response())
        }
        UpsertOAuthProviderConfigOutcome::DisableRequiresConfirmation { affected_count } => {
            Err(rejected(
                StatusCode::CONFLICT,
                "confirmation_required",
                format!("禁用该 Provider 会导致 {affected_count} 个用户无法登录"),
                Some(
                    json!({ "affected_count": affected_count, "action": "disable_oauth_provider" }),
                ),
            ))
        }
    }
}

async fn delete(
    State(state): State<AppState>,
    Path(provider_type): Path<String>,
) -> ApiResult<Json<Value>> {
    if state
        .get_oauth_provider_config(&provider_type)
        .await?
        .is_none()
    {
        return Err(invalid(NOT_FOUND));
    }
    let _guard = crate::oauth::lock_identity_oauth_mutation().await;
    let has_bindings = || {
        rejected(
            StatusCode::CONFLICT,
            "provider_has_bindings",
            "Provider 仍有用户绑定，必须先解除全部绑定",
            None,
        )
    };
    if state.has_oauth_links_for_provider(&provider_type).await? {
        return Err(has_bindings());
    }
    if !state
        .delete_oauth_provider_config_if_unlinked(&provider_type)
        .await?
    {
        return Err(
            match state.has_oauth_links_for_provider(&provider_type).await? {
                true => has_bindings(),
                false => invalid(NOT_FOUND),
            },
        );
    }
    Ok(Json(json!({ "message": "删除成功" })))
}

// ---- connectivity test ---------------------------------------------------------------

fn text<'a>(payload: &'a Value, field: &str) -> Option<&'a str> {
    payload
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

async fn test(
    State(state): State<AppState>,
    Path(provider_type): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    let payload: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::bad_request(INVALID))?;
    if text(&payload, "client_id").is_none() || text(&payload, "redirect_uri").is_none() {
        return Err(ApiError::bad_request(INVALID));
    }
    let result = test_result(&state, &provider_type, &payload).await?;
    Ok(attach_admin_audit_response(
        Json(result).into_response(),
        "admin_oauth_provider_tested",
        "test_oauth_provider_config",
        "oauth_provider",
        &provider_type,
    ))
}

async fn test_result(state: &AppState, provider_type: &str, payload: &Value) -> ApiResult<Value> {
    let outcome = |auth: bool, token: bool, secret: &str, details: &str| {
        json!({
            "authorization_url_reachable": auth,
            "token_url_reachable": token,
            "secret_status": secret,
            "details": details,
        })
    };
    if !is_supported(provider_type) {
        return Ok(outcome(false, false, "unknown", "provider 未安装/不可用"));
    }
    let stored = state.get_oauth_provider_config(provider_type).await?;
    let has_secret = text(payload, "client_secret").is_some()
        || stored
            .as_ref()
            .is_some_and(|p| p.client_secret_encrypted.is_some());
    let secret = if has_secret {
        "configured"
    } else {
        "not_provided"
    };
    let builtin = provider_type
        .eq_ignore_ascii_case("linuxdo")
        .then_some(LINUXDO_ENDPOINTS);
    let endpoint = |field: &str, stored_value: Option<&String>, default: Option<&str>| {
        text(payload, field)
            .map(str::to_string)
            .or_else(|| stored_value.cloned())
            .or_else(|| default.map(str::to_string))
    };
    let stored_ref = stored.as_ref();
    let Some(authorization) = endpoint(
        "authorization_url_override",
        stored_ref.and_then(|p| p.authorization_url_override.as_ref()),
        builtin.map(|b| b.0),
    ) else {
        return Ok(outcome(false, false, secret, "Authorization URL 未配置"));
    };
    let Some(token) = endpoint(
        "token_url_override",
        stored_ref.and_then(|p| p.token_url_override.as_ref()),
        builtin.map(|b| b.1),
    ) else {
        return Ok(outcome(false, false, secret, "Token URL 未配置"));
    };
    let mut domains = allowed_domains(provider_type, payload.get("extra_config"));
    if domains.is_empty() {
        domains = allowed_domains(
            provider_type,
            stored_ref.and_then(|p| p.extra_config.as_ref()),
        );
    }
    if domains.is_empty()
        || check_endpoint(&authorization, &domains, false).is_err()
        || check_endpoint(&token, &domains, false).is_err()
    {
        return Ok(outcome(
            false,
            false,
            secret,
            "OAuth 端点必须使用 https 且位于 provider 域名白名单中",
        ));
    }
    let linuxdo = provider_type.eq_ignore_ascii_case("linuxdo");
    let (auth_ok, token_ok) = tokio::join!(
        reachable(&authorization, &domains, linuxdo),
        reachable(&token, &domains, linuxdo),
    );
    let details = match auth_ok && token_ok {
        true => "OAuth 端点可达；client_secret 仅在授权回调兑换 code 时校验",
        false => "OAuth 端点不可达或返回不可用状态；请检查端点 URL 和网络配置",
    };
    Ok(outcome(auth_ok, token_ok, secret, details))
}

/// Follows up to [`TEST_MAX_REDIRECTS`] redirects, re-validating every hop.
async fn reachable(url: &str, domains: &[String], allow_benchmarking_ip: bool) -> bool {
    let Ok(mut current) = Url::parse(url) else {
        return false;
    };
    for hop in 0..=TEST_MAX_REDIRECTS {
        if check_endpoint(current.as_str(), domains, false).is_err() {
            return false;
        }
        let Ok((host, addrs)) = resolve_public(&current, allow_benchmarking_ip).await else {
            return false;
        };
        let mut builder = reqwest::Client::builder()
            .timeout(TEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy();
        if host.parse::<IpAddr>().is_err() {
            builder = builder.resolve_to_addrs(&host, &addrs);
        }
        let Ok(client) = builder.build() else {
            return false;
        };
        let request = client
            .get(current.clone())
            .header(reqwest::header::ACCEPT, "*/*")
            .header(
                reqwest::header::USER_AGENT,
                "Aether OAuth configuration tester",
            );
        let Ok(response) = request.send().await else {
            return false;
        };
        if !response.status().is_redirection() {
            return response.status().as_u16() < 500;
        }
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|location| current.join(location).ok());
        match next {
            Some(next) if hop < TEST_MAX_REDIRECTS => current = next,
            _ => return false,
        }
    }
    false
}

/// The host and its addresses, refusing private/reserved ones (LinuxDo's
/// fixed origin may resolve to benchmarking fake IPs behind some proxies).
async fn resolve_public(
    url: &Url,
    allow_benchmarking_ip: bool,
) -> Result<(String, Vec<SocketAddr>), ()> {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err(());
    }
    let host = url.host_str().ok_or(())?;
    let port = url.port_or_known_default().ok_or(())?;
    let addrs = match host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => aether_common::http::lookup_host_with_limits(
            host,
            port,
            aether_common::http::DEFAULT_DNS_LOOKUP_TIMEOUT,
        )
        .await
        .map_err(|_| ())?,
    };
    match public_addrs(url, &addrs, allow_benchmarking_ip) {
        true => Ok((host.to_string(), addrs)),
        false => Err(()),
    }
}

fn public_addrs(url: &Url, addrs: &[SocketAddr], allow_benchmarking_ip: bool) -> bool {
    let fixed_linuxdo = url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            h.trim_end_matches('.')
                .eq_ignore_ascii_case("connect.linux.do")
        })
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    !addrs.is_empty()
        && addrs.iter().all(|addr| {
            !aether_common::http::is_private_or_reserved_ip(addr.ip())
                || (allow_benchmarking_ip
                    && fixed_linuxdo
                    && aether_common::http::is_ipv4_benchmarking_fake_ip(addr.ip()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connectivity_test_refuses_loopback_before_connecting() {
        let url = Url::parse("https://127.0.0.1/oauth/token").expect("url");
        assert!(resolve_public(&url, false).await.is_err());
    }

    #[test]
    fn only_linuxdo_fixed_origin_may_resolve_to_benchmarking_addresses() {
        let fake = SocketAddr::from(([198, 18, 75, 234], 443));
        let loopback = SocketAddr::from(([127, 0, 0, 1], 443));
        let fixed = Url::parse("https://connect.linux.do/oauth2/token").expect("url");
        assert!(public_addrs(&fixed, &[fake], true));
        assert!(!public_addrs(&fixed, &[fake], false));
        assert!(!public_addrs(&fixed, &[fake, loopback], true));
        for raw in [
            "https://oauth.example.test/token",
            "https://connect.linux.do:8443/oauth2/token",
            "https://connect.linuxdo.org/oauth2/token",
            "https://connect.linux.do.evil.test/oauth2/token",
            "https://connect.linux.do/oauth2/token?tenant=unexpected",
        ] {
            let url = Url::parse(raw).expect("url");
            assert!(!public_addrs(&url, &[fake], true), "must not trust {raw}");
        }
    }

    #[test]
    fn endpoint_overrides_must_be_allow_listed_https_hosts() {
        let domains = vec!["example.com".to_string()];
        for (url, authorization, ok) in [
            ("https://auth.example.com/authorize", true, true),
            ("http://auth.example.com/authorize", false, false),
            ("https://1.2.3.4/authorize", false, false),
            ("https://user:pw@auth.example.com/", false, false),
            ("https://evil.test/authorize", false, false),
            (
                "https://auth.example.com/authorize?client_id=x",
                true,
                false,
            ),
            (
                "https://auth.example.com/authorize?client_id=x",
                false,
                true,
            ),
        ] {
            assert_eq!(
                check_endpoint(url, &domains, authorization).is_ok(),
                ok,
                "{url}"
            );
        }
    }
}
