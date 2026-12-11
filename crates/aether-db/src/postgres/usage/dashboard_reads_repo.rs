//! Dashboard and breakdown reads routed between aggregates and raw rows.

use super::*;

impl SqlxUsageReadRepository {
    pub(super) async fn resolve_dashboard_daily_split_or_fallback(
        &self,
        created_from_unix_secs: u64,
        created_until_unix_secs: u64,
    ) -> Result<Option<AggregateRangeSplit>, DataLayerError> {
        let cutoff_utc = match self.read_stats_daily_cutoff_date().await {
            Ok(Some(value)) => value,
            Ok(None) => return Ok(None),
            Err(err) if dashboard_should_fallback_to_raw_on_aggregate_error(&err) => {
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(created_from_unix_secs),
            dashboard_unix_secs_to_utc(created_until_unix_secs),
            cutoff_utc,
        );
        Ok(split.aggregate.map(|_| split))
    }

    pub async fn summarize_dashboard_usage(
        &self,
        query: &UsageDashboardSummaryQuery,
    ) -> Result<StoredUsageDashboardSummary, DataLayerError> {
        let user_id = query.user_id.as_deref();
        let Some(split) = self
            .resolve_dashboard_daily_split_or_fallback(
                query.created_from_unix_secs,
                query.created_until_unix_secs,
            )
            .await?
        else {
            return self
                .summarize_dashboard_usage_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    user_id,
                )
                .await;
        };
        match merge_split_range(
            split,
            StoredUsageDashboardSummary::default(),
            |acc, part| absorb_dashboard_summary(acc, &part),
            |raw_start, raw_end| {
                self.summarize_dashboard_usage_raw(
                    dashboard_utc_to_unix_secs(raw_start),
                    dashboard_utc_to_unix_secs(raw_end),
                    user_id,
                )
            },
            |agg_start, agg_end| {
                self.summarize_dashboard_usage_from_daily_aggregates(agg_start, agg_end, user_id)
            },
        )
        .await
        {
            Ok(summary) => Ok(summary),
            Err(err) if dashboard_should_fallback_to_raw_on_aggregate_error(&err) => {
                self.summarize_dashboard_usage_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    user_id,
                )
                .await
            }
            Err(err) => Err(err),
        }
    }

    pub async fn summarize_dashboard_stats(
        &self,
        query: &UsageDashboardSummaryQuery,
    ) -> Result<StoredUsageDashboardStatsSummary, DataLayerError> {
        if query.created_from_unix_secs >= query.created_until_unix_secs {
            return Ok(StoredUsageDashboardStatsSummary::default());
        }
        let user_id = query.user_id.as_deref();
        let Some(split) = self
            .resolve_dashboard_daily_split_or_fallback(
                query.created_from_unix_secs,
                query.created_until_unix_secs,
            )
            .await?
        else {
            return self
                .summarize_dashboard_stats_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    user_id,
                )
                .await;
        };
        match merge_split_range(
            split,
            StoredUsageDashboardStatsSummary::default(),
            absorb_dashboard_stats_summary,
            |raw_start, raw_end| {
                self.summarize_dashboard_stats_raw(
                    dashboard_utc_to_unix_secs(raw_start),
                    dashboard_utc_to_unix_secs(raw_end),
                    user_id,
                )
            },
            |agg_start, agg_end| async move {
                let usage = self
                    .summarize_dashboard_usage_from_daily_aggregates(agg_start, agg_end, user_id)
                    .await?;
                let cost_savings = self
                    .summarize_usage_cost_savings_from_daily_aggregates(
                        agg_start, agg_end, user_id, None, None,
                    )
                    .await?;
                Ok(StoredUsageDashboardStatsSummary {
                    usage,
                    cost_savings,
                })
            },
        )
        .await
        {
            Ok(summary) => Ok(summary),
            Err(err) if dashboard_should_fallback_to_raw_on_aggregate_error(&err) => {
                self.summarize_dashboard_stats_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    user_id,
                )
                .await
            }
            Err(err) => Err(err),
        }
    }

    pub(super) async fn list_dashboard_daily_breakdown_from_daily_aggregates(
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
  model,
  provider_name AS provider,
  COALESCE(SUM(total_requests), 0)::BIGINT AS requests,
  COALESCE(SUM(total_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd,
  COALESCE(SUM(response_time_sum_ms), 0) AS response_time_sum_ms,
  COALESCE(SUM(response_time_samples), 0)::BIGINT AS response_time_samples
FROM "#,
        );
        builder.push(if user_id.is_some() {
            "stats_user_daily_model_provider"
        } else {
            "stats_daily_model_provider"
        });
        builder
            .push(" WHERE date >= ")
            .push_bind(start_day_utc)
            .push(" AND date < ")
            .push_bind(end_day_utc);
        if let Some(user_id) = user_id {
            builder.push(" AND user_id = ").push_bind(user_id);
        }
        builder.push(" GROUP BY date, model, provider_name ORDER BY date ASC, total_cost_usd DESC, model ASC, provider_name ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        let mut detailed_dates = std::collections::BTreeSet::<String>::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            let item = decode_dashboard_daily_breakdown_row(&row)?;
            detailed_dates.insert(item.date.clone());
            items.push(item);
        }
        for item in self
            .list_dashboard_daily_breakdown_from_daily_totals(start_day_utc, end_day_utc, user_id)
            .await?
        {
            if !detailed_dates.contains(&item.date) {
                items.push(item);
            }
        }
        Ok(items)
    }

    pub(super) async fn list_dashboard_daily_breakdown_raw(
        &self,
        query: &UsageDashboardDailyBreakdownQuery,
    ) -> Result<Vec<StoredUsageDashboardDailyBreakdownRow>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  TO_CHAR(
    date_trunc('day', ("usage".created_at AT TIME ZONE 'UTC') + (
      "#,
        );
        builder.push_bind(query.tz_offset_minutes);
        builder.push(
            r#"::integer * INTERVAL '1 minute'
    )),
    'YYYY-MM-DD'
  ) AS date,
  "usage".model AS model,
  "usage".provider_name AS provider,
  COUNT(*)::BIGINT AS requests,
  COALESCE(SUM("usage".total_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS total_cost_usd,
  COALESCE(SUM(
    CASE
      WHEN "usage".response_time_ms IS NOT NULL
      THEN GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION
      ELSE 0
    END
  ), 0) AS response_time_sum_ms,
  COALESCE(SUM(
    CASE
      WHEN "usage".response_time_ms IS NOT NULL THEN 1
      ELSE 0
    END
  ), 0)::BIGINT AS response_time_samples
FROM usage_billing_facts AS "usage"
"#,
        );
        let mut has_where = false;
        push_usage_where_ts_range(
            &mut builder,
            &mut has_where,
            query.created_from_unix_secs,
            query.created_until_unix_secs,
        );
        builder.push(" AND \"usage\".status NOT IN ('pending', 'streaming') AND \"usage\".provider_name NOT IN ('unknown', 'pending')");
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".user_id",
            query.user_id.as_deref(),
        );
        builder.push(
            r#"
GROUP BY date, "usage".model, "usage".provider_name
ORDER BY date ASC, total_cost_usd DESC, "usage".model ASC, "usage".provider_name ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_dashboard_daily_breakdown_row(&row)?);
        }
        Ok(items)
    }

    pub async fn list_dashboard_daily_breakdown(
        &self,
        query: &UsageDashboardDailyBreakdownQuery,
    ) -> Result<Vec<StoredUsageDashboardDailyBreakdownRow>, DataLayerError> {
        if query.tz_offset_minutes != 0 {
            return self.list_dashboard_daily_breakdown_raw(query).await;
        }
        let Some(split) = self
            .resolve_dashboard_daily_split_or_fallback(
                query.created_from_unix_secs,
                query.created_until_unix_secs,
            )
            .await?
        else {
            return self.list_dashboard_daily_breakdown_raw(query).await;
        };
        match merge_split_range(
            split,
            Vec::new(),
            |acc, rows| acc.extend(rows),
            |raw_start, raw_end| async move {
                self.list_dashboard_daily_breakdown_raw(&UsageDashboardDailyBreakdownQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                    tz_offset_minutes: 0,
                    user_id: query.user_id.clone(),
                })
                .await
            },
            |agg_start, agg_end| {
                self.list_dashboard_daily_breakdown_from_daily_aggregates(
                    agg_start,
                    agg_end,
                    query.user_id.as_deref(),
                )
            },
        )
        .await
        {
            Ok(items) => Ok(finalize_dashboard_daily_breakdown_rows(items)),
            Err(err) if dashboard_should_fallback_to_raw_on_aggregate_error(&err) => {
                self.list_dashboard_daily_breakdown_raw(query).await
            }
            Err(err) => Err(err),
        }
    }

    pub async fn summarize_dashboard_provider_counts(
        &self,
        query: &UsageDashboardProviderCountsQuery,
    ) -> Result<Vec<StoredUsageDashboardProviderCount>, DataLayerError> {
        if query.user_id.is_some() {
            return self
                .summarize_dashboard_provider_counts_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    query.user_id.as_deref(),
                )
                .await;
        }
        let Some(cutoff_utc) = self.read_stats_hourly_cutoff().await? else {
            return self
                .summarize_dashboard_provider_counts_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    None,
                )
                .await;
        };
        let split = split_dashboard_hourly_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self
                .summarize_dashboard_provider_counts_raw(
                    query.created_from_unix_secs,
                    query.created_until_unix_secs,
                    None,
                )
                .await;
        }
        let grouped = merge_split_range(
            split,
            BTreeMap::<String, u64>::new(),
            absorb_dashboard_provider_counts,
            |raw_start, raw_end| {
                self.summarize_dashboard_provider_counts_raw(
                    dashboard_utc_to_unix_secs(raw_start),
                    dashboard_utc_to_unix_secs(raw_end),
                    None,
                )
            },
            |agg_start, agg_end| {
                self.summarize_dashboard_provider_counts_from_hourly_aggregates(agg_start, agg_end)
            },
        )
        .await?;
        Ok(finalize_dashboard_provider_counts(grouped))
    }

    pub(super) async fn summarize_usage_breakdown_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: &str,
        group_by: UsageBreakdownGroupBy,
    ) -> Result<Vec<StoredUsageBreakdownSummaryRow>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let (table_name, group_column) = match group_by {
            UsageBreakdownGroupBy::Model => ("stats_user_daily_model", "model"),
            UsageBreakdownGroupBy::Provider => ("stats_user_daily_provider", "provider_name"),
            UsageBreakdownGroupBy::ApiFormat => ("stats_user_daily_api_format", "api_format"),
        };
        let sql = format!(
            r#"
SELECT
  {group_column} AS group_key,
  COALESCE(SUM(total_requests), 0)::BIGINT AS request_count,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(total_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(effective_input_tokens), 0)::BIGINT AS effective_input_tokens,
  COALESCE(SUM(total_input_context), 0)::BIGINT AS total_input_context,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_creation_ephemeral_5m_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_5m_tokens,
  COALESCE(SUM(cache_creation_ephemeral_1h_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_1h_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd,
  COALESCE(SUM(actual_total_cost), 0)::DOUBLE PRECISION AS actual_total_cost_usd,
  COALESCE(SUM(success_requests), 0)::BIGINT AS success_count,
  COALESCE(SUM(successful_response_time_sum_ms), 0) AS response_time_sum_ms,
  COALESCE(SUM(successful_response_time_samples), 0)::BIGINT AS response_time_samples,
  COALESCE(SUM(response_time_sum_ms), 0) AS overall_response_time_sum_ms,
  COALESCE(SUM(response_time_samples), 0)::BIGINT AS overall_response_time_samples
FROM {table_name}
WHERE user_id = $1
  AND date >= $2
  AND date < $3
GROUP BY {group_column}
ORDER BY request_count DESC, group_key ASC
"#,
        );

        let mut rows = sqlx::query(&sql)
            .bind(user_id)
            .bind(start_day_utc)
            .bind(end_day_utc)
            .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_breakdown_summary_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_breakdown_raw(
        &self,
        query: &UsageBreakdownSummaryQuery,
    ) -> Result<Vec<StoredUsageBreakdownSummaryRow>, DataLayerError> {
        let (group_key_expr, filtered_extra_where) = match query.group_by {
            UsageBreakdownGroupBy::Model => ("\"usage\".model", ""),
            UsageBreakdownGroupBy::Provider => ("\"usage\".provider_name", ""),
            UsageBreakdownGroupBy::ApiFormat => (
                "\"usage\".api_format",
                " AND \"usage\".api_format IS NOT NULL",
            ),
        };

        let mut builder = QueryBuilder::<Postgres>::new(&format!(
            r#"
WITH filtered_usage AS (
  SELECT
    {group_key_expr} AS group_key,
    GREATEST(COALESCE("usage".input_tokens, 0), 0) AS input_tokens,
    GREATEST(COALESCE("usage".effective_input_tokens, 0), 0) AS effective_input_tokens,
    GREATEST(COALESCE("usage".output_tokens, 0), 0) AS output_tokens,
    GREATEST(COALESCE("usage".total_tokens, 0), 0) AS total_tokens,
    GREATEST(COALESCE("usage".total_input_context, 0), 0) AS total_input_context,
    GREATEST(COALESCE("usage".cache_creation_input_tokens, 0), 0) AS cache_creation_tokens,
    GREATEST(COALESCE("usage".cache_creation_input_tokens_5m, 0), 0)
      AS cache_creation_ephemeral_5m_tokens,
    GREATEST(COALESCE("usage".cache_creation_input_tokens_1h, 0), 0)
      AS cache_creation_ephemeral_1h_tokens,
    GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0) AS cache_read_tokens,
    COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0) AS total_cost_usd,
    COALESCE(CAST("usage".actual_total_cost_usd AS DOUBLE PRECISION), 0) AS actual_total_cost_usd,
    CASE
      WHEN "usage".status <> 'failed'
           AND ("usage".status_code IS NULL OR "usage".status_code < 400)
           AND "usage".error_message IS NULL
      THEN 1
      ELSE 0
    END AS success_flag,
    CASE
      WHEN "usage".response_time_ms IS NOT NULL
      THEN GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION
      ELSE 0
    END AS response_time_ms,
    CASE
      WHEN "usage".response_time_ms IS NOT NULL
      THEN 1
      ELSE 0
    END AS response_time_samples,
    CASE
      WHEN "usage".status <> 'failed'
           AND ("usage".status_code IS NULL OR "usage".status_code < 400)
           AND "usage".error_message IS NULL
           AND "usage".response_time_ms IS NOT NULL
      THEN GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION
      ELSE 0
    END AS successful_response_time_ms,
    CASE
      WHEN "usage".status <> 'failed'
           AND ("usage".status_code IS NULL OR "usage".status_code < 400)
           AND "usage".error_message IS NULL
           AND "usage".response_time_ms IS NOT NULL
      THEN 1
      ELSE 0
    END AS successful_response_time_samples
  FROM usage_billing_facts AS "usage"
"#,
        ));
        let mut has_where = false;
        push_usage_where_ts_range(
            &mut builder,
            &mut has_where,
            query.created_from_unix_secs,
            query.created_until_unix_secs,
        );
        builder.push(" AND \"usage\".status NOT IN ('pending', 'streaming') AND \"usage\".provider_name NOT IN ('unknown', 'pending')");
        for (column, value) in [
            ("\"usage\".user_id", query.user_id.as_deref()),
            ("\"usage\".provider_name", query.provider_name.as_deref()),
            ("\"usage\".model", query.model.as_deref()),
            ("\"usage\".api_format", query.api_format.as_deref()),
        ] {
            push_usage_where_opt_eq(&mut builder, &mut has_where, column, value);
        }
        push_postgres_usage_excluded_status_codes(
            &mut builder,
            &mut has_where,
            &query.exclude_status_codes,
        );
        builder.push(filtered_extra_where);
        builder.push(
            r#"
),
normalized_usage AS (
  SELECT
    group_key,
    input_tokens,
    effective_input_tokens,
    total_tokens,
    output_tokens,
    total_input_context,
    cache_creation_tokens,
    cache_creation_ephemeral_5m_tokens,
    cache_creation_ephemeral_1h_tokens,
    cache_read_tokens,
    total_cost_usd,
    actual_total_cost_usd,
    success_flag,
    response_time_ms,
    response_time_samples,
    successful_response_time_ms,
    successful_response_time_samples
  FROM filtered_usage
)
SELECT
  group_key,
  COUNT(*)::BIGINT AS request_count,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(total_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(effective_input_tokens), 0)::BIGINT AS effective_input_tokens,
  COALESCE(SUM(total_input_context), 0)::BIGINT AS total_input_context,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_creation_ephemeral_5m_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_5m_tokens,
  COALESCE(SUM(cache_creation_ephemeral_1h_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_1h_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(total_cost_usd), 0) AS total_cost_usd,
  COALESCE(SUM(actual_total_cost_usd), 0) AS actual_total_cost_usd,
  COALESCE(SUM(success_flag), 0)::BIGINT AS success_count,
  COALESCE(SUM(successful_response_time_ms), 0) AS response_time_sum_ms,
  COALESCE(SUM(successful_response_time_samples), 0)::BIGINT AS response_time_samples,
  COALESCE(SUM(response_time_ms), 0) AS overall_response_time_sum_ms,
  COALESCE(SUM(response_time_samples), 0)::BIGINT AS overall_response_time_samples
FROM normalized_usage
GROUP BY group_key
ORDER BY request_count DESC, group_key ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_breakdown_summary_row(&row)?);
        }
        Ok(items)
    }

    pub async fn summarize_usage_breakdown(
        &self,
        query: &UsageBreakdownSummaryQuery,
    ) -> Result<Vec<StoredUsageBreakdownSummaryRow>, DataLayerError> {
        if !query.exclude_status_codes.is_empty()
            || query.provider_name.is_some()
            || query.model.is_some()
            || query.api_format.is_some()
        {
            return self.summarize_usage_breakdown_raw(query).await;
        }
        let Some(user_id) = query.user_id.as_deref() else {
            return self.summarize_usage_breakdown_raw(query).await;
        };
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self.summarize_usage_breakdown_raw(query).await;
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self.summarize_usage_breakdown_raw(query).await;
        }
        let grouped = merge_split_range(
            split,
            BTreeMap::<String, StoredUsageBreakdownSummaryRow>::new(),
            absorb_usage_breakdown_rows,
            |raw_start, raw_end| async move {
                self.summarize_usage_breakdown_raw(&UsageBreakdownSummaryQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                    user_id: Some(user_id.to_string()),
                    provider_name: None,
                    model: None,
                    api_format: None,
                    exclude_status_codes: query.exclude_status_codes.clone(),
                    group_by: query.group_by,
                })
                .await
            },
            |agg_start, agg_end| {
                self.summarize_usage_breakdown_from_daily_aggregates(
                    agg_start,
                    agg_end,
                    user_id,
                    query.group_by,
                )
            },
        )
        .await?;
        Ok(finalize_usage_breakdown_rows(grouped))
    }
}
