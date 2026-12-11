//! Routing groups, their subject bindings and published config versions.
//! Timestamps are unix seconds.

pub use aether_common::routing::RoutingGroupBindingSubject as Subject;
use serde::Serialize;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};

use crate::DataLayerError;

/// `update_group` fails with `InvalidInput(VERSION_CONFLICT)` when the
/// caller's `expected_version` is stale.
pub const VERSION_CONFLICT: &str = "routing_group_version_conflict";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, Serialize)]
pub struct RoutingGroup {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub is_system_default: bool,
    /// Administrator display order; never consulted by routing.
    pub sort_order: i64,
    pub config_json: Value,
    pub version: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, Serialize)]
pub struct RoutingGroupBinding {
    pub id: String,
    pub group_id: String,
    #[sqlx(try_from = "SubjectColumn")]
    pub subject_type: Subject,
    pub subject_id: String,
    pub is_default: bool,
    pub allow_explicit_select: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, Serialize)]
pub struct RoutingGroupVersion {
    pub id: String,
    pub group_id: String,
    pub version: i64,
    pub config_json: Value,
    pub created_at: i64,
    pub created_by: Option<String>,
}

#[derive(sqlx::Type)]
#[sqlx(transparent)]
struct SubjectColumn(String);

impl TryFrom<SubjectColumn> for Subject {
    type Error = DataLayerError;

    fn try_from(SubjectColumn(value): SubjectColumn) -> Result<Self, DataLayerError> {
        subject_from_str(&value).ok_or_else(|| {
            DataLayerError::UnexpectedValue(format!(
                "invalid routing_group_bindings.subject_type: {value}"
            ))
        })
    }
}

pub fn subject_from_str(value: &str) -> Option<Subject> {
    match value {
        "user" => Some(Subject::User),
        "api_key" => Some(Subject::ApiKey),
        "user_group" => Some(Subject::UserGroup),
        _ => None,
    }
}

