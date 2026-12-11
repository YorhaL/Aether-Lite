//! System settings and key/value configuration: `/api/admin/system/{version,
//! aws-regions,stats,settings,configs,api-formats,smtp/test}`.
//!
//! Most keys live in `system_configs`; the system admission limits
//! (`rate_limit_per_minute`, `daily_usage_limit_usd`, `concurrent_limit`) are
//! presented as config keys but stored in the system admission policy.

use std::collections::{BTreeSet, HashMap};

use aether_db::repository::admission::{
    AdmissionPolicyDocument, AdmissionScopeKind, SYSTEM_ADMISSION_POLICY_SUBJECT,
};
use aether_db::system::SystemConfigEntry;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use regex::Regex;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};

use super::super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, JsonBody, Path};
use crate::email_delivery::{probe_smtp_connection, system_config_u16, SmtpDeliveryConfig};
use crate::handlers::shared::{
    attach_admin_audit_response, build_admin_usage_counter_health_payload,
    decrypt_or_migrate_smtp_password, encrypt_smtp_password, smtp_password_binding,
    system_config_bool, system_config_string,
};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const SETTINGS: &str = "/api/admin/system/settings";
    const CONFIG: &str = "/api/admin/system/configs/{config_key}";
    routes
        .get("/api/admin/system/version", spec("version"), version)
        .get(
            "/api/admin/system/aws-regions",
            spec("aws_regions"),
            aws_regions,
        )
        .get("/api/admin/system/stats", spec("stats"), stats)
        .get(
            "/api/admin/system/api-formats",
            spec("api_formats"),
            api_formats,
        )
        .get(SETTINGS, spec("settings_get"), get_settings)
        .put(SETTINGS, spec("settings_set"), set_settings)
        .get(
            "/api/admin/system/configs/",
            spec("configs_list"),
            list_configs,
        )
        .get(CONFIG, spec("config_get"), get_config)
        .put(CONFIG, spec("config_set"), set_config)
        .delete(CONFIG, spec("config_delete"), delete_config)
        .post("/api/admin/system/smtp/test", spec("smtp_test"), smtp_test)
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

// ---- static catalogs -----------------------------------------------------

const AWS_REGIONS: &[&str] = &[
    "af-south-1",
    "ap-east-1",
    "ap-northeast-1",
    "ap-northeast-2",
    "ap-northeast-3",
    "ap-south-1",
    "ap-south-2",
    "ap-southeast-1",
    "ap-southeast-2",
    "ap-southeast-3",
    "ap-southeast-4",
    "ca-central-1",
    "ca-west-1",
    "eu-central-1",
    "eu-central-2",
    "eu-north-1",
    "eu-south-1",
    "eu-south-2",
    "eu-west-1",
    "eu-west-2",
    "eu-west-3",
    "il-central-1",
    "me-central-1",
    "me-south-1",
    "sa-east-1",
    "us-east-1",
    "us-east-2",
    "us-west-1",
    "us-west-2",
];

/// `(value, label, default_path, aliases)`
const API_FORMATS: &[(&str, &str, &str, &[&str])] = &[
    (
        "openai:chat",
        "OpenAI Chat",
        "/v1/chat/completions",
        &["openai", "openai_compatible"],
    ),
    (
        "openai:responses",
        "OpenAI Responses",
        "/v1/responses",
        &["responses"],
    ),
    (
        "openai:responses:compact",
        "OpenAI Responses Compact",
        "/v1/responses/compact",
        &["responses_compact"],
    ),
    ("openai:realtime", "OpenAI Realtime", "/v1/realtime", &[]),
    (
        "openai:search",
        "OpenAI Search",
        "/v1/alpha/search",
        &["openai_search", "search"],
    ),
    (
        "openai:embedding",
        "OpenAI Embedding",
        "/v1/embeddings",
        &["openai_embedding", "embeddings"],
    ),
    (
        "openai:rerank",
        "OpenAI Rerank",
        "/v1/rerank",
        &["openai_rerank", "rerank"],
    ),
    (
        "openai:image",
        "OpenAI Image",
        "/v1/images/generations",
        &["openai_image", "images"],
    ),
    (
        "claude:messages",
        "Claude Messages",
        "/v1/messages",
        &["claude", "claude_compatible"],
    ),
    (
        "gemini:generate_content",
        "Gemini Generate Content",
        "/v1beta/models/{model}:{action}",
        &["gemini", "google", "vertex"],
    ),
    (
        "gemini:interactions",
        "Gemini Interactions",
        "/v1/interactions",
        &["gemini_interactions", "interactions"],
    ),
    (
        "gemini:embedding",
        "Gemini Embedding",
        "/v1beta/models/{model}:{action}",
        &["gemini_embedding"],
    ),
];

