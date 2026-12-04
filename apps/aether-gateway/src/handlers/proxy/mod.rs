mod body_buffer;
mod local;
mod websocket;

use self::body_buffer::{
    buffer_and_normalize_request_body, build_request_body_buffer_error_response,
    RequestBodyBufferError, RequestBodyBufferPolicy,
};
use self::local::{
    maybe_build_local_admin_proxy_response, maybe_build_local_internal_proxy_response,
};
pub(crate) use self::websocket::realtime::realtime_websocket;
pub(crate) use self::websocket::responses::responses_websocket;
use super::internal::resolve_local_proxy_execution_path;
pub(crate) use super::public::matches_model_mapping_for_models;
use crate::api::response::{
    build_client_response, build_client_response_from_parts, build_local_auth_rejection_response,
    build_local_http_error_response, build_local_http_error_response_with_request_path,
    build_local_overloaded_response, build_local_user_rpm_limited_response,
    insert_request_id_header_if_present,
};
use crate::constants::{
    CONTROL_CANDIDATE_ID_HEADER, DEPENDENCY_REASON_HEADER, EXECUTION_PATH_CONTROL_EXECUTE_STREAM,
    EXECUTION_PATH_CONTROL_EXECUTE_SYNC, EXECUTION_PATH_DISTRIBUTED_OVERLOADED,
    EXECUTION_PATH_EXECUTION_RUNTIME_STREAM, EXECUTION_PATH_EXECUTION_RUNTIME_SYNC,
    EXECUTION_PATH_LOCAL_AI_PUBLIC, EXECUTION_PATH_LOCAL_API_KEY_CONCURRENCY_LIMITED,
    EXECUTION_PATH_LOCAL_AUTH_DENIED, EXECUTION_PATH_LOCAL_EXECUTION_LOOP_DETECTED,
    EXECUTION_PATH_LOCAL_EXECUTION_PLANNING_TIMEOUT, EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS,
    EXECUTION_PATH_LOCAL_INVALID_REQUEST, EXECUTION_PATH_LOCAL_OVERLOADED,
    EXECUTION_PATH_LOCAL_RATE_LIMITED, EXECUTION_PATH_LOCAL_ROUTE_NOT_FOUND,
    EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH, EXECUTION_RUNTIME_LOOP_GUARD_HEADER,
    LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER,
};
use crate::control::{
    allows_control_execute_emergency, maybe_execute_via_control, request_model_local_rejection,
    should_buffer_request_for_local_auth, trusted_auth_local_rejection, GatewayControlDecision,
    GatewayPublicRequestContext,
};
use crate::executor::{
    beautify_local_execution_client_error_message, build_local_execution_runtime_miss_context,
    maybe_execute_stream_request, maybe_execute_sync_request,
    record_failed_usage_for_exhausted_request, record_failed_usage_for_runtime_miss_request,
    LocalExecutionRequestOutcome,
};
use crate::frontdoor_loop_guard::{
    frontdoor_self_loop_public_ai_path, request_has_execution_runtime_loop_guard,
};
use crate::handlers::shared::{
    build_admin_proxy_auth_required_response, build_admin_route_not_found_response, ip_rules_allow,
    json_ip_rules_allow, local_proxy_route_requires_buffered_body, request_enables_control_execute,
    should_strip_forwarded_provider_credential_header, should_strip_forwarded_trusted_admin_header,
};
use crate::headers::{
    effective_client_ip, extract_or_generate_trace_id, request_origin_from_headers_and_remote_addr,
    should_skip_request_header,
};
use crate::router::RequestAdmissionError;
use crate::scheduler::candidate::{
    is_auth_api_key_concurrency_limit_skip_reason, AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
    LEGACY_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
};
use crate::stage_metrics::observe_gateway_stage_ms;
use crate::{
    AppState, FrontdoorUserRpmOutcome, GatewayError, GatewayFallbackMetricKind,
    GatewayFallbackReason, LocalExecutionRuntimeMissDiagnostic,
};
use axum::body::{to_bytes, Body, Bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{self, header::HeaderName, header::HeaderValue, Response};
use futures_util::StreamExt;
use std::{collections::BTreeMap, time::Instant};
use tracing::{debug, info, warn};

const OPENAI_CHAT_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 OpenAI Chat Completions 请求无法在本地执行：没有匹配到可用的执行路径";
const OPENAI_RESPONSES_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 OpenAI Responses 请求无法在本地执行：没有匹配到可用的执行路径";
const OPENAI_RESPONSES_COMPACT_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 OpenAI Responses Compact 请求无法在本地执行：没有匹配到可用的执行路径";
const OPENAI_SEARCH_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 OpenAI Search 请求无法在本地执行：没有匹配到可用的执行路径";
const CLAUDE_MESSAGES_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 Claude Messages 请求无法在本地执行：没有匹配到可用的执行路径";
const GEMINI_PUBLIC_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL: &str =
    "当前 Gemini Public 请求无法在本地执行：没有匹配到可用的执行路径";
const LOCAL_ROUTE_NOT_FOUND_DETAIL: &str = "Route not found";
const LOCAL_EXECUTION_LOOP_DETECTED_DETAIL: &str =
    "Gateway detected an execution runtime request loop back into the local frontdoor";
const AUTH_API_KEY_CONCURRENCY_LIMIT_REACHED_DETAIL: &str =
    "当前调用方 API Key 并发请求数已达上限，请稍后重试";
const PROVIDER_KEY_CAPACITY_LIMIT_REACHED_DETAIL: &str =
    "所有可用上游账号当前均已达到并发或 RPM 上限，请稍后重试";
const PROVIDER_KEY_CAPACITY_LIMIT_SKIP_REASONS: &[&str] = &[
    "provider_key_concurrency_limit_reached",
    "key_rpm_exhausted",
];
const LOCAL_EXECUTION_PLANNING_TIMEOUT_DETAIL: &str =
    "当前 AI 请求在本地执行规划阶段超时，请稍后重试";
const MANAGEMENT_TOKEN_PREFIX: &str = "ae-";
const LEGACY_MANAGEMENT_TOKEN_PREFIX: &str = "ae_";

fn finalize_request_body_buffer_rejection(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    remote_addr: &std::net::SocketAddr,
    started_at: &std::time::Instant,
    trace_id: &str,
    request_permit: Option<aether_runtime::AdmissionPermit>,
    error: &RequestBodyBufferError,
) -> Result<Response<Body>, GatewayError> {
    let response = build_request_body_buffer_error_response(trace_id, request_context, error)?;
    let execution_path = if matches!(error, RequestBodyBufferError::Overloaded { .. }) {
        EXECUTION_PATH_LOCAL_OVERLOADED
    } else {
        EXECUTION_PATH_LOCAL_INVALID_REQUEST
    };
    Ok(finalize_gateway_response_with_context(
        state,
        response,
        remote_addr,
        request_context,
        execution_path,
        started_at,
        request_permit,
    ))
}

fn local_execution_planning_timeout_parts(error: &GatewayError) -> Option<(&'static str, u64)> {
    match error {
        GatewayError::LocalExecutionPlanningTimeout {
            phase, timeout_ms, ..
        } => Some((*phase, *timeout_ms)),
        _ => None,
    }
}

struct LocalExecutionRuntimeMissCleanup<'a> {
    state: &'a AppState,
    request_id: &'a str,
}

impl Drop for LocalExecutionRuntimeMissCleanup<'_> {
    fn drop(&mut self) {
        self.state
            .clear_local_execution_runtime_miss_diagnostic(self.request_id);
    }
}

fn finalize_local_execution_planning_timeout(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    remote_addr: &std::net::SocketAddr,
    started_at: &std::time::Instant,
    trace_id: &str,
    request_id: &str,
    request_permit: Option<aether_runtime::AdmissionPermit>,
    control_decision: Option<&GatewayControlDecision>,
    phase: &'static str,
    timeout_ms: u64,
) -> Result<Response<Body>, GatewayError> {
    let sanitized_path_and_query =
        crate::middleware::sanitize_access_log_path(&request_context.request_path_and_query());
    warn!(
        event_name = "frontdoor_local_execution_planning_timeout",
        log_type = "ops",
        trace_id,
        request_id,
        method = %request_context.request_method,
        path = %sanitized_path_and_query,
        route_family = control_decision
            .and_then(|decision| decision.route_family.as_deref())
            .unwrap_or("-"),
        route_kind = control_decision
            .and_then(|decision| decision.route_kind.as_deref())
            .unwrap_or("-"),
        phase,
        timeout_ms,
        "gateway failed local execution before a candidate could be selected"
    );
    let mut response = build_local_http_error_response(
        trace_id,
        control_decision,
        http::StatusCode::GATEWAY_TIMEOUT,
        LOCAL_EXECUTION_PLANNING_TIMEOUT_DETAIL,
    )?;
    insert_request_id_header_if_present(response.headers_mut(), Some(request_id))?;
    Ok(finalize_gateway_response_with_context(
        state,
        response,
        remote_addr,
        request_context,
        EXECUTION_PATH_LOCAL_EXECUTION_PLANNING_TIMEOUT,
        started_at,
        request_permit,
    ))
}

fn local_execution_outcome_label(outcome: &LocalExecutionRequestOutcome) -> &'static str {
    match outcome {
        LocalExecutionRequestOutcome::Responded(_) => "responded",
        LocalExecutionRequestOutcome::Exhausted(_) => "exhausted",
        LocalExecutionRequestOutcome::NoPath => "no_path",
    }
}

fn local_execution_response_path(
    response: &Response<Body>,
    default_path: &'static str,
) -> &'static str {
    if response
        .extensions()
        .get::<crate::daily_usage_limit::DailyUsageLimitedResponse>()
        .is_some()
    {
        EXECUTION_PATH_LOCAL_RATE_LIMITED
    } else {
        default_path
    }
}

fn request_hits_execution_loop_guard(parts: &http::request::Parts) -> bool {
    request_has_execution_runtime_loop_guard(&parts.headers)
        && frontdoor_self_loop_public_ai_path(parts.uri.path())
}

fn execution_runtime_candidate_header_value(decision: &GatewayControlDecision) -> &'static str {
    if decision.is_execution_runtime_candidate() {
        "true"
    } else {
        "false"
    }
}

fn api_key_remote_ip_allowed(ip_rules: Option<&[String]>, remote_ip: std::net::IpAddr) -> bool {
    ip_rules_allow(ip_rules, remote_ip)
}

async fn maybe_promote_management_token_admin_principal(
    state: &AppState,
    client_ip: std::net::IpAddr,
    headers: &http::HeaderMap,
    trace_id: &str,
    request_context: &mut GatewayPublicRequestContext,
) -> Result<(), GatewayError> {
    let Some(decision) = request_context.control_decision.as_mut() else {
        return Ok(());
    };
    if decision.route_class.as_deref() != Some("admin_proxy") || decision.admin_principal.is_some()
    {
        return Ok(());
    }

    let authenticated = match crate::management_token_auth::authenticate_management_token(
        state, headers, client_ip,
    )
    .await
    {
        Ok(authenticated) => authenticated,
        Err(crate::management_token_auth::ManagementTokenAuthError::Unavailable) => {
            return Err(GatewayError::Internal(
                "management token authentication unavailable".to_string(),
            ))
        }
        Err(
            crate::management_token_auth::ManagementTokenAuthError::Missing
            | crate::management_token_auth::ManagementTokenAuthError::Invalid,
        ) => return Ok(()),
    };

    decision.admin_principal = Some(crate::control::GatewayAdminPrincipalContext {
        user_id: authenticated.user.id.clone(),
        user_role: authenticated.user.role.clone(),
        session_id: None,
        management_token_id: Some(authenticated.token.id.clone()),
        management_token_permissions: Some(authenticated.permissions),
    });

    let remote_ip = client_ip.to_string();
    if let Err(err) = state
        .record_management_token_usage(&authenticated.token.id, Some(remote_ip.as_str()))
        .await
    {
        warn!(
            trace_id = %trace_id,
            token_id = %authenticated.token.id,
            error = ?err,
            "gateway failed to record management token usage"
        );
    }
    Ok(())
}

fn request_is_stream(
    parts: &http::request::Parts,
    decision: &GatewayControlDecision,
    body_bytes: &Bytes,
) -> bool {
    let Some(plan_kind) =
        crate::ai_serving::api::resolve_execution_runtime_stream_plan_kind(parts, decision)
    else {
        return false;
    };
    let Some((body_json, body_base64)) =
        crate::ai_serving::api::parse_direct_request_body(parts, body_bytes)
    else {
        return false;
    };
    crate::ai_serving::api::is_matching_stream_request(
        plan_kind,
        parts,
        &body_json,
        body_base64.as_deref(),
    )
}

