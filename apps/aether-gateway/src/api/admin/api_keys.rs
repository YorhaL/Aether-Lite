//! `/api/admin/api-keys`: standalone (wallet-backed, user-less) gateway keys,
//! plus the key helpers every API-key route shares.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use aether_db::repository::auth::{
    CreateStandaloneApiKeyRecord, StandaloneApiKeyExportListQuery, StoredAuthApiKeyExportRecord,
    UpdateStandaloneApiKeyBasicRecord,
};
use aether_db::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use super::users::{
    check_limits, default_key_name, hash_admin_user_api_key, key_name,
    normalize_admin_feature_settings, normalize_admin_user_api_formats,
    normalize_admin_user_ip_rules, normalize_admin_user_string_list, reveal,
};
use super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::admin::system::transfer::serialize_admin_system_users_export_wallet as wallet_json;
use crate::api::http::{de, ApiError, ApiResult, Json, JsonBody, Path, Query};
use crate::data::GatewayAuthApiKeyExportRecord;
use crate::handlers::public::{
    build_api_key_install_session_response, CreateApiKeyInstallSessionRequest,
};
use crate::handlers::shared::{
    api_key_placeholder_display, attach_admin_audit_response, generate_gateway_api_key_plaintext,
    mark_sensitive_admin_response_no_store, masked_gateway_api_key_display,
    normalize_optional_api_key_concurrent_limit, open_auth_api_key_secret,
    seal_auth_api_key_secret, unix_secs_to_rfc3339,
};
use crate::{AppState, GatewayError};

const INVALID: &str = "请求数据验证失败";
const NOT_FOUND: &str = "API密钥不存在";
const UNAVAILABLE: &str = "Admin standalone API key data unavailable";

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("api_keys_manage", kind, "admin:api_keys")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const KEYS: &str = "/api/admin/api-keys/";
    const KEY: &str = "/api/admin/api-keys/{key_id}";
    const KEY_SLASH: &str = "/api/admin/api-keys/{key_id}/";
    routes
        .get(KEYS, spec("list_api_keys"), list)
        .post(KEYS, spec("create_api_key"), create)
        .get(KEY_SLASH, spec("api_key_detail"), detail)
        .put(KEY_SLASH, spec("update_api_key"), update)
        .patch(KEY, spec("toggle_api_key"), toggle)
        .delete(KEY, spec("delete_api_key"), delete)
        .post(
            "/api/admin/api-keys/{key_id}/install-sessions/",
            spec("create_api_key_install_session"),
            install_session,
        )
}

// ---- shared key helpers ---------------------------------------------------------

pub(crate) fn unix_iso(secs: Option<u64>) -> Option<String> {
    secs.and_then(unix_secs_to_rfc3339)
}

/// The masked display of a stored key (a placeholder when it cannot be opened).
pub(crate) fn key_display(state: &AppState, record: &StoredAuthApiKeyExportRecord) -> String {
    match open_auth_api_key_secret(state, record) {
        Ok(secret) => masked_gateway_api_key_display(Some(&secret.plaintext)),
        Err(_) => api_key_placeholder_display(),
    }
}

/// A freshly generated key: shown once, stored hashed and sealed.
pub(crate) struct NewKey {
    pub(crate) id: String,
    pub(crate) plaintext: String,
    pub(crate) hash: String,
    pub(crate) encrypted: String,
}

pub(crate) fn new_key(state: &AppState, owner_id: &str, standalone: bool) -> ApiResult<NewKey> {
    let id = uuid::Uuid::new_v4().to_string();
    let plaintext = generate_gateway_api_key_plaintext();
    let hash = hash_admin_user_api_key(&plaintext);
    let encrypted = seal_auth_api_key_secret(state, owner_id, &id, &hash, standalone, &plaintext)
        .map_err(|_| {
        ApiError::Detail(StatusCode::INTERNAL_SERVER_ERROR, "API密钥加密失败".into())
    })?;
    Ok(NewKey {
        id,
        plaintext,
        hash,
        encrypted,
    })
}

