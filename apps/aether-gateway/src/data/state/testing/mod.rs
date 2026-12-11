use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use super::{GatewayDataState, StoredSystemConfigEntry};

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
        let now_unix_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let values = entries
            .into_iter()
            .map(|(key, value)| {
                let entry = StoredSystemConfigEntry {
                    key: key.clone(),
                    value,
                    description: None,
                    updated_at_unix_secs: Some(now_unix_secs),
                };
                (key, entry)
            })
            .collect();
        self.system_config_values = Some(Arc::new(RwLock::new(values)));
        self
    }
}
