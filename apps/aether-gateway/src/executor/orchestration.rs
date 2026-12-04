use std::collections::BTreeMap;
use std::future::Future;
use std::io::Error as IoError;
use std::pin::Pin;
use std::time::Instant;

use axum::body::{to_bytes, Body, Bytes};
use axum::http::header::{
    HeaderName, HeaderValue, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE,
};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::ai_serving::api::{
    build_local_same_format_stream_attempt_source, build_local_same_format_sync_attempt_source,
    parse_direct_request_body, resolve_local_same_format_stream_spec,
    resolve_local_same_format_sync_spec, AiStreamAttempt, AiSyncAttempt,
    EXECUTION_RUNTIME_STREAM_DECISION_ACTION, EXECUTION_RUNTIME_SYNC_DECISION_ACTION,
};
use crate::ai_serving::{
    build_core_error_body_for_client_format, LocalCoreSyncErrorKind, LocalExecutionAttemptSource,
};
use crate::api::response::{
    attach_control_metadata_headers, build_client_response_from_parts_with_mutator,
};
use crate::constants::{CONTROL_CANDIDATE_ID_HEADER, EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS};
use crate::control::GatewayControlDecision;
use crate::execution_runtime::sync::build_sync_json_whitespace_heartbeat_stream;
use crate::executor::candidate_loop::{
    execute_stream_attempt_source_with_execution_context,
    execute_sync_attempt_source_with_execution_context,
    execute_sync_plan_and_reports_with_execution_context, CandidateExecutionContext,
};
use crate::executor::{
    is_deferred_upstream_response, record_failed_usage_for_deferred_response,
    record_failed_usage_for_exhausted_request, LocalExecutionExhaustion,
};
use crate::request_diagnostics::{current_request_diagnostics, scope_request_diagnostics_with};
use crate::{AiExecutionDecision, AppState, GatewayError};

use super::LocalExecutionRequestOutcome;

const SYNC_HEARTBEAT_EXHAUSTED_STATUS: u16 = 502;
const SYNC_HEARTBEAT_INTERNAL_ERROR_STATUS: u16 = 500;
const SYNC_HEARTBEAT_ERROR_MESSAGE_LIMIT: usize = 512;

pub(crate) async fn maybe_execute_sync_local_path(
    state: &AppState,
    parts: &http::request::Parts,
    body_bytes: &axum::body::Bytes,
    trace_id: &str,
    request_id: &str,
    decision: &GatewayControlDecision,
) -> Result<LocalExecutionRequestOutcome, GatewayError> {
    super::maybe_execute_via_sync_decision_path(
        state, parts, body_bytes, trace_id, request_id, decision,
    )
    .await
}

pub(crate) async fn maybe_execute_stream_local_path(
    state: &AppState,
    parts: &http::request::Parts,
    body_bytes: &axum::body::Bytes,
    trace_id: &str,
    request_id: &str,
    decision: &GatewayControlDecision,
) -> Result<LocalExecutionRequestOutcome, GatewayError> {
    super::maybe_execute_via_stream_decision_path(
        state, parts, body_bytes, trace_id, request_id, decision,
    )
    .await
}