// ---- standalone keys ------------------------------------------------------------

fn view(
    state: &AppState,
    key: &GatewayAuthApiKeyExportRecord,
    wallet: Option<&StoredWalletSnapshot>,
) -> Value {
    json!({
        "id": key.api_key_id,
        "user_id": key.user_id,
        "name": key.name,
        "key_display": key_display(state, key),
        "is_active": key.is_active,
        "is_standalone": true,
        "total_requests": key.total_requests,
        "total_tokens": key.total_tokens,
        "total_cost_usd": key.total_cost_usd,
        "rate_limit": key.rate_limit,
        "daily_usage_limit_usd": key.daily_usage_limit_usd,
        "concurrent_limit": key.concurrent_limit,
        "allowed_providers": key.allowed_providers,
        "allowed_api_formats": key.allowed_api_formats,
        "allowed_models": key.allowed_models,
        "ip_rules": key.ip_rules,
        "last_used_at": unix_iso(key.last_used_at_unix_secs),
        "expires_at": unix_iso(key.expires_at_unix_secs),
        "created_at": unix_iso(key.created_at_unix_secs),
        "updated_at": unix_iso(key.updated_at_unix_secs),
        "auto_delete_on_expiry": key.auto_delete_on_expiry,
        "feature_settings": key.feature_settings,
        "wallet": wallet_json(wallet),
    })
}

async fn find(state: &AppState, id: &str) -> ApiResult<GatewayAuthApiKeyExportRecord> {
    state
        .data
        .find_auth_api_key_export_standalone_record_by_id(id)
        .await?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

async fn wallet(state: &AppState, id: &str) -> Result<Option<StoredWalletSnapshot>, GatewayError> {
    state.find_wallet(WalletLookupKey::ApiKeyId(id)).await
}

fn bad<T>(result: Result<T, String>) -> ApiResult<T> {
    result.map_err(ApiError::bad_request)
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default, deserialize_with = "skip")]
    skip: usize,
    #[serde(default = "default_limit", deserialize_with = "limit")]
    limit: usize,
    #[serde(default, deserialize_with = "de::flag")]
    is_active: Option<bool>,
}

fn skip<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    de::checked(d, |_| true, "skip must be a non-negative integer")
}

fn default_limit() -> usize {
    100
}

fn limit<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    let value: usize = de::checked(d, |_| true, "limit must be a positive integer")?;
    match (1..=500).contains(&value) {
        true => Ok(value),
        false => Err(serde::de::Error::custom("limit must be between 1 and 500")),
    }
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let page = StandaloneApiKeyExportListQuery {
        skip: query.skip,
        limit: query.limit,
        is_active: query.is_active,
    };
    let (total, keys) = tokio::try_join!(
        state
            .data
            .count_auth_api_key_export_standalone_records(query.is_active),
        state
            .data
            .list_auth_api_key_export_standalone_records_page(&page),
    )?;
    let ids: Vec<String> = keys.iter().map(|key| key.api_key_id.clone()).collect();
    let wallets: BTreeMap<String, StoredWalletSnapshot> = state
        .list_wallet_snapshots_by_api_key_ids(&ids)
        .await?
        .into_iter()
        .filter_map(|wallet| Some((wallet.api_key_id.clone()?, wallet)))
        .collect();
    let items: Vec<Value> = keys
        .iter()
        .map(|key| view(&state, key, wallets.get(&key.api_key_id)))
        .collect();
    Ok(Json(json!({
        "api_keys": items,
        "total": total,
        "limit": query.limit,
        "skip": query.skip,
    })))
}

#[derive(Deserialize)]
struct DetailQuery {
    #[serde(default, deserialize_with = "de::flag")]
    include_key: Option<bool>,
}

