//! Management tokens: scoped bearer credentials for admin automation.
//!
//! Every mutation takes an optional `owner`; when present the row must belong
//! to that user, so self-service routes can never touch another user's token.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::PgPool;

use crate::serde_time::{rfc3339, rfc3339_opt};
use crate::DataLayerError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize, ts_rs::TS)]
pub struct ManagementToken {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(skip)]
    #[ts(skip)]
    pub token_prefix: Option<String>,
    #[ts(type = "Array<string> | null")]
    pub allowed_ips: Option<Value>,
    #[ts(type = "Array<string> | null")]
    pub permissions: Option<Value>,
    #[serde(serialize_with = "rfc3339_opt")]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "rfc3339_opt")]
    pub last_used_at: Option<DateTime<Utc>>,
    pub last_used_ip: Option<String>,
    pub usage_count: i64,
    pub is_active: bool,
    #[serde(serialize_with = "rfc3339")]
    pub created_at: DateTime<Utc>,
    #[serde(serialize_with = "rfc3339")]
    pub updated_at: DateTime<Utc>,
    #[sqlx(flatten)]
    #[serde(skip)]
    #[ts(skip)]
    pub user: ManagementTokenUser,
}

impl ManagementToken {
    pub fn token_display(&self) -> String {
        match &self.token_prefix {
            Some(prefix) => format!("{prefix}...****"),
            None => "ae-****".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow, Serialize, ts_rs::TS)]
pub struct ManagementTokenUser {
    #[sqlx(rename = "user_row_id")]
    pub id: String,
    #[sqlx(rename = "user_email")]
    pub email: Option<String>,
    #[sqlx(rename = "user_username")]
    pub username: String,
    #[sqlx(rename = "user_role")]
    pub role: String,
}

/// Writable fields. `None` keeps the stored value; the inner `None` of a
/// nullable field clears it.
#[derive(Debug, Clone, Default)]
pub struct ManagementTokenFields {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub allowed_ips: Option<Option<Value>>,
    pub permissions: Option<Value>,
    pub expires_at: Option<Option<DateTime<Utc>>>,
}

/// A freshly generated secret: only its hash and display prefix are stored.
#[derive(Clone)]
pub struct ManagementTokenSecret {
    pub hash: String,
    pub prefix: Option<String>,
}

impl std::fmt::Debug for ManagementTokenSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ManagementTokenSecret([REDACTED])")
    }
}

const COLUMNS: &str = "mt.id, mt.user_id, mt.name, mt.description, mt.token_prefix, \
     mt.allowed_ips, mt.permissions, mt.expires_at, mt.last_used_at, mt.last_used_ip, \
     COALESCE(mt.usage_count, 0)::bigint AS usage_count, mt.is_active, mt.created_at, \
     mt.updated_at, u.id AS user_row_id, u.email AS user_email, u.username AS user_username, \
     u.role::text AS user_role";

/// Wraps a mutation `RETURNING *` as `mt` and joins the owner for the response row.
fn returning(mutation: &str) -> String {
    format!("WITH mt AS ({mutation} RETURNING *) SELECT {COLUMNS} FROM mt JOIN users u ON u.id = mt.user_id")
}

#[derive(Debug, Clone)]
pub struct ManagementTokens {
    pool: PgPool,
}

