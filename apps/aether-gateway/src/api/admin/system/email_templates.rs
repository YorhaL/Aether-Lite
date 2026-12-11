//! `/api/admin/system/email/templates`: transactional email templates
//! (verification, password reset) stored as system config overrides.

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Map, Value};

use super::super::support::{bad_request, AdminPath, AdminResult};
use super::super::{AdminRouteSpec, AdminRoutes};
use crate::handlers::shared::{
    admin_email_template_definition, admin_email_template_html_is_valid,
    admin_email_template_html_key, admin_email_template_subject_is_valid,
    admin_email_template_subject_key, read_admin_email_template_payload,
    render_admin_email_template_html, system_config_string, AdminEmailTemplateDefinition,
    ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES, ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES,
};
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const TEMPLATE: &str = "/api/admin/system/email/templates/{template_type}";
    routes
        .get(
            "/api/admin/system/email/templates/",
            spec("email_templates_list"),
            list_templates,
        )
        .get(TEMPLATE, spec("email_template_get"), get_template)
        .put(TEMPLATE, spec("email_template_set"), set_template)
        .post(
            "/api/admin/system/email/templates/{template_type}/preview",
            spec("email_template_preview"),
            preview_template,
        )
        .post(
            "/api/admin/system/email/templates/{template_type}/reset",
            spec("email_template_reset"),
            reset_template,
        )
}

const INVALID_REQUEST_DETAIL: &str = "请求数据验证失败";
const INVALID_SUBJECT_DETAIL: &str = "模板 subject 超过大小限制或包含非法控制字符";
const INVALID_HTML_DETAIL: &str = "模板 html 超过大小限制或包含非法控制字符";

fn template_not_found(template_type: &str) -> Response {
    super::super::support::not_found(format!("模板类型 '{template_type}' 不存在"))
}

/// Resolves a known template definition, or the 404 response for unknown types.
fn definition(template_type: &str) -> Result<&'static AdminEmailTemplateDefinition, Response> {
    admin_email_template_definition(template_type).ok_or_else(|| template_not_found(template_type))
}

async fn list_templates(State(state): State<AppState>) -> AdminResult {
    let mut templates = Vec::new();
    for template_type in ["verification", "password_reset"] {
        if let Some(mut payload) = read_admin_email_template_payload(&state, template_type).await? {
            if let Some(object) = payload.as_object_mut() {
                object.remove("default_subject");
                object.remove("default_html");
            }
            templates.push(payload);
        }
    }
    Ok(Json(json!({ "templates": templates })).into_response())
}

async fn get_template(
    State(state): State<AppState>,
    AdminPath(template_type): AdminPath<String>,
) -> AdminResult {
    Ok(
        match read_admin_email_template_payload(&state, &template_type).await? {
            Some(payload) => Json(payload).into_response(),
            None => template_not_found(&template_type),
        },
    )
}

/// `Some(Some(value))` sets, `Some(None)` is absent/null, `Err` rejects.
fn optional_template_field(
    payload: &Map<String, Value>,
    field: &str,
    is_valid: fn(&str) -> bool,
    invalid_detail: &str,
) -> Result<Option<String>, Response> {
    match payload.get(field) {
        Some(Value::String(value)) if is_valid(value) => Ok(Some(value.clone())),
        Some(Value::String(_)) => Err(bad_request(invalid_detail)),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err(bad_request(INVALID_REQUEST_DETAIL)),
    }
}

async fn set_template(
    State(state): State<AppState>,
    AdminPath(template_type): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    let definition = match definition(&template_type) {
        Ok(definition) => definition,
        Err(response) => return Ok(response),
    };
    if body.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES {
        return Ok(bad_request("模板请求体超过允许大小"));
    }
    let Ok(Value::Object(payload)) = serde_json::from_slice::<Value>(&body) else {
        return Ok(bad_request(INVALID_REQUEST_DETAIL));
    };
    let fields = optional_template_field(
        &payload,
        "subject",
        admin_email_template_subject_is_valid,
        INVALID_SUBJECT_DETAIL,
    )
    .and_then(|subject| {
        optional_template_field(
            &payload,
            "html",
            admin_email_template_html_is_valid,
            INVALID_HTML_DETAIL,
        )
        .map(|html| (subject, html))
    });
    let (subject, html) = match fields {
        Ok((None, None)) => return Ok(bad_request("请提供 subject 或 html")),
        Ok(fields) => fields,
        Err(response) => return Ok(response),
    };

    for (key, value) in [
        (
            admin_email_template_subject_key(definition.template_type),
            subject,
        ),
        (
            admin_email_template_html_key(definition.template_type),
            html,
        ),
    ] {
        match value.as_deref() {
            None => {}
            Some("") => {
                state.delete_system_config_value(&key).await?;
            }
            Some(value) => {
                state
                    .upsert_system_config_json_value(&key, &json!(value), None)
                    .await?;
            }
        }
    }
    Ok(Json(json!({ "message": "模板保存成功" })).into_response())
}

