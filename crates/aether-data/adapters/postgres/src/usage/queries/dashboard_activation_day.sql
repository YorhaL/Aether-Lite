WITH missing AS MATERIALIZED (
  SELECT
    CASE WHEN identity.owner_id IS NOT NULL AND identity.is_standalone=false THEN identity.owner_id END AS actor_user_id,
    CASE WHEN meta.usage_available
      THEN GREATEST(COALESCE(s.billing_input_tokens, u.input_tokens, 0), 0)::bigint END AS input_tokens,
    CASE WHEN meta.usage_available
      THEN GREATEST(COALESCE(s.billing_output_tokens, u.output_tokens, 0), 0)::bigint END AS output_tokens,
    CASE WHEN meta.usage_available
      THEN GREATEST(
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
      )::bigint END AS total_tokens,
    meta.usage_available,
    meta.billable_amount,
    CASE WHEN meta.usage_available
      THEN GREATEST(COALESCE(s.billing_cache_read_tokens, u.cache_read_input_tokens, 0), 0)::bigint END AS cache_read_input_tokens,
    CASE WHEN meta.usage_available
      THEN GREATEST(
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
      )::bigint END AS cache_creation_input_tokens,
    u.first_byte_time_ms,
    u.response_time_ms,
    COALESCE(u.upstream_is_stream, COALESCE(u.is_stream, FALSE)) AS upstream_is_stream,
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
    )::bigint AS total_input_context
  FROM public.usage u
  LEFT JOIN public.usage_settlement_snapshots s USING (request_id)
  LEFT JOIN public.usage_attribution_snapshots a USING (request_id)
  LEFT JOIN public.api_keys k ON k.id = u.api_key_id
  CROSS JOIN LATERAL public.usage_analytics_metadata_extract(
    u.request_metadata,
    k.is_standalone IS NULL,
    COALESCE(s.billing_total_cost_usd::numeric, u.total_cost_usd::numeric),
    COALESCE(s.billing_actual_total_cost_usd::numeric, u.actual_total_cost_usd::numeric),
    (s.billing_actual_total_cost_usd IS NOT NULL OR COALESCE(s.billing_status, u.billing_status) = 'settled')
  ) meta
  CROSS JOIN LATERAL (
    SELECT CASE WHEN a.request_id IS NOT NULL THEN a.credential_owner_id
      WHEN EXISTS (SELECT 1 FROM public.users WHERE id=u.user_id AND NOT is_deleted) THEN u.user_id END AS owner_id,
      COALESCE(k.is_standalone,
        meta.meta_is_standalone,
        CASE WHEN a.attribution_source='user_account' THEN false
          WHEN a.attribution_source='standalone_key' THEN true END,
        CASE WHEN u.api_key_id IS NULL THEN false END) AS is_standalone
  ) identity
  WHERE u.created_at >= $1 AND u.created_at < $2 AND COALESCE(a.record_kind, 'request') <> 'session'
), metrics AS (
  SELECT jsonb_build_object(
    'request_count', count(*),
    'input_tokens', COALESCE(sum(input_tokens),0),
    'output_tokens', COALESCE(sum(output_tokens),0),
    'total_tokens', COALESCE(sum(total_tokens),0),
    'usage_available_count', count(*) FILTER (WHERE usage_available),
    'pricing_available_count', count(billable_amount),
    'billable_amount', COALESCE(sum(billable_amount),0),
    'cache_read_tokens', COALESCE(sum(cache_read_input_tokens),0),
    'cache_creation_tokens', COALESCE(sum(cache_creation_input_tokens),0),
    'cache_input_tokens', COALESCE(sum(total_input_context) FILTER (WHERE usage_available),0),
    'first_byte_sum_ms', COALESCE(sum(first_byte_time_ms),0),
    'first_byte_sample_count', count(first_byte_time_ms),
    'response_sum_ms', COALESCE(sum(response_time_ms),0),
    'response_sample_count', count(response_time_ms),
    'stream_requests', count(*) FILTER (WHERE COALESCE(upstream_is_stream,false)),
    'standard_requests', count(*) FILTER (WHERE NOT COALESCE(upstream_is_stream,false))
  ) AS value FROM missing
), actors AS (
  SELECT actor_user_id FROM missing WHERE actor_user_id IS NOT NULL
  UNION
  SELECT actor_user_id FROM dashboard_actor_minute
  WHERE bucket_start >= date_trunc('minute',$2::timestamptz)
    AND bucket_start <= $3 AND request_count>0
), combined AS (
  SELECT dashboard_metrics_add($4::jsonb, value) AS value FROM metrics
)
SELECT value || jsonb_build_object(
  'billable_amount', round((value->>'billable_amount')::numeric,8)::text,
  'active_users', (SELECT count(*) FROM actors a JOIN users u
    ON u.id=a.actor_user_id AND NOT u.is_deleted)
) AS metrics FROM combined
