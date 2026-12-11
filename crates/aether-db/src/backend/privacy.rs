use crate::DataLayerError;

use super::PostgresBackend;

#[derive(Debug, Clone, Copy)]
pub struct PrivacyDataState<'a> {
    postgres: Option<&'a PostgresBackend>,
}

impl<'a> PrivacyDataState<'a> {
    pub fn new(postgres: Option<&'a PostgresBackend>) -> Self {
        Self { postgres }
    }

    pub async fn record_user_privacy_policy_acceptance(
        &self,
        user_id: &str,
        version: &str,
    ) -> Result<bool, DataLayerError> {
        if let Some(backend) = self.postgres {
            let affected = sqlx::query(
                r#"
UPDATE users
SET privacy_policy_accepted_version = $2,
    privacy_policy_accepted_at = NOW()
WHERE id = $1
"#,
            )
            .bind(user_id)
            .bind(version)
            .execute(&backend.pool_clone())
            .await
            .map_err(DataLayerError::postgres)?
            .rows_affected();
            return Ok(affected > 0);
        }

        Ok(false)
    }
}
