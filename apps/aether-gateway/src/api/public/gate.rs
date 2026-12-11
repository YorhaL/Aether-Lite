use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::Response;
use axum::middleware::Next;
use axum::response::IntoResponse;

use super::PublicRouteSpec;
use crate::api::response::build_local_auth_rejection_response;
use crate::constants::{EXECUTION_PATH_LOCAL_AUTH_DENIED, EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH};
use crate::control::{
    resolve_native_decision, GatewayLocalAuthRejection, GatewayPublicRequestContext,
};
use crate::handlers::proxy::{
    admit_request, api_key_remote_ip_allowed, buffer_and_normalize_request_body,
    finalize_gateway_response_with_context, finalize_request_body_buffer_rejection,
    resolve_local_proxy_execution_path, Admission, AdmissionOutcome, RequestBodyBufferPolicy,
};
use crate::handlers::public::{
    build_public_support_route_not_found_response, maybe_build_local_public_support_response,
};
use crate::handlers::shared::public_support_local_requires_buffered_body;
use crate::stage_metrics::observe_gateway_stage_ms;
use crate::{AppState, GatewayError};

/// Serves a route through the legacy family dispatcher.
pub(super) async fn serve(
    state: AppState,
    spec: PublicRouteSpec,
    remote_addr: SocketAddr,
    request: Request,
) -> Response<Body> {
    let usage_runtime = state.usage_runtime.clone();
    crate::request_lifecycle::run_request_with_usage(
        usage_runtime,
        Box::pin(serve_request(state, spec, remote_addr, request, None)),
    )
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

#[derive(Clone)]
pub(super) struct GateState {
    app: AppState,
    spec: PublicRouteSpec,
}

impl GateState {
    pub(super) fn new(app: AppState, spec: PublicRouteSpec) -> Self {
        Self { app, spec }
    }
}

/// Middleware in front of a native handler: same admission, auth context and
/// finalization as [`serve`]; the handler sees the request context as an extension.
pub(super) async fn public_gate(
    State(GateState { app, spec }): State<GateState>,
    ConnectInfo(remote_addr): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response<Body> {
    let usage_runtime = app.usage_runtime.clone();
    crate::request_lifecycle::run_request_with_usage(
        usage_runtime,
        Box::pin(serve_request(app, spec, remote_addr, request, Some(next))),
    )
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

async fn serve_request(
    state: AppState,
    spec: PublicRouteSpec,
    remote_addr: SocketAddr,
    request: Request,
    next: Option<Next>,
) -> Result<Response<Body>, GatewayError> {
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
        "public_support",
        spec.family,
        spec.kind,
        spec.signature,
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

    let finalize = |response: Response<Body>, execution_path, permit| {
        finalize_gateway_response_with_context(
            &state,
            response,
            &remote_addr,
            &request_context,
            execution_path,
            &started_at,
            permit,
        )
    };

    // API-key authenticated public endpoints honour the key's IP rules.
    if let Some(auth_context) = request_context
        .control_decision
        .as_ref()
        .and_then(|decision| decision.auth_context.as_ref())
    {
        if !api_key_remote_ip_allowed(auth_context.ip_rules.as_deref(), client_ip) {
            let rejection = GatewayLocalAuthRejection::IpNotAllowed {
                remote_ip: client_ip.to_string(),
            };
            let response = build_local_auth_rejection_response(
                &trace_id,
                request_context.control_decision.as_ref(),
                &rejection,
            )?;
            return Ok(finalize(
                response,
                EXECUTION_PATH_LOCAL_AUTH_DENIED,
                request_permit.take(),
            ));
        }
    }
    observe_gateway_stage_ms(
        "frontdoor_context",
        context_started_at.elapsed().as_millis() as u64,
    );

    let mut body = Some(body);
    let request_body = if public_support_local_requires_buffered_body(&request_context) {
        let stage_started_at = std::time::Instant::now();
        let buffered = buffer_and_normalize_request_body(
            &mut body,
            &mut parts.headers,
            "public gate should own the request body",
            &trace_id,
            &parts.method,
            &request_context.request_path_and_query(),
            "local_proxy",
            RequestBodyBufferPolicy::for_request_context(&state, &request_context),
        )
        .await;
        observe_gateway_stage_ms(
            "frontdoor_body_buffer",
            stage_started_at.elapsed().as_millis() as u64,
        );
        match buffered {
            Ok(bytes) => Some(bytes),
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
        None
    };

    let response = match next {
        Some(next) => {
            parts.extensions.insert(request_context.clone());
            let body = match request_body {
                Some(bytes) => Body::from(bytes),
                None => body.take().unwrap_or_else(Body::empty),
            };
            Some(next.run(Request::from_parts(parts, body)).await)
        }
        None => {
            maybe_build_local_public_support_response(
                &state,
                &request_context,
                &parts.headers,
                &remote_addr,
                client_ip,
                request_body.as_ref(),
            )
            .await
        }
    };
    Ok(match response {
        Some(response) => {
            let execution_path = resolve_local_proxy_execution_path(
                &response,
                EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            );
            finalize(response, execution_path, request_permit.take())
        }
        None => finalize(
            build_public_support_route_not_found_response(&request_context),
            EXECUTION_PATH_PUBLIC_PROXY_PASSTHROUGH,
            request_permit.take(),
        ),
    })
}
