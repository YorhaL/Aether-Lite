//! Transfer document formats: the typed configuration document, merge modes, import
//! counters, and the field readers used for the loosely-typed users document.

use aether_db::repository::wallet::StoredWalletSnapshot;
use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};

use crate::api::http::{ApiError, ApiResult};
use crate::handlers::shared::unix_secs_to_rfc3339;

pub(super) const CONFIG_VERSION: &str = "2.3";
const CONFIG_VERSIONS: &[&str] = &["2.0", "2.1", "2.2", CONFIG_VERSION];
pub(super) const USERS_VERSION: &str = "1.6";
pub(super) const USERS_VERSIONS: &[&str] = &["1.3", "1.4", "1.5", USERS_VERSION];
pub(super) const DATA_VERSION: &str = "1.0";
/// `credential_state` of every interactive export: secrets were left out.
pub(super) const NOT_EXPORTED: &str = "not_exported";

/// What an import does with a record that already exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MergeMode {
    #[default]
    Skip,
    Overwrite,
    Error,
}

pub(super) const MERGE_MODE_INVALID: &str = "merge_mode 仅支持 skip / overwrite / error";

impl MergeMode {
    pub(super) fn parse(value: Option<&Value>) -> ApiResult<Self> {
        match value {
            None | Some(Value::Null) => Ok(Self::Skip),
            Some(Value::String(raw)) => match raw.trim() {
                "" | "skip" => Ok(Self::Skip),
                "overwrite" => Ok(Self::Overwrite),
                "error" => Ok(Self::Error),
                _ => Err(ApiError::bad_request(MERGE_MODE_INVALID)),
            },
            Some(_) => Err(ApiError::bad_request(MERGE_MODE_INVALID)),
        }
    }
}

impl<'de> Deserialize<'de> for MergeMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Option::<Value>::deserialize(deserializer)?;
        Self::parse(value.as_ref()).map_err(|_| de::Error::custom(MERGE_MODE_INVALID))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(super) struct Counter {
    pub(super) created: u64,
    pub(super) updated: u64,
    pub(super) skipped: u64,
}

impl Counter {
    pub(super) fn record(&mut self, existed: bool) {
        match existed {
            true => self.updated += 1,
            false => self.created += 1,
        }
    }
}

fn default_true() -> bool {
    true
}

fn finite_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    const MESSAGE: &str = "expected a finite number or numeric string";
    let value = match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().parse().ok(),
        Some(_) => None,
    };
    value
        .filter(|value: &f64| value.is_finite())
        .map(Some)
        .ok_or_else(|| de::Error::custom(MESSAGE))
}

