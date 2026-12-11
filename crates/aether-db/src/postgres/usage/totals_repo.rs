//! Recent audits and per-key / per-user totals.

use super::*;

impl SqlxUsageReadRepository {
    pub async fn list_recent_usage_audits(
        &self,
        user_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(LIST_USAGE_AUDITS_PREFIX);
        if let Some(user_id) = user_id {
            builder
                .push(" WHERE \"usage\".user_id = ")
                .push_bind(user_id.to_string());
        }
        builder
            .push(" ORDER BY \"usage\".created_at DESC, \"usage\".id ASC LIMIT ")
            .push_bind(i64::try_from(limit).map_err(|_| {
                DataLayerError::InvalidInput(format!("invalid recent usage limit: {limit}"))
            })?);
        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(map_usage_row(&row, false)?);
        }
        Ok(items)
    }

    pub async fn summarize_total_tokens_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, u64>, DataLayerError> {
        if api_key_ids.is_empty() {
            return Ok(std::collections::BTreeMap::new());
        }

        let mut totals = std::collections::BTreeMap::new();
        if let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? {
            let mut aggregate_rows = sqlx::query(
                r#"
SELECT
  api_key_id,
  COALESCE(
    SUM(input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens),
    0
  )::BIGINT AS total_tokens
FROM stats_daily_api_key
WHERE api_key_id = ANY($1::TEXT[])
  AND date < $2
GROUP BY api_key_id
ORDER BY api_key_id ASC
"#,
            )
            .bind(api_key_ids)
            .bind(cutoff_utc)
            .fetch(&self.pool);

            while let Some(row) = aggregate_rows.try_next().await.map_postgres_err()? {
                let api_key_id: String = row.try_get("api_key_id").map_postgres_err()?;
                let total_tokens = row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64;
                totals.insert(api_key_id, total_tokens);
            }

            let mut builder = QueryBuilder::<Postgres>::new(
                r#"
SELECT
  api_key_id,
  COALESCE(
    SUM(GREATEST(COALESCE(total_tokens, 0), 0)),
    0
  )::BIGINT AS total_tokens
FROM usage_billing_facts AS "usage"
WHERE api_key_id = ANY(
"#,
            );
            builder
                .push_bind(api_key_ids)
                .push("::TEXT[]) AND created_at >= ")
                .push_bind(cutoff_utc)
                .push(
                    r#"
GROUP BY api_key_id
ORDER BY api_key_id ASC
"#,
                );

            let mut raw_rows = builder.build().fetch(&self.pool);
            while let Some(row) = raw_rows.try_next().await.map_postgres_err()? {
                let api_key_id: String = row.try_get("api_key_id").map_postgres_err()?;
                let total_tokens = row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64;
                let entry = totals.entry(api_key_id).or_default();
                *entry = entry.saturating_add(total_tokens);
            }
            return Ok(totals);
        }

        let mut rows = sqlx::query(SUMMARIZE_TOTAL_TOKENS_BY_API_KEY_IDS_SQL)
            .bind(api_key_ids)
            .fetch(&self.pool);
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            let api_key_id: String = row.try_get("api_key_id").map_postgres_err()?;
            let total_tokens = row
                .try_get::<i64, _>("total_tokens")
                .map_postgres_err()?
                .max(0) as u64;
            totals.insert(api_key_id, total_tokens);
        }
        Ok(totals)
    }

    pub async fn summarize_usage_totals_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredUsageUserTotals>, DataLayerError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut totals = std::collections::BTreeMap::<String, StoredUsageUserTotals>::new();
        if let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? {
            let mut summary_user_ids = std::collections::BTreeSet::<String>::new();
            let mut aggregate_rows = sqlx::query(
                r#"
SELECT
  user_id,
  COALESCE(all_time_requests, 0)::BIGINT AS request_count,
  COALESCE(
    all_time_input_tokens
      + all_time_output_tokens
      + all_time_cache_creation_tokens
      + all_time_cache_read_tokens,
    0
  )::BIGINT AS total_tokens
FROM stats_user_summary
WHERE user_id = ANY($1::TEXT[])
ORDER BY user_id ASC
"#,
            )
            .bind(user_ids)
            .fetch(&self.pool);

            while let Some(row) = aggregate_rows.try_next().await.map_postgres_err()? {
                let user_id = row.try_get::<String, _>("user_id").map_postgres_err()?;
                let request_count = row
                    .try_get::<i64, _>("request_count")
                    .map_postgres_err()?
                    .max(0) as u64;
                let total_tokens = row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64;
                summary_user_ids.insert(user_id.clone());
                totals.insert(
                    user_id.clone(),
                    StoredUsageUserTotals {
                        user_id,
                        request_count,
                        total_tokens,
                    },
                );
            }

            let mut daily_rows = sqlx::query(
                r#"
SELECT
  user_id,
  COALESCE(SUM(total_requests), 0)::BIGINT AS request_count,
  COALESCE(
    SUM(input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens),
    0
  )::BIGINT AS total_tokens
FROM stats_user_daily
WHERE user_id = ANY($1::TEXT[])
  AND date < $2
GROUP BY user_id
ORDER BY user_id ASC
"#,
            )
            .bind(user_ids)
            .bind(cutoff_utc)
            .fetch(&self.pool);

            while let Some(row) = daily_rows.try_next().await.map_postgres_err()? {
                let user_id = row.try_get::<String, _>("user_id").map_postgres_err()?;
                if summary_user_ids.contains(&user_id) {
                    continue;
                }
                let request_count = row
                    .try_get::<i64, _>("request_count")
                    .map_postgres_err()?
                    .max(0) as u64;
                let total_tokens = row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64;
                totals.insert(
                    user_id.clone(),
                    StoredUsageUserTotals {
                        user_id,
                        request_count,
                        total_tokens,
                    },
                );
            }

            let mut builder = QueryBuilder::<Postgres>::new(
                r#"
SELECT
  "usage".user_id,
  COUNT(*)::BIGINT AS request_count,
  COALESCE(SUM(GREATEST(COALESCE("usage".total_tokens, 0), 0)), 0)::BIGINT AS total_tokens
FROM usage_billing_facts AS "usage"
WHERE "usage".user_id = ANY(
"#,
            );
            builder
                .push_bind(user_ids)
                .push("::TEXT[])")
                .push(" AND \"usage\".created_at >= ")
                .push_bind(cutoff_utc)
                .push(
                    r#"
  AND "usage".status NOT IN ('pending', 'streaming')
  AND "usage".provider_name NOT IN ('unknown', 'pending')
GROUP BY "usage".user_id
ORDER BY "usage".user_id ASC
"#,
                );

            let mut raw_rows = builder.build().fetch(&self.pool);
            while let Some(row) = raw_rows.try_next().await.map_postgres_err()? {
                let user_id = row.try_get::<String, _>("user_id").map_postgres_err()?;
                let request_count = row
                    .try_get::<i64, _>("request_count")
                    .map_postgres_err()?
                    .max(0) as u64;
                let total_tokens = row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64;
                let entry =
                    totals
                        .entry(user_id.clone())
                        .or_insert_with(|| StoredUsageUserTotals {
                            user_id,
                            request_count: 0,
                            total_tokens: 0,
                        });
                entry.request_count = entry.request_count.saturating_add(request_count);
                entry.total_tokens = entry.total_tokens.saturating_add(total_tokens);
            }

            return Ok(totals.into_values().collect());
        }

        let mut rows = sqlx::query(SUMMARIZE_USAGE_TOTALS_BY_USER_IDS_SQL)
            .bind(user_ids)
            .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(StoredUsageUserTotals {
                user_id: row.try_get::<String, _>("user_id").map_postgres_err()?,
                request_count: row
                    .try_get::<i64, _>("request_count")
                    .map_postgres_err()?
                    .max(0) as u64,
                total_tokens: row
                    .try_get::<i64, _>("total_tokens")
                    .map_postgres_err()?
                    .max(0) as u64,
            });
        }
        Ok(items)
    }

    pub async fn list_usage_summary_totals_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredUsageUserTotals>, DataLayerError> {
        if user_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut rows = sqlx::query(
            r#"
SELECT
  user_id,
  COALESCE(all_time_requests, 0)::BIGINT AS request_count,
  COALESCE(
    all_time_input_tokens
      + all_time_output_tokens
      + all_time_cache_creation_tokens
      + all_time_cache_read_tokens,
    0
  )::BIGINT AS total_tokens
FROM stats_user_summary
WHERE user_id = ANY($1::TEXT[])
ORDER BY user_id ASC
"#,
        )
        .bind(user_ids)
        .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(StoredUsageUserTotals {
                user_id: pg_str(&row, "user_id")?,
                request_count: pg_u64(&row, "request_count")?,
                total_tokens: pg_u64(&row, "total_tokens")?,
            });
        }
        Ok(items)
    }
}