fn collect_response_headers(headers: &http::HeaderMap) -> BTreeMap<String, String> {
    let connection_declared = aether_http::connection_declared_header_names(
        headers
            .get_all(http::header::CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok()),
    );
    headers
        .iter()
        .filter_map(|(name, value)| {
            let normalized = name.as_str().to_ascii_lowercase();
            if crate::headers::should_skip_response_header(&normalized)
                || connection_declared.contains(&normalized)
            {
                return None;
            }
            value
                .to_str()
                .ok()
                .map(|value| (normalized, value.to_string()))
        })
        .collect()
}

fn replace_response_headers(
    headers: &mut http::HeaderMap,
    values: &BTreeMap<String, String>,
) -> Result<(), GatewayError> {
    headers.clear();
    for (name, value) in values {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|err| GatewayError::Internal(err.to_string()))?,
            HeaderValue::from_str(value).map_err(|err| GatewayError::Internal(err.to_string()))?,
        );
    }
    Ok(())
}

fn take_redaction_session_for_response(
    headers: &http::HeaderMap,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Option<crate::privacy::RedactionSession> {
    let candidate_id = headers
        .get(CONTROL_CANDIDATE_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    redaction_slot.take_for_candidate(candidate_id)
}

async fn restore_redacted_sync_execution_response(
    response: Response<Body>,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Result<Response<Body>, GatewayError> {
    let (mut parts, body) = response.into_parts();
    let Some(session) = take_redaction_session_for_response(&parts.headers, redaction_slot) else {
        return Ok(Response::from_parts(parts, body));
    };
    let mut headers = collect_response_headers(&parts.headers);
    let response_body_limit = crate::headers::max_redacted_sync_response_body_bytes();
    let body_bytes = to_bytes(
        body,
        usize::try_from(response_body_limit).unwrap_or(usize::MAX),
    )
    .await
    .map_err(|err| {
        GatewayError::Internal(format!(
            "failed to buffer redacted sync response within {response_body_limit} bytes: {err}"
        ))
    })?;
    let restored =
        crate::privacy::restore_sync_response_body(&mut headers, body_bytes.as_ref(), &session)?;
    replace_response_headers(&mut parts.headers, &headers)?;
    Ok(Response::from_parts(parts, Body::from(restored.body)))
}

fn restore_redacted_stream_execution_response(
    response: Response<Body>,
    redaction_slot: &crate::privacy::RedactionSessionSlot,
) -> Result<Response<Body>, GatewayError> {
    let (mut parts, body) = response.into_parts();
    let Some(session) = take_redaction_session_for_response(&parts.headers, redaction_slot) else {
        return Ok(Response::from_parts(parts, body));
    };
    let headers = collect_response_headers(&parts.headers);
    let _ = crate::privacy::StreamingResponseRestorer::new(&headers, &session)?;
    replace_response_headers(&mut parts.headers, &headers)?;
    parts.headers.remove(http::header::CONTENT_LENGTH);
    let stream_headers = headers;
    let stream = async_stream::stream! {
        let mut restorer = match crate::privacy::StreamingResponseRestorer::new(&stream_headers, &session) {
            Ok(restorer) => restorer,
            Err(err) => {
                yield Err(std::io::Error::other(format!("{err:?}")));
                return;
            }
        };
        let mut body_stream = body.into_data_stream();
        while let Some(chunk) = body_stream.next().await {
            match chunk {
                Ok(chunk) => match restorer.push_chunk(chunk.as_ref()) {
                    Ok(restored) if restored.is_empty() => {}
                    Ok(restored) => yield Ok(Bytes::from(restored)),
                    Err(err) => {
                        yield Err(std::io::Error::other(format!("{err:?}")));
                        return;
                    }
                },
                Err(err) => {
                    yield Err(std::io::Error::other(err.to_string()));
                    return;
                }
            }
        }
        match restorer.finish() {
            Ok(restored) if restored.is_empty() => {}
            Ok(restored) => yield Ok(Bytes::from(restored)),
            Err(err) => yield Err(std::io::Error::other(format!("{err:?}"))),
        }
    };
    Ok(Response::from_parts(parts, Body::from_stream(stream)))
}

pub(crate) async fn proxy_request(
    State(state): State<AppState>,
    ConnectInfo(remote_addr): ConnectInfo<std::net::SocketAddr>,
    request: Request,
) -> Result<Response<Body>, GatewayError> {
    crate::request_lifecycle::run_request_with_usage(
        state.usage_runtime.clone(),
        Box::pin(proxy_request_inner(state, remote_addr, request)),
    )
    .await
}

async fn proxy_request_inner(
    state: AppState,
    remote_addr: std::net::SocketAddr,
    request: Request,
) -> Result<Response<Body>, GatewayError> {
    let started_at = Instant::now();
    let direct_client_ip = effective_client_ip(request.headers(), &remote_addr);
    let trace_id = extract_or_generate_trace_id(request.headers());
    let accepted_at = request
        .extensions()
        .get::<aether_gateway_frontdoor::GatewayRequestAcceptedAt>()
        .map(|accepted_at| accepted_at.0)
        .unwrap_or(started_at);
    crate::request_diagnostics::record_request_accepted_at(accepted_at);
    if request
        .extensions()
        .get::<aether_gateway_frontdoor::GatewayRequestAcceptedAt>()
        .is_some()
    {
        observe_gateway_stage_ms(
            "frontdoor_handler_queue",
            started_at.duration_since(accepted_at).as_millis() as u64,
        );
    }
    let mut request_permit = match state.try_acquire_request_permit().await {
        Ok(permit) => permit,
        Err(RequestAdmissionError::Local(aether_runtime::ConcurrencyError::Saturated {
            gate,
            limit,
        })) => {
            let trace_id = extract_or_generate_trace_id(request.headers());
            let response = build_local_overloaded_response(
                &trace_id,
                None,
                Some(request.uri().path()),
                gate,
                limit,
            )?;
            return Ok(finalize_gateway_response(
                &state,
                response,
                &trace_id,
                &remote_addr,
                direct_client_ip,
                request.method(),
                request
                    .uri()
                    .path_and_query()
                    .map(|value| value.as_str())
                    .unwrap_or("/"),
                None,
                EXECUTION_PATH_LOCAL_OVERLOADED,
                &started_at,
                None,
            ));
        }
        Err(RequestAdmissionError::Local(aether_runtime::ConcurrencyError::Closed { gate })) => {
            return Err(GatewayError::Internal(format!(
                "gateway request concurrency gate {gate} is closed"
            )));
        }
        Err(RequestAdmissionError::Distributed(
            aether_runtime_state::RuntimeSemaphoreError::Saturated { gate, limit },
        ))
        | Err(RequestAdmissionError::Distributed(
            aether_runtime_state::RuntimeSemaphoreError::Unavailable { gate, limit, .. },
        )) => {
            let trace_id = extract_or_generate_trace_id(request.headers());
            let response = build_local_overloaded_response(
                &trace_id,
                None,
                Some(request.uri().path()),
                gate,
                limit,
            )?;
            return Ok(finalize_gateway_response(
                &state,
                response,
                &trace_id,
                &remote_addr,
                direct_client_ip,
                request.method(),
                request
                    .uri()
                    .path_and_query()
                    .map(|value| value.as_str())
                    .unwrap_or("/"),
                None,
                EXECUTION_PATH_DISTRIBUTED_OVERLOADED,
                &started_at,
                None,
            ));
        }
        Err(RequestAdmissionError::Distributed(
            aether_runtime_state::RuntimeSemaphoreError::InvalidConfiguration(message),
        )) => return Err(GatewayError::Internal(message)),
    };
    let request_admission_ms = started_at.elapsed().as_millis() as u64;
    observe_gateway_stage_ms("frontdoor_admission", request_admission_ms);
    let (mut parts, body) = request.into_parts();
    let mut request_body = Some(body);
    let client_ip = direct_client_ip;
    match state.admin_security_ip_blacklisted(client_ip).await {
        Ok(true) => {
            warn!(
                event_name = "frontdoor_ip_blacklist_rejected",
                log_type = "event",
                trace_id = %trace_id,
                client_ip = %client_ip,
                path = %parts.uri.path(),
                "gateway rejected blacklisted client IP"
            );
            let response = build_local_http_error_response_with_request_path(
                &trace_id,
                None,
                Some(parts.uri.path()),
                http::StatusCode::FORBIDDEN,
                "当前 IP 已被禁止访问",
            )?;
            return Ok(finalize_gateway_response(
                &state,
                response,
                &trace_id,
                &remote_addr,
                client_ip,
                &parts.method,
                parts
                    .uri
                    .path_and_query()
                    .map(|value| value.as_str())
                    .unwrap_or("/"),
                None,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                &started_at,
                request_permit.take(),
            ));
        }
        Ok(false) => {}
        Err(err) => {
            warn!(
                event_name = "frontdoor_ip_blacklist_check_failed",
                log_type = "ops",
                trace_id = %trace_id,
                client_ip = %client_ip,
                error = ?err,
                "gateway rejected request because IP blacklist state is unavailable"
            );
            let response = build_local_http_error_response_with_request_path(
                &trace_id,
                None,
                Some(parts.uri.path()),
                http::StatusCode::SERVICE_UNAVAILABLE,
                "IP 访问控制暂时不可用",
            )?;
            return Ok(finalize_gateway_response(
                &state,
                response,
                &trace_id,
                &remote_addr,
                client_ip,
                &parts.method,
                parts
                    .uri
                    .path_and_query()
                    .map(|value| value.as_str())
                    .unwrap_or("/"),
                None,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                &started_at,
                request_permit.take(),
            ));
        }
    }
    let redaction_slot = crate::privacy::RedactionSessionSlot::default();
    parts.extensions.insert(redaction_slot.clone());
    let mut request_origin =
        request_origin_from_headers_and_remote_addr(&parts.headers, &remote_addr);
    request_origin.client_ip = Some(client_ip.to_string());
    parts.extensions.insert(request_origin);
    let trace_id = extract_or_generate_trace_id(&parts.headers);
    if request_hits_execution_loop_guard(&parts) {
        warn!(
            event_name = "frontdoor_execution_loop_detected",
            log_type = "ops",
            trace_id = %trace_id,
            method = %parts.method,
            path = %parts.uri.path(),
            loop_guard_header = EXECUTION_RUNTIME_LOOP_GUARD_HEADER,
            "gateway rejected execution runtime request loop into frontdoor"
        );
        let response = build_local_http_error_response_with_request_path(
            &trace_id,
            None,
            Some(parts.uri.path()),
            http::StatusCode::LOOP_DETECTED,
            LOCAL_EXECUTION_LOOP_DETECTED_DETAIL,
        )?;
        return Ok(finalize_gateway_response(
            &state,
            response,
            &trace_id,
            &remote_addr,
            client_ip,
            &parts.method,
            parts
                .uri
                .path_and_query()
                .map(|value| value.as_str())
                .unwrap_or("/"),
            None,
            EXECUTION_PATH_LOCAL_EXECUTION_LOOP_DETECTED,
            &started_at,
            request_permit.take(),
        ));
    }
    let request_context_started_at = Instant::now();
    let mut request_context = crate::control::resolve_public_request_context_without_trusted_auth(
        &state,
        &parts.method,
        &parts.uri,
        &parts.headers,
        &trace_id,
    )
    .await?;
    request_context.client_ip = Some(client_ip.to_string());
    maybe_promote_management_token_admin_principal(
        &state,
        client_ip,
        &parts.headers,
        &trace_id,
        &mut request_context,
    )
    .await?;
    if let Some(auth_context) = request_context
        .control_decision
        .as_ref()
        .and_then(|decision| decision.auth_context.as_ref())
    {
        if !api_key_remote_ip_allowed(auth_context.ip_rules.as_deref(), client_ip) {
            let rejection = crate::control::GatewayLocalAuthRejection::IpNotAllowed {
                remote_ip: client_ip.to_string(),
            };
            let response = build_local_auth_rejection_response(
                &trace_id,
                request_context.control_decision.as_ref(),
                &rejection,
            )?;
            return Ok(finalize_gateway_response_with_context(
                &state,
                response,
                &remote_addr,
                &request_context,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                &started_at,
                request_permit.take(),
            ));
        }
    }
    let request_context_ms = request_context_started_at.elapsed().as_millis() as u64;
    observe_gateway_stage_ms("frontdoor_context", request_context_ms);
    if request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            decision.route_family.as_deref() == Some("api_keys_manage")
                && decision.route_kind.as_deref() == Some("list_api_keys")
        })
    {
        info!(
            event_name = "admin_api_keys_route_breakdown",
            log_type = "event",
            trace_id = %trace_id,
            method = %parts.method,
            path = %parts.uri.path(),
            request_admission_ms,
            request_context_ms,
            "measured admin api keys route pre-handler timing"
        );
    }
    let local_proxy_body = if local_proxy_route_requires_buffered_body(&request_context) {
        {
            let body_buffer_policy =
                RequestBodyBufferPolicy::for_request_context(&state, &request_context);
            let stage_started_at = Instant::now();
            let body = buffer_and_normalize_request_body(
                &mut request_body,
                &mut parts.headers,
                "local proxy body buffering should own request body",
                &trace_id,
                &parts.method,
                &request_context.request_path_and_query(),
                "local_proxy",
                body_buffer_policy,
            )
            .await;
            observe_gateway_stage_ms(
                "frontdoor_body_buffer",
                stage_started_at.elapsed().as_millis() as u64,
            );
            match body {
                Ok(body) => Some(body),
                Err(err) => {
                    return finalize_request_body_buffer_rejection(
                        &state,
                        &request_context,
                        &remote_addr,
                        &started_at,
                        &trace_id,
                        request_permit.take(),
                        &err,
                    );
                }
            }
        }
    } else {
        None
    };
    let method = request_context.request_method.clone();
    let request_path_and_query = request_context.request_path_and_query();
    let path_and_query = request_path_and_query.as_str();
    let control_decision = request_context.control_decision.as_ref();
    if let Some(response) = maybe_build_local_internal_proxy_response(
        &state,
        &request_context,
        &remote_addr,
        &parts.headers,
        local_proxy_body.as_ref(),
    )
    .await?
    {
        let execution_path =
            resolve_local_proxy_execution_path(&response, EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            execution_path,
            &started_at,
            request_permit.take(),
        ));
    }
    if let Some(response) = maybe_build_local_admin_proxy_response(
        &state,
        &request_context,
        &remote_addr,
        &parts.headers,
        local_proxy_body.as_ref(),
    )
    .await?
    {
        let execution_path =
            resolve_local_proxy_execution_path(&response, EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            execution_path,
            &started_at,
            request_permit.take(),
        ));
    }
    if request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            decision.route_class.as_deref() == Some("admin_proxy")
                && decision.admin_principal.is_none()
        })
    {
        let response = build_admin_proxy_auth_required_response(&request_context);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            &started_at,
            request_permit.take(),
        ));
    }
    if request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            decision.route_class.as_deref() == Some("admin_proxy")
                && decision.admin_principal.is_some()
        })
    {
        let response = build_admin_route_not_found_response(&request_context);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            &started_at,
            request_permit.take(),
        ));
    }
    if request_context.request_path.starts_with("/api/admin/") {
        let response = build_admin_route_not_found_response(&request_context);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            &started_at,
            request_permit.take(),
        ));
    }
    if let Some(response) = super::public::maybe_build_local_public_support_response(
        &state,
        &request_context,
        &parts.headers,
        &remote_addr,
        client_ip,
        local_proxy_body.as_ref(),
    )
    .await
    {
        let execution_path =
            resolve_local_proxy_execution_path(&response, EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            execution_path,
            &started_at,
            request_permit.take(),
        ));
    }
    if request_context
        .control_decision
        .as_ref()
        .and_then(|decision| decision.route_class.as_deref())
        == Some("public_support")
    {
        let response =
            super::public::build_public_support_route_not_found_response(&request_context);
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            &started_at,
            request_permit.take(),
        ));
    }
    if let Some(buffered_body) = local_proxy_body {
        request_body = Some(Body::from(buffered_body));
    }
    let should_try_control_execute = control_decision
        .map(|decision| {
            decision.is_execution_runtime_candidate()
                && decision.route_class.as_deref() == Some("ai_public")
        })
        .unwrap_or(false);
    let should_buffer_for_local_ai_public =
        super::public::ai_public_local_requires_buffered_body(&request_context);
    let should_buffer_for_local_auth =
        should_buffer_request_for_local_auth(control_decision, &parts.headers);
    let should_buffer_body = should_try_control_execute
        || should_buffer_for_local_auth
        || should_buffer_for_local_ai_public;

    let allow_control_execute_fallback = should_try_control_execute
        && control_decision.is_some_and(allows_control_execute_emergency)
        && request_enables_control_execute(&parts.headers);

    let buffered_body = if should_buffer_body {
        {
            let body_buffer_policy =
                RequestBodyBufferPolicy::for_request_context(&state, &request_context);
            let stage_started_at = Instant::now();
            let body = buffer_and_normalize_request_body(
                &mut request_body,
                &mut parts.headers,
                "buffered auth/execution runtime path should own request body",
                &trace_id,
                &parts.method,
                &request_context.request_path_and_query(),
                "auth_execution",
                body_buffer_policy,
            )
            .await;
            observe_gateway_stage_ms(
                "frontdoor_body_buffer",
                stage_started_at.elapsed().as_millis() as u64,
            );
            match body {
                Ok(body) => Some(body),
                Err(err) => {
                    return finalize_request_body_buffer_rejection(
                        &state,
                        &request_context,
                        &remote_addr,
                        &started_at,
                        &trace_id,
                        request_permit.take(),
                        &err,
                    );
                }
            }
        }
    } else {
        None
    };

    if let Some(rejection) = trusted_auth_local_rejection(control_decision, &parts.headers) {
        let response =
            build_local_auth_rejection_response(&trace_id, control_decision, &rejection)?;
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_LOCAL_AUTH_DENIED,
            &started_at,
            request_permit.take(),
        ));
    }

    if let Some(buffered_body) = buffered_body.as_ref() {
        let auth_model_started_at = Instant::now();
        let model_rejection = request_model_local_rejection(
            &state,
            control_decision,
            &parts.uri,
            &parts.headers,
            buffered_body,
        )
        .await?;
        observe_gateway_stage_ms(
            "frontdoor_auth_model",
            auth_model_started_at.elapsed().as_millis() as u64,
        );
        if let Some(rejection) = model_rejection {
            let response =
                build_local_auth_rejection_response(&trace_id, control_decision, &rejection)?;
            return Ok(finalize_gateway_response_with_context(
                &state,
                response,
                &remote_addr,
                &request_context,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                &started_at,
                request_permit.take(),
            ));
        }
    }

    let mut limits_control_decision = None;
    let ip_whitelist_applies =
        control_decision.and_then(|decision| decision.route_class.as_deref()) == Some("ai_public");
    let ip_whitelisted = if ip_whitelist_applies {
        state.admin_security_ip_whitelisted(client_ip).await
    } else {
        Ok(false)
    };
    match ip_whitelisted {
        Ok(true) => {
            limits_control_decision = control_decision.cloned();
            if let Some(auth) = limits_control_decision
                .as_mut()
                .and_then(|decision| decision.auth_context.as_mut())
            {
                auth.ip_bypass_limits = true;
            }
        }
        Ok(false) => {}
        Err(err) => {
            warn!(
                event_name = "frontdoor_ip_whitelist_check_failed",
                log_type = "ops",
                trace_id = %trace_id,
                client_ip = %client_ip,
                error = ?err,
                "gateway continued with rate limiting after IP whitelist check error"
            );
        }
    }
    let control_decision = limits_control_decision.as_ref().or(control_decision);

    let rpm_started_at = Instant::now();
    let rate_limit_outcome = if control_decision
        .and_then(|decision| decision.auth_context.as_ref())
        .is_some_and(|auth| auth.ip_bypass_limits)
    {
        FrontdoorUserRpmOutcome::NotApplicable
    } else {
        state
            .frontdoor_user_rpm()
            .check_and_consume(&state, control_decision)
            .await?
    };
    observe_gateway_stage_ms("frontdoor_rpm", rpm_started_at.elapsed().as_millis() as u64);
    if let FrontdoorUserRpmOutcome::Rejected(rejection) = &rate_limit_outcome {
        let auth_context = control_decision.and_then(|decision| decision.auth_context.as_ref());
        let user_id = auth_context
            .map(|auth_context| auth_context.user_id.as_str())
            .unwrap_or("-");
        let api_key_id = auth_context
            .map(|auth_context| auth_context.api_key_id.as_str())
            .unwrap_or("-");
        let path_and_query =
            crate::middleware::sanitize_access_log_path(&request_context.request_path_and_query());
        info!(
            event_name = "frontdoor_user_rpm_rejected",
            log_type = "event",
            trace_id = %trace_id,
            method = %parts.method,
            path = %path_and_query,
            user_id,
            api_key_id,
            scope = rejection.scope,
            limit = rejection.limit,
            retry_after = rejection.retry_after,
            "gateway rejected request at frontdoor user rpm limit"
        );
        let response =
            build_local_user_rpm_limited_response(&trace_id, control_decision, rejection)?;
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_LOCAL_RATE_LIMITED,
            &started_at,
            request_permit.take(),
        ));
    }

    let local_ai_public_started_at = Instant::now();
    let local_ai_public_response = super::public::maybe_build_local_ai_public_response(
        &request_context,
        buffered_body.as_ref(),
    )
    .await;
    observe_gateway_stage_ms(
        "frontdoor_local_ai_public",
        local_ai_public_started_at.elapsed().as_millis() as u64,
    );
    if let Some(response) = local_ai_public_response {
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_LOCAL_AI_PUBLIC,
            &started_at,
            request_permit.take(),
        ));
    }

    if control_decision.is_none() {
        let response = build_local_http_error_response_with_request_path(
            &trace_id,
            None,
            Some(request_context.request_path.as_str()),
            http::StatusCode::NOT_FOUND,
            LOCAL_ROUTE_NOT_FOUND_DETAIL,
        )?;
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            EXECUTION_PATH_LOCAL_ROUTE_NOT_FOUND,
            &started_at,
            request_permit.take(),
        ));
    }

    if control_decision.is_some_and(|decision| {
        decision.route_class.as_deref() == Some("ai_public") && decision.execution_runtime_candidate
    }) {
        let activity = state.request_activity.begin().into_admission_permit();
        crate::request_lifecycle::track_request_activity(activity.clone());
        request_permit = aether_runtime::AdmissionPermit::combine(
            request_permit.into_iter().chain(Some(activity)),
        );
    }
    if should_try_control_execute {
        let execution_request_id = uuid::Uuid::new_v4().to_string();
        let _runtime_miss_cleanup = LocalExecutionRuntimeMissCleanup {
            state: &state,
            request_id: execution_request_id.as_str(),
        };
        let buffered_body = buffered_body
            .as_ref()
            .expect("execution runtime/control auth gate should have buffered request body");
        let stream_request = control_decision
            .is_some_and(|decision| request_is_stream(&parts, decision, buffered_body));
        let mut local_execution_exhaustion = None;
        if stream_request {
            let execute_stream_started_at = Instant::now();
            let stream_outcome = match maybe_execute_stream_request(
                &state,
                &parts,
                buffered_body,
                &trace_id,
                &execution_request_id,
                control_decision,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(err) => {
                    observe_gateway_stage_ms(
                        "frontdoor_execute_stream",
                        execute_stream_started_at.elapsed().as_millis() as u64,
                    );
                    if let Some((phase, timeout_ms)) = local_execution_planning_timeout_parts(&err)
                    {
                        return finalize_local_execution_planning_timeout(
                            &state,
                            &request_context,
                            &remote_addr,
                            &started_at,
                            &trace_id,
                            &execution_request_id,
                            request_permit.take(),
                            control_decision,
                            phase,
                            timeout_ms,
                        );
                    }
                    return Err(err);
                }
            };
            observe_gateway_stage_ms(
                "frontdoor_execute_stream",
                execute_stream_started_at.elapsed().as_millis() as u64,
            );
            debug!(
                event_name = "proxy_stream_local_execute_outcome",
                log_type = "debug",
                trace_id = %trace_id,
                request_id = %execution_request_id,
                outcome = local_execution_outcome_label(&stream_outcome),
                route_family = control_decision
                    .and_then(|decision| decision.route_family.as_deref())
                    .unwrap_or("-"),
                route_kind = control_decision
                    .and_then(|decision| decision.route_kind.as_deref())
                    .unwrap_or("-"),
                request_path = %crate::middleware::sanitize_access_log_path(
                    &request_context.request_path_and_query()
                ),
                "gateway local stream execution returned to proxy"
            );
            match stream_outcome {
                LocalExecutionRequestOutcome::Responded(execution_runtime_response) => {
                    crate::executor::record_failed_usage_for_deferred_response(
                        &state,
                        &execution_runtime_response,
                    )
                    .await;
                    let execution_runtime_response = restore_redacted_stream_execution_response(
                        execution_runtime_response,
                        &redaction_slot,
                    )?;
                    let execution_path = local_execution_response_path(
                        &execution_runtime_response,
                        EXECUTION_PATH_EXECUTION_RUNTIME_STREAM,
                    );
                    state.clear_local_execution_runtime_miss_diagnostic(&execution_request_id);
                    return Ok(finalize_gateway_response_with_context(
                        &state,
                        execution_runtime_response,
                        &remote_addr,
                        &request_context,
                        execution_path,
                        &started_at,
                        request_permit.take(),
                    ));
                }
                LocalExecutionRequestOutcome::Exhausted(outcome) => {
                    local_execution_exhaustion = Some(outcome);
                }
                LocalExecutionRequestOutcome::NoPath => {}
            }
        }
        let execute_sync_started_at = Instant::now();
        let sync_outcome = match maybe_execute_sync_request(
            &state,
            &parts,
            buffered_body,
            &trace_id,
            &execution_request_id,
            control_decision,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(err) => {
                observe_gateway_stage_ms(
                    "frontdoor_execute_sync",
                    execute_sync_started_at.elapsed().as_millis() as u64,
                );
                if let Some((phase, timeout_ms)) = local_execution_planning_timeout_parts(&err) {
                    return finalize_local_execution_planning_timeout(
                        &state,
                        &request_context,
                        &remote_addr,
                        &started_at,
                        &trace_id,
                        &execution_request_id,
                        request_permit.take(),
                        control_decision,
                        phase,
                        timeout_ms,
                    );
                }
                return Err(err);
            }
        };
        observe_gateway_stage_ms(
            "frontdoor_execute_sync",
            execute_sync_started_at.elapsed().as_millis() as u64,
        );
        match sync_outcome {
            LocalExecutionRequestOutcome::Responded(execution_runtime_response) => {
                crate::executor::record_failed_usage_for_deferred_response(
                    &state,
                    &execution_runtime_response,
                )
                .await;
                let execution_runtime_response = restore_redacted_sync_execution_response(
                    execution_runtime_response,
                    &redaction_slot,
                )
                .await?;
                let execution_path = local_execution_response_path(
                    &execution_runtime_response,
                    EXECUTION_PATH_EXECUTION_RUNTIME_SYNC,
                );
                state.clear_local_execution_runtime_miss_diagnostic(&execution_request_id);
                return Ok(finalize_gateway_response_with_context(
                    &state,
                    execution_runtime_response,
                    &remote_addr,
                    &request_context,
                    execution_path,
                    &started_at,
                    request_permit.take(),
                ));
            }
            LocalExecutionRequestOutcome::Exhausted(outcome) => {
                local_execution_exhaustion = Some(outcome);
            }
            LocalExecutionRequestOutcome::NoPath => {}
        }
        if parts.method != http::Method::POST {
            let execute_stream_started_at = Instant::now();
            let stream_outcome = match maybe_execute_stream_request(
                &state,
                &parts,
                buffered_body,
                &trace_id,
                &execution_request_id,
                control_decision,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(err) => {
                    observe_gateway_stage_ms(
                        "frontdoor_execute_stream",
                        execute_stream_started_at.elapsed().as_millis() as u64,
                    );
                    if let Some((phase, timeout_ms)) = local_execution_planning_timeout_parts(&err)
                    {
                        return finalize_local_execution_planning_timeout(
                            &state,
                            &request_context,
                            &remote_addr,
                            &started_at,
                            &trace_id,
                            &execution_request_id,
                            request_permit.take(),
                            control_decision,
                            phase,
                            timeout_ms,
                        );
                    }
                    return Err(err);
                }
            };
            observe_gateway_stage_ms(
                "frontdoor_execute_stream",
                execute_stream_started_at.elapsed().as_millis() as u64,
            );
            match stream_outcome {
                LocalExecutionRequestOutcome::Responded(execution_runtime_response) => {
                    crate::executor::record_failed_usage_for_deferred_response(
                        &state,
                        &execution_runtime_response,
                    )
                    .await;
                    let execution_runtime_response = restore_redacted_stream_execution_response(
                        execution_runtime_response,
                        &redaction_slot,
                    )?;
                    let execution_path = local_execution_response_path(
                        &execution_runtime_response,
                        EXECUTION_PATH_EXECUTION_RUNTIME_STREAM,
                    );
                    state.clear_local_execution_runtime_miss_diagnostic(&execution_request_id);
                    return Ok(finalize_gateway_response_with_context(
                        &state,
                        execution_runtime_response,
                        &remote_addr,
                        &request_context,
                        execution_path,
                        &started_at,
                        request_permit.take(),
                    ));
                }
                LocalExecutionRequestOutcome::Exhausted(outcome) => {
                    local_execution_exhaustion = Some(outcome);
                }
                LocalExecutionRequestOutcome::NoPath => {}
            }
        }
        if allow_control_execute_fallback {
            match maybe_execute_via_control(
                &state,
                &parts,
                buffered_body.clone(),
                &trace_id,
                &execution_request_id,
                control_decision,
                stream_request,
            )
            .await?
            {
                LocalExecutionRequestOutcome::Responded(control_response) => {
                    crate::executor::record_failed_usage_for_deferred_response(
                        &state,
                        &control_response,
                    )
                    .await;
                    let reason = GatewayFallbackReason::ControlExecuteEmergency;
                    let control_execution_path = if stream_request {
                        EXECUTION_PATH_CONTROL_EXECUTE_STREAM
                    } else {
                        EXECUTION_PATH_CONTROL_EXECUTE_SYNC
                    };
                    state.record_fallback_metric(
                        GatewayFallbackMetricKind::ControlExecuteFallback,
                        control_decision,
                        None,
                        Some(control_execution_path),
                        reason,
                    );
                    state.record_fallback_metric(
                        GatewayFallbackMetricKind::RemoteExecuteEmergency,
                        control_decision,
                        None,
                        Some(control_execution_path),
                        reason,
                    );
                    let control_response = if stream_request {
                        restore_redacted_stream_execution_response(
                            control_response,
                            &redaction_slot,
                        )?
                    } else {
                        restore_redacted_sync_execution_response(control_response, &redaction_slot)
                            .await?
                    };
                    let mut control_response = control_response;
                    state.clear_local_execution_runtime_miss_diagnostic(&execution_request_id);
                    control_response.headers_mut().insert(
                        HeaderName::from_static(DEPENDENCY_REASON_HEADER),
                        HeaderValue::from_static(reason.as_label_value()),
                    );
                    return Ok(finalize_gateway_response_with_context(
                        &state,
                        control_response,
                        &remote_addr,
                        &request_context,
                        control_execution_path,
                        &started_at,
                        request_permit.take(),
                    ));
                }
                LocalExecutionRequestOutcome::Exhausted(outcome) => {
                    local_execution_exhaustion = Some(outcome);
                }
                LocalExecutionRequestOutcome::NoPath => {}
            }
        }
        let local_execution_runtime_miss_diagnostic =
            state.take_local_execution_runtime_miss_diagnostic(&execution_request_id);
        let local_execution_runtime_miss_context = build_local_execution_runtime_miss_context(
            &state,
            &execution_request_id,
            control_decision,
        )
        .await;
        let auth_api_key_concurrency_limited = diagnostic_is_auth_api_key_concurrency_limited(
            local_execution_runtime_miss_diagnostic.as_ref(),
        ) || local_execution_runtime_miss_context
            .all_candidates_skipped_for_reason(AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON)
            || local_execution_runtime_miss_context
                .all_candidates_skipped_for_reason(LEGACY_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON);
        let provider_key_capacity_limited = local_execution_runtime_miss_diagnostic
            .as_ref()
            .map(|diagnostic| diagnostic_is_provider_key_capacity_limited(Some(diagnostic)))
            .unwrap_or_else(|| {
                local_execution_runtime_miss_context
                    .all_candidates_skipped_for_reasons(PROVIDER_KEY_CAPACITY_LIMIT_SKIP_REASONS)
            });
        let local_execution_runtime_miss_detail = provider_key_capacity_limited
            .then_some(PROVIDER_KEY_CAPACITY_LIMIT_REACHED_DETAIL.to_string())
            .or_else(|| {
                (!auth_api_key_concurrency_limited)
                    .then(|| {
                        local_execution_runtime_miss_context
                            .all_provider_request_body_build_failures_detail()
                    })
                    .flatten()
            })
            .or_else(|| {
                local_execution_runtime_miss_detail(
                    control_decision,
                    local_execution_runtime_miss_diagnostic.as_ref(),
                    auth_api_key_concurrency_limited,
                    stream_request,
                )
            })
            .unwrap_or_else(|| "当前 AI 请求无法在本地执行：没有匹配到可用的执行路径".to_string());
        let local_execution_failure_path = if auth_api_key_concurrency_limited {
            EXECUTION_PATH_LOCAL_API_KEY_CONCURRENCY_LIMITED
        } else {
            EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS
        };
        let local_execution_failure_log = if auth_api_key_concurrency_limited {
            "gateway local execution blocked by api key concurrency limit"
        } else {
            "gateway local execution runtime miss"
        };
        state.record_fallback_metric(
            GatewayFallbackMetricKind::LocalExecutionRuntimeMiss,
            control_decision,
            None,
            Some(local_execution_failure_path),
            GatewayFallbackReason::LocalExecutionPathRequired,
        );
        warn!(
            trace_id = %trace_id,
            request_id = %execution_request_id,
            local_execution_runtime_miss_reason = local_execution_runtime_miss_diagnostic
                .as_ref()
                .map(|value| value.reason.as_str())
                .unwrap_or("unknown"),
            route_family = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.route_family.as_deref())
                .or_else(|| control_decision.and_then(|value| value.route_family.as_deref()))
                .unwrap_or_default(),
            route_kind = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.route_kind.as_deref())
                .or_else(|| control_decision.and_then(|value| value.route_kind.as_deref()))
                .unwrap_or_default(),
            public_path = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.public_path.as_deref())
                .filter(|value| !value.trim().is_empty())
                .map(str::to_string)
                .or_else(|| control_decision.map(GatewayControlDecision::proxy_path_and_query))
                .unwrap_or_default(),
            plan_kind = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.plan_kind.as_deref())
                .unwrap_or_default(),
            requested_model = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.requested_model.as_deref())
                .unwrap_or_default(),
            candidate_count = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.candidate_count)
                .unwrap_or(0),
            persisted_candidate_count = local_execution_runtime_miss_context.persisted_candidate_count(),
            skipped_candidate_count = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.skipped_candidate_count)
                .unwrap_or(0),
            skip_reasons = local_execution_runtime_miss_diagnostic
                .as_ref()
                .and_then(|value| value.skip_reasons_summary())
                .unwrap_or_default(),
            auth_user_id = local_execution_runtime_miss_context
                .auth_user_id
                .as_deref()
                .unwrap_or_default(),
            auth_api_key_id = local_execution_runtime_miss_context
                .auth_api_key_id
                .as_deref()
                .unwrap_or_default(),
            auth_api_key_name = local_execution_runtime_miss_context
                .auth_api_key_name
                .as_deref()
                .unwrap_or_default(),
            request_candidates = local_execution_runtime_miss_context
                .candidate_summary()
                .unwrap_or_default(),
            local_execution_failure_log
        );
        if let Some(exhaustion) = local_execution_exhaustion {
            record_failed_usage_for_exhausted_request(
                &state,
                exhaustion,
                &trace_id,
                &started_at,
                local_execution_runtime_miss_detail.as_str(),
                local_execution_failure_path,
                local_execution_runtime_miss_diagnostic.as_ref(),
            )
            .await;
        } else {
            record_failed_usage_for_runtime_miss_request(
                &state,
                &execution_request_id,
                &trace_id,
                &started_at,
                local_execution_runtime_miss_detail.as_str(),
                local_execution_failure_path,
                control_decision,
                local_execution_runtime_miss_diagnostic.as_ref(),
                &local_execution_runtime_miss_context,
                &parts.headers,
                Some(buffered_body),
            )
            .await;
        }
        let mut response = build_local_http_error_response(
            &trace_id,
            control_decision,
            local_execution_runtime_miss_status(provider_key_capacity_limited),
            local_execution_runtime_miss_client_message(
                local_execution_runtime_miss_detail.as_str(),
            )
            .as_str(),
        )?;
        insert_request_id_header_if_present(
            response.headers_mut(),
            Some(execution_request_id.as_str()),
        )?;
        let local_execution_runtime_miss_reason = local_execution_runtime_miss_diagnostic
            .as_ref()
            .map(|diagnostic| diagnostic.reason.trim())
            .filter(|reason| !reason.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                auth_api_key_concurrency_limited
                    .then_some(AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON.to_string())
            });
        if let Some(reason) = local_execution_runtime_miss_reason {
            response.headers_mut().insert(
                HeaderName::from_static(LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER),
                HeaderValue::from_str(reason.as_str())
                    .map_err(|err| GatewayError::Internal(err.to_string()))?,
            );
        }
        return Ok(finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            local_execution_failure_path,
            &started_at,
            request_permit.take(),
        ));
    }

    let response = build_local_http_error_response_with_request_path(
        &trace_id,
        control_decision,
        Some(request_context.request_path.as_str()),
        http::StatusCode::NOT_FOUND,
        LOCAL_ROUTE_NOT_FOUND_DETAIL,
    )?;
    Ok(finalize_gateway_response_with_context(
        &state,
        response,
        &remote_addr,
        &request_context,
        EXECUTION_PATH_LOCAL_ROUTE_NOT_FOUND,
        &started_at,
        request_permit.take(),
    ))
}