fn unsigned_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    const MESSAGE: &str = "expected a non-negative integer or numeric string";
    let value = match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Number(number)) => number.as_u64(),
        Some(Value::String(raw)) if !raw.trim().is_empty() => raw.trim().parse().ok(),
        Some(_) => None,
    };
    value.map(Some).ok_or_else(|| de::Error::custom(MESSAGE))
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct GlobalModel {
    pub(super) name: String,
    pub(super) display_name: String,
    #[serde(default, deserialize_with = "unsigned_number")]
    pub(super) usage_count: Option<u64>,
    #[serde(default, deserialize_with = "finite_number")]
    pub(super) default_price_per_request: Option<f64>,
    #[serde(default)]
    pub(super) default_tiered_pricing: Option<Value>,
    #[serde(default)]
    pub(super) supported_capabilities: Option<Vec<String>>,
    #[serde(default)]
    pub(super) config: Option<Value>,
    #[serde(default = "default_true")]
    pub(super) is_active: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Endpoint {
    pub(super) api_format: String,
    pub(super) base_url: String,
    #[serde(default)]
    pub(super) header_rules: Option<Value>,
    #[serde(default)]
    pub(super) body_rules: Option<Value>,
    #[serde(default)]
    pub(super) max_retries: Option<i32>,
    #[serde(default = "default_true")]
    pub(super) is_active: bool,
    #[serde(default)]
    pub(super) custom_path: Option<String>,
    #[serde(default)]
    pub(super) config: Option<Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ProviderKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) api_key: Option<String>,
    #[serde(default)]
    pub(super) auth_type: Option<String>,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) note: Option<String>,
    #[serde(default)]
    pub(super) api_formats: Option<Vec<String>>,
    #[serde(default)]
    pub(super) supported_endpoints: Option<Vec<String>>,
    #[serde(default)]
    pub(super) rate_multipliers: Option<Value>,
    #[serde(default)]
    pub(super) internal_priority: Option<i32>,
    #[serde(default)]
    pub(super) global_priority_by_format: Option<Value>,
    #[serde(default)]
    pub(super) rpm_limit: Option<u32>,
    #[serde(default)]
    pub(super) allowed_models: Option<Vec<String>>,
    #[serde(default)]
    pub(super) capabilities: Option<Value>,
    #[serde(default)]
    pub(super) cache_ttl_minutes: Option<i32>,
    #[serde(default)]
    pub(super) max_probe_interval_minutes: Option<i32>,
    #[serde(default)]
    pub(super) auto_fetch_models: Option<bool>,
    #[serde(default)]
    pub(super) locked_models: Option<Vec<String>>,
    #[serde(default)]
    pub(super) model_include_patterns: Option<Vec<String>>,
    #[serde(default)]
    pub(super) model_exclude_patterns: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub(super) is_active: bool,
    #[serde(default)]
    pub(super) fingerprint: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) credential_state: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ProviderModel {
    #[serde(default)]
    pub(super) global_model_name: Option<String>,
    pub(super) provider_model_name: String,
    #[serde(default)]
    pub(super) provider_model_mappings: Option<Value>,
    #[serde(default, deserialize_with = "finite_number")]
    pub(super) price_per_request: Option<f64>,
    #[serde(default)]
    pub(super) tiered_pricing: Option<Value>,
    #[serde(default)]
    pub(super) supports_vision: Option<bool>,
    #[serde(default)]
    pub(super) supports_function_calling: Option<bool>,
    #[serde(default)]
    pub(super) supports_streaming: Option<bool>,
    #[serde(default)]
    pub(super) supports_extended_thinking: Option<bool>,
    #[serde(default)]
    pub(super) supports_image_generation: Option<bool>,
    #[serde(default = "default_true")]
    pub(super) is_active: bool,
    #[serde(default)]
    pub(super) config: Option<Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Provider {
    pub(super) name: String,
    #[serde(default)]
    pub(super) description: Option<String>,
    #[serde(default)]
    pub(super) website: Option<String>,
    #[serde(default)]
    pub(super) provider_priority: Option<i32>,
    #[serde(default = "default_true")]
    pub(super) is_active: bool,
    #[serde(default)]
    pub(super) concurrent_limit: Option<i32>,
    #[serde(default)]
    pub(super) max_retries: Option<i32>,
    #[serde(default, deserialize_with = "finite_number")]
    pub(super) stream_first_byte_timeout: Option<f64>,
    #[serde(default, deserialize_with = "finite_number")]
    pub(super) request_timeout: Option<f64>,
    #[serde(default)]
    pub(super) config: Option<Value>,
    #[serde(default)]
    pub(super) endpoints: Vec<Endpoint>,
    #[serde(default)]
    pub(super) api_keys: Vec<ProviderKey>,
    #[serde(default)]
    pub(super) models: Vec<ProviderModel>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct OAuthProvider {
    pub(super) provider_type: String,
    pub(super) display_name: String,
    pub(super) client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) client_secret: Option<String>,
    #[serde(default)]
    pub(super) authorization_url_override: Option<String>,
    #[serde(default)]
    pub(super) token_url_override: Option<String>,
    #[serde(default)]
    pub(super) userinfo_url_override: Option<String>,
    #[serde(default)]
    pub(super) scopes: Option<Vec<String>>,
    pub(super) redirect_uri: String,
    pub(super) frontend_callback_url: String,
    #[serde(default)]
    pub(super) attribute_mapping: Option<Value>,
    #[serde(default)]
    pub(super) extra_config: Option<Value>,
    #[serde(default)]
    pub(super) is_enabled: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ConfigEntry {
    pub(super) key: String,
    #[serde(default)]
    pub(super) value: Value,
    #[serde(default)]
    pub(super) description: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct ConfigDocument {
    pub(super) version: String,
    #[serde(default)]
    pub(super) exported_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) credential_state: Option<String>,
    #[serde(default)]
    pub(super) global_models: Vec<GlobalModel>,
    #[serde(default)]
    pub(super) providers: Vec<Provider>,
    #[serde(default)]
    pub(super) oauth_providers: Vec<OAuthProvider>,
    #[serde(default)]
    pub(super) system_configs: Vec<ConfigEntry>,
}

/// A parsed configuration import: the typed document plus its raw JSON, which the
/// provider write builders read to tell present fields from absent ones.
pub(super) struct ConfigRequest {
    pub(super) document: ConfigDocument,
    pub(super) merge_mode: MergeMode,
    pub(super) root: Map<String, Value>,
    /// The document says its secrets were not exported (`credential_state=not_exported`).
    pub(super) redacted: bool,
}

pub(super) fn parse_root(body: &[u8]) -> ApiResult<Map<String, Value>> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(root)) => Ok(root),
        _ => Err(ApiError::bad_request("请求数据验证失败")),
    }
}

