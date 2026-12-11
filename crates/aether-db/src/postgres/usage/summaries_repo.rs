//! Audit, cache-hit, settled-cost and cache-affinity summaries.

use super::*;

impl SqlxUsageReadRepository {
    pub(super) async fn summarize_usage_audits_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
        user_ids: Option<&[String]>,
    ) -> Result<StoredUsageAuditSummary, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(StoredUsageAuditSummary::default());
        }

        let scoped_to_users = user_id.is_some() || user_ids.is_some();
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COALESCE(SUM(total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(
    CASE
      WHEN effective_input_tokens = 0 AND total_input_context = 0 AND input_tokens > 0
      THEN input_tokens
      ELSE effective_input_tokens
    END
    + output_tokens + cache_creation_tokens + cache_read_tokens
  ), 0)::BIGINT AS recorded_total_tokens,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_creation_ephemeral_5m_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_5m_tokens,
  COALESCE(SUM(cache_creation_ephemeral_1h_tokens), 0)::BIGINT
    AS cache_creation_ephemeral_1h_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd,
  COALESCE(SUM(actual_total_cost), 0)::DOUBLE PRECISION AS actual_total_cost_usd,
  COALESCE(SUM(cache_creation_cost), 0)::DOUBLE PRECISION AS cache_creation_cost_usd,
  COALESCE(SUM(cache_read_cost), 0)::DOUBLE PRECISION AS cache_read_cost_usd,
  COALESCE(SUM(response_time_sum_ms), 0)::DOUBLE PRECISION AS total_response_time_ms,
  COALESCE(SUM(error_requests), 0)::BIGINT AS error_requests
FROM "#,
        );
        builder.push(if scoped_to_users {
            "stats_user_daily"
        } else {
            "stats_daily"
        });
        builder
            .push(" WHERE date >= ")
            .push_bind(start_day_utc)
            .push(" AND date < ")
            .push_bind(end_day_utc);
        if scoped_to_users {
            push_usage_user_scope(&mut builder, "user_id", user_id, user_ids);
        }

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_audit_summary_row(&row)
    }

    pub(super) async fn summarize_usage_audits_raw(
        &self,
        query: &UsageAuditSummaryQuery,
    ) -> Result<StoredUsageAuditSummary, DataLayerError> {
        let created_from_unix_secs = query.created_from_unix_secs;
        let created_until_unix_secs = query.created_until_unix_secs;
        let user_id = query.user_id.as_deref();
        let user_ids = query.user_ids.as_deref();
        let provider_names = query.provider_names.as_deref();
        let provider_name = query.provider_name.as_deref();
        let model = query.model.as_deref();
        if created_from_unix_secs >= created_until_unix_secs {
            return Ok(StoredUsageAuditSummary::default());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COUNT(*)::BIGINT AS total_requests,
  COALESCE(SUM(GREATEST(COALESCE("usage".input_tokens, 0), 0)), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".output_tokens, 0), 0)), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".total_tokens, 0), 0)), 0)::BIGINT AS recorded_total_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_creation_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens_5m, 0), 0)), 0)::BIGINT
    AS cache_creation_ephemeral_5m_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens_1h, 0), 0)), 0)::BIGINT
    AS cache_creation_ephemeral_1h_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_read_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS total_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".actual_total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS actual_total_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".cache_creation_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_creation_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".cache_read_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_read_cost_usd,
  COALESCE(SUM(GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION), 0)
    AS total_response_time_ms,
  COALESCE(SUM(
    CASE
      WHEN COALESCE("usage".status_code, 0) >= 400 OR "usage".error_message IS NOT NULL THEN 1
      ELSE 0
    END
  ), 0)::BIGINT AS error_requests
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
        push_usage_user_scope(&mut builder, "\"usage\".user_id", user_id, user_ids);
        if let Some(names) = provider_names {
            builder
                .push(" AND \"usage\".provider_name = ANY(")
                .push_bind(names.to_vec())
                .push("::text[])");
        }
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".provider_name",
            provider_name,
        );
        push_usage_where_opt_eq(&mut builder, &mut has_where, "\"usage\".model", model);

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_audit_summary_row(&row)
    }

    pub async fn summarize_usage_audits(
        &self,
        query: &UsageAuditSummaryQuery,
    ) -> Result<StoredUsageAuditSummary, DataLayerError> {
        // Provider rollups lack cache-cost/error detail required by this response.
        // Keep these scopes on canonical facts rather than inventing missing daily totals.
        if query.provider_names.is_some() || query.provider_name.is_some() || query.model.is_some()
        {
            return self.summarize_usage_audits_raw(query).await;
        }
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self.summarize_usage_audits_raw(query).await;
        };

        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self.summarize_usage_audits_raw(query).await;
        }

        merge_split_range(
            split,
            StoredUsageAuditSummary::default(),
            absorb_usage_audit_summary,
            |raw_start, raw_end| async move {
                self.summarize_usage_audits_raw(&UsageAuditSummaryQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                    ..query.clone()
                })
                .await
            },
            |agg_start, agg_end| {
                self.summarize_usage_audits_from_daily_aggregates(
                    agg_start,
                    agg_end,
                    query.user_id.as_deref(),
                    query.user_ids.as_deref(),
                )
            },
        )
        .await
    }

    pub(super) async fn summarize_usage_cache_hit_summary_raw(
        &self,
        query: &UsageCacheHitSummaryQuery,
    ) -> Result<StoredUsageCacheHitSummary, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COUNT(*)::BIGINT AS total_requests,
  COUNT(*) FILTER (
    WHERE GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0) > 0
  )::BIGINT AS cache_hit_requests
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
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".user_id",
            query.user_id.as_deref(),
        );

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cache_hit_summary_row(&row)
    }

    pub(super) async fn summarize_usage_cache_hit_summary_from_aggregates(
        &self,
        table: &str,
        time_column: &str,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
    ) -> Result<StoredUsageCacheHitSummary, DataLayerError> {
        let sql = format!(
            "SELECT COALESCE(SUM(cache_hit_total_requests), 0)::BIGINT AS total_requests, COALESCE(SUM(cache_hit_requests), 0)::BIGINT AS cache_hit_requests FROM {table} WHERE {time_column} >= $1 AND {time_column} < $2"
        );
        let row = sqlx::query(&sql)
            .bind(start_utc)
            .bind(end_utc)
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cache_hit_summary_row(&row)
    }

    pub(super) async fn summarize_global_usage_cache_hit_summary_segment(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
    ) -> Result<StoredUsageCacheHitSummary, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(StoredUsageCacheHitSummary::default());
        }
        let raw_segment = |start, end| async move {
            self.summarize_usage_cache_hit_summary_raw(&UsageCacheHitSummaryQuery {
                created_from_unix_secs: dashboard_utc_to_unix_secs(start),
                created_until_unix_secs: dashboard_utc_to_unix_secs(end),
                user_id: None,
            })
            .await
        };
        let Some(cutoff_utc) = self.read_stats_hourly_cutoff().await? else {
            return raw_segment(start_utc, end_utc).await;
        };
        let split = split_dashboard_hourly_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return raw_segment(start_utc, end_utc).await;
        }
        merge_split_range(
            split,
            StoredUsageCacheHitSummary::default(),
            absorb_usage_cache_hit_summary,
            raw_segment,
            |agg_start, agg_end| {
                self.summarize_usage_cache_hit_summary_from_aggregates(
                    "stats_hourly",
                    "hour_utc",
                    agg_start,
                    agg_end,
                )
            },
        )
        .await
    }

    pub async fn summarize_usage_cache_hit_summary(
        &self,
        query: &UsageCacheHitSummaryQuery,
    ) -> Result<StoredUsageCacheHitSummary, DataLayerError> {
        if query.user_id.is_some() {
            return self.summarize_usage_cache_hit_summary_raw(query).await;
        }
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = dashboard_unix_secs_to_utc(query.created_until_unix_secs);
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_global_usage_cache_hit_summary_segment(start_utc, end_utc)
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return self
                .summarize_global_usage_cache_hit_summary_segment(start_utc, end_utc)
                .await;
        }
        merge_split_range(
            split,
            StoredUsageCacheHitSummary::default(),
            absorb_usage_cache_hit_summary,
            |raw_start, raw_end| {
                self.summarize_global_usage_cache_hit_summary_segment(raw_start, raw_end)
            },
            |agg_start, agg_end| {
                self.summarize_usage_cache_hit_summary_from_aggregates(
                    "stats_daily",
                    "date",
                    agg_start,
                    agg_end,
                )
            },
        )
        .await
    }

    pub(super) async fn summarize_usage_settled_cost_raw(
        &self,
        query: &UsageSettledCostSummaryQuery,
    ) -> Result<StoredUsageSettledCostSummary, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COALESCE(SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS total_cost_usd,
  COUNT(*)::BIGINT AS total_requests,
  COALESCE(SUM(GREATEST(COALESCE("usage".input_tokens, 0), 0)), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".output_tokens, 0), 0)), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_creation_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_read_tokens,
  MIN(CAST(EXTRACT(EPOCH FROM "usage".finalized_at) AS BIGINT))
    AS first_finalized_at_unix_secs,
  MAX(CAST(EXTRACT(EPOCH FROM "usage".finalized_at) AS BIGINT))
    AS last_finalized_at_unix_secs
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
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".user_id",
            query.user_id.as_deref(),
        );
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".api_key_id",
            query.api_key_id.as_deref(),
        );
        builder.push(" AND \"usage\".billing_status = 'settled' AND COALESCE(CAST(\"usage\".total_cost_usd AS DOUBLE PRECISION), 0) > 0");

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_settled_cost_row(&row)
    }

    pub(super) async fn summarize_usage_settled_cost_from_aggregates(
        &self,
        table: &str,
        time_column: &str,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<StoredUsageSettledCostSummary, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  CAST(COALESCE(SUM(settled_total_cost), 0) AS DOUBLE PRECISION) AS total_cost_usd,
  COALESCE(SUM(settled_total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(settled_input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(settled_output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(settled_cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(settled_cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  MIN(settled_first_finalized_at_unix_secs) AS first_finalized_at_unix_secs,
  MAX(settled_last_finalized_at_unix_secs) AS last_finalized_at_unix_secs
FROM "#,
        );
        builder
            .push(table)
            .push(" WHERE ")
            .push(time_column)
            .push(" >= ")
            .push_bind(start_utc)
            .push(" AND ")
            .push(time_column)
            .push(" < ")
            .push_bind(end_utc);
        if let Some(user_id) = user_id {
            builder.push(" AND user_id = ").push_bind(user_id);
        }
        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_settled_cost_row(&row)
    }

    pub(super) async fn summarize_usage_settled_cost_segment(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<StoredUsageSettledCostSummary, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(StoredUsageSettledCostSummary::default());
        }
        let raw_segment = |start, end| async move {
            self.summarize_usage_settled_cost_raw(&UsageSettledCostSummaryQuery {
                created_from_unix_secs: dashboard_utc_to_unix_secs(start),
                created_until_unix_secs: dashboard_utc_to_unix_secs(end),
                user_id: user_id.map(ToOwned::to_owned),
                api_key_id: None,
            })
            .await
        };
        let Some(cutoff_utc) = self.read_stats_hourly_cutoff().await? else {
            return raw_segment(start_utc, end_utc).await;
        };
        let split = split_dashboard_hourly_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return raw_segment(start_utc, end_utc).await;
        }
        let table = if user_id.is_some() {
            "stats_hourly_user"
        } else {
            "stats_hourly"
        };
        merge_split_range(
            split,
            StoredUsageSettledCostSummary::default(),
            absorb_usage_settled_cost_summary,
            raw_segment,
            |agg_start, agg_end| {
                self.summarize_usage_settled_cost_from_aggregates(
                    table, "hour_utc", agg_start, agg_end, user_id,
                )
            },
        )
        .await
    }

    pub async fn summarize_usage_settled_cost(
        &self,
        query: &UsageSettledCostSummaryQuery,
    ) -> Result<StoredUsageSettledCostSummary, DataLayerError> {
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = dashboard_unix_secs_to_utc(query.created_until_unix_secs);
        if query.api_key_id.is_some() {
            return self.summarize_usage_settled_cost_raw(query).await;
        }
        let user_id = query.user_id.as_deref();
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_usage_settled_cost_segment(start_utc, end_utc, user_id)
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return self
                .summarize_usage_settled_cost_segment(start_utc, end_utc, user_id)
                .await;
        }
        let table = if user_id.is_some() {
            "stats_user_daily"
        } else {
            "stats_daily"
        };
        merge_split_range(
            split,
            StoredUsageSettledCostSummary::default(),
            absorb_usage_settled_cost_summary,
            |raw_start, raw_end| {
                self.summarize_usage_settled_cost_segment(raw_start, raw_end, user_id)
            },
            |agg_start, agg_end| {
                self.summarize_usage_settled_cost_from_aggregates(
                    table, "date", agg_start, agg_end, user_id,
                )
            },
        )
        .await
    }

    pub(super) async fn summarize_usage_cache_affinity_hit_summary_raw(
        &self,
        query: &UsageCacheAffinityHitSummaryQuery,
    ) -> Result<StoredUsageCacheAffinityHitSummary, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  COUNT(*)::BIGINT AS total_requests,
  COALESCE(SUM(
    CASE
      WHEN GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0) > 0 THEN 1
      ELSE 0
    END
  ), 0)::BIGINT AS requests_with_cache_hit,
  COALESCE(SUM(GREATEST(COALESCE("usage".input_tokens, 0), 0)), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_read_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_creation_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".total_input_context, 0), 0)), 0)::BIGINT
    AS total_input_context,
  COALESCE(SUM(COALESCE(CAST("usage".cache_read_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_read_cost_usd,
  COALESCE(SUM(COALESCE(CAST("usage".cache_creation_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS cache_creation_cost_usd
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
        builder.push(" AND \"usage\".status = 'completed'");
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".user_id",
            query.user_id.as_deref(),
        );
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".api_key_id",
            query.api_key_id.as_deref(),
        );

        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cache_affinity_hit_summary_row(&row)
    }

    pub(super) async fn summarize_usage_cache_affinity_hit_summary_from_aggregates(
        &self,
        table: &str,
        time_column: &str,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
    ) -> Result<StoredUsageCacheAffinityHitSummary, DataLayerError> {
        let sql = format!(
            r#"
SELECT
  COALESCE(SUM(completed_total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(completed_cache_hit_requests), 0)::BIGINT AS requests_with_cache_hit,
  COALESCE(SUM(completed_input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(completed_cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(completed_cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(completed_total_input_context), 0)::BIGINT AS total_input_context,
  CAST(COALESCE(SUM(completed_cache_read_cost), 0) AS DOUBLE PRECISION) AS cache_read_cost_usd,
  CAST(COALESCE(SUM(completed_cache_creation_cost), 0) AS DOUBLE PRECISION)
    AS cache_creation_cost_usd
FROM {table}
WHERE {time_column} >= $1
  AND {time_column} < $2
"#
        );
        let row = sqlx::query(&sql)
            .bind(start_utc)
            .bind(end_utc)
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        decode_usage_cache_affinity_hit_summary_row(&row)
    }

    pub(super) async fn summarize_global_usage_cache_affinity_hit_summary_segment(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
    ) -> Result<StoredUsageCacheAffinityHitSummary, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(StoredUsageCacheAffinityHitSummary::default());
        }
        let raw_segment = |start, end| async move {
            self.summarize_usage_cache_affinity_hit_summary_raw(
                &UsageCacheAffinityHitSummaryQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(end),
                    user_id: None,
                    api_key_id: None,
                },
            )
            .await
        };
        let Some(cutoff_utc) = self.read_stats_hourly_cutoff().await? else {
            return raw_segment(start_utc, end_utc).await;
        };
        let split = split_dashboard_hourly_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return raw_segment(start_utc, end_utc).await;
        }
        merge_split_range(
            split,
            StoredUsageCacheAffinityHitSummary::default(),
            absorb_usage_cache_affinity_hit_summary,
            raw_segment,
            |agg_start, agg_end| {
                self.summarize_usage_cache_affinity_hit_summary_from_aggregates(
                    "stats_hourly",
                    "hour_utc",
                    agg_start,
                    agg_end,
                )
            },
        )
        .await
    }

    pub async fn summarize_usage_cache_affinity_hit_summary(
        &self,
        query: &UsageCacheAffinityHitSummaryQuery,
    ) -> Result<StoredUsageCacheAffinityHitSummary, DataLayerError> {
        if query.user_id.is_some() || query.api_key_id.is_some() {
            return self
                .summarize_usage_cache_affinity_hit_summary_raw(query)
                .await;
        }
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = dashboard_unix_secs_to_utc(query.created_until_unix_secs);
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_global_usage_cache_affinity_hit_summary_segment(start_utc, end_utc)
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return self
                .summarize_global_usage_cache_affinity_hit_summary_segment(start_utc, end_utc)
                .await;
        }
        merge_split_range(
            split,
            StoredUsageCacheAffinityHitSummary::default(),
            absorb_usage_cache_affinity_hit_summary,
            |raw_start, raw_end| {
                self.summarize_global_usage_cache_affinity_hit_summary_segment(raw_start, raw_end)
            },
            |agg_start, agg_end| {
                self.summarize_usage_cache_affinity_hit_summary_from_aggregates(
                    "stats_daily",
                    "date",
                    agg_start,
                    agg_end,
                )
            },
        )
        .await
    }

    pub async fn list_usage_cache_affinity_intervals(
        &self,
        query: &UsageCacheAffinityIntervalQuery,
    ) -> Result<Vec<StoredUsageCacheAffinityIntervalRow>, DataLayerError> {
        let group_column = match query.group_by {
            UsageCacheAffinityIntervalGroupBy::User => "\"usage\".user_id",
            UsageCacheAffinityIntervalGroupBy::ApiKey => "\"usage\".api_key_id",
        };
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
WITH filtered_usage AS (
  SELECT
    "#,
        );
        builder.push(group_column);
        builder.push(
            r#" AS group_id,
    "usage".username AS username,
    COALESCE("usage".model, '') AS model,
    "usage".created_at AS created_at,
    "usage".id AS usage_id
  FROM "usage"
"#,
        );
        let mut has_where = false;
        push_usage_where_ts_range(
            &mut builder,
            &mut has_where,
            query.created_from_unix_secs,
            query.created_until_unix_secs,
        );
        builder
            .push(" AND \"usage\".status = 'completed' AND ")
            .push(group_column)
            .push(" IS NOT NULL");
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".user_id",
            query.user_id.as_deref(),
        );
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".api_key_id",
            query.api_key_id.as_deref(),
        );
        builder.push(
            r#"
),
intervals AS (
  SELECT
    group_id,
    username,
    model,
    CAST(EXTRACT(EPOCH FROM created_at) AS BIGINT) AS created_at_unix_secs,
    usage_id,
    CAST((
      EXTRACT(EPOCH FROM (
        created_at - LAG(created_at) OVER (
          PARTITION BY group_id
          ORDER BY created_at ASC, usage_id ASC
        )
      )) / 60.0
    ) AS DOUBLE PRECISION) AS interval_minutes
  FROM filtered_usage
)
SELECT
  group_id,
  username,
  model,
  created_at_unix_secs,
  interval_minutes
FROM intervals
WHERE interval_minutes IS NOT NULL
ORDER BY created_at_unix_secs ASC, group_id ASC, usage_id ASC
"#,
        );

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(StoredUsageCacheAffinityIntervalRow {
                group_id: pg_str(&row, "group_id")?,
                username: pg_opt_str(&row, "username")?,
                model: pg_str(&row, "model")?,
                created_at_unix_secs: pg_u64(&row, "created_at_unix_secs")?,
                interval_minutes: pg_f64(&row, "interval_minutes")?,
            });
        }
        Ok(items)
    }
}
