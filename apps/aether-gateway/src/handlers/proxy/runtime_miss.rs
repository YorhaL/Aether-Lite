//! Client-facing details and status for requests no local execution path could serve.

use super::*;

pub(super) fn local_execution_runtime_miss_detail(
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

pub(super) fn local_execution_runtime_miss_client_message(detail: &str) -> String {
    beautify_local_execution_client_error_message(detail)
}

pub(super) fn local_execution_runtime_miss_diagnostic_detail(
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

pub(super) fn local_execution_runtime_miss_candidate_list_empty_detail(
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

pub(super) fn local_execution_runtime_miss_all_candidates_skipped_detail(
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

pub(super) fn diagnostic_requested_model(
    diagnostic: &LocalExecutionRuntimeMissDiagnostic,
) -> Option<&str> {
    diagnostic
        .requested_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub(super) fn local_execution_runtime_miss_skip_reasons_summary(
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

pub(super) fn local_execution_runtime_miss_skip_reason_label(reason: &str) -> &str {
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

pub(super) fn local_execution_runtime_miss_request_mode(stream_request: bool) -> &'static str {
    if stream_request {
        "流式"
    } else {
        "同步"
    }
}

pub(super) fn local_execution_runtime_miss_route_label(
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

pub(super) fn diagnostic_is_auth_api_key_concurrency_limited(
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

pub(super) fn diagnostic_is_provider_key_capacity_limited(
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

pub(super) fn local_execution_runtime_miss_status(
    provider_key_capacity_limited: bool,
) -> http::StatusCode {
    if provider_key_capacity_limited {
        http::StatusCode::TOO_MANY_REQUESTS
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    }
}

pub(super) fn local_execution_runtime_miss_route_detail(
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
