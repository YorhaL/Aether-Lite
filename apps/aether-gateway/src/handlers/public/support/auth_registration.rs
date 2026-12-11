use super::{
    auth_email_is_verified, auth_now, auth_registration_email_configured,
    auth_verification_code_expire_minutes, auth_verification_send_cooldown_seconds,
    build_auth_error_response, build_auth_json_response, build_auth_rate_limited_response,
    build_auth_verification_email, clear_auth_email_pending_code,
    consume_auth_email_registration_proof, consume_auth_email_verification_code,
    enforce_auth_identity_rate_limit, enforce_auth_ip_rate_limit, generate_auth_verification_code,
    generate_auth_verification_token, http, json, mark_auth_email_verified,
    mark_sensitive_response_no_store, read_auth_email_verification_code, read_auth_smtp_config,
    record_auth_verification_failure, send_auth_email, store_auth_email_verification_code,
    system_config_bool, system_config_f64, system_config_string, system_config_string_list,
    AppState, AuthVerificationFailureDecision, Body, GatewayError, Regex, Response,
    AUTH_REGISTER_RATE_LIMIT, AUTH_SEND_VERIFICATION_RATE_LIMIT,
    AUTH_VERIFICATION_STATUS_RATE_LIMIT, AUTH_VERIFY_EMAIL_RATE_LIMIT,
};
use crate::api::http::ApiError;
use crate::api::me::{UserError, UserResult};
use crate::api::public::{PublicContext, PublicRouteSpec, PublicRoutes};
use axum::extract::State;
use axum::routing::MethodFilter as M;
use serde::Deserialize;
use std::net::IpAddr;

const AUTH_REGISTRATION_STORAGE_UNAVAILABLE_DETAIL: &str = "注册数据存储暂不可用";
const AUTH_REGISTRATION_UNAVAILABLE_DETAIL: &str = "注册暂不可用，请稍后重试";
const AUTH_REGISTRATION_IDENTITY_UNAVAILABLE_DETAIL: &str = "无法使用该注册信息";
const AUTH_VERIFICATION_UNAVAILABLE_DETAIL: &str = "邮箱验证暂不可用，请稍后重试";

#[derive(Deserialize)]
struct AuthRegisterRequest {
    email: Option<String>,
    username: String,
    password: String,
    privacy_policy_accepted: Option<bool>,
    privacy_policy_version: Option<String>,
    email_verification_token: Option<String>,
}

#[derive(Deserialize)]
struct AuthEmailRequest {
    email: String,
}

#[derive(Deserialize)]
struct AuthVerifyEmailRequest {
    email: String,
    code: String,
    verification_token: String,
}

#[derive(Deserialize)]
struct AuthVerificationStatusRequest {
    email: String,
    verification_token: String,
}

fn normalize_auth_email(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() {
        return None;
    }
    let pattern = Regex::new(r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$")
        .expect("email regex should compile");
    pattern.is_match(&value).then_some(value)
}

fn normalize_auth_optional_email(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    normalize_auth_email(value)
        .map(Some)
        .ok_or_else(|| "邮箱格式无效".to_string())
}

fn validate_auth_register_username(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("用户名不能为空".to_string());
    }
    if value.len() < 3 {
        return Err("用户名长度至少为3个字符".to_string());
    }
    if value.len() > 30 {
        return Err("用户名长度不能超过30个字符".to_string());
    }
    let pattern = Regex::new(r"^[a-zA-Z0-9_.\\-]+$").expect("username regex should compile");
    if !pattern.is_match(value) {
        return Err("用户名只能包含字母、数字、下划线、连字符和点号".to_string());
    }
    if matches!(
        value.to_ascii_lowercase().as_str(),
        "admin"
            | "root"
            | "system"
            | "api"
            | "test"
            | "demo"
            | "user"
            | "guest"
            | "bot"
            | "webhook"
            | "support"
    ) {
        return Err("该用户名为系统保留用户名".to_string());
    }
    Ok(value.to_string())
}

struct RegistrationPrivacyPolicySettings {
    enabled: bool,
    version: String,
}

async fn read_registration_privacy_policy_settings(
    state: &AppState,
) -> Result<RegistrationPrivacyPolicySettings, GatewayError> {
    let enabled = state
        .read_system_config_json_value("registration_privacy_policy_enabled")
        .await?;
    let version = state
        .read_system_config_json_value("registration_privacy_policy_version")
        .await?;
    Ok(RegistrationPrivacyPolicySettings {
        enabled: system_config_bool(enabled.as_ref(), false),
        version: system_config_string(version.as_ref()).unwrap_or_else(|| "1".to_string()),
    })
}

