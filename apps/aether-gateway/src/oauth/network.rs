use crate::oauth_core::network::OAuthNetworkContext;
use crate::AppState;

pub(crate) async fn resolve_identity_oauth_network_context(
    _state: &AppState,
) -> OAuthNetworkContext {
    OAuthNetworkContext::direct_identity()
}
