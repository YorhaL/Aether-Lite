use crate::oauth_core::core::OAuthError;
use aether_common::contracts::{redact_url_for_debug, ResolvedTransportProfile};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::BTreeMap;

use super::OAuthNetworkContext;

#[derive(Clone, PartialEq)]
pub struct OAuthHttpRequest {
    pub request_id: String,
    pub method: reqwest::Method,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub content_type: Option<String>,
    pub json_body: Option<Value>,
    pub body_bytes: Option<Vec<u8>>,
    pub network: OAuthNetworkContext,
    pub transport_profile: Option<ResolvedTransportProfile>,
}

impl std::fmt::Debug for OAuthHttpRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OAuthHttpRequest")
            .field("request_id", &self.request_id)
            .field("method", &self.method)
            .field("url", &redact_url_for_debug(&self.url))
            .field("header_names", &self.headers.keys().collect::<Vec<_>>())
            .field("content_type", &self.content_type)
            .field("has_json_body", &self.json_body.is_some())
            .field("body_bytes_len", &self.body_bytes.as_ref().map(Vec::len))
            .field(
                "transport_profile_id",
                &self
                    .transport_profile
                    .as_ref()
                    .map(|profile| profile.profile_id.as_str()),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq)]
pub struct OAuthHttpResponse {
    pub status_code: u16,
    pub body_text: String,
    pub json_body: Option<Value>,
}

impl std::fmt::Debug for OAuthHttpResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OAuthHttpResponse")
            .field("status_code", &self.status_code)
            .field("body_bytes_len", &self.body_text.len())
            .field("has_json_body", &self.json_body.is_some())
            .finish()
    }
}

#[async_trait]
pub trait OAuthHttpExecutor: Send + Sync {
    async fn execute(&self, request: OAuthHttpRequest) -> Result<OAuthHttpResponse, OAuthError>;
}

#[cfg(test)]
mod tests {
    use super::{OAuthHttpRequest, OAuthHttpResponse};
    use crate::oauth_core::network::OAuthNetworkContext;
    use std::collections::BTreeMap;

    #[test]
    fn response_debug_output_does_not_expose_token_payloads() {
        let response = OAuthHttpResponse {
            status_code: 200,
            body_text: "{\"access_token\":\"response-body-canary\"}".to_string(),
            json_body: Some(serde_json::json!({"refresh_token": "response-json-canary"})),
        };

        let debug = format!("{response:?}");
        assert!(!debug.contains("response-body-canary"));
        assert!(!debug.contains("response-json-canary"));
        assert!(debug.contains("body_bytes_len"));
    }

    #[test]
    fn request_debug_redacts_url_credentials_and_query() {
        let request = OAuthHttpRequest {
            request_id: "request-1".into(),
            method: reqwest::Method::GET,
            url: "https://user:pass@example.test/oauth?client_secret=url-secret".into(),
            headers: BTreeMap::from([("authorization".into(), "Bearer header-secret".into())]),
            content_type: None,
            json_body: None,
            body_bytes: None,
            network: OAuthNetworkContext::direct_identity(),
            transport_profile: None,
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("user"));
        assert!(!debug.contains("pass"));
        assert!(!debug.contains("url-secret"));
        assert!(!debug.contains("header-secret"));
        assert!(debug.contains("https://example.test/oauth"));
    }
}