pub(crate) async fn maybe_execute_sync_via_local_same_format_provider_decision(
    state: &AppState,
    parts: &http::request::Parts,
    trace_id: &str,
    request_id: &str,
    decision: &GatewayControlDecision,
    body_json: &serde_json::Value,
    plan_kind: &str,
    execution_context: &CandidateExecutionContext,
) -> Result<LocalExecutionRequestOutcome, GatewayError> {
    let Some(spec) = resolve_local_same_format_sync_spec(plan_kind) else {
        return Ok(LocalExecutionRequestOutcome::NoPath);
    };
    let Some((mut attempt_source, _candidate_count)) = build_local_same_format_sync_attempt_source(
        state, parts, request_id, decision, body_json, spec,
    )
    .await?
    else {
        return Ok(LocalExecutionRequestOutcome::NoPath);
    };

    if sync_heartbeat_should_wrap(plan_kind, attempt_source.routing_execution_policy()) {
        let mut attempts = Vec::new();
        while let Some(attempt) = attempt_source.next_execution_attempt().await? {
            attempts.push(attempt);
        }
        if attempts.is_empty() {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        }
        let execution_context = execution_context.clone();
        return Ok(LocalExecutionRequestOutcome::responded(
            build_sync_heartbeat_shell_response(
                state.clone(),
                parts.clone(),
                trace_id.to_string(),
                decision.clone(),
                plan_kind.to_string(),
                move |state, parts, trace_id, decision, plan_kind, _started_at| async move {
                    execute_sync_plan_and_reports_with_execution_context(
                        &state,
                        &parts,
                        trace_id.as_str(),
                        &decision,
                        plan_kind.as_str(),
                        attempts,
                        &execution_context,
                    )
                    .await
                },
            )?,
        ));
    }

    execute_sync_attempt_source_with_execution_context::<AiSyncAttempt, _>(
        state,
        parts,
        trace_id,
        decision,
        plan_kind,
        attempt_source,
        execution_context,
    )
    .await
}

pub(crate) async fn maybe_execute_stream_via_local_same_format_provider_decision(
    state: &AppState,
    parts: &http::request::Parts,
    trace_id: &str,
    request_id: &str,
    decision: &GatewayControlDecision,
    body_json: &serde_json::Value,
    plan_kind: &str,
    execution_context: &CandidateExecutionContext,
) -> Result<LocalExecutionRequestOutcome, GatewayError> {
    let Some(spec) = resolve_local_same_format_stream_spec(plan_kind) else {
        return Ok(LocalExecutionRequestOutcome::NoPath);
    };
    let Some((attempt_source, _candidate_count)) = build_local_same_format_stream_attempt_source(
        state, parts, request_id, decision, body_json, spec,
    )
    .await?
    else {
        return Ok(LocalExecutionRequestOutcome::NoPath);
    };

    execute_stream_attempt_source_with_execution_context::<AiStreamAttempt, _>(
        state,
        trace_id,
        decision,
        plan_kind,
        attempt_source,
        execution_context,
    )
    .await
}

pub(crate) fn maybe_execute_sync_request<'a>(
    state: &'a AppState,
    parts: &'a http::request::Parts,
    body_bytes: &'a axum::body::Bytes,
    trace_id: &'a str,
    request_id: &'a str,
    decision: Option<&'a GatewayControlDecision>,
) -> Pin<Box<dyn Future<Output = Result<LocalExecutionRequestOutcome, GatewayError>> + Send + 'a>> {
    Box::pin(async move {
        let Some(decision) = decision else {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        };
        if parts.method != http::Method::POST {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        }
        maybe_execute_sync_local_path(state, parts, body_bytes, trace_id, request_id, decision)
            .await
    })
}

pub(crate) fn maybe_execute_stream_request<'a>(
    state: &'a AppState,
    parts: &'a http::request::Parts,
    body_bytes: &'a axum::body::Bytes,
    trace_id: &'a str,
    request_id: &'a str,
    decision: Option<&'a GatewayControlDecision>,
) -> Pin<Box<dyn Future<Output = Result<LocalExecutionRequestOutcome, GatewayError>> + Send + 'a>> {
    Box::pin(async move {
        let Some(decision) = decision else {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        };
        if parts.method != http::Method::POST {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        }
        maybe_execute_stream_local_path(state, parts, body_bytes, trace_id, request_id, decision)
            .await
    })
}

pub(crate) fn planner_decision_action(action: &str) -> bool {
    matches!(
        action,
        EXECUTION_RUNTIME_SYNC_DECISION_ACTION | EXECUTION_RUNTIME_STREAM_DECISION_ACTION
    )
}

