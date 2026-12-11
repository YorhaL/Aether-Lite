//! Local execution helpers: planning timeouts, outcome labels, API-key IP rules and management-token principal promotion.

use super::*;

pub(super) fn local_execution_planning_timeout_parts(
    error: &GatewayError,
) -> Option<(&'static str, u64)> {
    match error {
        GatewayError::LocalExecutionPlanningTimeout {
            phase, timeout_ms, ..
        } => Some((*phase, *timeout_ms)),
        _ => None,
    }
}

pub(super) struct LocalExecutionRuntimeMissCleanup<'a> {
    pub(super) state: &'a AppState,
    pub(super) request_id: &'a str,
}

impl Drop for LocalExecutionRuntimeMissCleanup<'_> {
    fn drop(&mut self) {
        self.state
            .clear_local_execution_runtime_miss_diagnostic(self.request_id);
    }
}

pub(super) fn finalize_local_execution_planning_timeout(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    remote_addr: &std::net::SocketAddr,
    started_at: &std::time::Instant,
    trace_id: &str,
    request_id: &str,
    request_permit: Option<aether_common::runtime::AdmissionPermit>,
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

pub(super) fn local_execution_outcome_label(
    outcome: &LocalExecutionRequestOutcome,
) -> &'static str {
    match outcome {
        LocalExecutionRequestOutcome::Responded(_) => "responded",
        LocalExecutionRequestOutcome::Exhausted(_) => "exhausted",
        LocalExecutionRequestOutcome::NoPath => "no_path",
    }
}

pub(super) fn local_execution_response_path(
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

pub(crate) fn api_key_remote_ip_allowed(
    ip_rules: Option<&[String]>,
    remote_ip: std::net::IpAddr,
) -> bool {
    ip_rules_allow(ip_rules, remote_ip)
}

pub(crate) async fn maybe_promote_management_token_admin_principal(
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

pub(super) fn request_is_stream(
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