fn local_execution_runtime_miss_detail(
    decision: Option<&GatewayControlDecision>,
    diagnostic: Option<&LocalExecutionRuntimeMissDiagnostic>,
    auth_api_key_concurrency_limited: bool,
    stream_request: bool,
) -> Option<String> {
    if auth_api_key_concurrency_limited
        || diagnostic_is_auth_api_key_concurrency_limited(diagnostic)
    {
        return Some(AUTH_API_KEY_CONCURRENCY_LIMIT_REACHED_DETAIL.to_string());
    }

    if let Some(detail) =
        local_execution_runtime_miss_diagnostic_detail(decision, diagnostic, stream_request)
    {
        return Some(detail);
    }

    local_execution_runtime_miss_route_detail(decision).map(ToOwned::to_owned)
}

fn local_execution_runtime_miss_client_message(detail: &str) -> String {
    beautify_local_execution_client_error_message(detail)
}

fn local_execution_runtime_miss_diagnostic_detail(
    decision: Option<&GatewayControlDecision>,
    diagnostic: Option<&LocalExecutionRuntimeMissDiagnostic>,
    stream_request: bool,
) -> Option<String> {
    let diagnostic = diagnostic?;
    let route_label = local_execution_runtime_miss_route_label(decision);
    let request_mode = local_execution_runtime_miss_request_mode(stream_request);

    match diagnostic.reason.as_str() {
        "candidate_list_empty" => {
            return Some(local_execution_runtime_miss_candidate_list_empty_detail(
                diagnostic,
                request_mode,
            ));
        }
        "all_candidates_skipped" => {
            return Some(local_execution_runtime_miss_all_candidates_skipped_detail(
                diagnostic,
                request_mode,
            ));
        }
        "missing_auth_context" => {
            return Some(format!(
                "请求缺少有效的用户或 API Key 认证上下文，无法选择上游提供商（{route_label}，原因代码: missing_auth_context）"
            ));
        }
        "missing_requested_model" => {
            return Some(format!(
                "请求缺少 model 字段，无法选择上游提供商（{route_label}，原因代码: missing_requested_model）"
            ));
        }
        "auth_snapshot_missing" => {
            return Some(format!(
                "当前 API Key 的本地执行配置不存在或已过期，无法选择上游提供商（{route_label}，原因代码: auth_snapshot_missing）"
            ));
        }
        "auth_snapshot_read_failed" => {
            return Some(format!(
                "读取 API Key 的本地执行配置失败，无法选择上游提供商（{route_label}，原因代码: auth_snapshot_read_failed）"
            ));
        }
        "decision_input_unavailable" => {
            return Some(format!(
                "请求缺少本地执行所需的认证、模型或配置上下文，无法选择上游提供商（{route_label}，原因代码: decision_input_unavailable）"
            ));
        }
        "execution_runtime_candidates_exhausted" => {
            return Some(format!(
                "已尝试所有本地执行候选提供商，但没有任何候选成功完成请求（{route_label}，原因代码: execution_runtime_candidates_exhausted）"
            ));
        }
        "candidate_evaluation_incomplete" => {
            return Some(format!(
                "本地执行候选评估未完成，暂时无法为本次{request_mode}请求选择上游提供商（{route_label}，原因代码: candidate_evaluation_incomplete）"
            ));
        }
        "no_local_sync_plans" | "no_local_stream_plans" => {
            return Some(format!(
                "找到了候选提供商，但无法为本次{request_mode}请求构建本地执行计划。请检查端点路径、认证方式和 Header/Body 规则（{route_label}，原因代码: {}）",
                diagnostic.reason
            ));
        }
        _ => {}
    }

    let reason = diagnostic.reason.trim();
    if reason.is_empty() {
        None
    } else {
        Some(format!(
            "当前请求无法在本地执行：{route_label} 的执行路径未就绪（原因代码: {reason}）"
        ))
    }
}