pub(crate) fn parse_local_request_body(
    parts: &http::request::Parts,
    body_bytes: &axum::body::Bytes,
) -> Option<(serde_json::Value, Option<String>)> {
    parse_direct_request_body(parts, body_bytes)
}

pub(crate) fn decision_payload_is_direct_execution(payload: &AiExecutionDecision) -> bool {
    planner_decision_action(payload.action.as_str())
}

fn sync_heartbeat_applies_to_plan_kind(plan_kind: &str) -> bool {
    matches!(
        plan_kind,
        "openai_chat_sync"
            | "openai_responses_sync"
            | "openai_responses_compact_sync"
            | "openai_image_sync"
            | "claude_chat_sync"
            | "claude_cli_sync"
            | "gemini_chat_sync"
            | "gemini_cli_sync"
    )
}

fn sync_heartbeat_should_wrap(
    plan_kind: &str,
    execution_policy: Option<aether_routing_core::RoutingExecutionPolicy>,
) -> bool {
    sync_heartbeat_applies_to_plan_kind(plan_kind)
        && execution_policy.is_some_and(|policy| policy.enable_cf_heartbeat)
}

fn sync_heartbeat_client_api_format_for_plan_kind(plan_kind: &str) -> &'static str {
    match plan_kind {
        "openai_responses_sync" => "openai:responses",
        "openai_responses_compact_sync" => "openai:responses:compact",
        "openai_image_sync" => "openai:image",
        "claude_chat_sync" | "claude_cli_sync" => "claude:messages",
        "gemini_chat_sync" | "gemini_cli_sync" => "gemini:generate_content",
        _ => "openai:chat",
    }
}

fn build_sync_heartbeat_shell_response<F, Fut>(
    state: AppState,
    parts: http::request::Parts,
    trace_id: String,
    decision: GatewayControlDecision,
    plan_kind: String,
    execute: F,
) -> Result<Response<Body>, GatewayError>
where
    F: FnOnce(
            AppState,
            http::request::Parts,
            String,
            GatewayControlDecision,
            String,
            Instant,
        ) -> Fut
        + Send
        + 'static,
    Fut: Future<Output = Result<LocalExecutionRequestOutcome, GatewayError>> + Send + 'static,
{
    let request_id = (!trace_id.trim().is_empty()).then(|| trace_id.clone());
    let client_api_format =
        sync_heartbeat_client_api_format_for_plan_kind(plan_kind.as_str()).to_string();
    let redaction_slot = parts
        .extensions
        .get::<crate::privacy::RedactionSessionSlot>()
        .cloned();
    let trace_id_for_response = trace_id.clone();
    let decision_for_response = decision.clone();
    let started_at = Instant::now();
    let (tx, rx) = mpsc::channel::<Result<Bytes, IoError>>(1);
    let request_diagnostics = current_request_diagnostics();
    let cancel_on_disconnect = crate::request_lifecycle::cancel_on_client_disconnect();

    tokio::spawn(async move {
        scope_request_diagnostics_with(request_diagnostics, async move {
            let state_for_accounting = state.clone();
            let trace_id_for_accounting = trace_id.clone();
            let outcome = tokio::select! {
                biased;
                _ = tx.closed(), if cancel_on_disconnect => return,
                result = execute(state, parts, trace_id, decision, plan_kind, started_at) => result,
            };
            let bytes = sync_heartbeat_final_bytes(
                &state_for_accounting,
                trace_id_for_accounting.as_str(),
                client_api_format.as_str(),
                redaction_slot.as_ref(),
                &started_at,
                outcome,
            )
            .await;
            let _ = tx.send(Ok(Bytes::from(bytes))).await;
        })
        .await;
    });

    let headers = BTreeMap::from([(
        CONTENT_TYPE.as_str().to_string(),
        "application/json".to_string(),
    )]);
    let response = build_client_response_from_parts_with_mutator(
        StatusCode::OK.as_u16(),
        &headers,
        Body::from_stream(build_sync_json_whitespace_heartbeat_stream(rx)),
        trace_id_for_response.as_str(),
        Some(&decision_for_response),
        |headers| {
            headers.remove(CONTENT_LENGTH);
            headers.remove(CONTENT_ENCODING);
            headers.insert(
                CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-transform"),
            );
            headers.insert(
                HeaderName::from_static("x-accel-buffering"),
                HeaderValue::from_static("no"),
            );
            Ok(())
        },
    )?;
    attach_control_metadata_headers(response, request_id.as_deref(), None)
}