async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<DetailQuery>,
) -> ApiResult<Response> {
    let snapshots = state
        .data
        .list_auth_api_key_snapshots_by_ids(std::slice::from_ref(&id))
        .await?;
    if snapshots
        .iter()
        .any(|snapshot| snapshot.api_key_id == id && !snapshot.api_key_is_standalone)
    {
        return Err(ApiError::bad_request("仅支持查看独立密钥"));
    }
    let key = find(&state, &id).await?;
    if query.include_key == Some(true) {
        let plaintext = reveal(&state, &key).await?;
        return Ok(mark_sensitive_admin_response_no_store(
            attach_admin_audit_response(
                Json(json!({ "key": plaintext })).into_response(),
                "admin_standalone_api_key_revealed",
                "reveal_standalone_api_key",
                "api_key",
                &id,
            ),
        ));
    }
    let wallet = wallet(&state, &id).await?;
    Ok(Json(view(&state, &key, wallet.as_ref())).into_response())
}

#[derive(Deserialize)]
struct CreateBody {
    name: Option<String>,
    allowed_providers: Option<Vec<String>>,
    allowed_api_formats: Option<Vec<String>>,
    allowed_models: Option<Vec<String>>,
    #[serde(alias = "allowed_ips")]
    ip_rules: Option<Vec<String>>,
    rate_limit: Option<i32>,
    daily_usage_limit_usd: Option<f64>,
    concurrent_limit: Option<i32>,
    initial_balance_usd: Option<f64>,
    unlimited_balance: Option<bool>,
    expire_days: Option<i32>,
    expires_at: Option<String>,
    auto_delete_on_expiry: Option<bool>,
    feature_settings: Option<Value>,
}

impl JsonBody for CreateBody {
    const INVALID: &'static str = INVALID;
}

/// `YYYY-MM-DD` (end of that day, UTC) or RFC 3339.
fn expires_at(value: Option<&str>) -> ApiResult<Option<u64>> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let secs = match chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        Ok(date) => date
            .and_hms_opt(23, 59, 59)
            .map(|at| at.and_utc().timestamp()),
        Err(_) => Some(
            chrono::DateTime::parse_from_rfc3339(value)
                .map_err(|_| ApiError::bad_request("expires_at 必须是 YYYY-MM-DD 或 RFC3339 时间"))?
                .timestamp(),
        ),
    };
    secs.and_then(|secs| u64::try_from(secs).ok())
        .map(Some)
        .ok_or_else(|| ApiError::bad_request("expires_at 超出有效时间范围"))
}

fn reject_expire_days(expire_days: Option<i32>) -> ApiResult<()> {
    match expire_days {
        Some(_) => Err(ApiError::bad_request(
            "expire_days 暂不支持，请改用 expires_at",
        )),
        None => Ok(()),
    }
}

fn require_expiry_for_auto_delete(auto_delete: bool, expires_at: Option<u64>) -> ApiResult<()> {
    match auto_delete && expires_at.is_none() {
        true => Err(ApiError::bad_request(
            "设置 auto_delete_on_expiry 前必须提供 expires_at",
        )),
        false => Ok(()),
    }
}

