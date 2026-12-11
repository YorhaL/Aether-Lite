//! Announcements and per-user read receipts.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use ts_rs::TS;

use crate::serde_time::{rfc3339, rfc3339_opt};
use crate::DataLayerError;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, TS)]
pub struct Announcement {
    pub id: String,
    pub title: String,
    pub content: String,
    #[sqlx(rename = "type")]
    #[serde(rename = "type")]
    #[ts(as = "AnnouncementKind")]
    pub kind: String,
    pub priority: i32,
    pub is_active: bool,
    pub is_pinned: bool,
    pub requires_ack: bool,
    #[sqlx(flatten)]
    pub author: AnnouncementAuthor,
    #[serde(serialize_with = "rfc3339_opt")]
    pub start_time: Option<DateTime<Utc>>,
    #[serde(serialize_with = "rfc3339_opt")]
    pub end_time: Option<DateTime<Utc>>,
    #[serde(serialize_with = "rfc3339")]
    pub created_at: DateTime<Utc>,
    #[serde(serialize_with = "rfc3339")]
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, TS)]
pub struct AnnouncementAuthor {
    #[sqlx(rename = "author_id")]
    pub id: Option<String>,
    #[sqlx(rename = "author_username")]
    pub username: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, TS)]
pub struct UserAnnouncement {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub announcement: Announcement,
    pub is_read: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct UserAnnouncementPage {
    pub items: Vec<UserAnnouncement>,
    pub total: i64,
    pub unread_count: i64,
}

/// The announcement categories, as stored in `announcements.type`.
#[derive(TS)]
#[ts(type = "'info' | 'warning' | 'maintenance' | 'important'")]
pub struct AnnouncementKind;

pub const ANNOUNCEMENT_KINDS: [&str; 4] = ["info", "warning", "maintenance", "important"];

/// Writable fields; `None` keeps the stored value (or the column default on
/// create). The schedule bounds can also be cleared: `Some(None)`.
#[derive(Debug, Clone, Default)]
pub struct AnnouncementFields {
    pub title: Option<String>,
    pub content: Option<String>,
    pub kind: Option<String>,
    pub priority: Option<i32>,
    pub is_active: Option<bool>,
    pub is_pinned: Option<bool>,
    pub requires_ack: Option<bool>,
    pub start_time: Option<Option<DateTime<Utc>>>,
    pub end_time: Option<Option<DateTime<Utc>>>,
}

impl AnnouncementFields {
    fn validate(&self) -> Result<(), DataLayerError> {
        let blank = [&self.title, &self.content, &self.kind]
            .into_iter()
            .flatten()
            .any(|value| value.trim().is_empty());
        if blank {
            return Err(DataLayerError::InvalidInput(
                "announcement title, content and type cannot be empty".into(),
            ));
        }
        match &self.kind {
            Some(kind) if !ANNOUNCEMENT_KINDS.contains(&kind.as_str()) => {
                Err(DataLayerError::InvalidInput(format!(
                    "announcement type must be one of: {}",
                    ANNOUNCEMENT_KINDS.join(", ")
                )))
            }
            _ => Ok(()),
        }
    }
}

const COLUMNS: &str = "a.id, a.title, a.content, a.type, a.priority, a.is_active, a.is_pinned, \
     a.requires_ack, a.author_id, u.username AS author_username, a.start_time, a.end_time, \
     a.created_at, a.updated_at";
const FROM: &str = "FROM announcements a LEFT JOIN users u ON u.id = a.author_id";
const VISIBLE: &str = "a.is_active = TRUE AND (a.start_time IS NULL OR a.start_time <= NOW()) \
     AND (a.end_time IS NULL OR a.end_time >= NOW())";
const IS_READ: &str = "EXISTS (SELECT 1 FROM announcement_reads r \
     WHERE r.user_id = $1 AND r.announcement_id = a.id)";
const ORDER: &str = "ORDER BY a.is_pinned DESC, a.priority DESC, a.created_at DESC, a.id ASC";

#[derive(Debug, Clone)]
pub struct Announcements {
    pool: PgPool,
}

impl Announcements {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// An announcement that is active and within its schedule right now.
    pub async fn find_visible(&self, id: &str) -> Result<Option<Announcement>, DataLayerError> {
        let sql = format!("SELECT {COLUMNS} {FROM} WHERE a.id = $1 AND {VISIBLE}");
        Ok(sqlx::query_as(&sql)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Every announcement, including inactive and scheduled ones (admin
    /// view), with the viewing user's read state.
    pub async fn list_all(
        &self,
        user_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<UserAnnouncementPage, DataLayerError> {
        let total = sqlx::query_scalar("SELECT COUNT(*) FROM announcements")
            .fetch_one(&self.pool)
            .await?;
        let unread_count = self.count_unread(user_id).await?;
        let sql =
            format!("SELECT {COLUMNS}, {IS_READ} AS is_read {FROM} {ORDER} LIMIT $2 OFFSET $3");
        let items = sqlx::query_as(&sql)
            .bind(user_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
        Ok(UserAnnouncementPage {
            items,
            total,
            unread_count,
        })
    }

    pub async fn list_for_user(
        &self,
        user_id: &str,
        unread_only: bool,
        limit: i64,
        offset: i64,
    ) -> Result<UserAnnouncementPage, DataLayerError> {
        let (total, unread_count) = self.counts_for_user(user_id, unread_only).await?;
        let sql = format!(
            "SELECT {COLUMNS}, {IS_READ} AS is_read {FROM} \
             WHERE {VISIBLE} AND (NOT $2 OR NOT {IS_READ}) {ORDER} LIMIT $3 OFFSET $4"
        );
        let items = sqlx::query_as(&sql)
            .bind(user_id)
            .bind(unread_only)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
        Ok(UserAnnouncementPage {
            items,
            total,
            unread_count,
        })
    }

    pub async fn count_unread(&self, user_id: &str) -> Result<i64, DataLayerError> {
        Ok(self.counts_for_user(user_id, false).await?.1)
    }

    /// `(visible total, or unread total when unread_only; unread total)`.
    async fn counts_for_user(
        &self,
        user_id: &str,
        unread_only: bool,
    ) -> Result<(i64, i64), DataLayerError> {
        let sql = format!(
            "SELECT COUNT(*) FILTER (WHERE NOT $2 OR NOT is_read), COUNT(*) FILTER (WHERE NOT is_read) \
             FROM (SELECT {IS_READ} AS is_read FROM announcements a WHERE {VISIBLE}) visible"
        );
        Ok(sqlx::query_as(&sql)
            .bind(user_id)
            .bind(unread_only)
            .fetch_one(&self.pool)
            .await?)
    }

    pub async fn list_required_unread(
        &self,
        user_id: &str,
        limit: i64,
    ) -> Result<Vec<Announcement>, DataLayerError> {
        let sql = format!(
            "SELECT {COLUMNS} {FROM} WHERE {VISIBLE} AND a.requires_ack = TRUE AND NOT {IS_READ} \
             {ORDER} LIMIT $2"
        );
        Ok(sqlx::query_as(&sql)
            .bind(user_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn create(
        &self,
        author_id: &str,
        fields: &AnnouncementFields,
    ) -> Result<Announcement, DataLayerError> {
        fields.validate()?;
        let sql = format!(
            "WITH a AS (INSERT INTO announcements (id, title, content, type, priority, author_id, \
               is_active, is_pinned, requires_ack, start_time, end_time, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, COALESCE($5, 0), $6, TRUE, COALESCE($7, FALSE), \
               COALESCE($8, FALSE), $9, $10, NOW(), NOW()) RETURNING *) \
             SELECT {COLUMNS} FROM a LEFT JOIN users u ON u.id = a.author_id"
        );
        Ok(sqlx::query_as(&sql)
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(&fields.title)
            .bind(&fields.content)
            .bind(&fields.kind)
            .bind(fields.priority)
            .bind(author_id)
            .bind(fields.is_pinned)
            .bind(fields.requires_ack)
            .bind(fields.start_time.flatten())
            .bind(fields.end_time.flatten())
            .fetch_one(&self.pool)
            .await?)
    }

    /// The updated announcement, or `None` when it does not exist.
    pub async fn update(
        &self,
        id: &str,
        fields: &AnnouncementFields,
    ) -> Result<Option<Announcement>, DataLayerError> {
        fields.validate()?;
        let sql = format!(
            "WITH a AS (UPDATE announcements SET title = COALESCE($2, title), \
               content = COALESCE($3, content), type = COALESCE($4, type), \
               priority = COALESCE($5, priority), is_active = COALESCE($6, is_active), \
               is_pinned = COALESCE($7, is_pinned), requires_ack = COALESCE($8, requires_ack), \
               start_time = CASE WHEN $9 THEN $10 ELSE start_time END, \
               end_time = CASE WHEN $11 THEN $12 ELSE end_time END, updated_at = NOW() \
             WHERE id = $1 RETURNING *) \
             SELECT {COLUMNS} FROM a LEFT JOIN users u ON u.id = a.author_id"
        );
        Ok(sqlx::query_as(&sql)
            .bind(id)
            .bind(&fields.title)
            .bind(&fields.content)
            .bind(&fields.kind)
            .bind(fields.priority)
            .bind(fields.is_active)
            .bind(fields.is_pinned)
            .bind(fields.requires_ack)
            .bind(fields.start_time.is_some())
            .bind(fields.start_time.flatten())
            .bind(fields.end_time.is_some())
            .bind(fields.end_time.flatten())
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Deletes the announcement and its read receipts; returns whether it existed.
    pub async fn delete(&self, id: &str) -> Result<bool, DataLayerError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM announcement_reads WHERE announcement_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let deleted = sqlx::query("DELETE FROM announcements WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(deleted.rows_affected() > 0)
    }

    pub async fn mark_read(&self, user_id: &str, id: &str) -> Result<(), DataLayerError> {
        sqlx::query(
            "INSERT INTO announcement_reads (id, user_id, announcement_id, read_at) \
             VALUES ($1, $2, $3, NOW()) ON CONFLICT (user_id, announcement_id) DO NOTHING",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(user_id)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Marks every currently visible announcement as read.
    pub async fn mark_all_read(&self, user_id: &str) -> Result<(), DataLayerError> {
        sqlx::query(&format!(
            "INSERT INTO announcement_reads (id, user_id, announcement_id, read_at) \
             SELECT gen_random_uuid()::text, $1, a.id, NOW() FROM announcements a WHERE {VISIBLE} \
             ON CONFLICT (user_id, announcement_id) DO NOTHING"
        ))
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