fn local_execution_runtime_miss_candidate_list_empty_detail(
    diagnostic: &LocalExecutionRuntimeMissDiagnostic,
    request_mode: &str,
) -> String {
    if let Some(requested_model) = diagnostic_requested_model(diagnostic) {
        return format!(
            "没有可用提供商支持模型 {requested_model} 的{request_mode}请求。请检查模型映射、端点启用状态和 API Key 权限（原因代码: candidate_list_empty）"
        );
    }

    format!(
        "没有可用提供商支持本次{request_mode}请求。请检查模型字段、模型映射、端点启用状态和 API Key 权限（原因代码: candidate_list_empty）"
    )
}

fn local_execution_runtime_miss_all_candidates_skipped_detail(
    diagnostic: &LocalExecutionRuntimeMissDiagnostic,
    request_mode: &str,
) -> String {
    let candidate_count = diagnostic.candidate_count.unwrap_or(0);
    let skipped_count = diagnostic
        .skipped_candidate_count
        .unwrap_or(candidate_count);
    let skipped_summary =
        local_execution_runtime_miss_skip_reasons_summary(&diagnostic.skip_reasons);
    let requested_model = diagnostic_requested_model(diagnostic);

    match (candidate_count, skipped_summary, requested_model) {
        (count, Some(summary), Some(model)) if count > 0 => format!(
            "找到 {count} 个支持模型 {model} 的候选提供商，但本次{request_mode}请求全部不可用：{summary}（原因代码: all_candidates_skipped）"
        ),
        (count, Some(summary), None) if count > 0 => format!(
            "找到 {count} 个候选提供商，但本次{request_mode}请求全部不可用：{summary}（原因代码: all_candidates_skipped）"
        ),
        (_, Some(summary), Some(model)) => format!(
            "支持模型 {model} 的候选提供商全部不可用：{summary}（原因代码: all_candidates_skipped）"
        ),
        (_, Some(summary), None) => {
            format!("候选提供商全部不可用：{summary}（原因代码: all_candidates_skipped）")
        }
        (count, None, Some(model)) if count > 0 => format!(
            "找到 {count} 个支持模型 {model} 的候选提供商，但都不满足本次{request_mode}请求要求（原因代码: all_candidates_skipped）"
        ),
        (count, None, None) if count > 0 => format!(
            "找到 {count} 个候选提供商，但都不满足本次{request_mode}请求要求（原因代码: all_candidates_skipped）"
        ),
        (_, None, Some(model)) if skipped_count > 0 => format!(
            "支持模型 {model} 的 {skipped_count} 个候选提供商都不满足本次{request_mode}请求要求（原因代码: all_candidates_skipped）"
        ),
        _ => format!(
            "候选提供商都不满足本次{request_mode}请求要求（原因代码: all_candidates_skipped）"
        ),
    }
}

