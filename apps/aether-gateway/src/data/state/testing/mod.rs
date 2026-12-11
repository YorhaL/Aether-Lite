use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use super::{GatewayDataState, SystemConfigEntry};

impl GatewayDataState {
    #[cfg(test)]
    pub(crate) fn with_encryption_key_for_tests(
        mut self,
        encryption_key: impl Into<String>,
    ) -> Self {
        self.config = self.config.with_encryption_key(encryption_key);
        if self.system_config_values.is_none() {
            self.system_config_values = Some(Arc::new(RwLock::new(BTreeMap::new())));
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn with_system_config_values_for_tests<I>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = (String, serde_json::Value)>,
    {
        let values = entries
            .into_iter()
            .map(|(key, value)| {
                let entry = SystemConfigEntry {
                    key: key.clone(),
                    value,
                    description: None,
                    updated_at: Some(chrono::Utc::now()),
                };
                (key, entry)
            })
            .collect();
        self.system_config_values = Some(Arc::new(RwLock::new(values)));
        self
    }
}
