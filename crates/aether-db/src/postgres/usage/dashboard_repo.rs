//! Dashboard summaries, breakdowns and provider counts (aggregate tables with raw fallback).

use super::*;

impl SqlxUsageReadRepository {
    pub(super) async fn read_stats_daily_cutoff_date(
        &self,
    ) -> Result<Option<DateTime<Utc>>, DataLayerError> {
        let row = sqlx::query(
            r#"
SELECT cutoff_date
FROM stats_summary
ORDER BY updated_at DESC, created_at DESC
LIMIT 1
"#,
        )
        .fetch_optional(&self.pool)
        .await
        .map_postgres_err()?;

        if let Some(row) = row {
            return row
                .try_get::<DateTime<Utc>, _>("cutoff_date")
                .map(Some)
                .map_postgres_err();
        }

        let row = sqlx::query(
            r#"
SELECT MAX(date) AS latest_date
FROM (
    SELECT MAX(date) AS date
    FROM stats_daily
    WHERE total_requests > 0
       OR is_complete IS TRUE
    UNION ALL
    SELECT MAX(date) AS date
    FROM stats_user_daily
    WHERE total_requests > 0
    UNION ALL
    SELECT MAX(date) AS date
    FROM stats_daily_api_key
    WHERE total_requests > 0
) AS imported_daily_aggregates
"#,
        )
        .fetch_one(&self.pool)
        .await
        .map_postgres_err()?;
        let latest_date = row
            .try_get::<Option<DateTime<Utc>>, _>("latest_date")
            .map_postgres_err()?;
        Ok(latest_date.map(|value| value + chrono::Duration::days(1)))
    }

    pub(super) async fn read_stats_hourly_cutoff(
        &self,
    ) -> Result<Option<DateTime<Utc>>, DataLayerError> {
        let row = sqlx::query(
            r#"
SELECT MAX(hour_utc) AS latest_hour
FROM stats_hourly
WHERE is_complete IS TRUE
"#,
        )
        .fetch_one(&self.pool)
        .await
        .map_postgres_err()?;
        let latest_hour = row
            .try_get::<Option<DateTime<Utc>>, _>("latest_hour")
            .map_postgres_err()?;
        Ok(latest_hour.map(|value| value + chrono::Duration::hours(1)))
    }

