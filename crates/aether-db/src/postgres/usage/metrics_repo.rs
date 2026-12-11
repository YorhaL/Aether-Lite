//! Error distribution, latency percentiles, provider performance and cost savings.

use super::*;

impl SqlxUsageReadRepository {
    pub async fn count_monitoring_usage_errors(
        &self,
        query: &UsageMonitoringErrorCountQuery,
    ) -> Result<u64, DataLayerError> {
        let row = sqlx::query(
            r#"
SELECT COUNT(*)::BIGINT AS total
FROM "usage"
WHERE "usage".created_at >= TO_TIMESTAMP($1::double precision)
  AND "usage".created_at < TO_TIMESTAMP($2::double precision)
  AND (
    lower(BTRIM(COALESCE("usage".status, ''))) IN ('failed', 'error')
    OR ("usage".error_category IS NOT NULL AND BTRIM("usage".error_category) <> '')
    OR (
      BTRIM(COALESCE("usage".status, '')) = ''
      AND (
        COALESCE("usage".status_code, 0) >= 400
        OR ("usage".error_message IS NOT NULL AND BTRIM("usage".error_message) <> '')
      )
    )
  )
"#,
        )
        .bind(query.created_from_unix_secs as f64)
        .bind(query.created_until_unix_secs as f64)
        .fetch_one(&self.pool)
        .await
        .map_postgres_err()?;

        Ok(row.try_get::<i64, _>("total").map_postgres_err()?.max(0) as u64)
    }

    pub async fn list_monitoring_usage_errors(
        &self,
        query: &UsageMonitoringErrorListQuery,
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(LIST_USAGE_AUDITS_PREFIX);
        builder.push(
            r#"
WHERE "usage".created_at >= TO_TIMESTAMP(
"#,
        );
        builder
            .push_bind(query.created_from_unix_secs as f64)
            .push(
                r#"::double precision)
  AND "usage".created_at < TO_TIMESTAMP(
"#,
            )
            .push_bind(query.created_until_unix_secs as f64)
            .push(
                r#"::double precision)
  AND (
    lower(BTRIM(COALESCE("usage".status, ''))) IN ('failed', 'error')
    OR ("usage".error_category IS NOT NULL AND BTRIM("usage".error_category) <> '')
    OR (
      BTRIM(COALESCE("usage".status, '')) = ''
      AND (
        COALESCE("usage".status_code, 0) >= 400
        OR ("usage".error_message IS NOT NULL AND BTRIM("usage".error_message) <> '')
      )
    )
  )
ORDER BY "usage".created_at DESC, "usage".id ASC
"#,
            );
        if let Some(limit) = query.limit {
            builder.push(" LIMIT ").push_bind(limit as i64);
        }

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(map_usage_row(&row, false)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_error_distribution_raw(
        &self,
        query: &UsageErrorDistributionQuery,
    ) -> Result<Vec<StoredUsageErrorDistributionRow>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  TO_CHAR(
    date_trunc('day', "usage".created_at + (
      "#,
        );
        builder.push_bind(query.tz_offset_minutes);
        builder.push(
            r#"::integer * INTERVAL '1 minute'
    )),
    'YYYY-MM-DD'
  ) AS date,
  "usage".error_category AS error_category,
  COUNT(*)::BIGINT AS count
FROM "usage"
WHERE "usage".created_at >= TO_TIMESTAMP("#,
        );
        builder.push_bind(query.created_from_unix_secs as f64);
        builder.push(
            r#"::double precision)
  AND "usage".created_at < TO_TIMESTAMP("#,
        );
        builder.push_bind(query.created_until_unix_secs as f64);
        builder.push(
            r#"::double precision)
  AND "usage".error_category IS NOT NULL
  AND BTRIM("usage".error_category) <> ''
GROUP BY date, "usage".error_category
ORDER BY date ASC, count DESC, "usage".error_category ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_error_distribution_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_error_distribution_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
    ) -> Result<Vec<StoredUsageErrorDistributionRow>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let mut rows = sqlx::query(
            r#"
SELECT
  TO_CHAR(date, 'YYYY-MM-DD') AS date,
  error_category,
  COALESCE(SUM(count), 0)::BIGINT AS count
FROM stats_daily_error
WHERE date >= $1
  AND date < $2
GROUP BY date, error_category
ORDER BY date ASC, count DESC, error_category ASC
"#,
        )
        .bind(start_day_utc)
        .bind(end_day_utc)
        .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_error_distribution_row(&row)?);
        }
        Ok(items)
    }

    pub async fn summarize_usage_error_distribution(
        &self,
        query: &UsageErrorDistributionQuery,
    ) -> Result<Vec<StoredUsageErrorDistributionRow>, DataLayerError> {
        if query.tz_offset_minutes != 0 {
            return self.summarize_usage_error_distribution_raw(query).await;
        }
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self.summarize_usage_error_distribution_raw(query).await;
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self.summarize_usage_error_distribution_raw(query).await;
        }
        let grouped = merge_split_range(
            split,
            BTreeMap::<(String, String), u64>::new(),
            absorb_usage_error_distribution_rows,
            |raw_start, raw_end| async move {
                self.summarize_usage_error_distribution_raw(&UsageErrorDistributionQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                    tz_offset_minutes: 0,
                })
                .await
            },
            |agg_start, agg_end| {
                self.summarize_usage_error_distribution_from_daily_aggregates(agg_start, agg_end)
            },
        )
        .await?;
        Ok(finalize_usage_error_distribution_rows(grouped))
    }

