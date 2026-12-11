use crate::AppState;

impl AppState {
    pub(crate) fn encrypt_catalog_secret_with_fallbacks(&self, secret: &str) -> Option<String> {
        crate::api::admin::shared::encrypt_catalog_secret_with_fallbacks(self, secret)
    }

    pub(crate) fn encrypt_system_config_secret(&self, key: &str, secret: &str) -> Option<String> {
        crate::handlers::shared::encrypt_system_config_secret(self, key, secret)
    }

    pub(crate) fn decrypt_catalog_secret_with_fallbacks(&self, ciphertext: &str) -> Option<String> {
        crate::api::admin::shared::decrypt_catalog_secret_with_fallbacks(
            self.encryption_key(),
            ciphertext,
        )
    }

    pub(crate) fn has_auth_api_key_writer(&self) -> bool {
        self.data.has_auth_api_key_writer()
    }
}
