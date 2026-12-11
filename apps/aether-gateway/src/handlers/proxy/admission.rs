//! Frontdoor admission shared by the legacy `proxy_request` pipeline and the
//! native Axum routes: request permit, IP blacklist, execution-loop guard and
//! the per-request extensions every downstream handler relies on.

use super::finalize::finalize_gateway_response;
use crate::api::response::{
    build_local_http_error_response_with_request_path, build_local_overloaded_response,
};
use crate::constants::{
    EXECUTION_PATH_DISTRIBUTED_OVERLOADED, EXECUTION_PATH_LOCAL_AUTH_DENIED,
    EXECUTION_PATH_LOCAL_EXECUTION_LOOP_DETECTED, EXECUTION_PATH_LOCAL_OVERLOADED,
    EXECUTION_RUNTIME_LOOP_GUARD_HEADER,
};
use crate::frontdoor_loop_guard::{
    frontdoor_self_loop_public_ai_path, request_has_execution_runtime_loop_guard,
};
use crate::headers::{
    effective_client_ip, extract_or_generate_trace_id, request_origin_from_headers_and_remote_addr,
};
use crate::router::RequestAdmissionError;
use crate::stage_metrics::observe_gateway_stage_ms;
use crate::{AppState, GatewayError};
use aether_common::runtime::AdmissionPermit;
use axum::body::Body;
use axum::http::{self, request::Parts, Response};
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;
use tracing::warn;

const LOCAL_EXECUTION_LOOP_DETECTED_DETAIL: &str =
    "Gateway detected an execution runtime request loop back into the local frontdoor";

/// A request that passed frontdoor admission.
pub(crate) struct Admission {
    pub(crate) started_at: Instant,
    pub(crate) trace_id: String,
    pub(crate) client_ip: IpAddr,
    pub(crate) request_admission_ms: u64,
    pub(crate) permit: Option<AdmissionPermit>,
}

/// Outcome of [`admit_request`]: either admitted, or an already finalized rejection.
pub(crate) enum AdmissionOutcome {
    Admitted(Admission),
    Rejected(Response<Body>),
}

pub(crate) async fn admit_request(
    state: &AppState,
    remote_addr: &SocketAddr,
    parts: &mut Parts,
) -> Result<AdmissionOutcome, GatewayError> {
    let started_at = Instant::now();
    let client_ip = effective_client_ip(&parts.headers, remote_addr);
    let trace_id = extract_or_generate_trace_id(&parts.headers);
    let accepted_at = parts
        .extensions
        .get::<crate::frontdoor::GatewayRequestAcceptedAt>()
        .map(|accepted_at| accepted_at.0);
    crate::request_diagnostics::record_request_accepted_at(accepted_at.unwrap_or(started_at));
    if let Some(accepted_at) = accepted_at {
        observe_gateway_stage_ms(
            "frontdoor_handler_queue",
            started_at.duration_since(accepted_at).as_millis() as u64,
        );
    }

    let reject = |response: Response<Body>,
                  execution_path: &'static str,
                  permit: Option<AdmissionPermit>| {
        finalize_gateway_response(
            state,
            response,
            &trace_id,
            remote_addr,
            client_ip,
            &parts.method,
            parts
                .uri
                .path_and_query()
                .map(|value| value.as_str())
                .unwrap_or("/"),
            None,
            execution_path,
            &started_at,
            permit,
        )
    };

    let mut permit = match state.try_acquire_request_permit().await {
        Ok(permit) => permit,
        Err(RequestAdmissionError::Local(
            aether_common::runtime::ConcurrencyError::Saturated { gate, limit },
        )) => {
            let response = build_local_overloaded_response(
                &trace_id,
                None,
                Some(parts.uri.path()),
                gate,
                limit,
            )?;
            return Ok(AdmissionOutcome::Rejected(reject(
                response,
                EXECUTION_PATH_LOCAL_OVERLOADED,
                None,
            )));
        }
        Err(RequestAdmissionError::Local(aether_common::runtime::ConcurrencyError::Closed {
            gate,
        })) => {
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
            let response = build_local_overloaded_response(
                &trace_id,
                None,
                Some(parts.uri.path()),
                gate,
                limit,
            )?;
            return Ok(AdmissionOutcome::Rejected(reject(
                response,
                EXECUTION_PATH_DISTRIBUTED_OVERLOADED,
                None,
            )));
        }
        Err(RequestAdmissionError::Distributed(
            aether_runtime_state::RuntimeSemaphoreError::InvalidConfiguration(message),
        )) => return Err(GatewayError::Internal(message)),
    };
    let request_admission_ms = started_at.elapsed().as_millis() as u64;
    observe_gateway_stage_ms("frontdoor_admission", request_admission_ms);

    match state.admin_security_ip_blacklisted(client_ip).await {
        Ok(false) => {}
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
            return Ok(AdmissionOutcome::Rejected(reject(
                response,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                permit.take(),
            )));
        }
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
            return Ok(AdmissionOutcome::Rejected(reject(
                response,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                permit.take(),
            )));
        }
    }

    if request_has_execution_runtime_loop_guard(&parts.headers)
        && frontdoor_self_loop_public_ai_path(parts.uri.path())
    {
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
        return Ok(AdmissionOutcome::Rejected(reject(
            response,
            EXECUTION_PATH_LOCAL_EXECUTION_LOOP_DETECTED,
            permit.take(),
        )));
    }

    let redaction_slot = crate::privacy::RedactionSessionSlot::default();
    parts.extensions.insert(redaction_slot);
    let mut request_origin =
        request_origin_from_headers_and_remote_addr(&parts.headers, remote_addr);
    request_origin.client_ip = Some(client_ip.to_string());
    parts.extensions.insert(request_origin);
    parts
        .extensions
        .insert(crate::ai_serving::ResolvedGatewayTraceId(trace_id.clone()));

    Ok(AdmissionOutcome::Admitted(Admission {
        started_at,
        trace_id,
        client_ip,
        request_admission_ms,
        permit,
    }))
}
