use crate::{AppState, GatewayError};
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::Duration;

pub(crate) const BLACKLIST_PREFIX: &str = "ip:blacklist:";
pub(crate) const WHITELIST_KEY: &str = "ip:whitelist";
const ADMIN_SECURITY_CACHE_TTL_MS_ENV: &str = "AETHER_GATEWAY_SECURITY_CACHE_TTL_MS";
const DEFAULT_ADMIN_SECURITY_CACHE_TTL_MS: u64 = 1_000;
const MAX_ADMIN_SECURITY_CACHE_TTL_MS: u64 = 30_000;
const ADMIN_SECURITY_WHITELIST_CACHE_KEY: &str = "rules";

static ADMIN_SECURITY_CACHE_TTL: LazyLock<Duration> = LazyLock::new(|| {
    let ttl_ms = std::env::var(ADMIN_SECURITY_CACHE_TTL_MS_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_ADMIN_SECURITY_CACHE_TTL_MS)
        .min(MAX_ADMIN_SECURITY_CACHE_TTL_MS);
    Duration::from_millis(ttl_ms)
});

fn admin_security_cache_ttl() -> Duration {
    *ADMIN_SECURITY_CACHE_TTL
}

impl AppState {
    pub(crate) async fn admin_security_ip_blacklisted(
        &self,
        ip_address: IpAddr,
    ) -> Result<bool, GatewayError> {
        let cache_key = ip_address.to_string();
        let runtime_key = format!("{BLACKLIST_PREFIX}{cache_key}");
        Ok(self
            .admin_security_blacklist_cache
            .get_or_load_once(cache_key, admin_security_cache_ttl(), || async {
                self.runtime_state
                    .kv_exists(&runtime_key)
                    .await
                    .map(Some)
                    .map_err(|err| GatewayError::Internal(err.to_string()))
            })
            .await?
            .unwrap_or(false))
    }

    pub(crate) async fn admin_security_ip_whitelisted(
        &self,
        ip_address: IpAddr,
    ) -> Result<bool, GatewayError> {
        let rules = self
            .admin_security_whitelist_cache
            .get_or_load_once(
                ADMIN_SECURITY_WHITELIST_CACHE_KEY.to_string(),
                admin_security_cache_ttl(),
                || async {
                    self.runtime_state
                        .set_members(WHITELIST_KEY)
                        .await
                        .map(Some)
                        .map_err(|err| GatewayError::Internal(err.to_string()))
                },
            )
            .await?
            .unwrap_or_default();
        Ok(rules
            .iter()
            .any(|rule| crate::handlers::shared::ip_rule_pattern_matches(rule.trim(), ip_address)))
    }

    /// Records an admin blacklist change so enforcement sees it without waiting for the cache TTL.
    pub(crate) fn remember_admin_security_blacklist(&self, ip_address: &str, blacklisted: bool) {
        if let Ok(ip_address) = ip_address.parse::<IpAddr>() {
            self.admin_security_blacklist_cache.insert(
                ip_address.to_string(),
                Some(blacklisted),
                admin_security_cache_ttl(),
            );
        }
    }
}