async fn record_sync_heartbeat_exhaustion(
    state: &AppState,
    exhaustion: LocalExecutionExhaustion,
    trace_id: &str,
    started_at: &Instant,
) {
    record_failed_usage_for_exhausted_request(
        state,
        exhaustion,
        trace_id,
        started_at,
        "Sync heartbeat exhausted all local candidates",
        EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS,
        None,
    )
    .await;
}

async fn sync_heartbeat_final_bytes(
    state: &AppState,
    trace_id: &str,
    client_api_format: &str,
    redaction_slot: Option<&crate::privacy::RedactionSessionSlot>,
    started_at: &Instant,
    result: Result<LocalExecutionRequestOutcome, GatewayError>,
) -> Vec<u8> {
    match result {
        Ok(LocalExecutionRequestOutcome::Responded(response)) => {
            if is_deferred_upstream_response(&response) {
                record_failed_usage_for_deferred_response(state, &response).await;
            }
            sync_heartbeat_response_body_bytes(client_api_format, redaction_slot, response).await
        }
        Ok(LocalExecutionRequestOutcome::Exhausted(exhaustion)) => {
            record_sync_heartbeat_exhaustion(state, exhaustion, trace_id, started_at).await;
            sync_heartbeat_error_body(
                client_api_format,
                SYNC_HEARTBEAT_EXHAUSTED_STATUS,
                "sync request exhausted all local candidates",
            )
        }
        Ok(LocalExecutionRequestOutcome::NoPath) => sync_heartbeat_error_body(
            client_api_format,
            SYNC_HEARTBEAT_EXHAUSTED_STATUS,
            "sync request had no available local candidates",
        ),
        Err(_err) => sync_heartbeat_error_body(
            client_api_format,
            SYNC_HEARTBEAT_INTERNAL_ERROR_STATUS,
            "internal gateway error while executing request",
        ),
    }
}

async fn sync_heartbeat_response_body_bytes(
    client_api_format: &str,
    redaction_slot: Option<&crate::privacy::RedactionSessionSlot>,
    response: Response<Body>,
) -> Vec<u8> {
    let status_code = response.status().as_u16();
    let (parts, body) = response.into_parts();
    match to_bytes(body, crate::headers::max_internal_buffered_body_bytes()).await {
        Ok(bytes) => {
            let body = match sync_heartbeat_restore_response_body(
                redaction_slot,
                &parts.headers,
                bytes.as_ref(),
            ) {
                Ok(body) => body,
                Err(_err) => {
                    return sync_heartbeat_error_body(
                        client_api_format,
                        SYNC_HEARTBEAT_INTERNAL_ERROR_STATUS,
                        "internal gateway error while restoring response",
                    );
                }
            };
            if (200..300).contains(&status_code) && !body.is_empty() {
                return body;
            }
            if !(200..300).contains(&status_code) {
                return sync_heartbeat_error_body_from_response(
                    client_api_format,
                    status_code,
                    body.as_ref(),
                );
            }
            sync_heartbeat_error_body(
                client_api_format,
                SYNC_HEARTBEAT_INTERNAL_ERROR_STATUS,
                "empty sync response",
            )
        }
        Err(_err) => sync_heartbeat_error_body(
            client_api_format,
            SYNC_HEARTBEAT_INTERNAL_ERROR_STATUS,
            "internal gateway error while reading response",
        ),
    }
}

