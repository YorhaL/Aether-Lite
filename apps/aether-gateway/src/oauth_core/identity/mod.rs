mod adapter;
pub mod providers;
mod service;

pub use adapter::{
    ExternalIdentity, IdentityClaims, IdentityOAuthExchangeContext, IdentityOAuthProvider,
    IdentityOAuthProviderConfig, IdentityOAuthStartContext,
};
pub use service::{login_with_oauth, BoundOAuthIdentity, IdentityOAuthService, OAuthLoginOutcome};