pub(super) fn required_version<'a>(
    root: &'a Map<String, Value>,
    supported: &[&str],
    label: &str,
) -> ApiResult<&'a str> {
    let version = root
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request("version 为必填字段"))?;
    if !supported.contains(&version) {
        return Err(ApiError::bad_request(format!(
            "不支持的{label}版本: {version}，支持的版本: {}",
            supported.join(", ")
        )));
    }
    Ok(version)
}

impl ConfigRequest {
    pub(super) fn parse(root: Map<String, Value>) -> ApiResult<Self> {
        required_version(&root, CONFIG_VERSIONS, "配置")?;
        let merge_mode = MergeMode::parse(root.get("merge_mode"))?;
        let document = serde_path_to_error::deserialize(Value::Object(root.clone())).map_err(
            |error: serde_path_to_error::Error<serde_json::Error>| {
                let path = error.path().to_string();
                ApiError::bad_request(match path.as_str() {
                    "" | "." => format!("配置文件格式无效: {}", error.into_inner()),
                    _ => format!("配置文件格式无效: {path}: {}", error.into_inner()),
                })
            },
        )?;
        let redacted = match root.get("credential_state") {
            None => false,
            Some(Value::String(state)) if state.trim() == NOT_EXPORTED => true,
            Some(_) => return Err(ApiError::bad_request("配置导出 credential_state 无效")),
        };
        Ok(Self {
            document,
            merge_mode,
            root,
            redacted,
        })
    }
}

/// The raw objects of `parent[field]`, index-aligned with its typed parse.
pub(super) fn raw_items<'a>(
    parent: &'a Map<String, Value>,
    field: &str,
) -> Vec<&'a Map<String, Value>> {
    parent
        .get(field)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

pub fn serialize_admin_system_users_export_wallet(
    wallet: Option<&StoredWalletSnapshot>,
) -> Option<Value> {
    let wallet = wallet?;
    Some(json!({
        "id": wallet.id,
        "balance": wallet.balance,
        "currency": wallet.currency,
        "status": wallet.status,
        "limit_mode": wallet.limit_mode,
        "unlimited": wallet.limit_mode.eq_ignore_ascii_case("unlimited"),
        "total_consumed": wallet.total_consumed,
        "updated_at": unix_secs_to_rfc3339(wallet.updated_at_unix_secs),
    }))
}

/// Typed readers for the users document, which is validated field by field.
pub(super) struct Fields<'a>(pub(super) &'a Map<String, Value>);

impl<'a> Fields<'a> {
    pub(super) fn object(value: &'a Value, path: &str) -> Result<Self, String> {
        value
            .as_object()
            .map(Self)
            .ok_or_else(|| format!("{path} 必须是对象"))
    }

    pub(super) fn has(&self, field: &str) -> bool {
        self.0.contains_key(field)
    }

