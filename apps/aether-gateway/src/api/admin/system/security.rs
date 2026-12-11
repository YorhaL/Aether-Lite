//! `/api/admin/security/ip/{blacklist,whitelist}`: frontdoor IP access control.

use std::net::IpAddr;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use super::super::support::{bad_request, detail_response, not_found, AdminPath, AdminResult};
use super::super::{AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::attach_admin_audit_response;
use crate::AppState;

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

const INVALID_REQUEST_DETAIL: &str = "请求数据验证失败";

fn audited(
    response: Response,
    event: &'static str,
    action: &'static str,
    target_type: &'static str,
    target_id: &str,
) -> Response {
    attach_admin_audit_response(response, event, action, target_type, target_id)
}

fn path_ip(raw: &str) -> Option<String> {
    let value = raw.trim().trim_matches('/');
    (!value.is_empty()).then(|| value.to_string())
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

#[derive(Debug, serde::Deserialize)]
struct BlacklistAddRequest {
    ip_address: String,
    reason: String,
    #[serde(default)]
    ttl: Option<u64>,
}

async fn blacklist_add(State(state): State<AppState>, body: Bytes) -> AdminResult {
    let payload = match serde_json::from_slice::<BlacklistAddRequest>(&body) {
        Ok(value)
            if value.ip_address.trim().parse::<IpAddr>().is_ok()
                && !value.reason.trim().is_empty()
                && value.reason.trim().chars().count() <= 200
                && value.ttl.is_none_or(|ttl| ttl > 0) =>
        {
            value
        }
        _ => return Ok(bad_request(INVALID_REQUEST_DETAIL)),
    };
    let ip_address = payload.ip_address.trim();
    let reason = payload.reason.trim();
    if !state
        .add_admin_security_blacklist(ip_address, reason, payload.ttl)
        .await?
    {
        return Ok(detail_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "添加 IP 到黑名单失败（Redis 不可用）",
        ));
    }
    let ttl = payload.ttl.map_or_else(|| json!("永久"), |ttl| json!(ttl));
    Ok(audited(
        Json(json!({
            "success": true,
            "message": format!("IP {ip_address} 已加入黑名单"),
            "reason": reason,
            "ttl": ttl,
        }))
        .into_response(),
        "admin_security_blacklist_added",
        "add_security_blacklist_entry",
        "security_blacklist_entry",
        ip_address,
    ))
}

async fn blacklist_remove(
    State(state): State<AppState>,
    AdminPath(raw): AdminPath<String>,
) -> AdminResult {
    let Some(ip_address) = path_ip(&raw).filter(|value| value.parse::<IpAddr>().is_ok()) else {
        return Ok(bad_request("缺少 ip_address"));
    };
    if !state.remove_admin_security_blacklist(&ip_address).await? {
        return Ok(not_found(format!("IP {ip_address} 不在黑名单中")));
    }
    Ok(audited(
        Json(json!({
            "success": true,
            "message": format!("IP {ip_address} 已从黑名单移除"),
        }))
        .into_response(),
        "admin_security_blacklist_removed",
        "remove_security_blacklist_entry",
        "security_blacklist_entry",
        &ip_address,
    ))
}

async fn blacklist_stats(State(state): State<AppState>) -> AdminResult {
    let (available, total, error) = state.admin_security_blacklist_stats().await?;
    let mut payload = json!({ "available": available, "total": total });
    if let Some(error) = error {
        payload["error"] = json!(error);
    }
    Ok(audited(
        Json(payload).into_response(),
        "admin_security_blacklist_stats_viewed",
        "view_security_blacklist_stats",
        "security_blacklist",
        "global",
    ))
}

async fn blacklist_list(State(state): State<AppState>) -> AdminResult {
    let entries = state.list_admin_security_blacklist().await?;
    let total = entries.len();
    Ok(audited(
        Json(json!({ "items": entries, "total": total })).into_response(),
        "admin_security_blacklist_viewed",
        "view_security_blacklist",
        "security_blacklist",
        "global",
    ))
}

#[derive(Debug, serde::Deserialize)]
struct WhitelistAddRequest {
    ip_address: String,
}

async fn whitelist_add(State(state): State<AppState>, body: Bytes) -> AdminResult {
    let Ok(payload) = serde_json::from_slice::<WhitelistAddRequest>(&body) else {
        return Ok(bad_request(INVALID_REQUEST_DETAIL));
    };
    let ip_address = payload.ip_address.trim();
    if !is_ip_or_cidr(ip_address) || !state.add_admin_security_whitelist(ip_address).await? {
        return Ok(bad_request(
            "添加 IP 到白名单失败（无效的 IP 格式或 Redis 不可用）",
        ));
    }
    Ok(audited(
        Json(json!({
            "success": true,
            "message": format!("IP {ip_address} 已加入白名单"),
        }))
        .into_response(),
        "admin_security_whitelist_added",
        "add_security_whitelist_entry",
        "security_whitelist_entry",
        ip_address,
    ))
}

async fn whitelist_remove(
    State(state): State<AppState>,
    AdminPath(raw): AdminPath<String>,
) -> AdminResult {
    let Some(ip_address) = path_ip(&raw).filter(|value| is_ip_or_cidr(value)) else {
        return Ok(bad_request("缺少 ip_address"));
    };
    if !state.remove_admin_security_whitelist(&ip_address).await? {
        return Ok(not_found(format!("IP {ip_address} 不在白名单中")));
    }
    Ok(audited(
        Json(json!({
            "success": true,
            "message": format!("IP {ip_address} 已从白名单移除"),
        }))
        .into_response(),
        "admin_security_whitelist_removed",
        "remove_security_whitelist_entry",
        "security_whitelist_entry",
        &ip_address,
    ))
}

async fn whitelist_list(State(state): State<AppState>) -> AdminResult {
    let whitelist = state.list_admin_security_whitelist().await?;
    let total = whitelist.len();
    Ok(audited(
        Json(json!({ "whitelist": whitelist, "total": total })).into_response(),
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