pub fn subject_str(subject: Subject) -> &'static str {
    match subject {
        Subject::User => "user",
        Subject::ApiKey => "api_key",
        Subject::UserGroup => "user_group",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Lookup {
    Id(String),
    Name(String),
    /// The most recently updated enabled system default.
    SystemDefault,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct BindingFilter {
    pub group_id: Option<String>,
    pub subject_type: Option<Subject>,
    pub subject_id: Option<String>,
}

/// Partial group update; `None` leaves a field unchanged.
#[derive(Debug, Clone, Default)]
pub struct GroupPatch {
    pub expected_version: Option<i64>,
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub enabled: Option<bool>,
    pub is_system_default: Option<bool>,
    pub sort_order: Option<i64>,
    pub config_json: Option<Value>,
    pub version: Option<i64>,
    pub published_at: Option<Option<i64>>,
    pub updated_at: i64,
}

impl GroupPatch {
    /// A config change always bumps the version past the current one.
    pub fn apply(self, group: &mut RoutingGroup) -> Result<(), DataLayerError> {
        if self.expected_version.is_some_and(|v| v != group.version) {
            return Err(DataLayerError::InvalidInput(VERSION_CONFLICT.into()));
        }
        let floor = match self.config_json {
            Some(_) => group.version.saturating_add(1),
            None => group.version,
        };
        set(&mut group.name, self.name);
        set(&mut group.description, self.description);
        set(&mut group.enabled, self.enabled);
        set(&mut group.is_system_default, self.is_system_default);
        set(
            &mut group.sort_order,
            self.sort_order.map(|order| order.max(0)),
        );
        set(&mut group.config_json, self.config_json);
        set(&mut group.published_at, self.published_at);
        group.version = self.version.unwrap_or(floor).max(floor);
        group.updated_at = self.updated_at;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct BindingPatch {
    pub group_id: Option<String>,
    pub subject_type: Option<Subject>,
    pub subject_id: Option<String>,
    pub is_default: Option<bool>,
    pub allow_explicit_select: Option<bool>,
    pub updated_at: i64,
}

fn set<T>(field: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *field = value;
    }
}

const GROUP_COLUMNS: &str =
    "SELECT id, name, description, enabled, is_system_default, sort_order, \
     config_json, version, created_at, updated_at, published_at FROM routing_groups";
const BINDING_COLUMNS: &str = "SELECT id, group_id, subject_type, subject_id, is_default, \
     allow_explicit_select, created_at, updated_at FROM routing_group_bindings";

#[derive(Debug, Clone)]
pub struct RoutingGroups {
    pool: PgPool,
}

impl RoutingGroups {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list_groups(&self) -> Result<Vec<RoutingGroup>, DataLayerError> {
        let sql = format!("{GROUP_COLUMNS} ORDER BY enabled DESC, sort_order, name, id");
        Ok(sqlx::query_as(&sql).fetch_all(&self.pool).await?)
    }

    pub async fn find_group(
        &self,
        lookup: &Lookup,
    ) -> Result<Option<RoutingGroup>, DataLayerError> {
        let (filter, value) = match lookup {
            Lookup::Id(id) => ("id = $1", Some(id)),
            Lookup::Name(name) => ("name = $1", Some(name)),
            Lookup::SystemDefault => (
                "is_system_default AND enabled ORDER BY updated_at DESC, id",
                None,
            ),
        };
        let sql = format!("{GROUP_COLUMNS} WHERE {filter} LIMIT 1");
        let mut query = sqlx::query_as(&sql);
        if let Some(value) = value {
            query = query.bind(value);
        }
        Ok(query.fetch_optional(&self.pool).await?)
    }

    pub async fn list_bindings(
        &self,
        filter: &BindingFilter,
    ) -> Result<Vec<RoutingGroupBinding>, DataLayerError> {
        let sql = format!(
            "{BINDING_COLUMNS} WHERE ($1::text IS NULL OR group_id = $1) \
             AND ($2::text IS NULL OR subject_type = $2) AND ($3::text IS NULL OR subject_id = $3) \
             ORDER BY created_at, id"
        );
        Ok(sqlx::query_as(&sql)
            .bind(&filter.group_id)
            .bind(filter.subject_type.map(subject_str))
            .bind(&filter.subject_id)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn has_any_binding(&self) -> Result<bool, DataLayerError> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM routing_group_bindings)")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    pub async fn list_versions(
        &self,
        group_id: &str,
    ) -> Result<Vec<RoutingGroupVersion>, DataLayerError> {
        Ok(sqlx::query_as(
            "SELECT id, group_id, version, config_json, created_at, created_by \
             FROM routing_group_versions WHERE group_id = $1 \
             ORDER BY version DESC, created_at DESC, id",
        )
        .bind(group_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Inserts `group`; a new system default demotes the previous one.
    pub async fn create_group(&self, group: &RoutingGroup) -> Result<(), DataLayerError> {
        let mut tx = self.pool.begin().await?;
        if group.is_system_default {
            demote_system_default(&mut tx, &group.id).await?;
        }
        sqlx::query(
            "INSERT INTO routing_groups (id, name, description, enabled, is_system_default, \
             sort_order, config_json, version, created_at, updated_at, published_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(&group.id)
        .bind(&group.name)
        .bind(&group.description)
        .bind(group.enabled)
        .bind(group.is_system_default)
        .bind(group.sort_order)
        .bind(&group.config_json)
        .bind(group.version)
        .bind(group.created_at)
        .bind(group.updated_at)
        .bind(group.published_at)
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    pub async fn update_group(
        &self,
        id: &str,
        patch: GroupPatch,
    ) -> Result<Option<RoutingGroup>, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("LOCK TABLE routing_groups IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let sql = format!("{GROUP_COLUMNS} WHERE id = $1 FOR UPDATE");
        let Some(mut group) = sqlx::query_as::<_, RoutingGroup>(&sql)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            return Ok(None);
        };
        patch.apply(&mut group)?;
        if group.is_system_default {
            demote_system_default(&mut tx, id).await?;
        }
        sqlx::query(
            "UPDATE routing_groups SET name = $2, description = $3, enabled = $4, \
             is_system_default = $5, sort_order = $6, config_json = $7, version = $8, \
             updated_at = $9, published_at = $10 WHERE id = $1",
        )
        .bind(id)
        .bind(&group.name)
        .bind(&group.description)
        .bind(group.enabled)
        .bind(group.is_system_default)
        .bind(group.sort_order)
        .bind(&group.config_json)
        .bind(group.version)
        .bind(group.updated_at)
        .bind(group.published_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(group))
    }

    /// Deletes the group with its bindings and versions.
    pub async fn delete_group(&self, id: &str) -> Result<bool, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        for table in ["routing_group_bindings", "routing_group_versions"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE group_id = $1"))
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let deleted = sqlx::query("DELETE FROM routing_groups WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(deleted > 0)
    }

    pub async fn create_version(
        &self,
        version: &RoutingGroupVersion,
    ) -> Result<(), DataLayerError> {
        sqlx::query(
            "INSERT INTO routing_group_versions (id, group_id, version, config_json, created_at, \
             created_by) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&version.id)
        .bind(&version.group_id)
        .bind(version.version)
        .bind(&version.config_json)
        .bind(version.created_at)
        .bind(&version.created_by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Inserts `binding`; a new default binding replaces the subject's previous default.
    pub async fn create_binding(
        &self,
        binding: &RoutingGroupBinding,
    ) -> Result<(), DataLayerError> {
        let mut tx = self.pool.begin().await?;
        if binding.is_default {
            demote_default_binding(&mut tx, binding).await?;
        }
        sqlx::query(
            "INSERT INTO routing_group_bindings (id, group_id, subject_type, subject_id, \
             is_default, allow_explicit_select, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&binding.id)
        .bind(&binding.group_id)
        .bind(subject_str(binding.subject_type))
        .bind(&binding.subject_id)
        .bind(binding.is_default)
        .bind(binding.allow_explicit_select)
        .bind(binding.created_at)
        .bind(binding.updated_at)
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    pub async fn update_binding(
        &self,
        id: &str,
        patch: BindingPatch,
    ) -> Result<Option<RoutingGroupBinding>, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("LOCK TABLE routing_group_bindings IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        let sql = format!("{BINDING_COLUMNS} WHERE id = $1 FOR UPDATE");
        let Some(mut binding) = sqlx::query_as::<_, RoutingGroupBinding>(&sql)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            return Ok(None);
        };
        set(&mut binding.group_id, patch.group_id);
        set(&mut binding.subject_type, patch.subject_type);
        set(&mut binding.subject_id, patch.subject_id);
        set(&mut binding.is_default, patch.is_default);
        set(
            &mut binding.allow_explicit_select,
            patch.allow_explicit_select,
        );
        binding.updated_at = patch.updated_at;
        if binding.is_default {
            demote_default_binding(&mut tx, &binding).await?;
        }
        sqlx::query(
            "UPDATE routing_group_bindings SET group_id = $2, subject_type = $3, \
             subject_id = $4, is_default = $5, allow_explicit_select = $6, updated_at = $7 \
             WHERE id = $1",
        )
        .bind(id)
        .bind(&binding.group_id)
        .bind(subject_str(binding.subject_type))
        .bind(&binding.subject_id)
        .bind(binding.is_default)
        .bind(binding.allow_explicit_select)
        .bind(binding.updated_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(binding))
    }

    pub async fn delete_binding(&self, id: &str) -> Result<bool, DataLayerError> {
        let deleted = sqlx::query("DELETE FROM routing_group_bindings WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(deleted.rows_affected() > 0)
    }
}

async fn demote_system_default(tx: &mut PgConnection, keep: &str) -> Result<(), DataLayerError> {
    sqlx::query("LOCK TABLE routing_groups IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE routing_groups SET is_system_default = FALSE \
         WHERE is_system_default AND id <> $1",
    )
    .bind(keep)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn demote_default_binding(
    tx: &mut PgConnection,
    keep: &RoutingGroupBinding,
) -> Result<(), DataLayerError> {
    sqlx::query("LOCK TABLE routing_group_bindings IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE routing_group_bindings SET is_default = FALSE \
         WHERE is_default AND subject_type = $1 AND subject_id = $2 AND id <> $3",
    )
    .bind(subject_str(keep.subject_type))
    .bind(&keep.subject_id)
    .bind(&keep.id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(version: i64) -> RoutingGroup {
        RoutingGroup {
            id: "g".into(),
            name: "g".into(),
            description: None,
            enabled: true,
            is_system_default: false,
            sort_order: 0,
            config_json: serde_json::json!({}),
            version,
            created_at: 0,
            updated_at: 0,
            published_at: None,
        }
    }

    #[test]
    fn patch_versions_and_conflicts() {
        // (patch config?, patch version, expected version) -> resulting version
        let cases = [
            (false, None, None, Some(3)),
            (true, None, None, Some(4)),
            (true, Some(2), None, Some(4)),
            (true, Some(9), None, Some(9)),
            (false, Some(1), None, Some(3)),
            (false, Some(7), Some(3), Some(7)),
            (false, None, Some(2), None),
        ];
        for (config, version, expected_version, want) in cases {
            let mut current = group(3);
            let patch = GroupPatch {
                config_json: config.then(|| serde_json::json!({"a": 1})),
                version,
                expected_version,
                sort_order: Some(-5),
                updated_at: 10,
                ..GroupPatch::default()
            };
            match (patch.apply(&mut current), want) {
                (Ok(()), Some(want)) => {
                    assert_eq!(current.version, want);
                    assert_eq!((current.sort_order, current.updated_at), (0, 10));
                }
                (Err(DataLayerError::InvalidInput(message)), None) => {
                    assert_eq!(message, VERSION_CONFLICT)
                }
                (result, want) => panic!("{result:?} vs {want:?}"),
            }
        }
    }
}