fn parse_preview_payload(body: &[u8]) -> Result<Map<String, Value>, Response> {
    if body.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES {
        return Err(bad_request("模板预览请求体超过允许大小"));
    }
    let payload = match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(payload)) => payload,
        Ok(Value::Null) => return Ok(Map::new()),
        _ => return Err(bad_request(INVALID_REQUEST_DETAIL)),
    };
    if let Some(Value::String(html)) = payload.get("html") {
        if !admin_email_template_html_is_valid(html) {
            return Err(bad_request(INVALID_HTML_DETAIL));
        }
    }
    if let Some(Value::String(subject)) = payload.get("subject") {
        if !admin_email_template_subject_is_valid(subject) {
            return Err(bad_request(INVALID_SUBJECT_DETAIL));
        }
    }
    if payload.values().any(|value| {
        value
            .as_str()
            .is_some_and(|value| value.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES)
    }) {
        return Err(bad_request("模板预览变量超过允许大小"));
    }
    Ok(payload)
}

async fn preview_template(
    State(state): State<AppState>,
    AdminPath(template_type): AdminPath<String>,
    body: Bytes,
) -> AdminResult {
    let definition = match definition(&template_type) {
        Ok(definition) => definition,
        Err(response) => return Ok(response),
    };
    let payload = match parse_preview_payload(&body) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let stored_html = read_admin_email_template_payload(&state, definition.template_type)
        .await?
        .and_then(|resolved| resolved["html"].as_str().map(str::to_owned));
    let html = payload
        .get("html")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or(stored_html.as_deref())
        .unwrap_or(definition.default_html);

    let email_app_name = state
        .read_system_config_json_value("email_app_name")
        .await?;
    let smtp_from_name = state
        .read_system_config_json_value("smtp_from_name")
        .await?;
    let app_name = system_config_string(email_app_name.as_ref())
        .or_else(|| system_config_string(smtp_from_name.as_ref()))
        .unwrap_or_else(|| "Aether Lite".to_string());
    let defaults = BTreeMap::from([
        ("app_name", app_name),
        ("code", "123456".to_string()),
        ("expire_minutes", "30".to_string()),
        ("email", "example@example.com".to_string()),
        (
            "reset_link",
            "https://example.com/reset?token=abc123".to_string(),
        ),
    ]);
    let variables = definition
        .variables
        .iter()
        .map(|key| {
            let value = payload
                .get(*key)
                .map(|value| match value {
                    Value::String(value) => value.clone(),
                    Value::Null => "None".to_string(),
                    _ => value.to_string(),
                })
                .or_else(|| defaults.get(key).cloned())
                .unwrap_or_else(|| format!("{{{{{key}}}}}"));
            ((*key).to_string(), value)
        })
        .collect::<BTreeMap<_, _>>();
    let rendered_html = render_admin_email_template_html(html, &variables)?;
    Ok(Json(json!({ "html": rendered_html, "variables": variables })).into_response())
}

async fn reset_template(
    State(state): State<AppState>,
    AdminPath(template_type): AdminPath<String>,
) -> AdminResult {
    let definition = match definition(&template_type) {
        Ok(definition) => definition,
        Err(response) => return Ok(response),
    };
    for key in [
        admin_email_template_subject_key(definition.template_type),
        admin_email_template_html_key(definition.template_type),
    ] {
        state.delete_system_config_value(&key).await?;
    }
    Ok(Json(json!({
        "message": "模板已重置为默认值",
        "template": {
            "type": definition.template_type,
            "name": definition.name,
            "subject": definition.default_subject,
            "html": definition.default_html,
        }
    }))
    .into_response())
}
