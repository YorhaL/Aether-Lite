//! Time series, leaderboards, aggregations and heatmaps.

use super::*;

impl SqlxUsageReadRepository {
    pub(super) async fn summarize_usage_time_series_raw(
        &self,
        query: &UsageTimeSeriesQuery,
        excluded_only: bool,
    ) -> Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new("SELECT ");
        push_usage_time_bucket_expr(
            &mut builder,
            "\"usage\".created_at",
            query.granularity,
            query.tz_offset_minutes,
            "bucket_key",
        );
        builder.push(
            r#",
  COUNT(*)::BIGINT AS total_requests,
  COALESCE(SUM(GREATEST(COALESCE("usage".input_tokens, 0), 0)), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".output_tokens, 0), 0)), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_creation_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_creation_tokens,
  COALESCE(SUM(GREATEST(COALESCE("usage".cache_read_input_tokens, 0), 0)), 0)::BIGINT
    AS cache_read_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS total_cost_usd,
  COALESCE(SUM(GREATEST(COALESCE("usage".response_time_ms, 0), 0)::DOUBLE PRECISION), 0)
    AS total_response_time_ms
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
        push_usage_user_scope(
            &mut builder,
            "\"usage\".user_id",
            query.user_id.as_deref(),
            query.user_ids.as_deref(),
        );
        if let Some(names) = query.provider_names.as_ref() {
            builder
                .push(" AND \"usage\".provider_name = ANY(")
                .push_bind(names.clone())
                .push("::text[])");
        }
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".provider_name",
            query.provider_name.as_deref(),
        );
        push_usage_where_opt_eq(
            &mut builder,
            &mut has_where,
            "\"usage\".model",
            query.model.as_deref(),
        );
        if excluded_only {
            builder.push(
                r#" AND (
  "usage".status IS NULL
  OR "usage".status IN ('pending', 'streaming')
  OR "usage".provider_name IS NULL
  OR "usage".provider_name IN ('unknown', 'pending')
)"#,
            );
        }
        builder.push(" GROUP BY bucket_key ORDER BY bucket_key ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_time_series_bucket_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_time_series_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
        user_ids: Option<&[String]>,
        provider_names: Option<&[String]>,
    ) -> Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let scoped_to_users = user_id.is_some() || user_ids.is_some();
        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  TO_CHAR(date, 'YYYY-MM-DD') AS bucket_key,
  COALESCE(SUM(total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(CAST(total_cost AS DOUBLE PRECISION)), 0) AS total_cost_usd,
  COALESCE(SUM(CAST(response_time_sum_ms AS DOUBLE PRECISION)), 0)
    AS total_response_time_ms
FROM "#,
        );
        builder.push(if provider_names.is_some() {
            "stats_user_daily_provider"
        } else if scoped_to_users {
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
        if let Some(names) = provider_names {
            builder
                .push(" AND provider_name = ANY(")
                .push_bind(names.to_vec())
                .push("::text[])");
        }
        builder.push(" GROUP BY date ORDER BY date ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_time_series_bucket_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_time_series_from_hourly_aggregates(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        granularity: UsageTimeSeriesGranularity,
        tz_offset_minutes: i32,
    ) -> Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new("SELECT ");
        push_usage_time_bucket_expr(
            &mut builder,
            "hour_utc",
            granularity,
            tz_offset_minutes,
            "bucket_key",
        );
        builder.push(
            r#",
  COALESCE(SUM(total_requests), 0)::BIGINT AS total_requests,
  COALESCE(SUM(input_tokens), 0)::BIGINT AS input_tokens,
  COALESCE(SUM(output_tokens), 0)::BIGINT AS output_tokens,
  COALESCE(SUM(cache_creation_tokens), 0)::BIGINT AS cache_creation_tokens,
  COALESCE(SUM(cache_read_tokens), 0)::BIGINT AS cache_read_tokens,
  COALESCE(SUM(CAST(total_cost AS DOUBLE PRECISION)), 0) AS total_cost_usd,
  COALESCE(SUM(CAST(response_time_sum_ms AS DOUBLE PRECISION)), 0) AS total_response_time_ms
FROM stats_hourly
WHERE is_complete IS TRUE
  AND hour_utc >= "#,
        );
        builder.push_bind(start_utc).push(
            r#"
  AND hour_utc < "#,
        );
        builder
            .push_bind(end_utc)
            .push("\nGROUP BY bucket_key ORDER BY bucket_key ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_time_series_bucket_row(&row)?);
        }
        Ok(items)
    }

    pub async fn summarize_usage_time_series(
        &self,
        query: &UsageTimeSeriesQuery,
    ) -> Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError> {
        if query.provider_name.is_some() || query.model.is_some() {
            return self.summarize_usage_time_series_raw(query, false).await;
        }
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = dashboard_unix_secs_to_utc(query.created_until_unix_secs);
        let sub_query =
            |s: DateTime<Utc>, e: DateTime<Utc>, clear_users: bool| UsageTimeSeriesQuery {
                created_from_unix_secs: dashboard_utc_to_unix_secs(s),
                created_until_unix_secs: dashboard_utc_to_unix_secs(e),
                user_id: (!clear_users).then(|| query.user_id.clone()).flatten(),
                user_ids: (!clear_users).then(|| query.user_ids.clone()).flatten(),
                provider_name: None,
                model: None,
                ..query.clone()
            };

        if query.granularity == UsageTimeSeriesGranularity::Day && query.tz_offset_minutes == 0 {
            if let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? {
                let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
                if split.aggregate.is_some() {
                    let grouped = merge_split_range(
                        split,
                        BTreeMap::<String, StoredUsageTimeSeriesBucket>::new(),
                        absorb_usage_time_series_buckets,
                        |s, e| async move {
                            self.summarize_usage_time_series_raw(&sub_query(s, e, false), false)
                                .await
                        },
                        |s, e| async move {
                            let mut rows = self
                                .summarize_usage_time_series_from_daily_aggregates(
                                    s,
                                    e,
                                    query.user_id.as_deref(),
                                    query.user_ids.as_deref(),
                                    query.provider_names.as_deref(),
                                )
                                .await?;
                            rows.extend(
                                self.summarize_usage_time_series_raw(&sub_query(s, e, false), true)
                                    .await?,
                            );
                            Ok(rows)
                        },
                    )
                    .await?;
                    return Ok(finalize_usage_time_series_buckets(grouped));
                }
            }
        }

        if query.provider_names.is_none()
            && query.user_id.is_none()
            && query.user_ids.is_none()
            && query.tz_offset_minutes % 60 == 0
        {
            if let Some(cutoff_utc) = self.read_stats_hourly_cutoff().await? {
                let split = split_dashboard_hourly_aggregate_range(start_utc, end_utc, cutoff_utc);
                if split.aggregate.is_some() {
                    let grouped = merge_split_range(
                        split,
                        BTreeMap::<String, StoredUsageTimeSeriesBucket>::new(),
                        absorb_usage_time_series_buckets,
                        |s, e| async move {
                            self.summarize_usage_time_series_raw(&sub_query(s, e, true), false)
                                .await
                        },
                        |s, e| async move {
                            let mut rows = self
                                .summarize_usage_time_series_from_hourly_aggregates(
                                    s,
                                    e,
                                    query.granularity,
                                    query.tz_offset_minutes,
                                )
                                .await?;
                            rows.extend(
                                self.summarize_usage_time_series_raw(&sub_query(s, e, true), true)
                                    .await?,
                            );
                            Ok(rows)
                        },
                    )
                    .await?;
                    return Ok(finalize_usage_time_series_buckets(grouped));
                }
            }
        }

        self.summarize_usage_time_series_raw(query, false).await
    }

    pub(super) async fn summarize_usage_leaderboard_raw(
        &self,
        query: &UsageLeaderboardQuery,
    ) -> Result<Vec<StoredUsageLeaderboardSummary>, DataLayerError> {
        let fragments = usage_leaderboard_sql_fragments(query.group_by);
        let sql = format!(
            r#"
SELECT
  {group_key_expr} AS group_key,
  MAX({legacy_name_expr}) AS legacy_name,
  COUNT(*)::BIGINT AS request_count,
  COALESCE(SUM(GREATEST(COALESCE("usage".total_tokens, 0), 0)), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(COALESCE(CAST("usage".total_cost_usd AS DOUBLE PRECISION), 0)), 0)
    AS total_cost_usd
FROM usage_billing_facts AS "usage"
WHERE "usage".created_at >= TO_TIMESTAMP($1::double precision)
  AND "usage".created_at < TO_TIMESTAMP($2::double precision)
  AND "usage".status NOT IN ('pending', 'streaming')
  AND "usage".provider_name NOT IN ('unknown', 'pending')
  {filtered_extra_where}
  AND ($3::varchar IS NULL OR "usage".user_id = $3)
  AND ($4::varchar IS NULL OR "usage".provider_name = $4)
  AND ($5::varchar IS NULL OR "usage".model = $5)
  AND ($6::text[] IS NULL OR "usage".user_id::text = ANY($6))
  AND ($7::text[] IS NULL OR "usage".provider_name = ANY($7))
GROUP BY group_key
ORDER BY group_key ASC
"#,
            group_key_expr = fragments.group_key_expr,
            legacy_name_expr = fragments.legacy_name_expr,
            filtered_extra_where = fragments.filtered_extra_where,
        );
        let mut rows = sqlx::query(&sql)
            .bind(query.created_from_unix_secs as f64)
            .bind(query.created_until_unix_secs as f64)
            .bind(query.user_id.as_deref())
            .bind(query.provider_name.as_deref())
            .bind(query.model.as_deref())
            .bind(query.user_ids.clone())
            .bind(query.provider_names.clone())
            .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_leaderboard_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_leaderboard_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        query: &UsageLeaderboardQuery,
    ) -> Result<Option<Vec<StoredUsageLeaderboardSummary>>, DataLayerError> {
        if let Some(names) = query.provider_names.as_ref() {
            let group_key = match query.group_by {
                UsageLeaderboardGroupBy::User => "user_id",
                UsageLeaderboardGroupBy::Model => "model",
                UsageLeaderboardGroupBy::ApiKey => return Ok(None),
            };
            let mut builder = QueryBuilder::<Postgres>::new(format!(
                r#"
SELECT
  {group_key} AS group_key,
  MAX(NULLIF(BTRIM(username), '')) AS legacy_name,
  COALESCE(SUM(total_requests), 0)::BIGINT AS request_count,
  COALESCE(SUM(total_tokens), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(total_cost), 0)::DOUBLE PRECISION AS total_cost_usd
FROM stats_user_daily_model_provider
WHERE date >=
"#
            ));
            builder
                .push_bind(start_day_utc)
                .push(" AND date < ")
                .push_bind(end_day_utc);
            builder
                .push(" AND provider_name = ANY(")
                .push_bind(names.clone())
                .push("::text[])");
            push_usage_user_scope(
                &mut builder,
                "user_id",
                query.user_id.as_deref(),
                query.user_ids.as_deref(),
            );
            if let Some(provider) = query.provider_name.as_ref() {
                builder
                    .push(" AND provider_name = ")
                    .push_bind(provider.clone());
            }
            if let Some(model) = query.model.as_ref() {
                builder.push(" AND model = ").push_bind(model.clone());
            }
            builder.push(format!(" GROUP BY {group_key} ORDER BY {group_key}"));
            return fetch_usage_leaderboard_query(builder.build(), &self.pool)
                .await
                .map(Some);
        }
        let items = match query.group_by {
            UsageLeaderboardGroupBy::Model => {
                let (table, total_tokens_expr) = match (
                    query.user_id.is_some(),
                    query.provider_name.is_some(),
                ) {
                    (true, true) => ("stats_user_daily_model_provider", "SUM(total_tokens)"),
                    (true, false) => ("stats_user_daily_model", "SUM(total_tokens)"),
                    (false, true) => ("stats_daily_model_provider", "SUM(total_tokens)"),
                    (false, false) => (
                        "stats_daily_model",
                        "SUM(input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens)",
                    ),
                };
                let mut builder = QueryBuilder::<Postgres>::new(format!(
                    "SELECT model AS group_key, NULL::varchar AS legacy_name, COALESCE(SUM(total_requests), 0)::BIGINT AS request_count, COALESCE({total_tokens_expr}, 0)::BIGINT AS total_tokens, CAST(COALESCE(SUM(total_cost), 0) AS DOUBLE PRECISION) AS total_cost_usd FROM {table} WHERE date >= "
                ));
                builder
                    .push_bind(start_day_utc)
                    .push(" AND date < ")
                    .push_bind(end_day_utc);
                if let Some(user_id) = query.user_id.as_deref() {
                    builder
                        .push(" AND user_id = ")
                        .push_bind(user_id.to_string());
                }
                if let Some(provider_name) = query.provider_name.as_deref() {
                    builder
                        .push(" AND provider_name = ")
                        .push_bind(provider_name.to_string());
                }
                if let Some(model) = query.model.as_deref() {
                    builder.push(" AND model = ").push_bind(model.to_string());
                }
                builder.push(" GROUP BY model ORDER BY model ASC");
                fetch_usage_leaderboard_query(builder.build(), &self.pool).await?
            }
            UsageLeaderboardGroupBy::User => {
                if query.provider_name.is_some() && query.model.is_some() {
                    return Ok(None);
                }
                let (table, total_tokens_expr, require_non_null_user) = if query
                    .provider_name
                    .is_some()
                {
                    ("stats_user_daily_provider", "SUM(total_tokens)", false)
                } else if query.model.is_some() {
                    ("stats_user_daily_model", "SUM(total_tokens)", false)
                } else {
                    (
                            "stats_user_daily",
                            "SUM(effective_input_tokens + output_tokens + cache_creation_tokens + cache_read_tokens)",
                            true,
                        )
                };
                let mut builder = QueryBuilder::<Postgres>::new(format!(
                    "SELECT user_id AS group_key, MAX(NULLIF(BTRIM(username), '')) AS legacy_name, COALESCE(SUM(total_requests), 0)::BIGINT AS request_count, COALESCE({total_tokens_expr}, 0)::BIGINT AS total_tokens, CAST(COALESCE(SUM(total_cost), 0) AS DOUBLE PRECISION) AS total_cost_usd FROM {table} WHERE date >= "
                ));
                builder
                    .push_bind(start_day_utc)
                    .push(" AND date < ")
                    .push_bind(end_day_utc);
                if let Some(provider_name) = query.provider_name.as_deref() {
                    builder
                        .push(" AND provider_name = ")
                        .push_bind(provider_name.to_string());
                }
                if let Some(model) = query.model.as_deref() {
                    builder.push(" AND model = ").push_bind(model.to_string());
                }
                if require_non_null_user {
                    builder.push(" AND user_id IS NOT NULL");
                }
                push_usage_user_scope(
                    &mut builder,
                    "user_id",
                    query.user_id.as_deref(),
                    query.user_ids.as_deref(),
                );
                builder.push(" GROUP BY user_id ORDER BY user_id ASC");
                fetch_usage_leaderboard_query(builder.build(), &self.pool).await?
            }
            UsageLeaderboardGroupBy::ApiKey => {
                if query.provider_name.is_some() || query.model.is_some() {
                    return Ok(None);
                }
                let mut builder = QueryBuilder::<Postgres>::new(
                    r#"
SELECT
  stats_daily_api_key.api_key_id AS group_key,
  COALESCE(
    MAX(NULLIF(BTRIM(stats_daily_api_key.api_key_name), '')),
    MAX(NULLIF(BTRIM(api_keys.name), ''))
  ) AS legacy_name,
  COALESCE(SUM(stats_daily_api_key.total_requests), 0)::BIGINT AS request_count,
  COALESCE(
    SUM(
      stats_daily_api_key.input_tokens
      + stats_daily_api_key.output_tokens
      + stats_daily_api_key.cache_creation_tokens
      + stats_daily_api_key.cache_read_tokens
    ),
    0
  )::BIGINT AS total_tokens,
  CAST(COALESCE(SUM(stats_daily_api_key.total_cost), 0) AS DOUBLE PRECISION) AS total_cost_usd
FROM stats_daily_api_key
LEFT JOIN api_keys ON api_keys.id = stats_daily_api_key.api_key_id
WHERE stats_daily_api_key.date >=
"#,
                );
                builder
                    .push_bind(start_day_utc)
                    .push(" AND stats_daily_api_key.date < ")
                    .push_bind(end_day_utc)
                    .push(" AND stats_daily_api_key.api_key_id IS NOT NULL");
                if let Some(user_id) = query.user_id.as_deref() {
                    builder
                        .push(" AND (api_keys.user_id = ")
                        .push_bind(user_id.to_string())
                        .push(
                            r#" OR (
  api_keys.id IS NULL
  AND stats_daily_api_key.api_key_id IN (
    SELECT identity_usage.api_key_id
    FROM usage AS identity_usage
    WHERE identity_usage.user_id = "#,
                        )
                        .push_bind(user_id.to_string())
                        .push(
                            r#"
      AND identity_usage.api_key_id IS NOT NULL
    GROUP BY identity_usage.api_key_id"#,
                        )
                        .push(")))");
                }
                builder.push(
                    " GROUP BY stats_daily_api_key.api_key_id ORDER BY stats_daily_api_key.api_key_id ASC",
                );
                fetch_usage_leaderboard_query(builder.build(), &self.pool).await?
            }
        };
        Ok(Some(items))
    }

    pub async fn summarize_usage_leaderboard(
        &self,
        query: &UsageLeaderboardQuery,
    ) -> Result<Vec<StoredUsageLeaderboardSummary>, DataLayerError> {
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self.summarize_usage_leaderboard_raw(query).await;
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        let raw_range = |start, end| async move {
            self.summarize_usage_leaderboard_raw(&UsageLeaderboardQuery {
                created_from_unix_secs: dashboard_utc_to_unix_secs(start),
                created_until_unix_secs: dashboard_utc_to_unix_secs(end),
                ..query.clone()
            })
            .await
        };
        let grouped = merge_split_range(
            split,
            BTreeMap::new(),
            absorb_usage_leaderboard_rows,
            raw_range,
            |agg_start, agg_end| async move {
                match self
                    .summarize_usage_leaderboard_from_daily_aggregates(agg_start, agg_end, query)
                    .await?
                {
                    Some(rows) => Ok(rows),
                    None => raw_range(agg_start, agg_end).await,
                }
            },
        )
        .await?;
        Ok(finalize_usage_leaderboard_rows(grouped))
    }

    pub(super) async fn aggregate_usage_audits_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        group_by: UsageAuditAggregationGroupBy,
    ) -> Result<Vec<StoredUsageAuditAggregation>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let (
            table_name,
            group_column,
            display_name_expr,
            avg_response_time_expr,
            success_count_expr,
            join_clause,
        ) = match group_by {
            UsageAuditAggregationGroupBy::Model => (
                "stats_user_daily_model",
                "model",
                "NULL::varchar",
                "NULL::DOUBLE PRECISION",
                "NULL::BIGINT",
                "",
            ),
            UsageAuditAggregationGroupBy::Provider => (
                "stats_user_daily_provider",
                "provider_name",
                "MAX(provider_name)",
                "CASE WHEN COALESCE(SUM(response_time_samples), 0) > 0 THEN COALESCE(SUM(response_time_sum_ms), 0) / COALESCE(SUM(response_time_samples), 0) ELSE NULL END",
                "COALESCE(SUM(success_requests), 0)::BIGINT",
                "",
            ),
            UsageAuditAggregationGroupBy::ApiFormat => (
                "stats_user_daily_api_format",
                "api_format",
                "NULL::varchar",
                "CASE WHEN COALESCE(SUM(response_time_samples), 0) > 0 THEN COALESCE(SUM(response_time_sum_ms), 0) / COALESCE(SUM(response_time_samples), 0) ELSE NULL END",
                "NULL::BIGINT",
                "",
            ),
            UsageAuditAggregationGroupBy::User => {
                return Ok(Vec::new());
            }
        };

        let provider_extra_where = if matches!(group_by, UsageAuditAggregationGroupBy::Provider) {
            " AND BTRIM(COALESCE(provider_name, '')) <> '' AND lower(BTRIM(COALESCE(provider_name, ''))) NOT IN ('unknown', 'unknow', 'pending')"
        } else {
            ""
        };

        let sql = format!(
            r#"
SELECT
  {group_column} AS group_key,
  {display_name_expr} AS display_name,
  NULL::varchar AS secondary_name,
  COALESCE(SUM(total_requests), 0)::BIGINT AS request_count,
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
  {avg_response_time_expr} AS avg_response_time_ms,
  {success_count_expr} AS success_count
FROM {table_name}
{join_clause}
WHERE date >= $1
  AND date < $2
  {provider_extra_where}
GROUP BY {group_column}
ORDER BY request_count DESC, group_key ASC
"#,
            group_column = group_column,
            display_name_expr = display_name_expr,
            avg_response_time_expr = avg_response_time_expr,
            success_count_expr = success_count_expr,
            table_name = table_name,
            join_clause = join_clause,
            provider_extra_where = provider_extra_where,
        );

        let mut rows = sqlx::query(&sql)
            .bind(start_day_utc)
            .bind(end_day_utc)
            .fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_audit_aggregation_row(&row)?);
        }
        Ok(items)
    }

    pub(super) async fn aggregate_usage_audits_raw(
        &self,
        query: &UsageAuditAggregationQuery,
    ) -> Result<Vec<StoredUsageAuditAggregation>, DataLayerError> {
        let fragments = usage_audit_aggregation_sql_fragments(query.group_by);
        let provider_extra_where =
            if matches!(query.group_by, UsageAuditAggregationGroupBy::Provider)
                || query.exclude_reserved_provider_labels
            {
                USAGE_PROVIDER_IDENTITY_FILTER_SQL
            } else {
                ""
            };
        let sql = format!(
            r#"
WITH filtered_usage AS (
  SELECT
    "usage".model AS model,
    "usage".user_id AS user_id,
    {provider_group_key_expr} AS provider_group_key,
    {provider_display_name_expr} AS provider_display_name,
    {provider_identity_source_expr} AS provider_identity_source,
    COALESCE("usage".api_format, 'unknown') AS api_format_group_key,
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
    GREATEST(COALESCE("usage".response_time_ms, 0), 0) AS response_time_ms,
    CASE
      WHEN "usage".status IN ('completed', 'success', 'ok', 'billed', 'settled')
           AND ("usage".status_code IS NULL OR "usage".status_code < 400)
      THEN 1
      ELSE 0
    END AS success_flag
  FROM usage_billing_facts AS "usage"
{provider_identity_join}
  WHERE "usage".created_at >= TO_TIMESTAMP($1::double precision)
    AND "usage".created_at < TO_TIMESTAMP($2::double precision)
    AND "usage".status NOT IN ('pending', 'streaming')
    {provider_extra_where}
    {filtered_extra_where}
),
normalized_usage AS (
  SELECT
    {group_key_expr} AS group_key,
    {display_name_expr} AS display_name,
    {secondary_name_expr} AS secondary_name,
    total_tokens,
    output_tokens,
    effective_input_tokens,
    total_input_context,
    cache_creation_tokens,
    cache_creation_ephemeral_5m_tokens,
    cache_creation_ephemeral_1h_tokens,
    cache_read_tokens,
    total_cost_usd,
    actual_total_cost_usd,
    response_time_ms,
    success_flag
  FROM filtered_usage
),
aggregated_usage AS (
  SELECT
    group_key,
    {aggregate_display_name_expr} AS display_name,
    {aggregate_secondary_name_expr} AS secondary_name,
    COUNT(*)::BIGINT AS request_count,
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
    {avg_response_time_expr} AS avg_response_time_ms,
    {success_count_expr} AS success_count
  FROM normalized_usage
  GROUP BY group_key
)
SELECT
  group_key,
  display_name,
  secondary_name,
  request_count,
  total_tokens,
  output_tokens,
  effective_input_tokens,
  total_input_context,
  cache_creation_tokens,
  cache_creation_ephemeral_5m_tokens,
  cache_creation_ephemeral_1h_tokens,
  cache_read_tokens,
  total_cost_usd,
  actual_total_cost_usd,
  avg_response_time_ms,
  success_count
FROM aggregated_usage
ORDER BY request_count DESC, group_key ASC
LIMIT $3
"#,
            provider_extra_where = provider_extra_where,
            filtered_extra_where = fragments.filtered_extra_where,
            provider_identity_join = fragments.provider_identity_join,
            provider_group_key_expr = fragments.provider_group_key_expr,
            provider_display_name_expr = fragments.provider_display_name_expr,
            provider_identity_source_expr = USAGE_PROVIDER_IDENTITY_SOURCE_SQL,
            group_key_expr = fragments.group_key_expr,
            display_name_expr = fragments.display_name_expr,
            secondary_name_expr = fragments.secondary_name_expr,
            aggregate_display_name_expr = fragments.aggregate_display_name_expr,
            aggregate_secondary_name_expr = fragments.aggregate_secondary_name_expr,
            avg_response_time_expr = fragments.avg_response_time_expr,
            success_count_expr = fragments.success_count_expr,
        );

        let mut rows = sqlx::query(&sql)
            .bind(query.created_from_unix_secs as f64)
            .bind(query.created_until_unix_secs as f64)
            .bind(i64::try_from(query.limit).map_err(|_| {
                DataLayerError::InvalidInput(format!(
                    "invalid usage aggregation limit: {}",
                    query.limit
                ))
            })?)
            .fetch(&self.pool);

        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(decode_usage_audit_aggregation_row(&row)?);
        }
        Ok(items)
    }

    pub async fn aggregate_usage_audits(
        &self,
        query: &UsageAuditAggregationQuery,
    ) -> Result<Vec<StoredUsageAuditAggregation>, DataLayerError> {
        if matches!(
            query.group_by,
            UsageAuditAggregationGroupBy::User | UsageAuditAggregationGroupBy::Provider
        ) || query.exclude_reserved_provider_labels
        {
            return self.aggregate_usage_audits_raw(query).await;
        }
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self.aggregate_usage_audits_raw(query).await;
        };
        let split = split_dashboard_daily_aggregate_range(
            dashboard_unix_secs_to_utc(query.created_from_unix_secs),
            dashboard_unix_secs_to_utc(query.created_until_unix_secs),
            cutoff_utc,
        );
        if split.aggregate.is_none() {
            return self.aggregate_usage_audits_raw(query).await;
        }
        let raw_merge_limit = query.limit.max(10_000);
        let grouped = merge_split_range(
            split,
            BTreeMap::<String, StoredUsageAuditAggregation>::new(),
            absorb_usage_audit_aggregation_rows,
            |raw_start, raw_end| async move {
                self.aggregate_usage_audits_raw(&UsageAuditAggregationQuery {
                    created_from_unix_secs: dashboard_utc_to_unix_secs(raw_start),
                    created_until_unix_secs: dashboard_utc_to_unix_secs(raw_end),
                    group_by: query.group_by,
                    limit: raw_merge_limit,
                    exclude_reserved_provider_labels: query.exclude_reserved_provider_labels,
                })
                .await
            },
            |agg_start, agg_end| {
                self.aggregate_usage_audits_from_daily_aggregates(
                    agg_start,
                    agg_end,
                    query.group_by,
                )
            },
        )
        .await?;
        Ok(finalize_usage_audit_aggregation_rows(grouped, query.limit))
    }

    pub(super) async fn summarize_usage_daily_heatmap_raw_from_range(
        &self,
        start_utc: DateTime<Utc>,
        end_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<Vec<StoredUsageDailySummary>, DataLayerError> {
        if start_utc >= end_utc {
            return Ok(Vec::new());
        }

        let mut sql = String::from(
            r#"SELECT
  DATE("usage".created_at) AS day,
  COUNT(*)::BIGINT AS requests,
  COALESCE(SUM(GREATEST(COALESCE("usage".total_tokens, 0), 0)), 0)::BIGINT AS total_tokens,
  COALESCE(SUM(CAST("usage".total_cost_usd AS DOUBLE PRECISION)), 0) AS total_cost_usd,
  COALESCE(SUM(CAST("usage".actual_total_cost_usd AS DOUBLE PRECISION)), 0) AS actual_total_cost_usd
FROM usage_billing_facts AS "usage"
WHERE "usage".created_at >= $1
  AND "usage".created_at < $2
  AND "usage".status NOT IN ('pending', 'streaming')
  AND "usage".provider_name NOT IN ('unknown', 'pending')"#,
        );
        let bind_index = 3;
        if user_id.is_some() {
            sql.push_str(&format!(" AND \"usage\".user_id = ${bind_index}"));
        }
        sql.push_str(" GROUP BY day ORDER BY day ASC");

        let mut q = sqlx::query(&sql).bind(start_utc).bind(end_utc);
        if let Some(user_id) = user_id {
            q = q.bind(user_id.to_string());
        }

        let mut rows = q.fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            let day: chrono::NaiveDate = row.try_get("day").map_postgres_err()?;
            let requests: i64 = row.try_get("requests").map_postgres_err()?;
            let total_tokens: i64 = row.try_get("total_tokens").map_postgres_err()?;
            let total_cost_usd: f64 = row.try_get("total_cost_usd").map_postgres_err()?;
            let actual_total_cost_usd: f64 =
                row.try_get("actual_total_cost_usd").map_postgres_err()?;
            items.push(StoredUsageDailySummary {
                date: day.to_string(),
                requests: requests.max(0) as u64,
                total_tokens: total_tokens.max(0) as u64,
                total_cost_usd,
                actual_total_cost_usd,
            });
        }
        Ok(items)
    }

    pub(super) async fn summarize_usage_daily_heatmap_from_daily_aggregates(
        &self,
        start_day_utc: DateTime<Utc>,
        end_day_utc: DateTime<Utc>,
        user_id: Option<&str>,
    ) -> Result<Vec<StoredUsageDailySummary>, DataLayerError> {
        if start_day_utc >= end_day_utc {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"
SELECT
  date,
  total_requests::BIGINT AS total_requests,
  input_tokens::BIGINT AS input_tokens,
  output_tokens::BIGINT AS output_tokens,
  cache_creation_tokens::BIGINT AS cache_creation_tokens,
  cache_read_tokens::BIGINT AS cache_read_tokens,
  total_cost::DOUBLE PRECISION AS total_cost,
  COALESCE(actual_total_cost, 0)::DOUBLE PRECISION AS actual_total_cost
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
        builder.push(" ORDER BY date ASC");

        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            let date = row.try_get::<DateTime<Utc>, _>("date").map_postgres_err()?;
            let input_tokens = row.try_get::<i64, _>("input_tokens").map_postgres_err()?;
            let output_tokens = row.try_get::<i64, _>("output_tokens").map_postgres_err()?;
            let cache_creation_tokens = row
                .try_get::<i64, _>("cache_creation_tokens")
                .map_postgres_err()?;
            let cache_read_tokens = row
                .try_get::<i64, _>("cache_read_tokens")
                .map_postgres_err()?;
            items.push(StoredUsageDailySummary {
                date: date.date_naive().to_string(),
                requests: pg_u64(&row, "total_requests")?,
                total_tokens: input_tokens
                    .saturating_add(output_tokens)
                    .saturating_add(cache_creation_tokens)
                    .saturating_add(cache_read_tokens)
                    .max(0) as u64,
                total_cost_usd: pg_f64(&row, "total_cost")?,
                actual_total_cost_usd: pg_f64(&row, "actual_total_cost")?,
            });
        }
        Ok(items)
    }

    pub async fn summarize_usage_daily_heatmap(
        &self,
        query: &UsageDailyHeatmapQuery,
    ) -> Result<Vec<StoredUsageDailySummary>, DataLayerError> {
        let start_utc = dashboard_unix_secs_to_utc(query.created_from_unix_secs);
        let end_utc = Utc::now() + chrono::Duration::seconds(1);
        let user_id = query.user_id.as_deref();
        let Some(cutoff_utc) = self.read_stats_daily_cutoff_date().await? else {
            return self
                .summarize_usage_daily_heatmap_raw_from_range(start_utc, end_utc, user_id)
                .await;
        };
        let split = split_dashboard_daily_aggregate_range(start_utc, end_utc, cutoff_utc);
        if split.aggregate.is_none() {
            return self
                .summarize_usage_daily_heatmap_raw_from_range(start_utc, end_utc, user_id)
                .await;
        }
        let mut items = merge_split_range(
            split,
            Vec::new(),
            |acc, rows| acc.extend(rows),
            |raw_start, raw_end| {
                self.summarize_usage_daily_heatmap_raw_from_range(raw_start, raw_end, user_id)
            },
            |agg_start, agg_end| {
                self.summarize_usage_daily_heatmap_from_daily_aggregates(
                    agg_start, agg_end, user_id,
                )
            },
        )
        .await?;
        items.sort_by(|left, right| left.date.cmp(&right.date));
        Ok(items)
    }
}