async fn validate_auth_email_suffix(
    state: &AppState,
    email: &str,
) -> Result<Result<(), String>, GatewayError> {
    let mode_config = state
        .read_system_config_json_value("email_suffix_mode")
        .await?;
    let mode = system_config_string(mode_config.as_ref()).unwrap_or_else(|| "none".to_string());
    if mode == "none" {
        return Ok(Ok(()));
    }

    let suffixes_config = state
        .read_system_config_json_value("email_suffix_list")
        .await?;
    let suffixes = system_config_string_list(suffixes_config.as_ref());
    if suffixes.is_empty() {
        return Ok(Ok(()));
    }

    let Some((_, suffix)) = email.split_once('@') else {
        return Ok(Err("邮箱格式无效".to_string()));
    };
    let suffix = suffix.to_ascii_lowercase();
    if mode == "whitelist" && !suffixes.iter().any(|item| item == &suffix) {
        return Ok(Err(format!(
            "该邮箱后缀不在允许列表中，仅支持: {}",
            suffixes.join(", ")
        )));
    }
    if mode == "blacklist" && suffixes.iter().any(|item| item == &suffix) {
        return Ok(Err(format!("该邮箱后缀 ({suffix}) 不允许注册")));
    }
    Ok(Ok(()))
}

pub(crate) fn routes(routes: PublicRoutes) -> PublicRoutes {
    let auth = |kind| PublicRouteSpec::new("auth", kind, "user:auth");
    routes
        .handle(
            M::POST,
            "/api/auth/send-verification-code",
            auth("send_verification_code"),
            send_verification_code,
        )
        .handle(M::POST, "/api/auth/register", auth("register"), register)
        .handle(
            M::POST,
            "/api/auth/verify-email",
            auth("verify_email"),
            verify_email,
        )
        .handle(
            M::POST,
            "/api/auth/verification-status",
            auth("verification_status"),
            verification_status,
        )
}

fn client_ip(context: &PublicContext) -> IpAddr {
    let ip = context
        .0
        .client_ip
        .as_deref()
        .and_then(|ip| ip.parse().ok());
    ip.unwrap_or(IpAddr::from([0, 0, 0, 0]))
}

fn fail(status: http::StatusCode, detail: impl Into<std::borrow::Cow<'static, str>>) -> UserError {
    UserError::from(ApiError::Detail(status, detail.into()))
}

fn invalid(detail: impl Into<std::borrow::Cow<'static, str>>) -> UserError {
    fail(http::StatusCode::BAD_REQUEST, detail)
}

/// Rejections already rendered as responses (rate limits).
fn rejected(response: Response<Body>) -> UserError {
    UserError::from(ApiError::Response(response))
}

/// A JSON body; `missing`/`malformed` are the details for an empty or bad one.
fn parse<T: serde::de::DeserializeOwned>(
    body: &[u8],
    missing: &'static str,
    malformed: &'static str,
) -> UserResult<T> {
    if body.is_empty() {
        return Err(invalid(missing));
    }
    serde_json::from_slice(body).map_err(|_| invalid(malformed))
}

type Instant = Option<chrono::DateTime<chrono::Utc>>;

/// When a pending code was issued and when it expires.
fn code_window(created_at: &str) -> (Instant, Instant) {
    let created = chrono::DateTime::parse_from_rfc3339(created_at)
        .ok()
        .map(|value| value.with_timezone(&chrono::Utc));
    let expires =
        created.map(|at| at + chrono::Duration::minutes(auth_verification_code_expire_minutes()));
    (created, expires)
}

