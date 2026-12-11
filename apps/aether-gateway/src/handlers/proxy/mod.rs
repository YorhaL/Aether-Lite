mod admission;
mod body_buffer;
mod local;
mod websocket;

pub(crate) use self::admission::{admit_request, Admission, AdmissionOutcome};
pub(crate) use self::body_buffer::{buffer_and_normalize_request_body, RequestBodyBufferPolicy};
use self::body_buffer::{build_request_body_buffer_error_response, RequestBodyBufferError};
pub(crate) use self::local::maybe_build_management_token_permission_denied_response;
pub(crate) use self::local::resolve_local_proxy_execution_path;
pub(crate) use self::websocket::realtime::realtime_websocket;
pub(crate) use self::websocket::responses::responses_websocket;
pub(crate) use super::public::matches_model_mapping_for_models;
use crate::api::response::{
    build_client_response_from_parts, build_local_auth_rejection_response,
    build_local_http_error_response, build_local_http_error_response_with_request_path,
    build_local_overloaded_response, build_local_user_rpm_limited_response,
    insert_request_id_header_if_present,
};
use crate::constants::{
    CONTROL_CANDIDATE_ID_HEADER, DEPENDENCY_REASON_HEADER, EXECUTION_PATH_DISTRIBUTED_OVERLOADED,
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
    request_model_local_rejection, should_buffer_request_for_local_auth,
    trusted_auth_local_rejection, GatewayControlDecision, GatewayPublicRequestContext,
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
    json_ip_rules_allow,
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

mod redaction;
mod runtime_miss;
mod support;

pub(crate) use redaction::*;
pub(crate) use runtime_miss::*;
pub(crate) use support::*;

#[cfg(test)]
mod tests;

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

pub(crate) fn finalize_request_body_buffer_rejection(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    remote_addr: &std::net::SocketAddr,
    started_at: &std::time::Instant,
    trace_id: &str,
    request_permit: Option<aether_common::runtime::AdmissionPermit>,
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
    let (mut parts, body) = request.into_parts();
    let mut request_body = Some(body);
    let Admission {
        started_at,
        trace_id,
        client_ip,
        request_admission_ms,
        permit: mut request_permit,
    } = match admit_request(&state, &remote_addr, &mut parts).await? {
        AdmissionOutcome::Admitted(admission) => admission,
        AdmissionOutcome::Rejected(response) => return Ok(response),
    };
    let redaction_slot = parts
        .extensions
        .get::<crate::privacy::RedactionSessionSlot>()
        .cloned()
        .unwrap_or_default();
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
    let method = request_context.request_method.clone();
    let request_path_and_query = request_context.request_path_and_query();
    let path_and_query = request_path_and_query.as_str();
    let control_decision = request_context.control_decision.as_ref();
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
        None,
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
        request_permit = aether_common::runtime::AdmissionPermit::combine(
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

#[path = "finalize.rs"]
mod finalize;

pub(crate) use self::finalize::finalize_gateway_response_with_context;
use self::finalize::{finalize_gateway_response, request_wants_stream};
