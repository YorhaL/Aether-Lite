use super::AdminAppState;

impl<'a> AdminAppState<'a> {
    pub(crate) fn encrypt_catalog_secret_with_fallbacks(&self, secret: &str) -> Option<String> {
        crate::handlers::admin::shared::encrypt_catalog_secret_with_fallbacks(self.app, secret)
    }

    pub(crate) fn encrypt_system_config_secret(&self, key: &str, secret: &str) -> Option<String> {
        crate::handlers::shared::encrypt_system_config_secret(self.app, key, secret)
    }

    pub(crate) fn decrypt_catalog_secret_with_fallbacks(&self, ciphertext: &str) -> Option<String> {
        crate::handlers::admin::shared::decrypt_catalog_secret_with_fallbacks(
            self.app.encryption_key(),
            ciphertext,
        )
    }

    pub(crate) fn has_auth_api_key_writer(&self) -> bool {
        self.app.data.has_auth_api_key_writer()
    }

    pub(crate) fn runtime_state(&self) -> &aether_runtime_state::RuntimeState {
        self.app.runtime_state.as_ref()
    }
}