    pub(super) async fn summarize_usage_performance_percentiles_raw(
        &self,
        query: &UsagePerformancePercentilesQuery,
    ) -> Result<Vec<StoredUsagePerformancePercentilesRow>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
WITH filtered_usage AS (
  SELECT
    TO_CHAR(
      date_trunc('day', "usage".created_at + (
        "#,
        );
        builder.push_bind(query.tz_offset_minutes);
        builder.push(
            r#"::integer * INTERVAL '1 minute'
      )),
      'YYYY-MM-DD'
    ) AS date,
    "usage".response_time_ms AS response_time_ms,
    "usage".first_byte_time_ms AS first_byte_time_ms
  FROM "usage"
  WHERE "usage".created_at >= TO_TIMESTAMP("#,
        );
        builder.push_bind(query.created_from_unix_secs as f64);
        builder.push(
            r#"::double precision)
    AND "usage".created_at < TO_TIMESTAMP("#,
        );
        builder.push_bind(query.created_until_unix_secs as f64);
        builder.push(
            r#"::double precision)
    AND "usage".status = 'completed'
)
SELECT
  date,
  CASE
    WHEN COUNT(response_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY response_time_ms))::BIGINT
    ELSE NULL
  END AS p50_response_time_ms,
  CASE
    WHEN COUNT(response_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.9) WITHIN GROUP (ORDER BY response_time_ms))::BIGINT
    ELSE NULL
  END AS p90_response_time_ms,
  CASE
    WHEN COUNT(response_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.99) WITHIN GROUP (ORDER BY response_time_ms))::BIGINT
    ELSE NULL
  END AS p99_response_time_ms,
  CASE
    WHEN COUNT(first_byte_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.5) WITHIN GROUP (ORDER BY first_byte_time_ms))::BIGINT
    ELSE NULL
  END AS p50_first_byte_time_ms,
  CASE
    WHEN COUNT(first_byte_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.9) WITHIN GROUP (ORDER BY first_byte_time_ms))::BIGINT
    ELSE NULL
  END AS p90_first_byte_time_ms,
  CASE
    WHEN COUNT(first_byte_time_ms) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.99) WITHIN GROUP (ORDER BY first_byte_time_ms))::BIGINT
    ELSE NULL
  END AS p99_first_byte_time_ms