async fn send_verification_code(
    State(state): State<AppState>,
    context: PublicContext,
    body: axum::body::Bytes,
) -> UserResult<Response<Body>> {
    let limit = AUTH_SEND_VERIFICATION_RATE_LIMIT;
    let ip = client_ip(&context);
    enforce_auth_ip_rate_limit(&state, limit, ip)
        .await
        .map_err(rejected)?;
    let body: AuthEmailRequest = parse(&body, "请求数据验证失败", "请求数据验证失败")?;
    let email = normalize_auth_email(&body.email).ok_or_else(|| invalid("邮箱格式无效"))?;
    enforce_auth_identity_rate_limit(&state, limit, &email)
        .await
        .map_err(rejected)?;
    validate_auth_email_suffix(&state, &email)
        .await?
        .map_err(invalid)?;
    let send_failed = || {
        fail(
            http::StatusCode::INTERNAL_SERVER_ERROR,
            "发送验证码失败，请稍后重试",
        )
    };
    let smtp = read_auth_smtp_config(&state)
        .await?
        .ok_or_else(send_failed)?;
    let now = auth_now();
    if let Ok(Some(stored)) = read_auth_email_verification_code(&state, &email).await {
        match code_window(&stored.created_at) {
            (_, Some(expires)) if expires <= now => {
                let _ = clear_auth_email_pending_code(&state, &email).await;
            }
            (Some(created), _) => {
                let elapsed = now.signed_duration_since(created).num_seconds();
                let remaining = auth_verification_send_cooldown_seconds() - elapsed;
                if remaining > 0 {
                    return Err(invalid(format!("请在 {remaining} 秒后重试")));
                }
            }
            _ => {}
        }
    }
    let minutes = auth_verification_code_expire_minutes();
    let code = generate_auth_verification_code();
    let token = generate_auth_verification_token();
    let message = build_auth_verification_email(&state, &email, &code, minutes).await?;
    let ttl = u64::try_from(minutes.saturating_mul(60)).unwrap_or(300);
    store_auth_email_verification_code(&state, &email, &code, &token, now, ttl).await?;
    if let Err(error) = send_auth_email(&state, smtp, message).await {
        tracing::warn!(
            event_name = "auth_verification_email_send_failed",
            error = %crate::error::redact_error_debug(&error),
            "failed to send authentication verification email"
        );
        let _ = clear_auth_email_pending_code(&state, &email).await;
        return Err(send_failed());
    }
    Ok(mark_sensitive_response_no_store(build_auth_json_response(
        http::StatusCode::OK,
        json!({
            "message": "验证码已发送，请查收邮件",
            "success": true,
            "expire_minutes": minutes,
            "verification_token": token,
        }),
        None,
    )))
}

async fn config_flag(state: &AppState, key: &str) -> Result<bool, GatewayError> {
    let value = state.read_system_config_json_value(key).await?;
    Ok(system_config_bool(value.as_ref(), false))
}

