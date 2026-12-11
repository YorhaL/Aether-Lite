use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{self, Response};
use axum::middleware::Next;
use axum::response::IntoResponse;

use super::{AdminContext, AdminRouteSpec};
use crate::constants::EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH;
use crate::control::{resolve_native_decision, GatewayPublicRequestContext};
use crate::handlers::proxy::{
    admit_request, buffer_and_normalize_request_body, finalize_gateway_response_with_context,
    finalize_request_body_buffer_rejection,
    maybe_build_management_token_permission_denied_response,
    maybe_promote_management_token_admin_principal, resolve_local_proxy_execution_path, Admission,
    AdmissionOutcome, RequestBodyBufferPolicy,
};
use crate::handlers::shared::build_admin_proxy_auth_required_response;
use crate::stage_metrics::observe_gateway_stage_ms;
use crate::{AppState, GatewayError};

#[derive(Clone)]
pub(super) struct GateState {
    app: AppState,
    spec: AdminRouteSpec,
}

impl GateState {
    pub(super) fn new(app: AppState, spec: AdminRouteSpec) -> Self {
        Self { app, spec }
    }
}

pub(super) async fn admin_gate(
    State(gate): State<GateState>,
    ConnectInfo(remote_addr): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response<Body> {
    let usage_runtime = gate.app.usage_runtime.clone();
    crate::request_lifecycle::run_request_with_usage(
        usage_runtime,
        Box::pin(gate_request(gate, remote_addr, request, next)),
    )
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

async fn gate_request(
    gate: GateState,
    remote_addr: SocketAddr,
    request: Request,
    next: Next,
) -> Result<Response<Body>, GatewayError> {
    let GateState { app: state, spec } = gate;
    let (mut parts, body) = request.into_parts();
    let Admission {
        started_at,
        trace_id,
        client_ip,
        permit: mut request_permit,
        ..
    } = match admit_request(&state, &remote_addr, &mut parts).await? {
        AdmissionOutcome::Admitted(admission) => admission,
        AdmissionOutcome::Rejected(response) => return Ok(response),
    };

    let context_started_at = std::time::Instant::now();
    let decision = resolve_native_decision(
        &state,
        &parts.uri,
        &parts.headers,
        &trace_id,
        "admin_proxy",
        spec.family,
        spec.kind,
        spec.scope,
    )
    .await?;
    let mut request_context = GatewayPublicRequestContext::from_request_parts(
        &trace_id,
        &parts.method,
        &parts.uri,
        &parts.headers,
        Some(decision),
    );
    request_context.client_ip = Some(client_ip.to_string());
    maybe_promote_management_token_admin_principal(
        &state,
        client_ip,
        &parts.headers,
        &trace_id,
        &mut request_context,
    )
    .await?;
    observe_gateway_stage_ms(
        "frontdoor_context",
        context_started_at.elapsed().as_millis() as u64,
    );

    let finalize = |response: Response<Body>,
                    request_context: &GatewayPublicRequestContext,
                    permit| {
        let execution_path =
            resolve_local_proxy_execution_path(&response, EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH);
        finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            request_context,
            execution_path,
            &started_at,
            permit,
        )
    };

    let has_principal = request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| decision.admin_principal.is_some());
    if !has_principal {
        let response = build_admin_proxy_auth_required_response(&request_context);
        return Ok(finalize(response, &request_context, request_permit.take()));
    }
    if let Some(response) =
        maybe_build_management_token_permission_denied_response(&request_context)
    {
        return Ok(finalize(response, &request_context, request_permit.take()));
    }

    let body = if request_may_carry_body(&parts) {
        let mut request_body = Some(body);
        let buffered = buffer_and_normalize_request_body(
            &mut request_body,
            &mut parts.headers,
            "admin gate should own the request body",
            &trace_id,
            &parts.method,
            &request_context.request_path_and_query(),
            "admin_native",
            RequestBodyBufferPolicy::for_request_context(&state, &request_context),
        )
        .await;
        match buffered {
            Ok(bytes) => Body::from(bytes),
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
    } else {
        body
    };

    let admin_context = AdminContext::new(request_context);
    parts.extensions.insert(admin_context.clone());
    let response = next.run(Request::from_parts(parts, body)).await;
    Ok(finalize(
        response,
        admin_context.public(),
        request_permit.take(),
    ))
}

fn request_may_carry_body(parts: &http::request::Parts) -> bool {
    !matches!(
        parts.method,
        http::Method::GET | http::Method::HEAD | http::Method::OPTIONS
    )
}
