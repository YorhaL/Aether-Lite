use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::{request::Parts, Method};

use crate::control::{
    GatewayAdminPrincipalContext, GatewayControlDecision, GatewayPublicRequestContext,
};
use crate::GatewayError;

/// Request context of an authenticated, permission-checked admin request.
///
/// Inserted by the admin gate; extracting it in a handler that was not
/// registered through [`super::AdminRoutes`] is an internal error.
#[derive(Clone)]
pub(crate) struct AdminContext {
    inner: Arc<GatewayPublicRequestContext>,
}

impl AdminContext {
    pub(crate) fn new(context: GatewayPublicRequestContext) -> Self {
        Self {
            inner: Arc::new(context),
        }
    }

    pub(crate) fn public(&self) -> &GatewayPublicRequestContext {
        &self.inner
    }

    pub(crate) fn decision(&self) -> Option<&GatewayControlDecision> {
        self.inner.control_decision.as_ref()
    }

    pub(crate) fn principal(&self) -> Option<&GatewayAdminPrincipalContext> {
        self.decision()
            .and_then(|decision| decision.admin_principal.as_ref())
    }

    pub(crate) fn route_family(&self) -> Option<&str> {
        self.decision()
            .and_then(|decision| decision.route_family.as_deref())
    }

    pub(crate) fn route_kind(&self) -> Option<&str> {
        self.decision()
            .and_then(|decision| decision.route_kind.as_deref())
    }

    pub(crate) fn content_type(&self) -> Option<&str> {
        self.inner.request_content_type.as_deref()
    }

    pub(crate) fn method(&self) -> &Method {
        &self.inner.request_method
    }

    pub(crate) fn path(&self) -> &str {
        &self.inner.request_path
    }

    pub(crate) fn query_string(&self) -> Option<&str> {
        self.inner.request_query_string.as_deref()
    }

    pub(crate) fn trace_id(&self) -> &str {
        &self.inner.trace_id
    }
}

impl std::ops::Deref for AdminContext {
    type Target = GatewayPublicRequestContext;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<S: Send + Sync> FromRequestParts<S> for AdminContext {
    type Rejection = GatewayError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<AdminContext>()
            .cloned()
            .ok_or_else(|| GatewayError::Internal("admin context missing on admin route".into()))
    }
}
