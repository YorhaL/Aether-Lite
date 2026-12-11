use super::AdminAppState;
use crate::GatewayError;

mod adaptive;
mod export;
mod import;
mod templates;

const ADMIN_SYSTEM_DATA_EXPORT_VERSION: &str = "1.0";

pub(crate) use self::export::{
    is_interactive_export_private_system_config_key, SystemExportMode,
    ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED,
};

impl<'a> AdminAppState<'a> {
    pub(crate) async fn read_admin_email_template_payload(
        &self,
        template_type: &str,
    ) -> Result<Option<serde_json::Value>, GatewayError> {
        crate::handlers::shared::read_admin_email_template_payload(self.app, template_type).await
    }
}