impl ManagementTokens {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list(
        &self,
        user_id: Option<&str>,
        is_active: Option<bool>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<ManagementToken>, i64), DataLayerError> {
        const FILTER: &str =
            "($1::text IS NULL OR mt.user_id = $1) AND ($2::bool IS NULL OR mt.is_active = $2)";
        let total = sqlx::query_scalar(&format!(
            "SELECT COUNT(*) FROM management_tokens mt WHERE {FILTER}"
        ))
        .bind(user_id)
        .bind(is_active)
        .fetch_one(&self.pool)
        .await?;
        let items = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM management_tokens mt JOIN users u ON u.id = mt.user_id \
             WHERE {FILTER} ORDER BY mt.created_at DESC, mt.id DESC LIMIT $3 OFFSET $4"
        ))
        .bind(user_id)
        .bind(is_active)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        Ok((items, total))
    }

    pub async fn find(&self, id: &str) -> Result<Option<ManagementToken>, DataLayerError> {
        self.find_by("mt.id", id).await
    }

    pub async fn find_by_hash(
        &self,
        hash: &str,
    ) -> Result<Option<ManagementToken>, DataLayerError> {
        self.find_by("mt.token_hash", hash).await
    }

    async fn find_by(
        &self,
        column: &str,
        value: &str,
    ) -> Result<Option<ManagementToken>, DataLayerError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM management_tokens mt JOIN users u ON u.id = mt.user_id \
             WHERE {column} = $1 LIMIT 1"
        );
        Ok(sqlx::query_as(&sql)
            .bind(value)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn create(
        &self,
        user_id: &str,
        secret: &ManagementTokenSecret,
        fields: &ManagementTokenFields,
    ) -> Result<ManagementToken, DataLayerError> {
        let name = fields.name.as_deref().unwrap_or_default();
        sqlx::query_as(&returning(
            "INSERT INTO management_tokens (id, user_id, token_hash, token_prefix, name, \
               description, allowed_ips, permissions, expires_at, is_active) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, TRUE)",
        ))
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(user_id)
        .bind(&secret.hash)
        .bind(&secret.prefix)
        .bind(name)
        .bind(fields.description.clone().flatten())
        .bind(fields.allowed_ips.clone().flatten().map(Json))
        .bind(fields.permissions.clone().map(Json))
        .bind(fields.expires_at.flatten())
        .fetch_one(&self.pool)
        .await
        .map_err(|err| write_error(err, Some(name)))
    }

    pub async fn update(
        &self,
        id: &str,
        owner: Option<&str>,
        fields: &ManagementTokenFields,
    ) -> Result<Option<ManagementToken>, DataLayerError> {
        sqlx::query_as(&returning(
            "UPDATE management_tokens SET name = COALESCE($3, name), \
               description = CASE WHEN $4 THEN $5 ELSE description END, \
               allowed_ips = CASE WHEN $6 THEN $7 ELSE allowed_ips END, \
               permissions = COALESCE($8, permissions), \
               expires_at = CASE WHEN $9 THEN $10 ELSE expires_at END, updated_at = NOW() \
             WHERE id = $1 AND ($2::text IS NULL OR user_id = $2)",
        ))
        .bind(id)
        .bind(owner)
        .bind(&fields.name)
        .bind(fields.description.is_some())
        .bind(fields.description.clone().flatten())
        .bind(fields.allowed_ips.is_some())
        .bind(fields.allowed_ips.clone().flatten().map(Json))
        .bind(fields.permissions.clone().map(Json))
        .bind(fields.expires_at.is_some())
        .bind(fields.expires_at.flatten())
        .fetch_optional(&self.pool)
        .await
        .map_err(|err| write_error(err, fields.name.as_deref()))
    }

    pub async fn set_active(
        &self,
        id: &str,
        owner: Option<&str>,
        is_active: bool,
    ) -> Result<Option<ManagementToken>, DataLayerError> {
        Ok(sqlx::query_as(&returning(
            "UPDATE management_tokens SET is_active = $3, updated_at = NOW() \
             WHERE id = $1 AND ($2::text IS NULL OR user_id = $2)",
        ))
        .bind(id)
        .bind(owner)
        .bind(is_active)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn regenerate(
        &self,
        id: &str,
        owner: Option<&str>,
        secret: &ManagementTokenSecret,
    ) -> Result<Option<ManagementToken>, DataLayerError> {
        Ok(sqlx::query_as(&returning(
            "UPDATE management_tokens SET token_hash = $3, token_prefix = $4, updated_at = NOW() \
             WHERE id = $1 AND ($2::text IS NULL OR user_id = $2)",
        ))
        .bind(id)
        .bind(owner)
        .bind(&secret.hash)
        .bind(&secret.prefix)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn delete(&self, id: &str, owner: Option<&str>) -> Result<bool, DataLayerError> {
        let deleted = sqlx::query(
            "DELETE FROM management_tokens WHERE id = $1 AND ($2::text IS NULL OR user_id = $2)",
        )
        .bind(id)
        .bind(owner)
        .execute(&self.pool)
        .await?;
        Ok(deleted.rows_affected() > 0)
    }

    pub async fn record_usage(&self, id: &str, ip: Option<&str>) -> Result<(), DataLayerError> {
        sqlx::query(
            "UPDATE management_tokens SET last_used_at = NOW(), last_used_ip = $2, \
               usage_count = COALESCE(usage_count, 0) + 1, updated_at = NOW() WHERE id = $1",
        )
        .bind(id)
        .bind(ip)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Constraint violations are caller errors (`InvalidInput`) with user-facing text.
fn write_error(err: sqlx::Error, name: Option<&str>) -> DataLayerError {
    let constraint = err
        .as_database_error()
        .map(|db| (db.code().map(|code| code.into_owned()), db.constraint()));
    match constraint {
        Some((Some(code), Some("uq_management_tokens_user_name"))) if code == "23505" => {
            DataLayerError::InvalidInput(match name {
                Some(name) => format!("已存在名为 '{name}' 的 Token"),
                None => "Management Token 名称已存在".to_string(),
            })
        }
        Some((Some(code), Some("check_allowed_ips_not_empty"))) if code == "23514" => {
            DataLayerError::InvalidInput(
                "IP 限制规则不能为空，如需取消限制请不提供此字段".to_string(),
            )
        }
        _ => err.into(),
    }
}
