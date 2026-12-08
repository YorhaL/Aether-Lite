WITH daily AS (
  SELECT CASE WHEN pg_typeof(date) IN ('bigint'::regtype,'integer'::regtype)
    THEN to_timestamp(date::text::double precision)
    ELSE date::text::timestamptz END AS day,
    total_requests AS request_count, input_tokens, output_tokens,
    CASE WHEN effective_input_tokens=0 AND total_input_context=0 AND input_tokens>0
      THEN input_tokens ELSE effective_input_tokens END
      + output_tokens + cache_creation_tokens + cache_read_tokens AS total_tokens,
    cache_creation_tokens, cache_read_tokens,
    CASE WHEN total_input_context=0 THEN
      CASE WHEN effective_input_tokens=0 AND input_tokens>0 THEN input_tokens
        ELSE effective_input_tokens END + cache_creation_tokens + cache_read_tokens
      ELSE total_input_context END AS cache_input_tokens,
    COALESCE(billing_cost,actual_total_cost::numeric) AS billable_amount
  FROM stats_daily
), live_rows AS (
  SELECT
    (u.created_at AT TIME ZONE 'UTC')::date AS day,
    1::bigint AS request_count,
    GREATEST(COALESCE(s.billing_input_tokens, u.input_tokens, 0), 0)::bigint AS input_tokens,
    GREATEST(COALESCE(s.billing_output_tokens, u.output_tokens, 0), 0)::bigint AS output_tokens,
    GREATEST(
      COALESCE(
        CASE
          WHEN s.billing_effective_input_tokens IS NOT NULL
          THEN GREATEST(s.billing_effective_input_tokens, 0)
            + GREATEST(COALESCE(s.billing_output_tokens, u.output_tokens, 0), 0)
            + GREATEST(
                COALESCE(
                  s.billing_cache_creation_tokens,
                  CASE
                    WHEN s.billing_cache_creation_5m_tokens IS NOT NULL
                      OR s.billing_cache_creation_1h_tokens IS NOT NULL
                    THEN COALESCE(s.billing_cache_creation_5m_tokens, 0)
                      + COALESCE(s.billing_cache_creation_1h_tokens, 0)
                  END,
                  CASE
                    WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                      AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                    THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                    ELSE COALESCE(u.cache_creation_input_tokens, 0)
                  END,
                  0
                ),
                0
              )
            + GREATEST(COALESCE(s.billing_cache_read_tokens, u.cache_read_input_tokens, 0), 0)
          WHEN s.billing_total_input_context IS NOT NULL
          THEN GREATEST(s.billing_total_input_context, 0)
            + GREATEST(COALESCE(s.billing_output_tokens, u.output_tokens, 0), 0)
        END,
        NULLIF(GREATEST(COALESCE(u.total_tokens, 0), 0), 0),
        CASE
          WHEN split_part(lower(COALESCE(COALESCE(u.endpoint_api_format, u.api_format), '')), ':', 1)
            IN ('openai', 'gemini', 'google')
          THEN GREATEST(COALESCE(u.input_tokens, 0), 0) + GREATEST(COALESCE(u.output_tokens, 0), 0)
          ELSE GREATEST(COALESCE(u.input_tokens, 0), 0)
            + GREATEST(COALESCE(u.output_tokens, 0), 0)
            + GREATEST(
                CASE
                  WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                    AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                  THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                  ELSE COALESCE(u.cache_creation_input_tokens, 0)
                END,
                0
              )
            + GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0)
        END,
        0
      ),
      0
    )::bigint AS total_tokens,
    GREATEST(
      COALESCE(
        s.billing_cache_creation_tokens,
        CASE
          WHEN s.billing_cache_creation_5m_tokens IS NOT NULL
            OR s.billing_cache_creation_1h_tokens IS NOT NULL
          THEN COALESCE(s.billing_cache_creation_5m_tokens, 0) + COALESCE(s.billing_cache_creation_1h_tokens, 0)
        END,
        CASE
          WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
            AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
          THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
          ELSE COALESCE(u.cache_creation_input_tokens, 0)
        END,
        0
      ),
      0
    )::bigint AS cache_creation_tokens,
    GREATEST(COALESCE(s.billing_cache_read_tokens, u.cache_read_input_tokens, 0), 0)::bigint AS cache_read_tokens,
    GREATEST(
      COALESCE(
        CASE
          WHEN s.billing_effective_input_tokens IS NOT NULL
          THEN GREATEST(s.billing_effective_input_tokens, 0)
            + GREATEST(
                COALESCE(
                  s.billing_cache_creation_tokens,
                  CASE
                    WHEN s.billing_cache_creation_5m_tokens IS NOT NULL
                      OR s.billing_cache_creation_1h_tokens IS NOT NULL
                    THEN COALESCE(s.billing_cache_creation_5m_tokens, 0) + COALESCE(s.billing_cache_creation_1h_tokens, 0)
                  END,
                  CASE
                    WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                      AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                    THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                    ELSE COALESCE(u.cache_creation_input_tokens, 0)
                  END,
                  0
                ),
                0
              )
            + GREATEST(COALESCE(s.billing_cache_read_tokens, u.cache_read_input_tokens, 0), 0)
        END,
        s.billing_total_input_context,
        CASE
          WHEN split_part(lower(COALESCE(COALESCE(u.endpoint_api_format, u.api_format), '')), ':', 1)
            IN ('claude', 'anthropic')
          THEN GREATEST(COALESCE(u.input_tokens, 0), 0)
            + CASE
                WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                  AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                ELSE COALESCE(u.cache_creation_input_tokens, 0)
              END
            + GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0)
          WHEN split_part(lower(COALESCE(COALESCE(u.endpoint_api_format, u.api_format), '')), ':', 1) = 'openai'
          THEN CASE
                 WHEN GREATEST(COALESCE(u.input_tokens, 0), 0) <= 0 THEN 0
                 WHEN GREATEST(COALESCE(u.cache_creation_input_tokens, 0), 0) <= 0
                   AND GREATEST(COALESCE(u.cache_creation_input_tokens_5m, 0), 0) <= 0
                   AND GREATEST(COALESCE(u.cache_creation_input_tokens_1h, 0), 0) <= 0
                   AND GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0) <= 0
                 THEN GREATEST(COALESCE(u.input_tokens, 0), 0)
                 ELSE GREATEST(
                   GREATEST(COALESCE(u.input_tokens, 0), 0)
                     - GREATEST(
                         CASE
                           WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                             AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                           THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                           ELSE COALESCE(u.cache_creation_input_tokens, 0)
                         END,
                         0
                       )
                     - GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0),
                   0
                 )
               END
            + GREATEST(
                CASE
                  WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                    AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                  THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                  ELSE COALESCE(u.cache_creation_input_tokens, 0)
                END,
                0
              )
            + GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0)
          WHEN split_part(lower(COALESCE(COALESCE(u.endpoint_api_format, u.api_format), '')), ':', 1)
            IN ('gemini', 'google')
          THEN CASE
                 WHEN GREATEST(COALESCE(u.input_tokens, 0), 0) <= 0 THEN 0
                 WHEN GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0) <= 0 THEN GREATEST(COALESCE(u.input_tokens, 0), 0)
                 ELSE GREATEST(GREATEST(COALESCE(u.input_tokens, 0), 0) - GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0), 0)
               END
            + GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0)
          ELSE GREATEST(COALESCE(u.input_tokens, 0), 0)
            + CASE
                WHEN COALESCE(u.cache_creation_input_tokens, 0) = 0
                  AND (COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)) > 0
                THEN COALESCE(u.cache_creation_input_tokens_5m, 0) + COALESCE(u.cache_creation_input_tokens_1h, 0)
                ELSE COALESCE(u.cache_creation_input_tokens, 0)
              END
            + GREATEST(COALESCE(u.cache_read_input_tokens, 0), 0)
        END,
        0
      ),
      0
    )::bigint AS cache_input_tokens,
    CASE
      WHEN c.request_id IS NOT NULL AND c.metrics ? 'request_count' THEN
        CASE WHEN (c.metrics->>'pricing_available_count')::bigint > 0
          THEN round((c.metrics->>'billable_amount')::numeric, 8) END
      ELSE meta.billable_amount
    END AS billable_amount
  FROM public.usage u
  LEFT JOIN public.usage_settlement_snapshots s USING (request_id)
  LEFT JOIN public.dashboard_request_contributions c USING (request_id)
  CROSS JOIN LATERAL public.usage_analytics_metadata_extract(
    CASE WHEN c.request_id IS NULL OR NOT (c.metrics ? 'request_count') THEN u.request_metadata END,
    false,
    COALESCE(s.billing_total_cost_usd::numeric, u.total_cost_usd::numeric),
    COALESCE(s.billing_actual_total_cost_usd::numeric, u.actual_total_cost_usd::numeric),
    (s.billing_actual_total_cost_usd IS NOT NULL OR COALESCE(s.billing_status, u.billing_status) = 'settled')
  ) meta
  WHERE u.created_at >= $1 AND u.created_at < $2
    AND u.status NOT IN ('pending','streaming')
    AND u.provider_name NOT IN ('unknown','pending')
), facts AS MATERIALIZED (
  SELECT (day AT TIME ZONE 'UTC')::date AS day, request_count,
    input_tokens, output_tokens, total_tokens, cache_creation_tokens,
    cache_read_tokens, cache_input_tokens, billable_amount
  FROM daily WHERE day<$1
  UNION ALL
  SELECT day, request_count,
    input_tokens, output_tokens, total_tokens, cache_creation_tokens,
    cache_read_tokens, cache_input_tokens, billable_amount
  FROM live_rows
), activity AS (
  SELECT day, sum(request_count)::bigint AS requests FROM facts
  GROUP BY day HAVING sum(request_count)>0
)
SELECT jsonb_build_object(
  'request_count', COALESCE(sum(request_count),0)::bigint,
  'input_tokens', COALESCE(sum(input_tokens),0)::bigint,
  'output_tokens', COALESCE(sum(output_tokens),0)::bigint,
  'total_tokens', COALESCE(sum(total_tokens),0)::bigint,
  'cache_creation_tokens', COALESCE(sum(cache_creation_tokens),0)::bigint,
  'cache_read_tokens', COALESCE(sum(cache_read_tokens),0)::bigint,
  'cache_input_tokens', COALESCE(sum(cache_input_tokens),0)::bigint,
  'usage_available_count', COALESCE(sum(request_count),0)::bigint,
  'pricing_available_count', COALESCE(sum(request_count) FILTER (WHERE billable_amount IS NOT NULL),0)::bigint,
  'billable_amount', round(COALESCE(sum(billable_amount),0),8)::text
) AS metrics,
  (SELECT COALESCE(jsonb_agg(jsonb_build_object('date',day::text,'requests',requests)
    ORDER BY day),'[]'::jsonb) FROM activity) AS days
FROM facts