async fn create(
    State(state): State<AppState>,
    admin: AdminContext,
    Json(body): Json<CreateBody>,
) -> ApiResult<Response> {
    state.db()?;
    let operator = admin
        .principal()
        .map(|principal| principal.user_id.clone())
        .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))?;
    reject_expire_days(body.expire_days)?;
    let name = key_name(body.name)?.unwrap_or_else(default_key_name);
    let providers = bad(normalize_admin_user_string_list(
        body.allowed_providers,
        "allowed_providers",
    ))?;
    let formats = bad(normalize_admin_user_api_formats(body.allowed_api_formats))?;
    let models = bad(normalize_admin_user_string_list(
        body.allowed_models,
        "allowed_models",
    ))?;
    let ip_rules = bad(normalize_admin_user_ip_rules(body.ip_rules))?;
    check_limits(body.rate_limit, body.daily_usage_limit_usd)?;
    let concurrent_limit = bad(normalize_optional_api_key_concurrent_limit(
        body.concurrent_limit,
    ))?;
    let unlimited = body
        .unlimited_balance
        .unwrap_or(body.initial_balance_usd.is_none());
    let balance = match (unlimited, body.initial_balance_usd) {
        (true, _) => 0.0,
        (false, Some(value)) if value.is_finite() && value > 0.0 => value,
        (false, _) => return Err(ApiError::bad_request("initial_balance_usd 必须大于 0")),
    };
    let expires = expires_at(body.expires_at.as_deref())?;
    let auto_delete = body.auto_delete_on_expiry.unwrap_or(false);
    require_expiry_for_auto_delete(auto_delete, expires)?;
    let feature_settings = bad(normalize_admin_feature_settings(body.feature_settings))?;
    let key = new_key(&state, &operator, true)?;
    let created = state
        .create_standalone_api_key(
            CreateStandaloneApiKeyRecord {
                user_id: operator,
                api_key_id: key.id.clone(),
                key_hash: key.hash,
                key_encrypted: Some(key.encrypted),
                name: Some(name),
                allowed_providers: providers,
                allowed_api_formats: formats,
                allowed_models: models,
                ip_rules,
                rate_limit: body.rate_limit,
                concurrent_limit,
                force_capabilities: None,
                is_active: true,
                expires_at_unix_secs: expires,
                auto_delete_on_expiry: auto_delete,
                total_requests: 0,
                total_tokens: 0,
                total_cost_usd: 0.0,
            },
            body.daily_usage_limit_usd,
        )
        .await?
        .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))?;
    let provisioned = state
        .initialize_auth_api_key_wallet_with_outcome(&key.id, balance, unlimited)
        .await;
    let wallet = match provisioned {
        Ok(Some(initialized)) => initialized.wallet,
        failed => {
            let cleanup = compensate_creation(&state, &key.id).await;
            if let Err(error) = &cleanup {
                tracing::error!(
                    api_key_id = %key.id,
                    error = %crate::error::redact_error_debug(error),
                    "standalone API key wallet provisioning cleanup failed"
                );
            }
            failed?;
            cleanup?;
            return Err(ApiError::unavailable(UNAVAILABLE));
        }
    };
    let created = match feature_settings {
        Some(settings) => state
            .set_standalone_api_key_feature_settings(&key.id, Some(settings))
            .await?
            .unwrap_or(created),
        None => created,
    };
    let body = json!({
        "id": created.api_key_id,
        "key": key.plaintext,
        "name": created.name,
        "key_display": key_display(&state, &created),
        "is_standalone": true,
        "is_active": created.is_active,
        "rate_limit": created.rate_limit,
        "daily_usage_limit_usd": created.daily_usage_limit_usd,
        "concurrent_limit": created.concurrent_limit,
        "allowed_providers": created.allowed_providers,
        "allowed_api_formats": created.allowed_api_formats,
        "allowed_models": created.allowed_models,
        "expires_at": unix_iso(created.expires_at_unix_secs),
        "auto_delete_on_expiry": created.auto_delete_on_expiry,
        "feature_settings": created.feature_settings,
        "wallet": wallet_json(Some(&wallet)),
        "message": "独立余额Key创建成功，请妥善保存完整密钥，后续将无法查看",
    });
    Ok(mark_sensitive_admin_response_no_store(
        attach_admin_audit_response(
            Json(body).into_response(),
            "admin_standalone_api_key_created",
            "create_standalone_api_key",
            "api_key",
            &created.api_key_id,
        ),
    ))
}

/// Undoes a key whose wallet could not be provisioned. The wallet goes first,
/// and only while untouched; a funded or referenced wallet keeps its key.
async fn compensate_creation(state: &AppState, id: &str) -> Result<(), GatewayError> {
    if let Some(existing) = wallet(state, id).await? {
        let removed = state
            .delete_wallet_if_unreferenced(&existing.id, WalletLookupKey::ApiKeyId(id))
            .await?;
        if !removed
            && state
                .find_wallet(WalletLookupKey::WalletId(&existing.id))
                .await?
                .is_some()
        {
            return Err(GatewayError::Internal(format!(
                "refusing to delete standalone API key {id}: wallet is still referenced"
            )));
        }
    }
    state.delete_standalone_api_key(id).await?;
    Ok(())
}

