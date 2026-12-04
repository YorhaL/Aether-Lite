mod memory;

pub use aether_data_contracts::repository::auth_modules::{
    AuthModuleReadRepository, StoredOAuthProviderModuleConfig,
};
#[cfg(feature = "postgres")]
pub use aether_data_postgres::SqlxAuthModuleReadRepository;
pub use memory::InMemoryAuthModuleReadRepository;
