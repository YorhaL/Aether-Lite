use crate::runtime::config::ServiceRuntimeConfig;
use crate::runtime::error::RuntimeBootstrapError;

pub fn init_service_runtime(config: ServiceRuntimeConfig) -> Result<(), RuntimeBootstrapError> {
    crate::runtime::tracing::init_tracing(config.clone())?;
    crate::runtime::metrics::init_metrics(config);
    Ok(())
}
