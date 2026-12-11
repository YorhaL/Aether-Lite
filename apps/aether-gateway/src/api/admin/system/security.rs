//! `/api/admin/security/ip/{blacklist,whitelist}`: frontdoor IP access control,
//! stored in runtime state and enforced by `AppState::admin_security_ip_*`.

use std::net::IpAddr;
use std::time::Duration;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, JsonBody, Path};
use crate::handlers::shared::attach_admin_audit_response;
use crate::state::runtime::security::{BLACKLIST_PREFIX, WHITELIST_KEY};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("security_manage", kind, "admin:security")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const BLACKLIST: &str = "/api/admin/security/ip/blacklist/";
    const WHITELIST: &str = "/api/admin/security/ip/whitelist/";
    routes
        .get(BLACKLIST, spec("blacklist_list"), blacklist_list)
        .post(BLACKLIST, spec("blacklist_add"), blacklist_add)
        .get(
            "/api/admin/security/ip/blacklist/stats/",
            spec("blacklist_stats"),
            blacklist_stats,
        )
        // CIDR entries may arrive with a literal `/`, hence the catch-all segment.
        .delete(
            "/api/admin/security/ip/blacklist/{*ip_address}",
            spec("blacklist_remove"),
            blacklist_remove,
        )
        .get(WHITELIST, spec("whitelist_list"), whitelist_list)
        .post(WHITELIST, spec("whitelist_add"), whitelist_add)
        .delete(
            "/api/admin/security/ip/whitelist/{*ip_address}",
            spec("whitelist_remove"),
            whitelist_remove,
        )
}

const INVALID: &str = "请求数据验证失败";

fn audited(
    body: Value,
    event: &'static str,
    action: &'static str,
    kind: &'static str,
    id: &str,
) -> Response {
    attach_admin_audit_response(axum::Json(body).into_response(), event, action, kind, id)
}

fn runtime_error(error: impl std::fmt::Display) -> ApiError {
    GatewayError::Internal(error.to_string()).into()
}

fn is_ip_or_cidr(value: &str) -> bool {
    let value = value.trim();
    if value.parse::<IpAddr>().is_ok() {
        return true;
    }
    let Some((host, prefix)) = value.split_once('/') else {
        return false;
    };
    match (host.trim().parse::<IpAddr>(), prefix.trim().parse::<u8>()) {
        (Ok(IpAddr::V4(_)), Ok(prefix)) => prefix <= 32,
        (Ok(IpAddr::V6(_)), Ok(prefix)) => prefix <= 128,
        _ => false,
    }
}

/// The path's address when it passes `valid`.
fn path_ip(raw: &str, valid: impl Fn(&str) -> bool) -> ApiResult<String> {
    let value = raw.trim().trim_matches('/');
    match !value.is_empty() && valid(value) {
        true => Ok(value.to_owned()),
        false => Err(ApiError::bad_request("缺少 ip_address")),
    }
}

#[derive(Deserialize)]
struct BlacklistAdd {
    ip_address: String,
    reason: String,
    ttl: Option<u64>,
}

impl JsonBody for BlacklistAdd {
    const INVALID: &'static str = INVALID;
}

async fn blacklist_add(
    State(state): State<AppState>,
    Json(body): Json<BlacklistAdd>,
) -> ApiResult<Response> {
    let (ip_address, reason) = (body.ip_address.trim(), body.reason.trim());
    let valid = ip_address.parse::<IpAddr>().is_ok()
        && !reason.is_empty()
        && reason.chars().count() <= 200
        && body.ttl.is_none_or(|ttl| ttl > 0);
    if !valid {
        return Err(ApiError::bad_request(INVALID));
    }
    let key = format!("{BLACKLIST_PREFIX}{ip_address}");
    let ttl = body.ttl.map(Duration::from_secs);
    state
        .runtime_state
        .kv_set(&key, reason.to_owned(), ttl)
        .await
        .map_err(runtime_error)?;
    state.remember_admin_security_blacklist(ip_address, true);
    Ok(audited(
        json!({
            "success": true,
            "message": format!("IP {ip_address} 已加入黑名单"),
            "reason": reason,
            "ttl": body.ttl.map_or_else(|| json!("永久"), |ttl| json!(ttl)),
        }),
        "admin_security_blacklist_added",
        "add_security_blacklist_entry",
        "security_blacklist_entry",
        ip_address,
    ))
}

async fn blacklist_remove(
    State(state): State<AppState>,
    Path(raw): Path<String>,
) -> ApiResult<Response> {
    let ip_address = path_ip(&raw, |value| value.parse::<IpAddr>().is_ok())?;
    let key = format!("{BLACKLIST_PREFIX}{ip_address}");
    let removed = state
        .runtime_state
        .kv_delete(&key)
        .await
        .map_err(runtime_error)?;
    state.remember_admin_security_blacklist(&ip_address, false);
    if !removed {
        return Err(ApiError::not_found(format!("IP {ip_address} 不在黑名单中")));
    }
    Ok(audited(
        json!({ "success": true, "message": format!("IP {ip_address} 已从黑名单移除") }),
        "admin_security_blacklist_removed",
        "remove_security_blacklist_entry",
        "security_blacklist_entry",
        &ip_address,
    ))
}