    pub(super) async fn summarize_dashboard_usage_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<StoredUsageDashboardSummary, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(StoredUsageDashboardSummary::default());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COALESCE(SUM(total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(
    CASE
      WHEN effective_input_tokens = 0 AND total_input_context = 0 AND input_tokens > 0
      THEN input_tokens
      ELSE effective_input_tokens
    END
  ), 0)::BIGINT AS effective_input_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(
    CASE
      WHEN effective_input_tokens = 0 AND total_input_context = 0 AND input_tokens > 0
      THEN input_tokens
      ELSE effective_input_tokens
    END
    + output_tokens + cache_creation_tokens + cache_read_tokens
  ), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(total_input_context), 0)::BIGINT AS total_input_context,
  COALESCE(SUM(cache_creation_cost), 0)::DOUBLE PRECISION AS cache_creation_cost_usd,
  COALESCE(SUM(cache_read_cost), 0)::DOUBLE PRECISION AS cache_read_cost_usd,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd,
  COALESCE(SUM(actual_total_cost), 0)::DOUBLE PRECISION AS actual_total_cost_usd,
  COALESCE(SUM(error_requests), 0)::BIGINT AS error_requests,
  COALESCE(SUM(response_time_sum_ms), 0)::DOUBLE PRECISION AS response_time_sum_ms,
  COALESCE(SUM(response_time_samples), 0)::BIGINT AS response_time_samples
FROM "#,
        );
        builder.push(if user_id.is_some() {
            "stats_user_daily"
        } else {
            "stats_daily"
        });
        builder
            .push(" WHERE date >= ")
            .push_bind(start_day_utc)
            .push(" AND date < ")
            .push_bind(end_day_utc);
        if let Some(user_id) = user_id {
            builder.push(" AND user_id = ").push_bind(user_id);
        }

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_dashboard_summary_row(&row)
    }

    pub(super) async fn list_dashboard_daily_breakdown_from_daily_totals(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<Vec<StoredUsageDashboardDailyBreakdownRow>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  TO_CHAR(date, 'YYYY-MM-DD') AS date,
  'aggregate'::TEXT AS model,
  'aggregate'::TEXT AS provider,
  COALESCE(SUM(total_requests), 0)::BIGINT AS requests,
  COALESCE(SUM(input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd,
  0::DOUBLE PRECISION AS response_time_sum_ms,
  0::BIGINT AS response_time_samples
FROM "#,
        );
        builder.push(if user_id.is_some() {
            "stats_user_daily"
        } else {
            "stats_daily"
        });
        builder
            .push(" WHERE date >= ")
            .push_bind(start_day_utc)
            .push(" AND date < ")
            .push_bind(end_day_utc)
            .push(" AND total_requests > 0");
        if let Some(user_id) = user_id {
            builder.push(" AND user_id = ").push_bind(user_id);
        }
        builder.push(" GROUP BY date ORDER BY date ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_dashboard_daily_breakdown_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_dashboard_stats_raw(
        &self,
        created_from_unix_secs: u64,
        created_until_unix_secs: u64,
        user_id: Option<&str>,
    ) -> Result<StoredUsageDashboardStatsSummary, DataLayerError> {
        if created_from_unix_secs >= created_until_unix_secs {
            return Ok(StoredUsageDashboardStatsSummary::default());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COUNT(*) FILTER (WHERE "usage".dashboard_eligible)::BIGINT AS total_requests,
  COALESCE(
    SUM("usage".input_tokens)
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )::BIGINT AS input_tokens,
  COALESCE(SUM("usage".effective_input_tokens)
    FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS effective_input_tokens,
  COALESCE(
    SUM("usage".output_tokens)
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )::BIGINT AS output_tokens,
  COALESCE(SUM("usage".total_tokens)
    FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS total_tokens,
  COALESCE(SUM("usage".cache_creation_input_tokens)
    FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(
    SUM("usage".cache_read_input_tokens)
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )::BIGINT AS cache_read_tokens,
  COALESCE(SUM("usage".total_input_context)
    FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS total_input_context,
  COALESCE(
    SUM(COALESCE(CAST("usage".cache_creation_cost_usd AS DOUBLE PRECISION), 0))
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )
    AS cache_creation_cost_usd,
  COALESCE(
    SUM(COALESCE(CAST("usage".cache_read_cost_usd AS DOUBLE PRECISION), 0))
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )
    AS cache_read_cost_usd,
  COALESCE(
    SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0))
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )
    AS total_cost_usd,
  COALESCE(
    SUM(COALESCE(CAST("usage".actual_total_cost_usd AS DOUBLE PRECISION), 0))
      FILTER (WHERE "usage".dashboard_eligible),
    0
  )
    AS actual_total_cost_usd,
  COALESCE(SUM(
    CASE
      WHEN COALESCE("usage".status_code, 0) >= 400
           OR lower(COALESCE("usage".status, '')) = 'failed'
      THEN 1
      ELSE 0
    END
  ) FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS error_requests,
  COALESCE(SUM(
    CASE
      WHEN "usage".response_time_ms IS NOT NULL
      THEN GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION
      ELSE 0
    END
  ) FILTER (WHERE "usage".dashboard_eligible), 0) AS response_time_sum_ms,
  COALESCE(SUM(
    CASE
      WHEN "usage".response_time_ms IS NOT NULL THEN 1
      ELSE 0
    END
  ) FILTER (WHERE "usage".dashboard_eligible), 0)::BIGINT AS response_time_samples,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS savings_cache_read_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".cache_read_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS savings_cache_read_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".cache_creation_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS savings_cache_creation_cost_usd,
  COALESCE(SUM(
    COALESCE(CAST("usage".input_price_per_1m AS DOUBLE PRECISION), 0)
      * GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)::DOUBLE PRECISION
      / 1000000.0
  ), 0) AS savings_estimated_full_cost_usd
FROM (
  SELECT
    "range_usage".*,
    "range_usage".status NOT IN ('pending', 'streaming')
      AND "range_usage".provider_name NOT IN ('unknown', 'pending')
      AS dashboard_eligible
  FROM usage_billing_facts AS "range_usage"
) AS "usage"
"#,
        );
        let mut has_where = false;
        push_usage_where_ts_range(
            &mut builder,
            &mut has_where,
            created_from_unix_secs,
            created_until_unix_secs,
        );
        push_usage_where_opt_eq(&mut builder, &mut has_where, "\"usage\".user_id", user_id);

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        Ok(StoredUsageDashboardStatsSummary {
            usage: decode_dashboard_summary_row(&row)?,
            cost_savings: StoredUsageCostSavingsSummary {
                cache_read_tokens: pg_u64(&row, "savings_cache_read_tokens")?,
                cache_read_cost_usd: pg_f64(&row, "savings_cache_read_cost_usd")?,
                cache_creation_cost_usd: pg_f64(&row, "savings_cache_creation_cost_usd")?,
                estimated_full_cost_usd: pg_f64(&row, "savings_estimated_full_cost_usd")?,
            },
        })
    }

    pub(super) async fn summarize_dashboard_usage_raw(
        &self,
        created_from_unix_secs: u64,
        created_until_unix_secs: u64,
        user_id: Option<&str>,
    ) -> Result<StoredUsageDashboardSummary, DataLayerError> {
        Ok(self
            .summarize_dashboard_stats_raw(created_from_unix_secs, created_until_unix_secs, user_id)
            .await?
            .usage)
    }

    pub(super) async fn summarize_dashboard_provider_counts_from_hourly_aggregates(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
    ) -> Result<Vec<StoredUsageDashboardProviderCount>, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(Vec::new());
        }

        let mut rows = sqlx::query(
            r#"
SELECT
  provider_name,
  COALESCE(SUM(total_requests), 0)::BIGINT AS request_count
FROM stats_hourly_provider
WHERE hour_utc >= $1
  AND hour_utc < $2
GROUP BY provider_name
ORDER BY request_count DESC, provider_name ASC
"#,
        )
        .bind(start_utc)
        .bind(end_utc)
        .fetch(&self.pool);

        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(StoredUsageDashboardProviderCount {
                provider_name: row
                    .try_get::<String, _>("provider_name")
                    .map_postgres_err()?,
                request_count: row
                    .try_get::<i64, _>("request_count")
                    .map_postgres_err()?
                    .max(0) as u64,
            });
        }
        Ok(items)
    }

    pub(super) async fn summarize_dashboard_provider_counts_raw(
        &self,
        created_from_unix_secs: u64,
        created_until_unix_secs: u64,
        user_id: Option<&str>,
    ) -> Result<Vec<StoredUsageDashboardProviderCount>, DataLayerError> {
        if created_from_unix_secs >= created_until_unix_secs {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  "usage".provider_name AS provider_name,
  COUNT(*)::BIGINT AS request_count
FROM usage_billing_facts AS "usage"
"#,
        );
        let mut has_where = false;
        push_usage_where_ts_range(
            &mut builder,
            &mut has_where,
            created_from_unix_secs,
            created_until_unix_secs,
        );
        builder.push(" AND \"usage\".status NOT IN ('pending', 'streaming') AND \"usage\".provider_name NOT IN ('unknown', 'pending')");
        push_usage_where_opt_eq(&mut builder, &mut has_where, "\"usage\".user_id", user_id);
        builder.push(
            r#"
GROUP BY "usage".provider_name
ORDER BY request_count DESC, "usage".provider_name ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(StoredUsageDashboardProviderCount {
                provider_name: pg_str(&row, "provider_name")?,
                request_count: pg_u64(&row, "request_count")?,
            });
        }
        Ok(items)
    }
}