FROM filtered_usage
GROUP BY date
ORDER BY date ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_performance_percentiles_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_performance_percentiles_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
    ) -> Result<Vec<StoredUsagePerformancePercentilesRow>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let mut rows = sqlx::query(
            r#"
SELECT
  TO_CHAR(date, 'YYYY-MM-DD') AS date,
  CASE
    WHEN p50_response_time_ms IS NOT NULL THEN GREATEST(p50_response_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p50_response_time_ms,
  CASE
    WHEN p90_response_time_ms IS NOT NULL THEN GREATEST(p90_response_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p90_response_time_ms,
  CASE
    WHEN p99_response_time_ms IS NOT NULL THEN GREATEST(p99_response_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p99_response_time_ms,
  CASE
    WHEN p50_first_byte_time_ms IS NOT NULL THEN GREATEST(p50_first_byte_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p50_first_byte_time_ms,
  CASE
    WHEN p90_first_byte_time_ms IS NOT NULL THEN GREATEST(p90_first_byte_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p90_first_byte_time_ms,
  CASE
    WHEN p99_first_byte_time_ms IS NOT NULL THEN GREATEST(p99_first_byte_time_ms, 0)::BIGINT
    ELSE NULL
  END AS p99_first_byte_time_ms
FROM stats_daily
WHERE date >= $1
  AND date < $2
ORDER BY date ASC
"#,
        )
        .bind(start_day_utc)
        .bind(end_day_utc)
        .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_performance_percentiles_row(&row)?);
        }
        Ok(items)
    }

    pub async fn summarize_usage_performance_percentiles(
        &self,
        query: &UsagePerformancePercentilesQuery,
    ) -> Result<Vec<StoredUsagePerformancePercentilesRow>, DataLayerError> {
        if query.tz_offset_minutes != 0 {
            return self
                .summarize_usage_performance_percentiles_raw(query)
                .await;
        }
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_usage_performance_percentiles_raw(query)
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self
                .summarize_usage_performance_percentiles_raw(query)
                .await;
        }
        let mut items = merge_split_range(
            split,
            Vec::new(),
            |acc, rows| acc.extend(rows),
            |raw_start, raw_end| async move {
                self.summarize_usage_performance_percentiles_raw(
                    &UsagePerformancePercentilesQuery {
                        created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                        created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                        tz_offset_minutes: 0,
                    },
                )
                .await
            },
            |agg_start, agg_end| {
                self.summarize_usage_performance_percentiles_from_daily_aggregates(
                    agg_start, agg_end,
                )
            },
        )
        .await?;
        items.sort_by(|left, right| left.date.cmp(&right.date));
        Ok(items)
    }

    pub(super) fn push_provider_performance_filtered_cte(
        builder: &mut QueryBuilder<'_, Postgres>,
        query: &UsageProviderPerformanceQuery,
        include_provider_identity: bool,
        provider_ids: Option<&[String]>,
    ) {
        if include_provider_identity {
            builder.push(
                r#"    COALESCE("usage".provider_id, '') AS provider_id,
    COALESCE(NULLIF(BTRIM("usage".provider_name), ''), COALESCE("usage".provider_id, '')) AS provider,
"#,
            );
        }
        builder
            .push(
                r#"    GREATEST(COALESCE("usage".output_tokens, 0), 0) AS output_tokens,
    GREATEST(COALESCE("usage".response_time_ms, 0), 0) AS response_time_ms,
    GREATEST(COALESCE("usage".first_byte_time_ms, 0), 0) AS first_byte_time_ms,
    "usage".response_time_ms IS NOT NULL AS has_response_time,
    "usage".first_byte_time_ms IS NOT NULL AS has_first_byte_time,
    CASE
      WHEN COALESCE("usage".upstream_is_stream, "usage".is_stream, false)
      THEN CASE
        WHEN "usage".response_time_ms IS NOT NULL
             AND "usage".first_byte_time_ms IS NOT NULL
             AND GREATEST(COALESCE("usage".response_time_ms, 0), 0) > GREATEST(COALESCE("usage".first_byte_time_ms, 0), 0)
        THEN GREATEST(COALESCE("usage".response_time_ms, 0), 0) - GREATEST(COALESCE("usage".first_byte_time_ms, 0), 0)
        ELSE 0
      END
      ELSE GREATEST(COALESCE("usage".response_time_ms, 0), 0)
    END AS output_tps_duration_ms,
    CASE
      WHEN lower(COALESCE("usage".status, '')) IN ('completed', 'success', 'ok', 'billed', 'settled')
           AND ("usage".status_code IS NULL OR "usage".status_code < 400)
      THEN 1
      ELSE 0
    END AS success_flag
  FROM usage_billing_facts AS "usage"
  WHERE "usage".created_at >= TO_TIMESTAMP("#,
            )
            .push_bind(query.created_from_unix_secs as f64)
            .push("::double precision)\n    AND \"usage\".created_at < TO_TIMESTAMP(")
            .push_bind(query.created_until_unix_secs as f64)
            .push(
                r#"::double precision)
    AND COALESCE("usage".status, '') NOT IN ('pending', 'streaming')
    AND NULLIF(BTRIM(COALESCE("usage".provider_id, '')), '') IS NOT NULL
    AND lower(BTRIM(COALESCE("usage".provider_id, ''))) NOT IN ('unknown', 'pending')
    AND lower(BTRIM(COALESCE("usage".provider_name, ''))) NOT IN ('unknown', 'pending')
"#,
            );
        push_usage_provider_performance_filters(builder, query);
        if let Some(provider_ids) = provider_ids {
            builder
                .push("\n    AND \"usage\".provider_id = ANY(")
                .push_bind(provider_ids.to_vec())
                .push(")");
        }
        builder.push("\n)\nSELECT\n");
    }

    pub(super) fn push_provider_performance_agg_metrics(
        builder: &mut QueryBuilder<'_, Postgres>,
        include_percentiles: bool,
        slow_threshold_ms: u64,
    ) {
        builder.push(
            r#"  CASE
    WHEN COALESCE(SUM(CASE
      WHEN success_flag = 1 AND response_time_ms > 0 AND output_tokens > 0
      THEN response_time_ms
      ELSE 0
    END), 0) > 0
    THEN COALESCE(SUM(CASE
      WHEN success_flag = 1 AND response_time_ms > 0 AND output_tokens > 0
      THEN output_tokens
      ELSE 0
    END), 0)::DOUBLE PRECISION * 1000.0 / COALESCE(SUM(CASE
      WHEN success_flag = 1 AND response_time_ms > 0 AND output_tokens > 0
      THEN response_time_ms
      ELSE 0
    END), 0)::DOUBLE PRECISION
    ELSE NULL
  END AS avg_output_tps,
  AVG(first_byte_time_ms::DOUBLE PRECISION)
    FILTER (WHERE success_flag = 1 AND has_first_byte_time) AS avg_first_byte_time_ms,
  AVG(response_time_ms::DOUBLE PRECISION)
    FILTER (WHERE success_flag = 1 AND has_response_time) AS avg_response_time_ms,
"#,
        );
        if include_percentiles {
            builder.push(
                r#"  CASE
    WHEN COUNT(response_time_ms) FILTER (WHERE success_flag = 1 AND has_response_time) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.9) WITHIN GROUP (ORDER BY response_time_ms)
      FILTER (WHERE success_flag = 1 AND has_response_time))::BIGINT
    ELSE NULL
  END AS p90_response_time_ms,
  CASE
    WHEN COUNT(response_time_ms) FILTER (WHERE success_flag = 1 AND has_response_time) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.99) WITHIN GROUP (ORDER BY response_time_ms)
      FILTER (WHERE success_flag = 1 AND has_response_time))::BIGINT
    ELSE NULL
  END AS p99_response_time_ms,
  CASE
    WHEN COUNT(first_byte_time_ms) FILTER (WHERE success_flag = 1 AND has_first_byte_time) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.9) WITHIN GROUP (ORDER BY first_byte_time_ms)
      FILTER (WHERE success_flag = 1 AND has_first_byte_time))::BIGINT
    ELSE NULL
  END AS p90_first_byte_time_ms,
  CASE
    WHEN COUNT(first_byte_time_ms) FILTER (WHERE success_flag = 1 AND has_first_byte_time) >= 10
    THEN FLOOR(PERCENTILE_CONT(0.99) WITHIN GROUP (ORDER BY first_byte_time_ms)
      FILTER (WHERE success_flag = 1 AND has_first_byte_time))::BIGINT
    ELSE NULL
  END AS p99_first_byte_time_ms,
  COALESCE(SUM(CASE
    WHEN success_flag = 1 AND response_time_ms > 0 AND output_tokens > 0
    THEN 1
    ELSE 0
  END), 0)::BIGINT AS tps_sample_count,
  (COUNT(response_time_ms) FILTER (WHERE success_flag = 1 AND has_response_time))::BIGINT
    AS response_time_sample_count,
  (COUNT(first_byte_time_ms) FILTER (WHERE success_flag = 1 AND has_first_byte_time))::BIGINT
    AS first_byte_sample_count,