fn diagnostic_requested_model(diagnostic: &LocalExecutionRuntimeMissDiagnostic) -> Option<&str> {
    diagnostic
        .requested_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn local_execution_runtime_miss_skip_reasons_summary(
    skip_reasons: &BTreeMap<String, usize>,
) -> Option<String> {
    if skip_reasons.is_empty() {
        return None;
    }

    Some(
        skip_reasons
            .iter()
            .map(|(reason, count)| {
                format!(
                    "{} {} 次",
                    local_execution_runtime_miss_skip_reason_label(reason),
                    count
                )
            })
            .collect::<Vec<_>>()
            .join("，"),
    )
}

fn local_execution_runtime_miss_skip_reason_label(reason: &str) -> &str {
    match reason {
        "auth_api_key_concurrency_limit_reached" | "api_key_concurrency_limit_reached" => {
            "调用方 API Key 并发已达上限"
        }
        "auth_channel_mismatch" => "认证通道不匹配",
        "auth_snapshot_missing" => "API Key 本地执行配置缺失",
        "endpoint_api_format_changed" => "端点 API 格式已变更",
        "endpoint_inactive" => "端点未启用",
        "key_api_format_disabled" => "API Key 未启用该 API 格式",
        "key_inactive" => "API Key 未启用",
        "key_model_disabled" => "API Key 未允许该模型",
        "mapped_model_missing" => "模型映射缺失",
        "provider_concurrency_limit_reached" => "上游提供商并发已达上限",
        "provider_inactive" => "提供商未启用",
        "provider_key_concurrency_limit_reached" => "上游账号并发已达上限",
        "provider_request_body_missing" => "无法构建上游请求体",
        "provider_request_body_build_failed" => "上游请求体构建失败",
        "transport_api_format_mismatch" => "传输层 API 格式不匹配",
        "transport_auth_unavailable" => "上游认证信息不可用",
        "transport_body_rules_unsupported" => "Body 规则不支持本地执行",
        "transport_custom_path_unsupported" => "自定义路径不支持本地执行",
        "transport_header_rules_unsupported" => "Header 规则不支持本地执行",
        "transport_header_rules_apply_failed" => "Header 规则应用失败",
        "transport_snapshot_missing" => "提供商传输配置缺失",
        "transport_unsupported" => "传输配置不支持本地执行",
        "upstream_url_missing" => "无法构建上游请求地址",
        other => other,
    }
}

fn local_execution_runtime_miss_request_mode(stream_request: bool) -> &'static str {
    if stream_request {
        "流式"
    } else {
        "同步"
    }
}

fn local_execution_runtime_miss_route_label(
    decision: Option<&GatewayControlDecision>,
) -> &'static str {
    let Some(decision) = decision else {
        return "AI 请求";
    };
    match decision.public_path.as_str() {
        "/v1/chat/completions" => "OpenAI Chat Completions",
        "/v1/responses" => "OpenAI Responses",
        "/v1/responses/compact" => "OpenAI Responses Compact",
        "/v1/alpha/search" => "OpenAI Search",
        "/v1/messages" => "Claude Messages",
        path if decision.route_family.as_deref() == Some("gemini")
            && (path.starts_with("/v1beta/models/") || path.starts_with("/v1/models/")) =>
        {
            "Gemini Public"
        }
        _ => "AI 请求",
    }
}

fn diagnostic_is_auth_api_key_concurrency_limited(
    diagnostic: Option<&LocalExecutionRuntimeMissDiagnostic>,
) -> bool {
    let Some(diagnostic) = diagnostic else {
        return false;
    };
    is_auth_api_key_concurrency_limit_skip_reason(diagnostic.reason.as_str())
        || (diagnostic.reason == "all_candidates_skipped"
            && diagnostic.skip_reasons.len() == 1
            && diagnostic.skip_reasons.iter().any(|(reason, count)| {
                is_auth_api_key_concurrency_limit_skip_reason(reason.as_str()) && *count > 0
            }))
}

fn diagnostic_is_provider_key_capacity_limited(
    diagnostic: Option<&LocalExecutionRuntimeMissDiagnostic>,
) -> bool {
    let Some(diagnostic) = diagnostic else {
        return false;
    };
    PROVIDER_KEY_CAPACITY_LIMIT_SKIP_REASONS.contains(&diagnostic.reason.as_str())
        || (diagnostic.candidate_count.is_some_and(|candidate_count| {
            candidate_count > 0
                && diagnostic.skipped_candidate_count.unwrap_or(0) >= candidate_count
        }) && !diagnostic.skip_reasons.is_empty()
            && diagnostic.skip_reasons.iter().all(|(reason, count)| {
                PROVIDER_KEY_CAPACITY_LIMIT_SKIP_REASONS.contains(&reason.as_str()) && *count > 0
            }))
}