async fn version() -> Json<Value> {
    let version = option_env!("AETHER_BUILD_VERSION")
        .filter(|version| !version.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    Json(json!({ "version": version }))
}

async fn aws_regions() -> Json<Value> {
    Json(json!({ "regions": AWS_REGIONS }))
}

async fn api_formats() -> Json<Value> {
    let formats = API_FORMATS.iter().map(|(value, label, default_path, aliases)| {
        json!({ "value": value, "label": label, "default_path": default_path, "aliases": aliases })
    });
    Json(json!({ "formats": formats.collect::<Vec<_>>() }))
}

async fn stats(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let providers = state
        .list_provider_catalog_providers(false)
        .await
        .unwrap_or_default();
    let active_providers = providers
        .iter()
        .filter(|provider| provider.is_active)
        .count();
    let stats = state.db()?.system().stats().await?;
    let usage_counter = state
        .read_cached_usage_counter_health()
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    Ok(Json(json!({
        "users": { "total": stats.total_users, "active": stats.active_users },
        "providers": { "total": providers.len(), "active": active_providers },
        "api_keys": stats.total_api_keys,
        "requests": stats.total_requests,
        "usage_counter": build_admin_usage_counter_health_payload(&usage_counter, now),
    })))
}

// ---- settings ------------------------------------------------------------

const PASSWORD_POLICIES: [&str; 3] = ["weak", "medium", "strong"];

async fn get_settings(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let read = |key| state.read_system_config_json_value(key);
    let default_provider = match system_config_string(read("default_provider").await?.as_ref()) {
        Some(name) => Some(name),
        None => state
            .list_provider_catalog_providers(false)
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|provider| provider.is_active)
            .map(|provider| provider.name),
    };
    let password_policy_level = system_config_string(read("password_policy_level").await?.as_ref())
        .filter(|level| PASSWORD_POLICIES.contains(&level.as_str()))
        .unwrap_or_else(|| "weak".into());
    Ok(Json(json!({
        "default_provider": default_provider,
        "default_model": system_config_string(read("default_model").await?.as_ref()),
        "enable_usage_tracking": system_config_bool(read("enable_usage_tracking").await?.as_ref(), true),
        "password_policy_level": password_policy_level,
    })))
}

/// Present fields deserialize as `T` (so `null` only passes where `T` accepts it);
/// absent fields stay `None`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct SettingsUpdate {
    #[serde(default, deserialize_with = "present")]
    default_provider: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    default_model: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    enable_usage_tracking: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    password_policy_level: Option<String>,
}

impl JsonBody for SettingsUpdate {
    const INVALID: &'static str = INVALID;
}

