//! `/api/admin/system/email/templates`: transactional email templates
//! (verification, password reset) stored as system config overrides.

use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::State;
use serde_json::{json, Map, Value};

use super::super::{AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json, Path};
use crate::handlers::shared::{
    admin_email_template_definition, admin_email_template_html_is_valid,
    admin_email_template_html_key, admin_email_template_subject_is_valid,
    admin_email_template_subject_key, read_admin_email_template_payload,
    render_admin_email_template_html, system_config_string, AdminEmailTemplateDefinition,
    ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES, ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES,
};
use crate::AppState;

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

const INVALID: &str = "请求数据验证失败";
const INVALID_SUBJECT: &str = "模板 subject 超过大小限制或包含非法控制字符";
const INVALID_HTML: &str = "模板 html 超过大小限制或包含非法控制字符";

fn not_found(template_type: &str) -> ApiError {
    ApiError::not_found(format!("模板类型 '{template_type}' 不存在"))
}

fn definition(template_type: &str) -> ApiResult<&'static AdminEmailTemplateDefinition> {
    admin_email_template_definition(template_type).ok_or_else(|| not_found(template_type))
}

async fn list_templates(State(state): State<AppState>) -> ApiResult<Json<Value>> {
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
    Ok(Json(json!({ "templates": templates })))
}

async fn get_template(
    State(state): State<AppState>,
    Path(template_type): Path<String>,
) -> ApiResult<Json<Value>> {
    let template = read_admin_email_template_payload(&state, &template_type).await?;
    template.map(Json).ok_or_else(|| not_found(&template_type))
}

/// The body as a JSON object, bounded in size.
fn object(body: &[u8], too_large: &'static str) -> ApiResult<Map<String, Value>> {
    if body.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES {
        return Err(ApiError::bad_request(too_large));
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(payload)) => Ok(payload),
        _ => Err(ApiError::bad_request(INVALID)),
    }
}

/// A string field that must pass `valid`; `null`/absent is `None`.
fn field(
    payload: &Map<String, Value>,
    name: &str,
    valid: fn(&str) -> bool,
    invalid: &'static str,
) -> ApiResult<Option<String>> {
    match payload.get(name) {
        Some(Value::String(value)) if valid(value) => Ok(Some(value.clone())),
        Some(Value::String(_)) => Err(ApiError::bad_request(invalid)),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err(ApiError::bad_request(INVALID)),
    }
}

/// Saves the given parts; an empty string restores that part's default.
async fn set_template(
    State(state): State<AppState>,
    Path(template_type): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let definition = definition(&template_type)?;
    let payload = object(&body, "模板请求体超过允许大小")?;
    let subject = field(
        &payload,
        "subject",
        admin_email_template_subject_is_valid,
        INVALID_SUBJECT,
    )?;
    let html = field(
        &payload,
        "html",
        admin_email_template_html_is_valid,
        INVALID_HTML,
    )?;
    if subject.is_none() && html.is_none() {
        return Err(ApiError::bad_request("请提供 subject 或 html"));
    }
    let template_type = definition.template_type;
    for (key, value) in [
        (admin_email_template_subject_key(template_type), subject),
        (admin_email_template_html_key(template_type), html),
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
    Ok(Json(json!({ "message": "模板保存成功" })))
}

async fn preview_template(
    State(state): State<AppState>,
    Path(template_type): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let definition = definition(&template_type)?;
    let payload = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Null) if body.len() <= ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_BYTES => Map::new(),
        _ => object(&body, "模板预览请求体超过允许大小")?,
    };
    // Invalid strings are rejected; other types fall back to the stored values.
    if let Some(Value::String(html)) = payload.get("html") {
        if !admin_email_template_html_is_valid(html) {
            return Err(ApiError::bad_request(INVALID_HTML));
        }
    }
    if let Some(Value::String(subject)) = payload.get("subject") {
        if !admin_email_template_subject_is_valid(subject) {
            return Err(ApiError::bad_request(INVALID_SUBJECT));
        }
    }
    let oversized = |value: &Value| {
        value
            .as_str()
            .is_some_and(|value| value.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES)
    };
    if payload.values().any(oversized) {
        return Err(ApiError::bad_request("模板预览变量超过允许大小"));
    }

    let stored = read_admin_email_template_payload(&state, definition.template_type).await?;
    let stored_html = stored.and_then(|stored| stored["html"].as_str().map(str::to_owned));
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
        .unwrap_or_else(|| "Aether Lite".into());
    let sample = |key: &str| match key {
        "app_name" => Some(app_name.clone()),
        "code" => Some("123456".into()),
        "expire_minutes" => Some("30".into()),
        "email" => Some("example@example.com".into()),
        "reset_link" => Some("https://example.com/reset?token=abc123".into()),
        _ => None,
    };
    let variables = definition
        .variables
        .iter()
        .map(|key| {
            let value = match payload.get(*key) {
                Some(Value::String(value)) => value.clone(),
                Some(Value::Null) => "None".into(),
                Some(value) => value.to_string(),
                None => sample(key).unwrap_or_else(|| format!("{{{{{key}}}}}")),
            };
            ((*key).to_owned(), value)
        })
        .collect::<BTreeMap<_, _>>();
    let html = render_admin_email_template_html(html, &variables)?;
    Ok(Json(json!({ "html": html, "variables": variables })))
}

async fn reset_template(
    State(state): State<AppState>,
    Path(template_type): Path<String>,
) -> ApiResult<Json<Value>> {
    let definition = definition(&template_type)?;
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
    })))
}