fn local_execution_runtime_miss_status(provider_key_capacity_limited: bool) -> http::StatusCode {
    if provider_key_capacity_limited {
        http::StatusCode::TOO_MANY_REQUESTS
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    }
}

fn local_execution_runtime_miss_route_detail(
    decision: Option<&GatewayControlDecision>,
) -> Option<&'static str> {
    let decision = decision?;
    if decision.route_class.as_deref() != Some("ai_public") {
        return None;
    }
    let public_path = decision.public_path.as_str();
    match public_path {
        "/v1/chat/completions" => Some(OPENAI_CHAT_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL),
        "/v1/responses" => Some(OPENAI_RESPONSES_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL),
        "/v1/responses/compact" => {
            Some(OPENAI_RESPONSES_COMPACT_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL)
        }
        "/v1/alpha/search" => Some(OPENAI_SEARCH_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL),
        "/v1/messages" => Some(CLAUDE_MESSAGES_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL),
        path if decision.route_family.as_deref() == Some("gemini")
            && (path.starts_with("/v1beta/models/") || path.starts_with("/v1/models/")) =>
        {
            Some(GEMINI_PUBLIC_LOCAL_EXECUTION_RUNTIME_MISS_DETAIL)
        }
        _ => None,
    }
}

#[path = "finalize.rs"]
mod finalize;