"#,
            );
        }
        builder
            .push("  COALESCE(SUM(CASE\n    WHEN has_response_time AND response_time_ms >= ")
            .push_bind(slow_threshold_ms as i64)
            .push("\n    THEN 1\n    ELSE 0\n  END), 0)::BIGINT AS slow_request_count\nFROM filtered_usage\n");
    }

    pub(super) async fn summarize_usage_provider_performance_summary(
        &self,
        query: &UsageProviderPerformanceQuery,
    ) -> Result<StoredUsageProviderPerformanceSummary, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new("WITH filtered_usage AS (\n  SELECT\n");
        Self::push_provider_performance_filtered_cte(&mut builder, query, false, None);
        builder.push(
            "  COUNT(*)::BIGINT AS request_count,\n  COALESCE(SUM(success_flag), 0)::BIGINT AS success_count,\n",
        );
        Self::push_provider_performance_agg_metrics(&mut builder, true, query.slow_threshold_ms);
        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_provider_performance_summary(&row)
    }

    pub(super) async fn summarize_usage_provider_performance_groups(
        &self,
        query: &UsageProviderPerformanceQuery,
        include_summary: bool,
    ) -> Result<
        (
            Option<StoredUsageProviderPerformanceSummary>,
            Vec<StoredUsageProviderPerformanceProviderRow>,
        ),
        DataLayerError,
    > {
        let mut builder = QueryBuilder::<Postgres>::new("WITH filtered_usage AS (\n  SELECT\n");
        Self::push_provider_performance_filtered_cte(&mut builder, query, true, None);
        builder.push(if include_summary {
            "  GROUPING(provider_id)::INTEGER AS is_summary,\n"
        } else {
            "  0::INTEGER AS is_summary,\n"
        });
        builder.push(
            r#"  provider_id,
  COALESCE(MAX(NULLIF(provider, '')), provider_id) AS provider,
  COUNT(*)::BIGINT AS request_count,
  COALESCE(SUM(success_flag), 0)::BIGINT AS success_count,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
"#,
        );
        Self::push_provider_performance_agg_metrics(&mut builder, true, query.slow_threshold_ms);
        builder.push(if include_summary {
            "GROUP BY GROUPING SETS ((provider_id), ())\nORDER BY GROUPING(provider_id) DESC, request_count DESC, provider_id ASC\n"
        } else {
            "GROUP BY provider_id\nORDER BY request_count DESC, provider_id ASC\n"
        });

        let mut rows = builder.build().fetch(&self.pool);
        let mut summary = None;
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            if row.try_get::<i32, _>("is_summary").map_postgres_err()? == 1 {
                summary = Some(decode_usage_provider_performance_summary(&row)?);
            } else {
                items.push(decode_usage_provider_performance_provider_row(&row)?);
            }
        }
        Ok((summary, items))
    }

    pub(super) async fn summarize_usage_provider_performance_timeline(
        &self,
        query: &UsageProviderPerformanceQuery,
        provider_ids: &[String],
    ) -> Result<Vec<StoredUsageProviderPerformanceTimelineRow>, DataLayerError> {
        if provider_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut builder = QueryBuilder::<Postgres>::new("WITH filtered_usage AS ( SELECT ");
        push_usage_time_bucket_expr(
            &mut builder,
            "\"usage\".created_at",
            query.granularity,
            query.tz_offset_minutes,
            "date",
        );
        builder.push(",\n");
        Self::push_provider_performance_filtered_cte(&mut builder, query, true, Some(provider_ids));
        builder.push(
            r#"  date,
  provider_id,
  COALESCE(MAX(NULLIF(provider, '')), provider_id) AS provider,
  COUNT(*)::BIGINT AS request_count,
  COALESCE(SUM(success_flag), 0)::BIGINT AS success_count,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
"#,
        );
        Self::push_provider_performance_agg_metrics(&mut builder, false, query.slow_threshold_ms);
        builder.push("GROUP BY date, provider_id\nORDER BY date ASC, provider_id ASC\n");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_provider_performance_timeline_row(&row)?);
        }
        Ok(items)
    }

    pub async fn summarize_usage_provider_performance(
        &self,
        query: &UsageProviderPerformanceQuery,
    ) -> Result<StoredUsageProviderPerformance, DataLayerError> {
        if query.created_from_unix_secs >= query.created_until_unix_secs {
            return Ok(StoredUsageProviderPerformance::default());
        }

        // Without a timeline, the summary and provider ranking use identical filters and
        // aggregate expressions. GROUPING SETS produces both result levels from one range scan
        // and one billing-snapshot join instead of issuing two full raw-fact queries.
        if !query.include_timeline {
            let (summary, mut providers) = self
                .summarize_usage_provider_performance_groups(query, true)
                .await?;
            providers.truncate(query.limit.max(1));
            return Ok(StoredUsageProviderPerformance {
                summary: summary.unwrap_or_default(),
                providers,
                timeline: Vec::new(),
            });
        }

        // The summary does not depend on the ranked provider IDs. Run it in parallel with
        // the providers -> timeline chain so the pool can execute both independent scans on
        // separate connections while preserving the timeline's dependency on the ranking.
        let summary_future = self.summarize_usage_provider_performance_summary(query);
        let providers_and_timeline_future = async {
            let (_, mut providers) = self
                .summarize_usage_provider_performance_groups(query, false)
                .await?;
            providers.truncate(query.limit.max(1));
            let provider_ids = providers
                .iter()
                .map(|row| row.provider_id.clone())
                .collect::<Vec<_>>();
            let timeline = if query.include_timeline {
                self.summarize_usage_provider_performance_timeline(query, &provider_ids)
                    .await?
            } else {
                Vec::new()
            };
            Ok::<_, DataLayerError>((providers, timeline))
        };
        let (summary, (providers, timeline)) =
            try_join(summary_future, providers_and_timeline_future).await?;

        Ok(StoredUsageProviderPerformance {
            summary,
            providers,
            timeline,
        })
    }

    pub(super) async fn summarize_usage_cost_savings_raw_from_range(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        user_id: Option<&str>,
        provider_name: Option<&str>,
        model: Option<&str>,
    ) -> Result<StoredUsageCostSavingsSummary, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(StoredUsageCostSavingsSummary::default());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_read_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".cache_read_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_read_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".cache_creation_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_creation_cost_usd,
  COALESCE(SUM(
    COALESCE(
      CAST("usage".input_price_per_1m AS DOUBLE PRECISION),
      0
    ) * GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)::DOUBLE PRECISION / 1000000.0
  ), 0) AS estimated_full_cost_usd