async fn register(
    State(state): State<AppState>,
    context: PublicContext,
    body: axum::body::Bytes,
) -> UserResult<Response<Body>> {
    let limit = AUTH_REGISTER_RATE_LIMIT;
    let ip = client_ip(&context);
    enforce_auth_ip_rate_limit(&state, limit, ip)
        .await
        .map_err(rejected)?;
    let body: AuthRegisterRequest = parse(&body, "缺少请求体", "输入验证失败")?;
    let email = normalize_auth_optional_email(body.email.as_deref()).map_err(invalid)?;
    let username = validate_auth_register_username(&body.username).map_err(invalid)?;
    if let Some(email) = email.as_deref() {
        enforce_auth_identity_rate_limit(&state, limit, email)
            .await
            .map_err(rejected)?;
    }
    let username_identity = format!("username:{}", username.to_ascii_lowercase());
    enforce_auth_identity_rate_limit(&state, limit, &username_identity)
        .await
        .map_err(rejected)?;
    let policy = crate::api::admin::users::password_policy(&state).await?;
    crate::api::admin::users::validate_password(&body.password, &policy).map_err(invalid)?;
    if !config_flag(&state, "enable_registration").await? {
        return Err(fail(http::StatusCode::FORBIDDEN, "系统暂不开放注册"));
    }
    let privacy = read_registration_privacy_policy_settings(&state).await?;
    let accepted = body.privacy_policy_version.as_deref().map(str::trim);
    if privacy.enabled
        && (body.privacy_policy_accepted != Some(true)
            || accepted.unwrap_or_default() != privacy.version)
    {
        return Err(invalid("请先阅读并同意当前版本的隐私政策"));
    }
    let email_configured = auth_registration_email_configured(&state).await?;
    let require_verification = config_flag(&state, "require_email_verification").await?;
    if require_verification && !email_configured {
        tracing::error!(
            event_name = "auth_registration_verification_channel_unavailable",
            "email verification is required but SMTP delivery is not configured"
        );
        return Err(fail(
            http::StatusCode::SERVICE_UNAVAILABLE,
            AUTH_REGISTRATION_UNAVAILABLE_DETAIL,
        ));
    }
    let token = body
        .email_verification_token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    // Proof of a verified email, required when verification is on.
    let proof = match (require_verification, email.as_deref(), token) {
        (false, _, _) => None,
        (true, None, _) => return Err(invalid("系统要求邮箱验证，请填写邮箱")),
        (true, Some(_), None) => {
            return Err(invalid("请先完成邮箱验证。请发送验证码并验证后再注册。"))
        }
        (true, Some(email), Some(token)) => Some((email, token)),
    };
    let taken = || invalid(AUTH_REGISTRATION_IDENTITY_UNAVAILABLE_DETAIL);
    let users = state.db()?.users();
    if let Some(email) = email.as_deref() {
        validate_auth_email_suffix(&state, email)
            .await?
            .map_err(invalid)?;
        if let Some((email, token)) = proof {
            if !auth_email_is_verified(&state, email, token).await? {
                return Err(invalid("邮箱验证凭据无效或已过期，请重新验证"));
            }
        }
        if users.find_user_auth_by_identifier(email).await?.is_some() {
            return Err(taken());
        }
    }
    if users
        .find_user_auth_by_identifier(&username)
        .await?
        .is_some()
    {
        return Err(taken());
    }
    let password_hash = bcrypt::hash(&body.password, bcrypt::DEFAULT_COST)
        .map_err(|_| invalid("密码长度不能超过72字节"))?;
    let balance = state
        .read_system_config_json_value("default_user_initial_balance_usd")
        .await?;
    let balance = system_config_f64(balance.as_ref(), 10.0);
    if let Some((email, token)) = proof {
        if !consume_auth_email_registration_proof(&state, email, token).await? {
            return Err(invalid("邮箱验证凭据无效或已过期，请重新验证"));
        }
    }
    let registered = state
        .data
        .register_local_auth_user_with_wallet_outcome(
            email.clone(),
            proof.is_some(),
            username,
            password_hash,
            balance,
            false,
        )
        .await?;
    let storage_unavailable = || {
        fail(
            http::StatusCode::SERVICE_UNAVAILABLE,
            AUTH_REGISTRATION_STORAGE_UNAVAILABLE_DETAIL,
        )
    };
    let (user, wallet, wallet_created) = registered.ok_or_else(storage_unavailable)?;
    let owned_wallet = wallet_created.then_some(wallet.id.as_str());
    let finished = async {
        state
            .assign_default_group_to_self_registered_user(&user.id)
            .await?;
        if privacy.enabled
            && !state
                .record_user_privacy_policy_acceptance(&user.id, &privacy.version)
                .await?
        {
            return Err(storage_unavailable());
        }
        Ok::<_, UserError>(())
    };
    if let Err(error) = finished.await {
        let _ = state
            .rollback_provisional_auth_user_with_wallet(&user.id, owned_wallet)
            .await;
        return Err(error);
    }
    state.invalidate_auth_context_cache();
    Ok(build_auth_json_response(
        http::StatusCode::OK,
        json!({
            "user_id": user.id,
            "email": user.email,
            "username": user.username,
            "message": "注册成功",
        }),
        None,
    ))
}