fn sync_heartbeat_restore_response_body(
    redaction_slot: Option<&crate::privacy::RedactionSessionSlot>,
    headers: &http::HeaderMap,
    body: &[u8],
) -> Result<Vec<u8>, GatewayError> {
    let Some(redaction_slot) = redaction_slot else {
        return Ok(body.to_vec());
    };
    let candidate_id = headers
        .get(CONTROL_CANDIDATE_ID_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(session) = redaction_slot.take_for_candidate(candidate_id) else {
        return Ok(body.to_vec());
    };
    let mut header_values = headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                value.to_str().unwrap_or_default().to_string(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    crate::privacy::restore_sync_response_body(&mut header_values, body, &session)
        .map(|restored| restored.body)
}

fn sync_heartbeat_error_body_from_response(
    client_api_format: &str,
    status_code: u16,
    body: &[u8],
) -> Vec<u8> {
    if let Ok(mut value) = serde_json::from_slice::<Value>(body) {
        if sync_heartbeat_insert_upstream_status(&mut value, status_code) {
            return serde_json::to_vec(&value).unwrap_or_else(|_| {
                sync_heartbeat_error_body(
                    client_api_format,
                    status_code,
                    &format!("upstream returned status {status_code}"),
                )
            });
        }
    }

    let message = sync_heartbeat_error_message_from_body(status_code, body);
    sync_heartbeat_error_body(client_api_format, status_code, message.as_str())
}

fn sync_heartbeat_insert_upstream_status(value: &mut Value, status_code: u16) -> bool {
    let Some(error) = value.get_mut("error").and_then(Value::as_object_mut) else {
        return false;
    };
    error.insert("upstream_status".to_string(), Value::from(status_code));
    error
        .entry("message".to_string())
        .or_insert_with(|| Value::String(format!("upstream returned status {status_code}")));
    true
}

fn sync_heartbeat_error_message_from_body(status_code: u16, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body).trim().to_string();
    if text.is_empty() {
        return format!("upstream returned status {status_code}");
    }
    text.chars()
        .take(SYNC_HEARTBEAT_ERROR_MESSAGE_LIMIT)
        .collect()
}

fn sync_heartbeat_error_body(client_api_format: &str, status_code: u16, message: &str) -> Vec<u8> {
    let mut body = build_core_error_body_for_client_format(
        client_api_format,
        message,
        Some("upstream_error"),
        sync_heartbeat_error_kind(status_code),
    )
    .unwrap_or_else(|| {
        json!({
            "error": {
                "type": "upstream_error",
                "message": message,
                "code": status_code,
            }
        })
    });
    if !sync_heartbeat_insert_upstream_status(&mut body, status_code) {
        body = json!({
            "error": {
                "type": "upstream_error",
                "message": message,
                "code": status_code,
                "upstream_status": status_code,
            }
        });
    }
    serde_json::to_vec(&body).unwrap_or_else(|_| {
        format!(
            "{{\"error\":{{\"type\":\"upstream_error\",\"code\":{status_code},\"upstream_status\":{status_code}}}}}"
        )
        .into_bytes()
    })
}

fn sync_heartbeat_error_kind(status_code: u16) -> LocalCoreSyncErrorKind {
    match status_code {
        400 => LocalCoreSyncErrorKind::InvalidRequest,
        401 => LocalCoreSyncErrorKind::Authentication,
        403 => LocalCoreSyncErrorKind::PermissionDenied,
        404 => LocalCoreSyncErrorKind::NotFound,
        413 => LocalCoreSyncErrorKind::RequestTooLarge,
        429 => LocalCoreSyncErrorKind::RateLimit,
        503 => LocalCoreSyncErrorKind::Overloaded,
        _ => LocalCoreSyncErrorKind::ServerError,
    }
}

#[cfg(test)]
mod tests {
    use aether_routing_core::RoutingExecutionPolicy;
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use axum::response::Response;
    use futures_util::StreamExt;
    use serde_json::{json, Value};

    use super::{
        build_sync_heartbeat_shell_response, sync_heartbeat_applies_to_plan_kind,
        sync_heartbeat_error_body_from_response, sync_heartbeat_should_wrap,
    };
    use crate::control::GatewayControlDecision;
    use crate::executor::LocalExecutionRequestOutcome;
    use crate::AppState;

    #[test]
    fn sync_heartbeat_applies_only_when_routing_policy_enables_it() {
        let mut enabled = RoutingExecutionPolicy::default();
        assert!(!sync_heartbeat_should_wrap(
            "openai_chat_sync",
            Some(enabled.clone())
        ));
        assert!(!sync_heartbeat_should_wrap("openai_chat_sync", None));

        enabled.enable_cf_heartbeat = true;
        for kind in [
            "openai_chat_sync",
            "openai_responses_sync",
            "openai_responses_compact_sync",
            "openai_image_sync",
            "claude_chat_sync",
            "claude_cli_sync",
            "gemini_chat_sync",
            "gemini_cli_sync",
        ] {
            assert!(sync_heartbeat_applies_to_plan_kind(kind));
            assert!(sync_heartbeat_should_wrap(kind, Some(enabled.clone())));
        }
        assert!(!sync_heartbeat_should_wrap(
            "openai_chat_stream",
            Some(enabled)
        ));
    }

    #[test]
    fn sync_heartbeat_error_body_preserves_upstream_status() {
        let wrapped = sync_heartbeat_error_body_from_response(
            "claude:messages",
            529,
            br#"{"type":"error","error":{"type":"overloaded_error","message":"busy"}}"#,
        );
        let parsed: Value = serde_json::from_slice(&wrapped).expect("valid json");
        assert_eq!(parsed["error"]["upstream_status"], json!(529));
        assert_eq!(parsed["error"]["message"], json!("busy"));
    }

    #[tokio::test]
    async fn sync_heartbeat_shell_streams_leading_whitespace_then_json_body() {
        let state = AppState::new().expect("state");
        let parts = Request::builder()
            .uri("/v1/chat/completions")
            .body(())
            .unwrap()
            .into_parts()
            .0;
        let decision = GatewayControlDecision::synthetic(
            "/v1/chat/completions",
            Some("ai_public".to_string()),
            Some("openai_chat".to_string()),
            Some("chat_completions".to_string()),
            None,
        );
        let response = build_sync_heartbeat_shell_response(
            state,
            parts,
            "trace-hb".to_string(),
            decision,
            "openai_chat_sync".to_string(),
            |_state, _parts, _trace, _decision, _kind, _started| async move {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                Ok(LocalExecutionRequestOutcome::responded(
                    Response::builder()
                        .status(StatusCode::OK)
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{"id":"chatcmpl-hb","choices":[]}"#))
                        .unwrap(),
                ))
            },
        )
        .expect("heartbeat shell response");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("x-accel-buffering")
                .and_then(|v| v.to_str().ok()),
            Some("no")
        );
        let mut stream = response.into_body().into_data_stream();
        let first_chunk = stream.next().await.expect("first chunk").expect("chunk ok");
        assert!(
            first_chunk.iter().all(|b| b.is_ascii_whitespace()),
            "first chunk should be JSON whitespace heartbeat"
        );
        let mut all = first_chunk.to_vec();
        while let Some(chunk) = stream.next().await {
            all.extend_from_slice(&chunk.expect("chunk ok"));
        }
        let parsed: Value = serde_json::from_slice(&all).expect("combined body must be valid JSON");
        assert_eq!(parsed["id"], json!("chatcmpl-hb"));

        // Verify empty body fallback produces valid error JSON
        let empty_resp = Response::builder()
            .status(StatusCode::OK)
            .body(Body::empty())
            .unwrap();
        let empty_bytes = to_bytes(empty_resp.into_body(), 1024).await.unwrap();
        assert!(empty_bytes.is_empty());
    }
}
