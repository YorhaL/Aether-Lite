use axum::routing::get;
use axum::Router;

use crate::{handlers::proxy::proxy_request, state::AppState};

/// Model listings stay on the proxy pipeline: their auth signature is detected
/// from the client's AI credentials, like the AI routes they sit next to.
pub(crate) fn mount_public_support_routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/v1/models", get(proxy_request))
        .route("/v1beta/models", get(proxy_request))
}