async fn verify_email(
    State(state): State<AppState>,
    context: PublicContext,
    body: axum::body::Bytes,
) -> UserResult<Response<Body>> {
    let limit = AUTH_VERIFY_EMAIL_RATE_LIMIT;
    let ip = client_ip(&context);
    enforce_auth_ip_rate_limit(&state, limit, ip)
        .await
        .map_err(rejected)?;
    let body: AuthVerifyEmailRequest = parse(&body, "缺少请求体", "输入验证失败")?;
    let email = normalize_auth_email(&body.email).ok_or_else(|| invalid("邮箱格式无效"))?;
    enforce_auth_identity_rate_limit(&state, limit, &email)
        .await
        .map_err(rejected)?;
    let expired = || invalid("验证会话无效或已过期");
    let (code, token) = (body.code.trim(), body.verification_token.trim());
    if token.is_empty() {
        return Err(expired());
    }
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid("验证码必须是6位数字"));
    }
    let pending = read_auth_email_verification_code(&state, &email)
        .await?
        .filter(|pending| super::auth_verification_token_matches(pending, token))
        .ok_or_else(expired)?;
    let (_, expires) = code_window(&pending.created_at);
    if expires.is_some_and(|at| at <= auth_now()) {
        let _ = clear_auth_email_pending_code(&state, &email).await;
        return Err(expired());
    }
    if !super::auth_verification_code_matches(&pending, token, code) {
        let default_ttl = u64::try_from(auth_verification_code_expire_minutes().saturating_mul(60));
        let ttl = expires
            .map(|at| {
                let secs = at.signed_duration_since(auth_now()).num_seconds();
                secs.max(1).unsigned_abs()
            })
            .unwrap_or_else(|| default_ttl.unwrap_or(300).max(1));
        let decision = record_auth_verification_failure(
            &state,
            &email,
            &pending.created_at,
            &pending.code_hash,
            ttl,
        )
        .await;
        return Err(match decision {
            Ok(AuthVerificationFailureDecision::Incorrect) => invalid("验证码错误"),
            Ok(AuthVerificationFailureDecision::Exhausted { retry_after }) => {
                // The failure counter is atomic; clearing the challenge is best-effort.
                let _ = clear_auth_email_pending_code(&state, &email).await;
                rejected(build_auth_rate_limited_response(
                    "验证码尝试次数过多，请重新获取",
                    retry_after,
                ))
            }
            Err(response) => {
                let _ = clear_auth_email_pending_code(&state, &email).await;
                rejected(response)
            }
        });
    }
    let consumed = match consume_auth_email_verification_code(&state, &email).await {
        Ok(Some(consumed)) => {
            consumed.code_hash == pending.code_hash
                && super::auth_verification_token_matches(&consumed, token)
        }
        Ok(None) => false,
        Err(error) => {
            tracing::warn!(
                event_name = "auth_email_verification_consume_failed",
                error = %crate::error::redact_error_debug(&error),
                "failed to consume email verification challenge"
            );
            false
        }
    };
    let marked = consumed
        && mark_auth_email_verified(&state, &email, token)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(
                    event_name = "auth_registration_proof_store_failed",
                    error = %crate::error::redact_error_debug(&error),
                    "failed to store email registration proof"
                );
                false
            });
    if !marked {
        return Err(expired());
    }
    Ok(build_auth_json_response(
        http::StatusCode::OK,
        json!({ "message": "邮箱验证成功", "success": true }),
        None,
    ))
}

async fn verification_status(
    State(state): State<AppState>,
    context: PublicContext,
    body: axum::body::Bytes,
) -> UserResult<Response<Body>> {
    let limit = AUTH_VERIFICATION_STATUS_RATE_LIMIT;
    let ip = client_ip(&context);
    enforce_auth_ip_rate_limit(&state, limit, ip)
        .await
        .map_err(rejected)?;
    let body: AuthVerificationStatusRequest = parse(&body, "缺少请求体", "输入验证失败")?;
    let email = normalize_auth_email(&body.email).ok_or_else(|| invalid("邮箱格式无效"))?;
    let token = body.verification_token.trim();
    if token.is_empty() {
        return Err(invalid("验证会话无效或已过期"));
    }
    enforce_auth_identity_rate_limit(&state, limit, &email)
        .await
        .map_err(rejected)?;
    let pending = read_auth_email_verification_code(&state, &email)
        .await
        .ok()
        .flatten()
        .filter(|pending| super::auth_verification_token_matches(pending, token));
    let is_verified = auth_email_is_verified(&state, &email, token)
        .await
        .unwrap_or(false);
    if pending.is_none() && !is_verified {
        return Err(invalid("验证会话无效或已过期"));
    }
    let now = auth_now();
    let positive = |secs: i64| (secs > 0).then(|| i32::try_from(secs).ok()).flatten();
    let window = pending.as_ref().map(|p| code_window(&p.created_at));
    let (has_pending, cooldown, expires_in) = match window {
        Some((_, Some(expires))) if expires <= now => {
            let _ = clear_auth_email_pending_code(&state, &email).await;
            (false, None, None)
        }
        Some((created, expires)) => (
            true,
            created.and_then(|at| {
                let elapsed = now.signed_duration_since(at).num_seconds();
                positive(auth_verification_send_cooldown_seconds() - elapsed)
            }),
            expires.and_then(|at| positive(at.signed_duration_since(now).num_seconds())),
        ),
        None => (false, None, None),
    };
    Ok(build_auth_json_response(
        http::StatusCode::OK,
        json!({
            "email": email,
            "has_pending_code": has_pending,
            "is_verified": is_verified,
            "cooldown_remaining": cooldown,
            "code_expires_in": expires_in,
        }),
        None,
    ))
}