    fn get(&self, field: &str) -> Option<&'a Value> {
        self.0.get(field).filter(|value| !value.is_null())
    }

    /// Trimmed string; blank counts as absent.
    pub(super) fn string(&self, field: &str) -> Result<Option<String>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::String(raw)) => {
                Ok(Some(raw.trim().to_string()).filter(|value| !value.is_empty()))
            }
            Some(_) => Err("字段必须是字符串".to_string()),
        }
    }

    pub(super) fn bool(&self, field: &str) -> Result<Option<bool>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err("字段必须是布尔值".to_string()),
        }
    }

    pub(super) fn i32(&self, field: &str) -> Result<Option<i32>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::Number(number)) => number
                .as_i64()
                .ok_or_else(|| format!("{field} 必须是整数"))
                .and_then(|value| i32::try_from(value).map_err(|_| format!("{field} 超出范围")))
                .map(Some),
            Some(_) => Err(format!("{field} 必须是整数")),
        }
    }

    /// Non-negative integer that fits a `BIGINT`.
    pub(super) fn count(&self, field: &str) -> Result<Option<u64>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::Number(number)) => {
                let value = number
                    .as_u64()
                    .ok_or_else(|| format!("{field} 必须是非负整数"))?;
                match i64::try_from(value) {
                    Ok(_) => Ok(Some(value)),
                    Err(_) => Err(format!("{field} 超出数据库整数范围")),
                }
            }
            Some(_) => Err(format!("{field} 必须是非负整数")),
        }
    }

    /// Finite number (or numeric string) within the `NUMERIC(20,8)` money range.
    pub(super) fn money(&self, field: &str, label: &str) -> Result<Option<f64>, String> {
        let value = match self.get(field) {
            None => return Ok(None),
            Some(Value::Number(number)) => number.as_f64(),
            Some(Value::String(raw)) => raw.trim().parse().ok(),
            Some(_) => None,
        }
        .filter(|value: &f64| value.is_finite())
        .ok_or_else(|| format!("{label} 必须是有限数值"))?;
        check_money(value, label)?;
        Ok(Some(value))
    }

    pub(super) fn json_object(&self, field: &str) -> Result<Option<Value>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(value @ Value::Object(_)) => Ok(Some(value.clone())),
            Some(_) => Err(format!("{field} 必须是对象")),
        }
    }

    /// Trimmed non-empty strings; non-string items are dropped.
    pub(super) fn strings(&self, field: &str) -> Result<Option<Vec<String>>, String> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::Array(items)) => Ok(Some(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .collect(),
            )),
            Some(_) => Err(format!("{field} 必须是字符串列表")),
        }
    }

    pub(super) fn array(&self, field: &str) -> Result<&'a [Value], String> {
        match self.get(field) {
            None => Ok(&[]),
            Some(Value::Array(items)) => Ok(items),
            Some(_) => Err(format!("{field} 必须是数组")),
        }
    }

    /// RFC 3339 (or naive ISO-8601, read as UTC) as unix seconds.
    pub(super) fn unix_secs(&self, field: &str, label: &str) -> Result<Option<u64>, String> {
        let Some(raw) = self.string(field)? else {
            return Ok(None);
        };
        chrono::DateTime::parse_from_rfc3339(&raw)
            .map(|parsed| parsed.timestamp())
            .or_else(|_| {
                chrono::NaiveDateTime::parse_from_str(&raw, "%Y-%m-%dT%H:%M:%S%.f")
                    .map(|parsed| parsed.and_utc().timestamp())
            })
            .map(|secs| Some(secs.max(0) as u64))
            .map_err(|_| format!("{label} 必须是 RFC3339 时间"))
    }
}

/// Imported money is stored as `NUMERIC(20,8)`.
pub(super) fn check_money(value: f64, label: &str) -> Result<(), String> {
    match value.is_finite() && value.abs() < 1_000_000_000_000.0 {
        true => Ok(()),
        false if !value.is_finite() => Err(format!("{label} 必须是有限数值")),
        false => Err(format!("{label} 超出数据库金额范围")),
    }
}