/// Update body: `Some(None)` is an explicit `null`.
#[derive(Deserialize)]
struct UpdateBody {
    #[serde(default, deserialize_with = "de::present")]
    name: Option<Option<String>>,
    #[serde(default, deserialize_with = "de::present")]
    allowed_providers: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "de::present")]
    allowed_api_formats: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "de::present")]
    allowed_models: Option<Option<Vec<String>>>,
    #[serde(default, alias = "allowed_ips", deserialize_with = "de::present")]
    ip_rules: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "de::present")]
    rate_limit: Option<Option<i32>>,
    #[serde(default, deserialize_with = "de::present")]
    daily_usage_limit_usd: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de::present")]
    concurrent_limit: Option<Option<i32>>,
    #[serde(default, deserialize_with = "de::present")]
    unlimited_balance: Option<Option<bool>>,
    expire_days: Option<i32>,
    #[serde(default, deserialize_with = "de::present")]
    expires_at: Option<Option<String>>,
    #[serde(default, deserialize_with = "de::present")]
    auto_delete_on_expiry: Option<Option<bool>>,
    #[serde(default, deserialize_with = "de::present")]
    feature_settings: Option<Option<Value>>,
}

impl JsonBody for UpdateBody {
    const INVALID: &'static str = INVALID;
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> ApiResult<Response> {
    state.db()?;
    let feature_settings = body
        .feature_settings
        .map(|settings| bad(normalize_admin_feature_settings(settings)))
        .transpose()?;
    if body.unlimited_balance == Some(None) {
        return Err(ApiError::bad_request("unlimited_balance 必须是布尔值"));
    }
    if body.auto_delete_on_expiry == Some(None) {
        return Err(ApiError::bad_request("auto_delete_on_expiry 必须是布尔值"));
    }
    reject_expire_days(body.expire_days)?;
    let existing = find(&state, &id).await?;
    let name = key_name(body.name.clone().flatten())?;
    let rate_limit = body.rate_limit.flatten();
    check_limits(rate_limit, body.daily_usage_limit_usd.flatten())?;
    let concurrent_limit = bad(normalize_optional_api_key_concurrent_limit(
        body.concurrent_limit.flatten(),
    ))?;
    let list = |values: Option<Option<Vec<String>>>, field| {
        values
            .map(|values| bad(normalize_admin_user_string_list(values, field)))
            .transpose()
    };
    let providers = list(body.allowed_providers, "allowed_providers")?;
    let formats = body
        .allowed_api_formats
        .map(|values| bad(normalize_admin_user_api_formats(values)))
        .transpose()?;
    let models = list(body.allowed_models, "allowed_models")?;
    let ip_rules = body
        .ip_rules
        .map(|rules| bad(normalize_admin_user_ip_rules(rules)))
        .transpose()?;
    let expires = match &body.expires_at {
        Some(value) => expires_at(value.as_deref())?,
        None => existing.expires_at_unix_secs,
    };
    let auto_delete = match body.auto_delete_on_expiry {
        Some(value) => value.unwrap_or(false),
        None => existing.auto_delete_on_expiry,
    };
    require_expiry_for_auto_delete(auto_delete, expires)?;
    let mut current_wallet = wallet(&state, &id).await?;
    if let Some(Some(unlimited)) = body.unlimited_balance {
        let mode = if unlimited { "unlimited" } else { "finite" };
        current_wallet = match current_wallet {
            Some(w) if w.limit_mode.eq_ignore_ascii_case(mode) => Some(w),
            Some(_) => {
                state
                    .update_auth_api_key_wallet_limit_mode(&id, mode)
                    .await?
            }
            None => {
                state
                    .initialize_auth_api_key_wallet(&id, 0.0, unlimited)
                    .await?
            }
        };
    }
    let updated = state
        .update_standalone_api_key_basic(
            UpdateStandaloneApiKeyBasicRecord {
                api_key_id: id.clone(),
                key_encrypted: None,
                key_encrypted_present: false,
                name_present: body.name.is_some(),
                name,
                force_capabilities: None,
                rate_limit_present: body.rate_limit.is_some(),
                rate_limit,
                concurrent_limit_present: body.concurrent_limit.is_some(),
                concurrent_limit,
                allowed_providers: providers,
                allowed_api_formats: formats,
                allowed_models: models,
                ip_rules,
                expires_at_present: body.expires_at.is_some(),
                expires_at_unix_secs: body.expires_at.is_some().then_some(expires).flatten(),
                auto_delete_on_expiry_present: body.auto_delete_on_expiry.is_some(),
                auto_delete_on_expiry: auto_delete,
            },
            body.daily_usage_limit_usd,
        )
        .await?
        .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))?;
    let updated = match feature_settings {
        Some(settings) => state
            .set_standalone_api_key_feature_settings(&id, settings)
            .await?
            .unwrap_or(updated),
        None => updated,
    };
    if current_wallet.is_none() {
        current_wallet = wallet(&state, &id).await?;
    }
    let mut payload = view(&state, &updated, current_wallet.as_ref());
    payload["message"] = json!("API密钥已更新");
    Ok(attach_admin_audit_response(
        Json(payload).into_response(),
        "admin_standalone_api_key_updated",
        "update_standalone_api_key",
        "api_key",
        &id,
    ))
}