FROM usage_billing_facts AS "usage"
"#,
        );
        builder
            .push(" WHERE \"usage\".created_at >= ")
            .push_bind(start_utc);
        builder
            .push(" AND \"usage\".created_at < ")
            .push_bind(end_utc);
        if let Some(user_id) = user_id {
            builder.push(" AND ");
            builder
                .push("\"usage\".user_id = ")
                .push_bind(user_id.to_string());
        }
        if let Some(provider_name) = provider_name {
            builder.push(" AND ");
            builder
                .push("\"usage\".provider_name = ")
                .push_bind(provider_name.to_string());
        }
        if let Some(model) = model {
            builder.push(" AND ");
            builder
                .push("\"usage\".model = ")
                .push_bind(model.to_string());
        }

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cost_savings_row(&row)
    }

    pub(super) async fn summarize_usage_cost_savings_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
        provider_name: Option<&str>,
        model: Option<&str>,
    ) -> Result<StoredUsageCostSavingsSummary, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(StoredUsageCostSavingsSummary::default());
        }

        let table = match (user_id.is_some(), provider_name.is_some(), model.is_some()) {
            (false, false, false) => "stats_daily_cost_savings",
            (false, true, false) => "stats_daily_cost_savings_provider",
            (false, false, true) => "stats_daily_cost_savings_model",
            (false, true, true) => "stats_daily_cost_savings_model_provider",
            (true, false, false) => "stats_user_daily_cost_savings",
            (true, true, false) => "stats_user_daily_cost_savings_provider",
            (true, false, true) => "stats_user_daily_cost_savings_model",
            (true, true, true) => "stats_user_daily_cost_savings_model_provider",
        };
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(cache_read_cost), 0)::DOUBLE PRECISION AS cache_read_cost_usd,
  COALESCE(SUM(cache_creation_cost), 0)::DOUBLE PRECISION AS cache_creation_cost_usd,
  COALESCE(SUM(estimated_full_cost), 0)::DOUBLE PRECISION AS estimated_full_cost_usd