use self::finalize::{
    finalize_gateway_response, finalize_gateway_response_with_context, request_wants_stream,
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::{
        api_key_remote_ip_allowed, buffer_and_normalize_request_body,
        diagnostic_is_auth_api_key_concurrency_limited, local_execution_runtime_miss_detail,
        request_is_stream, restore_redacted_stream_execution_response,
        restore_redacted_sync_execution_response, GatewayControlDecision,
        LocalExecutionRuntimeMissDiagnostic, RequestBodyBufferError, RequestBodyBufferPolicy,
    };
    use axum::body::{to_bytes, Body, Bytes};
    use axum::http::{header, HeaderMap, HeaderValue, Method, Response, StatusCode};
    use flate2::{write::GzEncoder, Compression};
    use serde_json::json;
    use std::io::Write;
    use tokio::sync::Semaphore;

    #[test]
    fn search_requests_use_non_stream_timeout_semantics() {
        let request = http::Request::builder()
            .method(Method::POST)
            .uri("/v1/alpha/search")
            .header(header::CONTENT_TYPE, "application/json")
            .body(())
            .expect("request should build");
        let (parts, _) = request.into_parts();
        let decision = GatewayControlDecision::synthetic(
            "/v1/alpha/search",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("search".to_string()),
            Some("openai:search".to_string()),
        );
        let body =
            Bytes::from_static(br#"{"model":"gpt-5.6-sol","input":"find docs","stream":true}"#);
        let is_stream = request_is_stream(&parts, &decision, &body);
        let timeouts = aether_contracts::ExecutionTimeouts {
            total_ms: Some(aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_MS),
            first_byte_ms: Some(10),
            ..aether_contracts::ExecutionTimeouts::default()
        };

        assert!(!is_stream);
        assert_eq!(
            crate::execution_runtime::transport::resolve_non_stream_total_timeout_for_request(
                is_stream,
                "openai:search",
                Some(&timeouts),
            ),
            Some(Duration::from_millis(
                aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_MS
            ))
        );
        assert_eq!(
            crate::execution_runtime::transport::resolve_stream_first_byte_timeout_for_request(
                is_stream,
                Some(&timeouts),
            ),
            None
        );
    }

    #[test]
    fn detects_streaming_for_stream_capable_protocols() {
        let chat_request = http::Request::builder()
            .method(Method::POST)
            .uri("/v1/chat/completions")
            .header(header::CONTENT_TYPE, "application/json")
            .body(())
            .expect("request should build");
        let (chat_parts, _) = chat_request.into_parts();
        let chat_decision = GatewayControlDecision::synthetic(
            "/v1/chat/completions",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("chat".to_string()),
            Some("openai:chat".to_string()),
        );

        assert!(request_is_stream(
            &chat_parts,
            &chat_decision,
            &Bytes::from_static(br#"{"model":"gpt-5.6-sol","stream":true}"#),
        ));
        assert!(!request_is_stream(
            &chat_parts,
            &chat_decision,
            &Bytes::from_static(br#"{"model":"gpt-5.6-sol","stream":false}"#),
        ));

        let image_request = http::Request::builder()
            .method(Method::POST)
            .uri("/v1/images/generations")
            .header(header::CONTENT_TYPE, "application/json")
            .body(())
            .expect("request should build");
        let (image_parts, _) = image_request.into_parts();
        let image_decision = GatewayControlDecision::synthetic(
            "/v1/images/generations",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("image".to_string()),
            Some("openai:image".to_string()),
        );
        assert!(request_is_stream(
            &image_parts,
            &image_decision,
            &Bytes::from_static(br#"{"model":"gpt-image-1","stream":true}"#),
        ));

        let compact_request = http::Request::builder()
            .method(Method::POST)
            .uri("/v1/responses/compact")
            .header(header::CONTENT_TYPE, "application/json")
            .body(())
            .expect("request should build");
        let (compact_parts, _) = compact_request.into_parts();
        let compact_decision = GatewayControlDecision::synthetic(
            "/v1/responses/compact",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("responses:compact".to_string()),
            Some("openai:responses:compact".to_string()),
        );
        assert!(!request_is_stream(
            &compact_parts,
            &compact_decision,
            &Bytes::from_static(br#"{"model":"gpt-5.6-sol","stream":true}"#),
        ));
    }

    #[test]
    fn api_key_remote_ip_allows_unrestricted_keys() {
        let remote_ip = "203.0.113.10".parse().expect("valid ip");
        assert!(api_key_remote_ip_allowed(None, remote_ip));
    }

    #[test]
    fn api_key_remote_ip_applies_ip_rules() {
        let ip_rules = vec![
            "198.51.100.1".to_string(),
            "203.0.113.*".to_string(),
            "!203.0.113.13".to_string(),
        ];

        assert!(api_key_remote_ip_allowed(
            Some(&ip_rules),
            "198.51.100.1".parse().expect("valid ip"),
        ));
        assert!(api_key_remote_ip_allowed(
            Some(&ip_rules),
            "203.0.113.42".parse().expect("valid ip"),
        ));
        assert!(!api_key_remote_ip_allowed(
            Some(&ip_rules),
            "203.0.113.13".parse().expect("valid ip"),
        ));
    }

    fn redaction_slot_for_email() -> (crate::privacy::RedactionSessionSlot, String) {
        let masked = crate::privacy::mask_chat_request_json(
            br#"{"messages":[{"role":"user","content":"Email alice@example.com"}]}"#,
            crate::privacy::RedactionSessionConfig::new(
                b"proxy-wrapper-test-key".to_vec(),
                300,
                600,
            ),
        );
        let sentinel = masked
            .session
            .sentinel_for_original("alice@example.com")
            .expect("email sentinel should exist")
            .to_string();
        let slot = crate::privacy::RedactionSessionSlot::default();
        slot.put(masked.session);
        (slot, sentinel)
    }

    #[tokio::test]
    async fn proxy_pii_redaction_sync_response_wrapper_restores_current_request_sentinel() {
        let (slot, sentinel) = redaction_slot_for_email();
        let body = serde_json::to_vec(&json!({
            "choices": [{"message": {"role": "assistant", "content": format!("hello {sentinel}")}}]
        }))
        .expect("response should serialize");
        let response = Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, body.len().to_string())
            .body(Body::from(body))
            .expect("response should build");

        let restored = restore_redacted_sync_execution_response(response, &slot)
            .await
            .expect("sync wrapper should restore");
        let restored_content_length = restored
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned);
        let body = to_bytes(restored.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("body should parse");

        assert_eq!(restored_content_length, Some(body.len().to_string()));
        assert_eq!(
            value["choices"][0]["message"]["content"],
            "hello alice@example.com"
        );
    }

    #[tokio::test]
    async fn proxy_pii_redaction_sync_wrapper_strips_all_connection_declared_headers() {
        let (slot, sentinel) = redaction_slot_for_email();
        let body = serde_json::to_vec(&json!({
            "choices": [{"message": {"role": "assistant", "content": sentinel}}]
        }))
        .expect("response should serialize");
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("response should build");
        response
            .headers_mut()
            .append(header::CONNECTION, HeaderValue::from_static("x-first-hop"));
        response
            .headers_mut()
            .append(header::CONNECTION, HeaderValue::from_static("x-second-hop"));
        response
            .headers_mut()
            .insert("x-first-hop", HeaderValue::from_static("first-secret"));
        response
            .headers_mut()
            .insert("x-second-hop", HeaderValue::from_static("second-secret"));

        let restored = restore_redacted_sync_execution_response(response, &slot)
            .await
            .expect("sync wrapper should restore");

        assert!(restored.headers().get(header::CONNECTION).is_none());
        assert!(restored.headers().get("x-first-hop").is_none());
        assert!(restored.headers().get("x-second-hop").is_none());
    }

    #[tokio::test]
    async fn proxy_pii_redaction_stream_response_wrapper_restores_current_request_sentinel() {
        let (slot, sentinel) = redaction_slot_for_email();
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CONTENT_LENGTH, "999")
            .body(Body::from(format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"hello {sentinel}\"}}}}]}}\n\n"
            )))
            .expect("response should build");
        response
            .headers_mut()
            .append(header::CONNECTION, HeaderValue::from_static("x-first-hop"));
        response
            .headers_mut()
            .append(header::CONNECTION, HeaderValue::from_static("x-second-hop"));
        response
            .headers_mut()
            .insert("x-first-hop", HeaderValue::from_static("first-secret"));
        response
            .headers_mut()
            .insert("x-second-hop", HeaderValue::from_static("second-secret"));

        let restored = restore_redacted_stream_execution_response(response, &slot)
            .expect("stream wrapper should restore");
        assert!(restored.headers().get(header::CONTENT_LENGTH).is_none());
        assert!(restored.headers().get(header::CONNECTION).is_none());
        assert!(restored.headers().get("x-first-hop").is_none());
        assert!(restored.headers().get("x-second-hop").is_none());
        let body = to_bytes(restored.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let text = String::from_utf8(body.to_vec()).expect("body should be utf8");

        assert!(text.contains("hello alice@example.com"));
        assert!(!text.contains(&sentinel));
    }

    #[tokio::test]
    async fn proxy_pii_redaction_compressed_response_safe_error() {
        let (slot, sentinel) = redaction_slot_for_email();
        let response = Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_ENCODING, "gzip")
            .header(header::CONTENT_LENGTH, "999")
            .body(Body::from(format!(
                "{{\"choices\":[{{\"message\":{{\"content\":\"hello {sentinel}\"}}}}]}}"
            )))
            .expect("response should build");

        let err = restore_redacted_sync_execution_response(response, &slot)
            .await
            .expect_err("compressed active redaction should fail safely");
        let message = format!("{err:?}");

        assert!(message.contains("encoded response bodies"));
        assert!(!message.contains("alice@example.com"));
        assert!(!message.contains(&sentinel));
    }

    #[tokio::test]
    async fn request_body_buffer_rejects_chunked_body_when_limit_is_exceeded() {
        let mut body = Some(Body::from(Bytes::from_static(b"abcdef")));
        let mut headers = HeaderMap::new();

        let err = buffer_and_normalize_request_body(
            &mut body,
            &mut headers,
            "test owns body",
            "trace-body-large",
            &Method::POST,
            "/v1/responses",
            "test",
            RequestBodyBufferPolicy::for_tests(5, Duration::from_secs(1)),
        )
        .await
        .expect_err("body exceeding the ingress limit should fail");

        assert!(matches!(
            err,
            RequestBodyBufferError::TooLarge { limit_bytes: 5 }
        ));
    }

    #[tokio::test]
    async fn request_body_buffer_caps_decompressed_body_at_shared_budget() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&[b'a'; 128])
            .expect("test gzip body should encode");
        let encoded = encoder.finish().expect("test gzip body should finish");
        assert!(
            encoded.len() <= 64,
            "fixture must fit the compressed budget"
        );

        let mut body = Some(Body::from(encoded));
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        let err = buffer_and_normalize_request_body(
            &mut body,
            &mut headers,
            "test owns body",
            "trace-body-decompression-budget",
            &Method::POST,
            "/v1/responses",
            "test",
            RequestBodyBufferPolicy::for_tests_with_budget(
                1024,
                Duration::from_secs(1),
                Duration::from_secs(1),
                64,
                Arc::new(Semaphore::new(1)),
            ),
        )
        .await
        .expect_err("decoded body above the shared budget must fail closed");

        assert!(matches!(
            err,
            RequestBodyBufferError::Normalization(
                crate::headers::RequestBodyNormalizationError::DecompressedBodyTooLarge {
                    limit_bytes: 64,
                    ..
                }
            )
        ));
    }

    #[tokio::test]
    async fn request_body_buffer_allows_parallel_compressed_uploads() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(br#"{"model":"test"}"#).unwrap();
        let encoded = Bytes::from(encoder.finish().unwrap());
        let budget_bytes = 2 * crate::state::REQUEST_BODY_BUFFER_PERMIT_BYTES;
        let budget = Arc::new(Semaphore::new(2));
        let policy = RequestBodyBufferPolicy::for_tests_with_budget(
            budget_bytes as u64,
            Duration::from_secs(1),
            Duration::from_millis(50),
            budget_bytes,
            Arc::clone(&budget),
        );
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(encoded.len()));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = tokio::sync::oneshot::channel();
        let first_policy = policy.clone();
        let mut first_headers = headers.clone();
        let first_encoded = encoded.clone();
        let first = async move {
            let stream = async_stream::stream! {
                let middle = first_encoded.len() / 2;
                yield Ok::<_, std::io::Error>(first_encoded.slice(..middle));
                let _ = started_tx.send(());
                let _ = finish_rx.await;
                yield Ok(first_encoded.slice(middle..));
            };
            buffer_and_normalize_request_body(
                &mut Some(Body::from_stream(stream)),
                &mut first_headers,
                "test owns body",
                "trace-compressed-first",
                &Method::POST,
                "/v1/responses",
                "test",
                first_policy,
            )
            .await
        };
        let second = async move {
            started_rx.await.unwrap();
            let result = buffer_and_normalize_request_body(
                &mut Some(Body::from(encoded)),
                &mut headers,
                "test owns body",
                "trace-compressed-second",
                &Method::POST,
                "/v1/responses",
                "test",
                policy,
            )
            .await;
            let _ = finish_tx.send(());
            result
        };
        let (first, second) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(first, second)
        })
        .await
        .expect("concurrent compressed requests should finish");
        assert_eq!(first.unwrap().as_ref(), br#"{"model":"test"}"#);
        assert_eq!(second.unwrap().as_ref(), br#"{"model":"test"}"#);
        assert_eq!(budget.available_permits(), 2);
    }

    #[tokio::test]
    async fn request_body_buffer_rejects_decompression_growth_when_budget_is_busy() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&vec![b'a'; 100_000]).unwrap();
        let encoded = encoder.finish().unwrap();
        let budget_bytes = 2 * crate::state::REQUEST_BODY_BUFFER_PERMIT_BYTES;
        let budget = Arc::new(Semaphore::new(2));
        let held = Arc::clone(&budget).acquire_owned().await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(encoded.len()));
        let result = buffer_and_normalize_request_body(
            &mut Some(Body::from(encoded)),
            &mut headers,
            "test owns body",
            "trace-decompression-overload",
            &Method::POST,
            "/v1/responses",
            "test",
            RequestBodyBufferPolicy::for_tests_with_budget(
                budget_bytes as u64,
                Duration::from_secs(1),
                Duration::from_secs(1),
                budget_bytes,
                Arc::clone(&budget),
            ),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            result,
            RequestBodyBufferError::Overloaded { timeout_ms: 0, .. }
        ));
        assert_eq!(result.http_status(), http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(budget.available_permits(), 1);
        drop(held);
        assert_eq!(budget.available_permits(), 2);
    }

    #[tokio::test]
    async fn request_body_buffer_times_out_instead_of_waiting_forever() {
        let stream = async_stream::stream! {
            yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"{"));
            std::future::pending::<()>().await;
        };
        let mut body = Some(Body::from_stream(stream));
        let mut headers = HeaderMap::new();

        let err = buffer_and_normalize_request_body(
            &mut body,
            &mut headers,
            "test owns body",
            "trace-body-timeout",
            &Method::POST,
            "/v1/responses",
            "test",
            RequestBodyBufferPolicy::for_tests(1024, Duration::from_millis(5)),
        )
        .await
        .expect_err("body buffering should time out");

        assert!(matches!(
            err,
            RequestBodyBufferError::Timeout { timeout_ms: 5 }
        ));
    }

    #[tokio::test]
    async fn request_body_buffer_without_read_timeout_allows_slow_body_to_complete() {
        let stream = async_stream::stream! {
            yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"{"));
            tokio::time::sleep(Duration::from_millis(20)).await;
            yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"}"));
        };
        let mut body = Some(Body::from_stream(stream));
        let mut headers = HeaderMap::new();

        let buffered = tokio::time::timeout(
            Duration::from_secs(1),
            buffer_and_normalize_request_body(
                &mut body,
                &mut headers,
                "test owns body",
                "trace-body-no-timeout",
                &Method::POST,
                "/v1/responses",
                "test",
                RequestBodyBufferPolicy::for_tests_without_read_timeout(1024),
            ),
        )
        .await
        .expect("test body should finish")
        .expect("disabled read timeout should allow a slow body");

        assert_eq!(buffered.as_ref(), b"{}");
    }

    #[tokio::test]
    async fn request_body_buffer_rejects_when_weighted_budget_is_exhausted() {
        let budget = Arc::new(Semaphore::new(1));
        let _held = Arc::clone(&budget)
            .acquire_owned()
            .await
            .expect("test budget should be open");
        let mut body = Some(Body::from(Bytes::from_static(b"{}")));
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("2"));

        let err = buffer_and_normalize_request_body(
            &mut body,
            &mut headers,
            "test owns body",
            "trace-body-budget",
            &Method::POST,
            "/v1/responses",
            "test",
            RequestBodyBufferPolicy::for_tests_with_budget(
                1024,
                Duration::from_secs(1),
                Duration::from_millis(5),
                crate::state::REQUEST_BODY_BUFFER_PERMIT_BYTES,
                budget,
            ),
        )
        .await
        .expect_err("exhausted body budget should reject quickly");

        assert!(matches!(
            err,
            RequestBodyBufferError::Overloaded {
                requested_bytes: 2,
                ..
            }
        ));
    }

    #[test]
    fn runtime_miss_detail_returns_model_specific_stream_message_when_candidates_are_unavailable() {
        let decision = GatewayControlDecision::synthetic(
            "/v1/chat/completions",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("chat".to_string()),
            Some("openai:chat".to_string()),
        );
        let diagnostic = LocalExecutionRuntimeMissDiagnostic {
            reason: "candidate_list_empty".to_string(),
            requested_model: Some("gpt-5.4".to_string()),
            ..LocalExecutionRuntimeMissDiagnostic::default()
        };

        let detail =
            local_execution_runtime_miss_detail(Some(&decision), Some(&diagnostic), false, true);

        assert_eq!(
            detail.as_deref(),
            Some(
                "没有可用提供商支持模型 gpt-5.4 的流式请求。请检查模型映射、端点启用状态和 API Key 权限（原因代码: candidate_list_empty）"
            )
        );
    }

    #[test]
    fn runtime_miss_detail_returns_auth_context_message_when_auth_context_is_missing() {
        let decision = GatewayControlDecision::synthetic(
            "/v1/messages",
            Some("ai_public".to_string()),
            Some("claude".to_string()),
            Some("messages".to_string()),
            Some("claude:messages".to_string()),
        );
        let diagnostic = LocalExecutionRuntimeMissDiagnostic {
            reason: "missing_auth_context".to_string(),
            requested_model: Some("claude-sonnet-4-5".to_string()),
            ..LocalExecutionRuntimeMissDiagnostic::default()
        };

        let detail =
            local_execution_runtime_miss_detail(Some(&decision), Some(&diagnostic), false, false);

        assert_eq!(
            detail.as_deref(),
            Some(
                "请求缺少有效的用户或 API Key 认证上下文，无法选择上游提供商（Claude Messages，原因代码: missing_auth_context）"
            )
        );
    }

    #[test]
    fn runtime_miss_detail_returns_api_key_concurrency_message_for_exact_all_skipped_limit_case() {
        let decision = GatewayControlDecision::synthetic(
            "/v1/responses",
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("responses".to_string()),
            Some("openai:responses".to_string()),
        );
        let diagnostic = LocalExecutionRuntimeMissDiagnostic {
            reason: "all_candidates_skipped".to_string(),
            skip_reasons: std::collections::BTreeMap::from([(
                "auth_api_key_concurrency_limit_reached".to_string(),
                1,
            )]),
            requested_model: Some("gpt-5.4".to_string()),
            ..LocalExecutionRuntimeMissDiagnostic::default()
        };

        let detail =
            local_execution_runtime_miss_detail(Some(&decision), Some(&diagnostic), false, false);

        assert_eq!(
            detail.as_deref(),
            Some("当前调用方 API Key 并发请求数已达上限，请稍后重试")
        );
        assert!(diagnostic_is_auth_api_key_concurrency_limited(Some(
            &diagnostic
        )));
    }

    async fn start_test_http_server(app: axum::Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = crate::test_support::bind_loopback_listener()
            .await
            .expect("test listener should bind");
        let addr = listener.local_addr().expect("local addr should resolve");
        let handle = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .expect("test server should run");
        });
        (format!("http://{addr}"), handle)
    }

    fn test_sha256_hex(value: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(value.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    async fn wait_for_stored_usage_status<T>(
        repository: &T,
        request_id: &str,
        expected_status: &str,
    ) -> aether_data_contracts::repository::usage::StoredRequestUsageAudit
    where
        T: aether_data_contracts::repository::usage::UsageReadRepository + ?Sized,
    {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let stored = repository
                .find_by_request_id(request_id)
                .await
                .expect("usage lookup should succeed");
            if let Some(usage) = stored {
                if usage.status == expected_status {
                    return usage;
                }
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "usage for {request_id} did not reach status {expected_status}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn build_reused_trace_id_test_gateway_state(
        upstream_base_url: String,
        api_key_secret: &str,
        include_model_mapping: bool,
    ) -> (
        crate::AppState,
        Arc<aether_data::repository::usage::InMemoryUsageReadRepository>,
        Arc<aether_data::repository::candidates::InMemoryRequestCandidateRepository>,
    ) {
        use aether_crypto::{encrypt_fernet_plaintext, DEVELOPMENT_ENCRYPTION_KEY};
        use aether_data::repository::auth::{
            InMemoryAuthApiKeySnapshotRepository, StoredAuthApiKeySnapshot,
        };
        use aether_data::repository::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
        use aether_data::repository::candidates::InMemoryRequestCandidateRepository;
        use aether_data::repository::provider_catalog::InMemoryProviderCatalogReadRepository;
        use aether_data::repository::usage::InMemoryUsageReadRepository;
        use aether_data_contracts::repository::candidate_selection::{
            StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
        };
        use aether_data_contracts::repository::provider_catalog::{
            StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
        };

        let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
        let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(test_sha256_hex(api_key_secret)),
            StoredAuthApiKeySnapshot::new(
                "user-reused-trace".to_string(),
                "guichuan.chen".to_string(),
                Some("guichuan@example.com".to_string()),
                "user".to_string(),
                "local".to_string(),
                true,
                false,
                None,
                None,
                None,
                "api-key-reused-trace".to_string(),
                Some("gpt".to_string()),
                true,
                false,
                false,
                Some(4_102_444_800),
                None,
                None,
                None,
            )
            .expect("auth snapshot should build"),
        )]));

        let candidate_rows = if include_model_mapping {
            vec![StoredMinimalCandidateSelectionRow {
                provider_id: "provider-cmc".to_string(),
                provider_name: "DeepSeek - CMC".to_string(),
                provider_priority: 10,
                provider_is_active: true,
                endpoint_id: "endpoint-cmc-chat".to_string(),
                endpoint_api_format: "openai:chat".to_string(),
                endpoint_api_family: Some("openai".to_string()),
                endpoint_kind: Some("chat".to_string()),
                endpoint_is_active: true,
                key_id: "key-cmc-jp".to_string(),
                key_name: "JP".to_string(),
                key_auth_type: "api_key".to_string(),
                key_is_active: true,
                key_api_formats: Some(vec!["openai:chat".to_string()]),
                key_allowed_models: None,
                key_capabilities: None,
                key_internal_priority: 10,
                key_global_priority_by_format: Some(serde_json::json!({"openai:chat": 1})),
                model_id: "model-ds-flash".to_string(),
                global_model_id: "global-model-ds-flash".to_string(),
                global_model_name: "deepseek-flash".to_string(),
                global_model_mappings: None,
                global_model_supports_streaming: Some(true),
                model_provider_model_name: "deepseek/deepseek-v4.1-flash-fast".to_string(),
                model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
                    name: "deepseek/deepseek-v4.1-flash-fast".to_string(),
                    priority: 1,
                    api_formats: Some(vec!["openai:chat".to_string()]),
                    endpoint_ids: None,
                    operations: None,
                }]),
                model_supports_streaming: Some(true),
                model_is_active: true,
                model_is_available: true,
            }]
        } else {
            Vec::new()
        };
        let candidate_selection_repository = Arc::new(
            InMemoryMinimalCandidateSelectionReadRepository::seed(candidate_rows),
        );
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![StoredProviderCatalogProvider::new(
                "provider-cmc".to_string(),
                "DeepSeek - CMC".to_string(),
                Some("https://commandcode.ai".to_string()),
            )
            .expect("provider should build")
            .with_transport_fields(true, None, Some(1), Some(20.0), None, None)],
            vec![StoredProviderCatalogEndpoint::new(
                "endpoint-cmc-chat".to_string(),
                "provider-cmc".to_string(),
                "openai:chat".to_string(),
                Some("openai".to_string()),
                Some("chat".to_string()),
                true,
            )
            .expect("endpoint should build")
            .with_transport_fields(upstream_base_url, None, None, Some(1), None, None)
            .expect("endpoint transport should build")],
            vec![StoredProviderCatalogKey::new(
                "key-cmc-jp".to_string(),
                "provider-cmc".to_string(),
                "JP".to_string(),
                "api_key".to_string(),
                None,
                true,
            )
            .expect("key should build")
            .with_transport_fields(
                Some(serde_json::json!(["openai:chat"])),
                encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, "sk-upstream-jp")
                    .expect("api key should encrypt"),
                None,
                Some(serde_json::json!({"openai:chat": 1})),
                None,
                None,
                None,
            )
            .expect("key transport should build")],
        ));

        let gateway_state = crate::AppState::new()
            .expect("gateway state should build")
            .with_data_state_for_tests(
                crate::data::GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    Arc::clone(&usage_repository),
                    DEVELOPMENT_ENCRYPTION_KEY,
                ),
            )
            .with_usage_runtime_for_tests(crate::UsageRuntimeConfig {
                enabled: true,
                ..crate::UsageRuntimeConfig::default()
            });
        (
            gateway_state,
            usage_repository,
            request_candidate_repository,
        )
    }

    #[tokio::test]
    async fn proxy_assigns_unique_request_ids_when_client_reuses_x_trace_id_sync() {
        use aether_data_contracts::repository::candidates::{
            RequestCandidateReadRepository, RequestCandidateStatus,
        };
        use aether_data_contracts::repository::usage::UsageReadRepository;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_counter_clone = Arc::clone(&turn_counter);
        let upstream = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |_request: axum::extract::Request| {
                let counter = Arc::clone(&turn_counter_clone);
                async move {
                    let turn = counter.fetch_add(1, Ordering::SeqCst) + 1;
                    let (prompt_tokens, completion_tokens) =
                        if turn == 1 { (10, 5) } else { (20, 5) };
                    axum::Json(serde_json::json!({
                        "id": format!("chatcmpl-turn-{turn}"),
                        "object": "chat.completion",
                        "model": "deepseek/deepseek-v4.1-flash-fast",
                        "choices": [],
                        "usage": {
                            "prompt_tokens": prompt_tokens,
                            "completion_tokens": completion_tokens,
                            "total_tokens": prompt_tokens + completion_tokens
                        }
                    }))
                }
            }),
        );
        let (upstream_url, upstream_handle) = start_test_http_server(upstream).await;
        let (gateway_state, usage_repository, candidate_repository) =
            build_reused_trace_id_test_gateway_state(
                format!("{upstream_url}/v1"),
                "sk-workbuddy-sync",
                true,
            );
        let (gateway_url, gateway_handle) =
            start_test_http_server(crate::build_router_with_state(gateway_state)).await;

        let shared_trace_id = "5ad0b471151b49818e8a2c0b292017da";
        let client = reqwest::Client::new();
        let mut request_ids = Vec::new();
        for _ in 0..2 {
            let response = client
                .post(format!("{gateway_url}/v1/chat/completions"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .header(http::header::AUTHORIZATION, "Bearer sk-workbuddy-sync")
                .header(crate::constants::TRACE_ID_HEADER, shared_trace_id)
                .body("{\"model\":\"deepseek-flash\",\"messages\":[]}")
                .send()
                .await
                .expect("request should succeed");
            assert_eq!(response.status(), http::StatusCode::OK);
            let headers = response.headers().clone();
            assert_eq!(
                headers
                    .get(crate::constants::TRACE_ID_HEADER)
                    .and_then(|value| value.to_str().ok()),
                Some(shared_trace_id)
            );
            let request_id = headers
                .get(crate::constants::CONTROL_REQUEST_ID_HEADER)
                .and_then(|value| value.to_str().ok())
                .expect("response must include x-aether-control-request-id")
                .to_string();
            assert_ne!(request_id, shared_trace_id);
            assert!(uuid::Uuid::parse_str(&request_id).is_ok());
            request_ids.push(request_id);
        }

        assert_ne!(request_ids[0], request_ids[1]);

        let usage_1 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[0], "completed")
                .await;
        let usage_2 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[1], "completed")
                .await;
        assert_eq!(usage_1.total_tokens, 15);
        assert_eq!(usage_2.total_tokens, 25);
        assert_eq!(usage_1.trace_id(), Some(shared_trace_id));
        assert_eq!(usage_2.trace_id(), Some(shared_trace_id));
        assert!(usage_repository
            .find_by_request_id(shared_trace_id)
            .await
            .expect("lookup should succeed")
            .is_none());

        for request_id in &request_ids {
            let candidates = candidate_repository
                .list_by_request_id(request_id)
                .await
                .expect("candidate lookup should succeed");
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].status, RequestCandidateStatus::Success);
        }
        assert!(candidate_repository
            .list_by_request_id(shared_trace_id)
            .await
            .expect("candidate lookup should succeed")
            .is_empty());

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn proxy_assigns_unique_request_ids_when_client_reuses_x_trace_id_stream() {
        use aether_data_contracts::repository::candidates::{
            RequestCandidateReadRepository, RequestCandidateStatus,
        };
        use aether_data_contracts::repository::usage::UsageReadRepository;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_counter_clone = Arc::clone(&turn_counter);
        let upstream = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |_request: axum::extract::Request| {
                let counter = Arc::clone(&turn_counter_clone);
                async move {
                    let turn = counter.fetch_add(1, Ordering::SeqCst) + 1;
                    let (prompt_tokens, completion_tokens) =
                        if turn == 1 { (90, 10) } else { (220, 30) };
                    let sse = format!(
                        "data: {{\"id\":\"chatcmpl-stream-{turn}\",\"object\":\"chat.completion.chunk\",\"model\":\"deepseek/deepseek-v4.1-flash-fast\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"ok\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: {{\"id\":\"chatcmpl-stream-{turn}\",\"object\":\"chat.completion.chunk\",\"model\":\"deepseek/deepseek-v4.1-flash-fast\",\"choices\":[],\"usage\":{{\"prompt_tokens\":{prompt_tokens},\"completion_tokens\":{completion_tokens},\"total_tokens\":{}}}}}\n\ndata: [DONE]\n\n",
                        prompt_tokens + completion_tokens
                    );
                    Response::builder()
                        .status(http::StatusCode::OK)
                        .header(http::header::CONTENT_TYPE, "text/event-stream")
                        .body(Body::from(sse))
                        .expect("stream response should build")
                }
            }),
        );
        let (upstream_url, upstream_handle) = start_test_http_server(upstream).await;
        let (gateway_state, usage_repository, candidate_repository) =
            build_reused_trace_id_test_gateway_state(
                format!("{upstream_url}/v1"),
                "sk-workbuddy-stream",
                true,
            );
        let (gateway_url, gateway_handle) =
            start_test_http_server(crate::build_router_with_state(gateway_state)).await;

        let shared_trace_id = "7d1f3380f29ac01c9005dc3f009716c4";
        let client = reqwest::Client::new();
        let mut request_ids = Vec::new();
        for _ in 0..2 {
            let response = client
                .post(format!("{gateway_url}/v1/chat/completions"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .header(http::header::AUTHORIZATION, "Bearer sk-workbuddy-stream")
                .header(crate::constants::TRACE_ID_HEADER, shared_trace_id)
                .body("{\"model\":\"deepseek-flash\",\"messages\":[],\"stream\":true}")
                .send()
                .await
                .expect("stream request should succeed");
            assert_eq!(response.status(), http::StatusCode::OK);
            assert_eq!(
                response
                    .headers()
                    .get(crate::constants::TRACE_ID_HEADER)
                    .and_then(|value| value.to_str().ok()),
                Some(shared_trace_id)
            );
            let request_id = response
                .headers()
                .get(crate::constants::CONTROL_REQUEST_ID_HEADER)
                .and_then(|value| value.to_str().ok())
                .expect("stream response must include x-aether-control-request-id")
                .to_string();
            let body_text = response.text().await.expect("stream body should read");
            assert!(body_text.contains("[DONE]"));
            assert_ne!(request_id, shared_trace_id);
            assert!(uuid::Uuid::parse_str(&request_id).is_ok());
            request_ids.push(request_id);
        }

        assert_ne!(request_ids[0], request_ids[1]);

        let usage_1 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[0], "completed")
                .await;
        let usage_2 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[1], "completed")
                .await;
        assert_eq!(usage_1.total_tokens, 100);
        assert_eq!(usage_2.total_tokens, 250);
        assert_eq!(usage_1.trace_id(), Some(shared_trace_id));
        assert_eq!(usage_2.trace_id(), Some(shared_trace_id));
        assert!(usage_repository
            .find_by_request_id(shared_trace_id)
            .await
            .expect("lookup should succeed")
            .is_none());

        for request_id in &request_ids {
            let candidates = candidate_repository
                .list_by_request_id(request_id)
                .await
                .expect("candidate lookup should succeed");
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].status, RequestCandidateStatus::Success);
        }

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn proxy_assigns_unique_request_ids_for_runtime_miss_when_client_reuses_x_trace_id() {
        use aether_data_contracts::repository::usage::UsageReadRepository;

        let (gateway_state, usage_repository, _candidate_repository) =
            build_reused_trace_id_test_gateway_state(
                "http://127.0.0.1:9/v1".to_string(),
                "sk-workbuddy-miss",
                false,
            );
        let (gateway_url, gateway_handle) =
            start_test_http_server(crate::build_router_with_state(gateway_state)).await;

        let shared_trace_id = "e472081b81718af6ae254f968f69d540";
        let client = reqwest::Client::new();
        let mut request_ids = Vec::new();
        for _ in 0..2 {
            let response = client
                .post(format!("{gateway_url}/v1/chat/completions"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .header(http::header::AUTHORIZATION, "Bearer sk-workbuddy-miss")
                .header(crate::constants::TRACE_ID_HEADER, shared_trace_id)
                .body("{\"model\":\"deepseek-flash\",\"messages\":[]}")
                .send()
                .await
                .expect("runtime miss request should return response");
            assert_eq!(response.status(), http::StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(
                response
                    .headers()
                    .get(crate::constants::TRACE_ID_HEADER)
                    .and_then(|value| value.to_str().ok()),
                Some(shared_trace_id)
            );
            let request_id = response
                .headers()
                .get(crate::constants::CONTROL_REQUEST_ID_HEADER)
                .and_then(|value| value.to_str().ok())
                .expect("runtime miss response must include x-aether-control-request-id")
                .to_string();
            assert_ne!(request_id, shared_trace_id);
            assert!(uuid::Uuid::parse_str(&request_id).is_ok());
            request_ids.push(request_id);
        }

        assert_ne!(request_ids[0], request_ids[1]);

        let usage_1 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[0], "failed")
                .await;
        let usage_2 =
            wait_for_stored_usage_status(usage_repository.as_ref(), &request_ids[1], "failed")
                .await;
        assert_eq!(usage_1.trace_id(), Some(shared_trace_id));
        assert_eq!(usage_2.trace_id(), Some(shared_trace_id));
        assert!(usage_repository
            .find_by_request_id(shared_trace_id)
            .await
            .expect("lookup should succeed")
            .is_none());

        gateway_handle.abort();
    }
}