/// Trimmed; blank means unset.
fn non_blank(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

async fn set_settings(
    State(state): State<AppState>,
    Json(update): Json<SettingsUpdate>,
) -> ApiResult<Response> {
    let password_policy_level = update
        .password_policy_level
        .map(|level| level.trim().to_owned());
    if password_policy_level
        .as_ref()
        .is_some_and(|level| !PASSWORD_POLICIES.contains(&level.as_str()))
    {
        return Err(ApiError::bad_request(INVALID));
    }
    if let Some(provider) = update.default_provider.map(non_blank) {
        let description = match &provider {
            Some(name) => {
                let providers = state
                    .list_provider_catalog_providers(false)
                    .await
                    .unwrap_or_default();
                if !providers.iter().any(|p| p.is_active && &p.name == name) {
                    return Err(ApiError::bad_request(format!(
                        "提供商 '{name}' 不存在或未启用"
                    )));
                }
                Some("系统默认提供商，当用户未设置个人提供商时使用")
            }
            None => None,
        };
        state
            .upsert_system_config_json_value("default_provider", &json!(provider), description)
            .await?;
    }
    let writes = [
        (
            "default_model",
            update.default_model.map(|model| json!(non_blank(model))),
        ),
        (
            "enable_usage_tracking",
            update.enable_usage_tracking.map(Value::Bool),
        ),
        (
            "password_policy_level",
            password_policy_level.map(Value::String),
        ),
    ];
    for (key, value) in writes {
        if let Some(value) = value {
            state
                .upsert_system_config_json_value(key, &value, None)
                .await?;
        }
    }
    Ok(audited(
        json!({ "message": "系统设置更新成功" }),
        "admin_system_settings_updated",
        "update_system_settings",
        "system_settings",
        "global",
    ))
}

// ---- configs -------------------------------------------------------------

const REQUEST_RECORD_LEVEL_KEY: &str = "request_record_level";
const LEGACY_REQUEST_LOG_LEVEL_KEY: &str = "request_log_level";
const COMPACT_BASE64_IMAGES_KEY: &str = "request_record_compact_base64_images";
const MAX_BODY_SIZE_KB_KEY: &str = "request_record_max_body_size_kb";
const MAX_BODY_SIZE_KB: u64 = 1_048_576;
const PII_RULES_KEY: &str = "module.chat_pii_redaction.rules";
const ADMISSION_KEYS: [&str; 3] = [
    "rate_limit_per_minute",
    "daily_usage_limit_usd",
    "concurrent_limit",
];

/// Trims the key and maps the legacy `request_log_level` alias to `request_record_level`.
pub(crate) fn normalize_key(key: &str) -> String {
    let key = key.trim();
    match key.eq_ignore_ascii_case(LEGACY_REQUEST_LOG_LEVEL_KEY) {
        true => REQUEST_RECORD_LEVEL_KEY.into(),
        false => key.into(),
    }
}

/// Secret keys: stored encrypted, never returned.
pub(crate) fn is_sensitive(key: &str) -> bool {
    key.eq_ignore_ascii_case("smtp_password")
}

fn is_admission_key(key: &str) -> bool {
    ADMISSION_KEYS.contains(&key)
}

fn default_value(key: &str) -> Option<Value> {
    Some(match key {
        "site_name" | "smtp_from_name" => json!("Aether Lite"),
        "site_subtitle" => json!("AI Gateway"),
        "default_user_initial_balance_usd" => json!(10.0),
        "daily_usage_limit_usd" => json!(0.0),
        "rate_limit_per_minute"
        | "concurrent_limit"
        | MAX_BODY_SIZE_KB_KEY
        | "max_request_body_size"
        | "max_response_body_size" => json!(0),
        "password_policy_level" => json!("weak"),
        REQUEST_RECORD_LEVEL_KEY => json!("basic"),
        "sensitive_headers" => {
            json!([
                "authorization",
                "x-api-key",
                "api-key",
                "cookie",
                "set-cookie"
            ])
        }
        "detail_log_retention_days" => json!(7),
        "compressed_log_retention_days" | "request_candidates_retention_days" => json!(30),
        "header_retention_days" => json!(90),
        "log_retention_days" => json!(365),
        "cleanup_batch_size" => json!(1000),
        "request_candidates_cleanup_batch_size" => json!(5000),
        "provider_checkin_time" => json!("01:05"),
        "email_suffix_mode" => json!("none"),
        "email_suffix_list" => json!([]),
        "enable_auto_cleanup"
        | "enable_provider_checkin"
        | "enable_db_maintenance"
        | "smtp_use_tls" => json!(true),
        COMPACT_BASE64_IMAGES_KEY
        | "auto_delete_expired_keys"
        | "cyber_continue_failover"
        | "enable_model_directives"
        | "smtp_use_ssl"
        | "module.chat_pii_redaction.enabled" => {
            json!(false)
        }
        // Failover after a provider-side Cyber policy refusal is an explicit opt-in.
        "model_directives" => aether_ai::formats::default_model_directives_config(),
        "smtp_host" | "smtp_user" | "smtp_password" | "smtp_from_email" => Value::Null,
        "smtp_port" => json!(587),
        PII_RULES_KEY => default_pii_rules(),
        "module.chat_pii_redaction.cache_ttl_seconds" => json!(300),
        "module.chat_pii_redaction.placeholder_prefix" => json!("AETHER"),
        _ => return None,
    })
}

fn default_pii_rules() -> Value {
    const RULES: &[(&str, &str, &str)] = &[
        (
            "email",
            "邮箱",
            r"(?i)[A-Z0-9._%+-]{1,64}@[A-Z0-9.-]{1,253}\.[A-Z]{2,63}",
        ),
        (
            "cn_phone",
            "手机号",
            r"(?:\+?86[- ]?)?(?:1[3-9]\d[- ]?\d{4}[- ]?\d{4}|0\d{2,3}[- ]\d{7,8}(?:-\d{1,6})?)",
        ),
        ("global_phone", "国际号码", r"\+[1-9]\d(?:[ -]?\d){6,13}\d"),
        ("cn_id", "身份证号", r"(?i)\b\d{17}[\dX]\b"),
        ("payment_card", "银行卡号", r"\b(?:\d[ -]?){12,18}\d\b"),
        ("ipv4", "IPv4", r"\b(?:\d{1,3}\.){3}\d{1,3}\b"),
        (
            "ipv6",
            "IPv6",
            r"\b(?:[0-9A-Fa-f]{1,4}:){2,7}[0-9A-Fa-f:.]{1,39}\b",
        ),
        (
            "api_key",
            "API Key",
            r"\b(?:sk-(?:proj-)?[A-Za-z0-9_-]{20,}|sk-ant-[A-Za-z0-9_-]{20,}|(?:gh[pousr]_[A-Za-z0-9_]{30,}|github_pat_[A-Za-z0-9_]{30,})|xox[baprs]-[A-Za-z0-9-]{20,}|(?:AKIA|ASIA)[0-9A-Z]{16}|[A-Za-z0-9_-]{32,})\b",
        ),
        (
            "access_token",
            "Access Token",
            r#"(?i)\baccess[_-]?token\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#,
        ),
        (
            "secret_key",
            "Secret Key",
            r#"(?i)\bsecret[_-]?key\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#,
        ),
        (
            "bearer_token",
            "Bearer Token",
            r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{20,}",
        ),
        (
            "jwt",
            "JWT",
            r"\b[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b",
        ),
    ];
    RULES
        .iter()
        .map(|(id, name, pattern)| {
            json!({ "id": id, "name": name, "pattern": pattern, "enabled": true,
                    "features": { "validator": id }, "system": true })
        })
        .collect()
}

/// Validates the PII rules, normalizing each to `{id, name, pattern, enabled, system, features}`.
fn normalize_pii_rules(value: &Value) -> Option<Value> {
    let text = |rule: &Map<String, Value>, field| {
        rule.get(field)?
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let mut rules = Vec::new();
    for rule in value.as_array()? {
        let rule = rule.as_object()?;
        let pattern = text(rule, "pattern")?;
        Regex::new(&pattern).ok()?;
        let mut features = match rule.get("features") {
            Some(Value::Object(features)) => features.clone(),
            Some(Value::Null) | None => Map::new(),
            Some(_) => return None,
        };
        // The legacy `kind` field names the validator when `features` does not.
        if !features.contains_key("validator") {
            match rule.get("kind") {
                Some(Value::String(kind)) if !kind.trim().is_empty() => {
                    features.insert("validator".into(), json!(kind.trim()));
                }
                Some(Value::String(_) | Value::Null) | None => {}
                Some(_) => return None,
            }
        }
        match features.get("validator") {
            Some(Value::String(validator)) if !validator.trim().is_empty() => {
                let validator = validator.trim().to_owned();
                features.insert("validator".into(), json!(validator));
            }
            Some(Value::String(_) | Value::Null) => {
                features.remove("validator");
            }
            Some(_) => return None,
            None => {}
        }
        rules.push(json!({
            "id": text(rule, "id")?,
            "name": text(rule, "name")?,
            "pattern": pattern,
            "enabled": rule.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            "system": rule.get("system").and_then(Value::as_bool).unwrap_or(false),
            "features": features,
        }));
    }
    Some(Value::Array(rules))
}

/// A model-directive suffix: non-blank, no leading/trailing `-`, unique ignoring case.
fn unique_suffix(seen: &mut BTreeSet<String>, suffix: &str) -> bool {
    let suffix = suffix.trim();
    !suffix.is_empty()
        && !suffix.starts_with('-')
        && !suffix.ends_with('-')
        && seen.insert(suffix.to_ascii_lowercase())
}

fn model_directives_valid(value: &Value) -> Option<()> {
    let reasoning = value.as_object()?.get("reasoning_effort")?.as_object()?;
    let is_flag = |config: &Map<String, Value>| config.get("enabled").is_none_or(Value::is_boolean);
    if !is_flag(reasoning) {
        return None;
    }
    let Some(api_formats) = reasoning.get("api_formats") else {
        return Some(());
    };
    let mut formats = BTreeSet::new();
    for (api_format, config) in api_formats.as_object()? {
        let canonical = aether_ai::formats::normalize_api_format_alias(api_format);
        if api_format.trim().is_empty() || !formats.insert(canonical) {
            return None;
        }
        if config.is_boolean() {
            continue;
        }
        let config = config.as_object()?;
        if !is_flag(config) {
            return None;
        }
        if let Some(suffixes) = config.get("suffixes") {
            let mut seen = BTreeSet::new();
            for suffix in suffixes.as_array()? {
                unique_suffix(&mut seen, suffix.as_str()?).then_some(())?;
            }
        }
        if let Some(mappings) = config.get("mappings") {
            let mut seen = BTreeSet::new();
            for (suffix, mapping) in mappings.as_object()? {
                (unique_suffix(&mut seen, suffix) && mapping.is_object()).then_some(())?;
            }
        }
    }
    Some(())
}

fn normalize_placeholder_prefix(raw: &str) -> Option<String> {
    let value = raw.trim();
    let valid = !value.is_empty()
        && value.len() <= 32
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    valid.then(|| value.to_ascii_uppercase())
}

/// Validates and normalizes `value` for `key`; `null` resets keys with a typed default.
fn normalize_value(key: &str, value: Value) -> ApiResult<Value> {
    const TYPED: &[&str] = &[
        "password_policy_level",
        "enable_model_directives",
        "cyber_continue_failover",
        COMPACT_BASE64_IMAGES_KEY,
        MAX_BODY_SIZE_KB_KEY,
        "model_directives",
        "module.chat_pii_redaction.enabled",
        PII_RULES_KEY,
        "module.chat_pii_redaction.cache_ttl_seconds",
        "module.chat_pii_redaction.placeholder_prefix",
    ];
    let invalid = || ApiError::bad_request(INVALID);
    let value = match key {
        _ if !TYPED.contains(&key) => value,
        _ if value.is_null() => default_value(key).unwrap_or(Value::Null),
        "password_policy_level" => match value.as_str().map(str::trim) {
            Some(level) if PASSWORD_POLICIES.contains(&level) => json!(level),
            _ => return Err(invalid()),
        },
        MAX_BODY_SIZE_KB_KEY => json!(value
            .as_u64()
            .filter(|kb| *kb <= MAX_BODY_SIZE_KB)
            .ok_or_else(invalid)?),
        "model_directives" => match model_directives_valid(&value) {
            Some(()) => value,
            None => return Err(ApiError::bad_request("模型后缀参数配置格式无效")),
        },
        PII_RULES_KEY => normalize_pii_rules(&value).ok_or_else(invalid)?,
        "module.chat_pii_redaction.cache_ttl_seconds" => {
            json!(value
                .as_u64()
                .filter(|ttl| matches!(ttl, 300 | 3600))
                .ok_or_else(invalid)?)
        }
        "module.chat_pii_redaction.placeholder_prefix" => {
            json!(value
                .as_str()
                .and_then(normalize_placeholder_prefix)
                .ok_or_else(invalid)?)
        }
        _ => json!(value.as_bool().ok_or_else(invalid)?),
    };
    if is_sensitive(key) && !matches!(value, Value::Null | Value::String(_)) {
        return Err(invalid());
    }
    Ok(value)
}

/// A validated config write.
pub(crate) struct ConfigUpdate {
    pub(crate) key: String,
    pub(crate) value: Value,
    pub(crate) description: Option<String>,
}

impl ConfigUpdate {
    pub(crate) fn parse(
        requested_key: &str,
        value: Value,
        description: Option<String>,
    ) -> ApiResult<Self> {
        let key = normalize_key(requested_key);
        let value = normalize_value(&key, value)?;
        let description = description.map(|description| description.trim().to_owned());
        Ok(Self {
            key,
            value,
            description,
        })
    }
}

#[derive(Deserialize)]
struct ConfigBody {
    #[serde(default)]
    value: Value,
    description: Option<String>,
}

impl JsonBody for ConfigBody {
    const INVALID: &'static str = INVALID;
}

async fn admission_document(state: &AppState) -> ApiResult<AdmissionPolicyDocument> {
    let kind = AdmissionScopeKind::System;
    let document = state
        .data
        .scoped_admission_document(kind, SYSTEM_ADMISSION_POLICY_SUBJECT);
    Ok(document
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?)
}

async fn store_admission_document(
    state: &AppState,
    document: &AdmissionPolicyDocument,
) -> ApiResult<()> {
    let kind = AdmissionScopeKind::System;
    let store =
        state
            .data
            .store_scoped_admission_document(kind, SYSTEM_ADMISSION_POLICY_SUBJECT, document);
    store
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    state.invalidate_auth_context_cache();
    Ok(())
}

fn admission_value(document: &AdmissionPolicyDocument, key: &str) -> Option<Value> {
    match key {
        "rate_limit_per_minute" => document.requests_per_minute().map(Value::from),
        "daily_usage_limit_usd" => document.daily_usage_limit_usd().map(Value::from),
        "concurrent_limit" => document.concurrent_requests().map(Value::from),
        _ => None,
    }
}

/// `document` with the admission rule behind `key` set to `value` (or removed).
fn with_admission_value(
    document: AdmissionPolicyDocument,
    key: &str,
    value: Option<&Value>,
) -> AdmissionPolicyDocument {
    let limit = value
        .and_then(Value::as_u64)
        .and_then(|limit| u32::try_from(limit).ok());
    match key {
        "rate_limit_per_minute" => document.with_requests_per_minute(limit),
        "daily_usage_limit_usd" => {
            document.with_daily_usage_limit_usd(value.and_then(Value::as_f64))
        }
        _ => document.with_concurrent_requests(limit),
    }
}

/// Admission limits accept numbers or numeric strings.
fn normalize_admission_value(key: &str, value: &Value) -> Result<Value, String> {
    let text = value.as_str().map(str::trim);
    if key == "daily_usage_limit_usd" {
        return value
            .as_f64()
            .or_else(|| text?.parse().ok())
            .filter(|limit: &f64| limit.is_finite() && *limit >= 0.0)
            .map(Value::from)
            .ok_or_else(|| "daily_usage_limit_usd 必须是大于等于 0 的有限数值".into());
    }
    value
        .as_u64()
        .or_else(|| text?.parse().ok())
        .and_then(|limit| u32::try_from(limit).ok())
        .map(Value::from)
        .ok_or_else(|| format!("{key} 必须是 0 到 4294967295 之间的整数"))
}

/// Every stored entry, with the admission limits merged in from their policy.
pub(crate) async fn list_entries(state: &AppState) -> ApiResult<Vec<SystemConfigEntry>> {
    let mut entries = state.data.list_system_config_entries().await?;
    entries.retain(|entry| !is_admission_key(&entry.key));
    let document = admission_document(state).await?;
    entries.extend(ADMISSION_KEYS.iter().filter_map(|key| {
        Some(SystemConfigEntry {
            key: (*key).into(),
            value: admission_value(&document, key)?,
            description: None,
            updated_at: None,
        })
    }));
    Ok(entries)
}

/// Whether a secret value counts as configured.
fn is_set(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.trim().is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

async fn list_configs(State(state): State<AppState>) -> ApiResult<Json<Vec<Value>>> {
    let entries = list_entries(&state).await?;
    // A legacy alias is hidden when its canonical key is stored as well.
    let canonical = entries
        .iter()
        .filter(|entry| entry.key.eq_ignore_ascii_case(&normalize_key(&entry.key)))
        .map(|entry| entry.key.to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    let items = entries.into_iter().filter_map(|mut entry| {
        let key = normalize_key(&entry.key);
        if !entry.key.eq_ignore_ascii_case(&key) && canonical.contains(&key.to_ascii_lowercase()) {
            return None;
        }
        let secret = is_sensitive(&key).then(|| is_set(&entry.value));
        entry.key = key;
        if secret.is_some() {
            entry.value = Value::Null;
        }
        let mut item = json!(entry);
        if let Some(is_set) = secret {
            item["is_set"] = json!(is_set);
        }
        Some(item)
    });
    Ok(Json(items.collect()))
}

async fn get_config(
    State(state): State<AppState>,
    Path(requested): Path<String>,
) -> ApiResult<Json<Value>> {
    let requested = requested.trim();
    let key = normalize_key(requested);
    let value = match is_admission_key(&key) {
        true => admission_value(&admission_document(&state).await?, &key),
        false => state.read_system_config_json_value(&key).await?,
    };
    let Some(value) = value.or_else(|| default_value(&key)) else {
        return Err(ApiError::not_found(format!("配置项 '{requested}' 不存在")));
    };
    Ok(Json(match is_sensitive(&key) {
        true => json!({ "key": requested, "value": null, "is_set": is_set(&value) }),
        false => json!({ "key": requested, "value": value }),
    }))
}

/// Applies a config write and returns the API view of the stored entry.
pub(crate) async fn apply_update(state: &AppState, update: ConfigUpdate) -> ApiResult<Value> {
    let ConfigUpdate {
        key,
        mut value,
        description,
    } = update;
    if is_admission_key(&key) {
        let value = normalize_admission_value(&key, &value).map_err(ApiError::bad_request)?;
        let document = with_admission_value(admission_document(state).await?, &key, Some(&value));
        store_admission_document(state, &document).await?;
        return Ok(
            json!({ "key": key, "value": value, "description": description, "updated_at": null }),
        );
    }
    if is_sensitive(&key) {
        if let Some(password) = value.as_str().filter(|raw| !raw.is_empty()) {
            let binding = smtp_binding(&saved_smtp_config(state).await?).ok_or_else(|| {
                ApiError::bad_request("保存 SMTP 密码前必须先配置有效的 smtp_host 和 smtp_user")
            })?;
            let encrypted = encrypt_smtp_password(state, &binding, password)
                .ok_or_else(|| ApiError::unavailable("系统配置写入需要可用的加密密钥"))?;
            value = json!(encrypted);
        }
    }
    let mut entry = state
        .upsert_system_config_entry(&key, &value, description.as_deref())
        .await?;
    if is_sensitive(&key) {
        entry.value = json!("********");
    }
    Ok(json!(entry))
}

async fn set_config(
    State(state): State<AppState>,
    Path(requested): Path<String>,
    Json(body): Json<ConfigBody>,
) -> ApiResult<Response> {
    let update = ConfigUpdate::parse(&requested, body.value, body.description)?;
    Ok(audited(
        apply_update(&state, update).await?,
        "admin_system_config_updated",
        "update_system_config",
        "system_config",
        &requested,
    ))
}

async fn delete_config(
    State(state): State<AppState>,
    Path(requested): Path<String>,
) -> ApiResult<Response> {
    let key = normalize_key(&requested);
    let mut keys = vec![key.as_str()];
    if key == REQUEST_RECORD_LEVEL_KEY {
        keys.push(LEGACY_REQUEST_LOG_LEVEL_KEY);
    }
    let mut deleted = false;
    for key in keys {
        if is_admission_key(key) {
            let document = admission_document(&state).await?;
            if admission_value(&document, key).is_some() {
                store_admission_document(&state, &with_admission_value(document, key, None))
                    .await?;
                deleted = true;
            }
        } else {
            deleted |= state.delete_system_config_value(key).await?;
        }
    }
    if !deleted {
        return Err(ApiError::not_found(format!("配置项 '{requested}' 不存在")));
    }
    Ok(audited(
        json!({ "message": format!("配置项 '{}' 已删除", requested.trim()) }),
        "admin_system_config_deleted",
        "delete_system_config",
        "system_config",
        &requested,
    ))
}

// ---- SMTP test -----------------------------------------------------------

const SMTP_KEYS: [&str; 8] = [
    "smtp_host",
    "smtp_port",
    "smtp_user",
    "smtp_password",
    "smtp_use_tls",
    "smtp_use_ssl",
    "smtp_from_email",
    "smtp_from_name",
];

type SmtpValues = HashMap<&'static str, Value>;

async fn saved_smtp_config(state: &AppState) -> ApiResult<SmtpValues> {
    let mut saved = HashMap::new();
    for key in SMTP_KEYS {
        if let Some(value) = state.read_system_config_json_value(key).await? {
            saved.insert(key, value);
        }
    }
    Ok(saved)
}

/// The transport a stored SMTP password is bound to.
fn smtp_binding(config: &SmtpValues) -> Option<crate::handlers::shared::SmtpPasswordBinding> {
    smtp_password_binding(
        &system_config_string(config.get("smtp_host"))?,
        system_config_u16(config.get("smtp_port"), 587),
        system_config_string(config.get("smtp_user")).as_deref(),
        system_config_bool(config.get("smtp_use_tls"), true),
        system_config_bool(config.get("smtp_use_ssl"), false),
    )
}

/// Connection errors in the administrator's language: `(all of these fragments, message)`.
const SMTP_ERRORS: &[(&[&str], &str)] = &[
    (
        &["username and password not accepted"],
        "用户名或密码错误，请检查 SMTP 凭据",
    ),
    (&["authentication failed"], "认证失败，请检查用户名和密码"),
    (&["auth", "535"], "认证失败，请检查用户名和密码"),
    (&["invalid credentials"], "凭据无效，请检查用户名和密码"),
    (&["badcredentials"], "凭据无效，请检查用户名和密码"),
    (
        &["smtp auth extension is not supported"],
        "服务器不支持认证，请尝试使用 TLS 或 SSL 加密",
    ),
    (
        &["connection refused"],
        "连接被拒绝，请检查服务器地址和端口",
    ),
    (&["os error 61"], "连接被拒绝，请检查服务器地址和端口"),
    (&["timed out"], "连接超时，请检查网络或服务器地址"),
    (
        &["name or service not known"],
        "无法解析服务器地址，请检查 SMTP 服务器地址",
    ),
    (
        &["getaddrinfo failed"],
        "无法解析服务器地址，请检查 SMTP 服务器地址",
    ),
    (
        &["nodename nor servname provided"],
        "无法解析服务器地址，请检查 SMTP 服务器地址",
    ),
    (
        &["failed to lookup address information"],
        "无法解析服务器地址，请检查 SMTP 服务器地址",
    ),
    (&["network is unreachable"], "网络不可达，请检查网络连接"),
    (
        &["certificate", "verify"],
        "SSL 证书验证失败，请检查服务器证书或尝试其他加密方式",
    ),
    (
        &["ssl", "wrong version"],
        "SSL 版本不匹配，请尝试其他加密方式",
    ),
    (&["starttls"], "STARTTLS 握手失败，请检查加密设置"),
    (
        &["sender address rejected"],
        "发件人地址被拒绝，请检查发件人邮箱设置",
    ),
    (
        &["relay access denied"],
        "中继访问被拒绝，请检查 SMTP 服务器配置",
    ),
];

fn translate_smtp_error(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    SMTP_ERRORS
        .iter()
        .find(|(fragments, _)| fragments.iter().all(|fragment| lower.contains(fragment)))
        .map_or_else(
            || error.trim().to_owned(),
            |(_, message)| (*message).to_owned(),
        )
}

/// Tests the SMTP settings in the body (falling back to the saved ones). A
/// saved password is only reused for the transport it was encrypted for.
async fn smtp_test(State(state): State<AppState>, body: Bytes) -> ApiResult<Json<Value>> {
    let request: Map<String, Value> = match body.is_empty() {
        true => Map::new(),
        false => {
            serde_json::from_slice(&body).map_err(|err| GatewayError::Internal(err.to_string()))?
        }
    };
    let saved = saved_smtp_config(&state).await?;
    let pick = |key: &str| {
        request
            .get(key)
            .filter(|value| !value.is_null())
            .or(saved.get(key))
    };
    let text = |key: &str| {
        request
            .get(key)
            .and_then(|value| system_config_string(Some(value)))
            .or_else(|| system_config_string(saved.get(key)))
    };
    let mut effective: SmtpValues = SMTP_KEYS
        .iter()
        .filter_map(|key| Some((*key, pick(key)?.clone())))
        .collect();
    for key in ["smtp_host", "smtp_user"] {
        match text(key) {
            Some(value) => effective.insert(key, json!(value)),
            None => effective.remove(key),
        };
    }
    let requested_password = request
        .get("smtp_password")
        .and_then(|value| system_config_string(Some(value)));
    let password = match requested_password {
        Some(password) => Some(password),
        None => match (smtp_binding(&saved), smtp_binding(&effective)) {
            (Some(saved_binding), Some(binding)) if saved_binding == binding => {
                match system_config_string(saved.get("smtp_password")) {
                    Some(stored) => {
                        Some(decrypt_or_migrate_smtp_password(&state, &binding, stored).await?)
                    }
                    None => None,
                }
            }
            _ => None,
        },
    };
    let config = SmtpDeliveryConfig {
        host: text("smtp_host").unwrap_or_default(),
        port: system_config_u16(pick("smtp_port"), 587),
        user: text("smtp_user"),
        password,
        use_tls: system_config_bool(pick("smtp_use_tls"), true),
        use_ssl: system_config_bool(pick("smtp_use_ssl"), false),
        from_email: text("smtp_from_email").unwrap_or_default(),
        from_name: text("smtp_from_name").unwrap_or_else(|| "Aether Lite".into()),
    };
    let blank = |value: Option<&str>| value.is_none_or(|value| value.trim().is_empty());
    let missing = [
        ("smtp_host", blank(Some(&config.host))),
        ("smtp_user", blank(config.user.as_deref())),
        ("smtp_password", blank(config.password.as_deref())),
        ("smtp_from_email", blank(Some(&config.from_email))),
    ]
    .into_iter()
    .filter_map(|(field, missing)| missing.then_some(field))
    .collect::<Vec<_>>();
    if !missing.is_empty() {
        let message = format!("SMTP 配置不完整，请检查 {}", missing.join(", "));
        return Ok(Json(json!({ "success": false, "message": message })));
    }
    Ok(Json(match probe_smtp_connection(config).await {
        Ok(()) => json!({ "success": true, "message": "SMTP 连接测试成功" }),
        Err(GatewayError::Internal(message)) => {
            json!({ "success": false, "message": translate_smtp_error(&message) })
        }
        Err(error) => {
            json!({ "success": false, "message": translate_smtp_error(&format!("{error:?}")) })
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_config_values_are_normalized_or_rejected() {
        let cases = [
            (
                "password_policy_level",
                json!(" strong "),
                Some(json!("strong")),
            ),
            ("password_policy_level", json!(null), Some(json!("weak"))),
            ("password_policy_level", json!("lax"), None),
            ("cyber_continue_failover", json!(null), Some(json!(false))),
            ("cyber_continue_failover", json!("yes"), None),
            (MAX_BODY_SIZE_KB_KEY, json!(MAX_BODY_SIZE_KB + 1), None),
            (
                "module.chat_pii_redaction.cache_ttl_seconds",
                json!(3600),
                Some(json!(3600)),
            ),
            (
                "module.chat_pii_redaction.cache_ttl_seconds",
                json!(60),
                None,
            ),
            (
                "module.chat_pii_redaction.placeholder_prefix",
                json!(" pii_1 "),
                Some(json!("PII_1")),
            ),
            (
                "module.chat_pii_redaction.placeholder_prefix",
                json!("a-b"),
                None,
            ),
            ("smtp_password", json!(5), None),
            ("site_name", json!(null), Some(json!(null))),
        ];
        for (key, value, expected) in cases {
            assert_eq!(normalize_value(key, value).ok(), expected, "{key}");
        }
        assert_eq!(
            normalize_key(" REQUEST_LOG_LEVEL "),
            REQUEST_RECORD_LEVEL_KEY
        );
    }

    #[test]
    fn pii_rules_and_model_directives_are_validated() {
        let rules = normalize_pii_rules(
            &json!([{ "id": "x", "name": "X", "pattern": "a+", "kind": "email" }]),
        );
        assert_eq!(
            rules.map(|rules| rules[0]["features"].clone()),
            Some(json!({ "validator": "email" }))
        );
        assert!(
            normalize_pii_rules(&json!([{ "id": "x", "name": "X", "pattern": "(" }])).is_none()
        );
        assert!(normalize_pii_rules(&default_pii_rules()).is_some());
        assert!(
            model_directives_valid(&aether_ai::formats::default_model_directives_config())
                .is_some()
        );
        let duplicated = json!({ "reasoning_effort": { "api_formats": { "openai:chat": { "suffixes": ["high", "HIGH"] } } } });
        assert!(model_directives_valid(&duplicated).is_none());
    }

    #[test]
    fn admission_limits_accept_numbers_and_numeric_strings_only() {
        assert_eq!(
            normalize_admission_value("concurrent_limit", &json!("32")),
            Ok(json!(32))
        );
        assert!(normalize_admission_value("concurrent_limit", &json!(-1)).is_err());
        assert!(normalize_admission_value("rate_limit_per_minute", &json!(1.5)).is_err());
        assert_eq!(
            normalize_admission_value("daily_usage_limit_usd", &json!(25.5)),
            Ok(json!(25.5))
        );
        let document = ADMISSION_KEYS
            .iter()
            .fold(AdmissionPolicyDocument::default(), |document, key| {
                with_admission_value(document, key, Some(&json!(8)))
            });
        assert!(ADMISSION_KEYS
            .iter()
            .all(|key| admission_value(&document, key).is_some()));
    }

    #[test]
    fn smtp_errors_are_translated() {
        assert_eq!(
            translate_smtp_error("535 authentication failed"),
            "认证失败，请检查用户名和密码"
        );
        assert_eq!(
            translate_smtp_error("connection refused"),
            "连接被拒绝，请检查服务器地址和端口"
        );
        assert_eq!(translate_smtp_error(" other "), "other");
    }
}