#[derive(Deserialize)]
struct ToggleBody {
    is_active: Option<bool>,
}

async fn toggle(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Response> {
    state.db()?;
    let requested = match body.is_empty() {
        true => None,
        false => {
            serde_json::from_slice::<ToggleBody>(&body)
                .map_err(|_| ApiError::bad_request(INVALID))?
                .is_active
        }
    };
    let snapshot = state
        .data
        .list_auth_api_key_snapshots_by_ids(std::slice::from_ref(&id))
        .await?
        .into_iter()
        .find(|snapshot| snapshot.api_key_id == id)
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    if !snapshot.api_key_is_standalone {
        return Err(ApiError::bad_request("仅支持独立密钥"));
    }
    let active = requested.unwrap_or(!snapshot.api_key_is_active);
    let updated = state
        .set_standalone_api_key_active(&id, active)
        .await?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?;
    let message = if updated.is_active {
        "API密钥已启用"
    } else {
        "API密钥已禁用"
    };
    Ok(attach_admin_audit_response(
        Json(
            json!({ "id": updated.api_key_id, "is_active": updated.is_active, "message": message }),
        )
        .into_response(),
        "admin_standalone_api_key_toggled",
        "toggle_standalone_api_key",
        "api_key",
        &id,
    ))
}

async fn delete(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<Response> {
    state.db()?;
    if !state.delete_standalone_api_key(&id).await? {
        return Err(ApiError::not_found(NOT_FOUND));
    }
    Ok(attach_admin_audit_response(
        Json(json!({ "message": "API密钥已删除" })).into_response(),
        "admin_standalone_api_key_deleted",
        "delete_standalone_api_key",
        "api_key",
        &id,
    ))
}

impl JsonBody for CreateApiKeyInstallSessionRequest {
    const INVALID: &'static str = INVALID;
}

async fn install_session(
    State(state): State<AppState>,
    ConnectInfo(remote_addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    admin: AdminContext,
    Path(id): Path<String>,
    Json(body): Json<CreateApiKeyInstallSessionRequest>,
) -> ApiResult<Response> {
    state.db()?;
    let key = find(&state, &id).await?;
    let response = build_api_key_install_session_response(
        &state,
        admin.public(),
        &headers,
        &remote_addr,
        &key,
        body,
    )
    .await;
    Ok(match response.status().is_success() {
        true => attach_admin_audit_response(
            response,
            "admin_standalone_api_key_install_session_created",
            "create_standalone_api_key_install_session",
            "api_key",
            &id,
        ),
        false => response,
    })
}