async fn blacklist_keys(state: &AppState) -> ApiResult<Vec<String>> {
    let pattern = format!("{BLACKLIST_PREFIX}*");
    state
        .runtime_state
        .scan_keys(&pattern, 100)
        .await
        .map_err(runtime_error)
}

async fn blacklist_stats(State(state): State<AppState>) -> ApiResult<Response> {
    let total = blacklist_keys(&state).await?.len();
    Ok(audited(
        json!({ "available": true, "total": total }),
        "admin_security_blacklist_stats_viewed",
        "view_security_blacklist_stats",
        "security_blacklist",
        "global",
    ))
}

#[derive(Serialize)]
struct BlacklistEntry {
    ip_address: String,
    reason: String,
    ttl_seconds: Option<i64>,
}

async fn blacklist_list(State(state): State<AppState>) -> ApiResult<Response> {
    let runtime = &state.runtime_state;
    let mut items = Vec::new();
    for full_key in blacklist_keys(&state).await? {
        let key = runtime.strip_namespace(&full_key);
        let Some(reason) = runtime.kv_get(key).await.map_err(runtime_error)? else {
            continue;
        };
        let ttl_seconds = runtime.kv_ttl_seconds(key).await.map_err(runtime_error)?;
        items.push(BlacklistEntry {
            ip_address: key.strip_prefix(BLACKLIST_PREFIX).unwrap_or(key).to_owned(),
            reason,
            ttl_seconds: ttl_seconds.filter(|ttl| *ttl >= 0),
        });
    }
    items.sort_by(|a, b| a.ip_address.cmp(&b.ip_address));
    Ok(audited(
        json!({ "total": items.len(), "items": items }),
        "admin_security_blacklist_viewed",
        "view_security_blacklist",
        "security_blacklist",
        "global",
    ))
}

#[derive(Deserialize)]
struct WhitelistAdd {
    ip_address: String,
}

impl JsonBody for WhitelistAdd {
    const INVALID: &'static str = INVALID;
}

async fn whitelist_add(
    State(state): State<AppState>,
    Json(body): Json<WhitelistAdd>,
) -> ApiResult<Response> {
    let ip_address = body.ip_address.trim();
    if !is_ip_or_cidr(ip_address) {
        return Err(ApiError::bad_request(
            "添加 IP 到白名单失败（无效的 IP 格式或 Redis 不可用）",
        ));
    }
    state
        .runtime_state
        .set_add(WHITELIST_KEY, ip_address)
        .await
        .map_err(runtime_error)?;
    state.admin_security_whitelist_cache.clear();
    Ok(audited(
        json!({ "success": true, "message": format!("IP {ip_address} 已加入白名单") }),
        "admin_security_whitelist_added",
        "add_security_whitelist_entry",
        "security_whitelist_entry",
        ip_address,
    ))
}

async fn whitelist_remove(
    State(state): State<AppState>,
    Path(raw): Path<String>,
) -> ApiResult<Response> {
    let ip_address = path_ip(&raw, is_ip_or_cidr)?;
    let removed = state
        .runtime_state
        .set_remove(WHITELIST_KEY, &ip_address)
        .await
        .map_err(runtime_error)?;
    state.admin_security_whitelist_cache.clear();
    if !removed {
        return Err(ApiError::not_found(format!("IP {ip_address} 不在白名单中")));
    }
    Ok(audited(
        json!({ "success": true, "message": format!("IP {ip_address} 已从白名单移除") }),
        "admin_security_whitelist_removed",
        "remove_security_whitelist_entry",
        "security_whitelist_entry",
        &ip_address,
    ))
}

async fn whitelist_list(State(state): State<AppState>) -> ApiResult<Response> {
    let whitelist = state
        .runtime_state
        .set_members(WHITELIST_KEY)
        .await
        .map_err(runtime_error)?;
    Ok(audited(
        json!({ "total": whitelist.len(), "whitelist": whitelist }),
        "admin_security_whitelist_viewed",
        "view_security_whitelist",
        "security_whitelist",
        "global",
    ))
}

#[cfg(test)]
mod tests {
    use super::is_ip_or_cidr;

    #[test]
    fn validates_ip_and_cidr_entries() {
        for valid in ["10.0.0.1", "10.0.0.0/8", "::1", "2001:db8::/32"] {
            assert!(is_ip_or_cidr(valid), "{valid}");
        }
        for invalid in ["", "10.0.0.0/33", "::/129", "host.example", "10.0.0.1/x"] {
            assert!(!is_ip_or_cidr(invalid), "{invalid}");
        }
    }
}