FROM "#,
        );
        builder
            .push(table)
            .push(" WHERE date >= ")
            .push_bind(start_day_utc)
            .push(" AND date < ")
            .push_bind(end_day_utc);
        for (column, value) in [
            ("user_id", user_id),
            ("provider_name", provider_name),
            ("model", model),
        ] {
            if let Some(value) = value {
                builder
                    .push(" AND ")
                    .push(column)
                    .push(" = ")
                    .push_bind(value);
            }
        }
        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cost_savings_row(&row)
    }

    pub async fn summarize_usage_cost_savings(
        &self,
        query: &UsageCostSavingsSummaryQuery,
    ) -> Result<StoredUsageCostSavingsSummary, DataLayerError> {
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = dashboard_unix_secs_to_utc(query.created_until_unix_secs);
        let user_id = query.user_id.as_deref();
        let provider_name = query.provider_name.as_deref();
        let model = query.model.as_deref();
        if start_utc >= end_utc {
            return Ok(StoredUsageCostSavingsSummary::default());
        }
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_usage_cost_savings_raw_from_range(
                    start_utc,
                    end_utc,
                    user_id,
                    provider_name,
                    model,
                )
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return self
                .summarize_usage_cost_savings_raw_from_range(
                    start_utc,
                    end_utc,
                    user_id,
                    provider_name,
                    model,
                )
                .await;
        }
        merge_split_range(
            split,
            StoredUsageCostSavingsSummary::default(),
            absorb_usage_cost_savings_summary,
            |raw_start, raw_end| {
                self.summarize_usage_cost_savings_raw_from_range(
                    raw_start,
                    raw_end,
                    user_id,
                    provider_name,
                    model,
                )
            },
            |agg_start, agg_end| {
                self.summarize_usage_cost_savings_from_daily_aggregates(
                    agg_start,
                    agg_end,
                    user_id,
                    provider_name,
                    model,
                )
            },
        )
        .await
    }
}
