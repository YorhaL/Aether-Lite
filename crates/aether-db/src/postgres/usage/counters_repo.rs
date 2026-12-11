//! Usage counter deltas, stale pending cleanup and counter health.

use super::*;

impl SqlxUsageReadRepository {
    pub async fn flush_usage_counter_deltas(
        &self,
        batch_size: usize,
    ) -> Result<UsageCounterFlushSummary, DataLayerError> {
        if batch_size == 0 {
            return Ok(UsageCounterFlushSummary::default());
        }
        let batch_size_i64 = i64::try_from(batch_size).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "usage counter flush batch size is out of range: {batch_size}"
            ))
        })?;

        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    if !try_lock_usage_counter_flush_in_tx(tx).await? {
                        return Ok(UsageCounterFlushSummary::default());
                    }

                    let rows = claim_usage_counter_deltas_in_tx(tx, batch_size_i64).await?;
                    if rows.is_empty() {
                        return Ok(UsageCounterFlushSummary::default());
                    }

                    let row_ids = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
                    let aggregates = UsageCounterDeltaAggregates::from_rows(&rows)?;

                    for (api_key_id, delta) in &aggregates.api_keys {
                        apply_api_key_usage_delta_in_tx(tx, api_key_id.as_str(), delta).await?;
                    }
                    for (model, delta) in &aggregates.models {
                        apply_global_model_usage_delta_in_tx(tx, model.as_str(), delta).await?;
                    }
                    for (key_id, delta) in &aggregates.provider_api_keys {
                        apply_provider_api_key_main_usage_delta_in_tx(tx, key_id.as_str(), delta)
                            .await?;
                    }
                    for (provider_id, delta) in &aggregates.provider_monthly {
                        apply_provider_monthly_usage_delta_in_tx(tx, provider_id.as_str(), *delta)
                            .await?;
                    }
                    for (token_id, delta) in &aggregates.management_tokens {
                        apply_management_token_counter_delta_in_tx(tx, token_id.as_str(), delta)
                            .await?;
                    }
                    for (api_key_id, delta) in &aggregates.api_key_last_used {
                        apply_api_key_last_used_delta_in_tx(tx, api_key_id.as_str(), delta).await?;
                    }

                    mark_usage_counter_deltas_processed_in_tx(tx, &row_ids).await?;

                    Ok(UsageCounterFlushSummary {
                        rows_claimed: rows.len(),
                        api_key_targets: aggregates.api_keys.len(),
                        provider_api_key_targets: aggregates.provider_api_keys.len(),
                        model_targets: aggregates.models.len(),
                        provider_monthly_targets: aggregates.provider_monthly.len(),
                        management_token_targets: aggregates.management_tokens.len(),
                        api_key_last_used_targets: aggregates.api_key_last_used.len(),
                    })
                })
                    as BoxFuture<'_, Result<UsageCounterFlushSummary, DataLayerError>>
            })
            .await
    }

    pub async fn enqueue_management_token_counter_delta(
        &self,
        delta: ManagementTokenCounterDelta,
    ) -> Result<bool, DataLayerError> {
        if delta.is_noop() {
            return Ok(false);
        }
        let token_id = delta.token_id.trim().to_string();
        let last_used_ip = delta
            .last_used_ip
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let last_used_at = delta
            .last_used_at_unix_secs
            .unwrap_or_else(|| chrono::Utc::now().timestamp().max(0) as u64);
        let request_id = format!("management_token:{token_id}:{}", Uuid::new_v4());
        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    insert_usage_counter_delta_in_tx(
                        tx,
                        UsageCounterDeltaInsert {
                            request_id: &request_id,
                            kind: USAGE_COUNTER_KIND_MANAGEMENT_TOKEN,
                            target_id: &token_id,
                            target_tunnel_generation: None,
                            request_count_delta: delta.usage_count_delta,
                            total_requests_delta: 0,
                            success_count_delta: 0,
                            error_count_delta: 0,
                            total_tokens_delta: 0,
                            total_cost_usd_delta: 0.0,
                            total_response_time_ms_delta: 0,
                            last_used_at_unix_secs: Some(last_used_at),
                            last_used_ip: last_used_ip.as_deref(),
                            candidate_last_used_at_unix_secs: None,
                            removed_last_used_at_unix_secs: None,
                            usage_created_at_unix_secs: None,
                        },
                    )
                    .await?;
                    Ok(true)
                }) as BoxFuture<'_, Result<bool, DataLayerError>>
            })
            .await
    }

    pub async fn enqueue_api_key_last_used_delta(
        &self,
        delta: ApiKeyLastUsedDelta,
    ) -> Result<bool, DataLayerError> {
        if delta.is_noop() {
            return Ok(false);
        }
        let api_key_id = delta.api_key_id.trim().to_string();
        let request_id = format!("api_key_last_used:{api_key_id}:{}", Uuid::new_v4());
        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    insert_usage_counter_delta_in_tx(
                        tx,
                        UsageCounterDeltaInsert {
                            request_id: &request_id,
                            kind: USAGE_COUNTER_KIND_API_KEY_LAST_USED,
                            target_id: &api_key_id,
                            target_tunnel_generation: None,
                            request_count_delta: 0,
                            total_requests_delta: 0,
                            success_count_delta: 0,
                            error_count_delta: 0,
                            total_tokens_delta: 0,
                            total_cost_usd_delta: 0.0,
                            total_response_time_ms_delta: 0,
                            last_used_at_unix_secs: Some(delta.last_used_at_unix_secs),
                            last_used_ip: None,
                            candidate_last_used_at_unix_secs: None,
                            removed_last_used_at_unix_secs: None,
                            usage_created_at_unix_secs: None,
                        },
                    )
                    .await?;
                    Ok(true)
                }) as BoxFuture<'_, Result<bool, DataLayerError>>
            })
            .await
    }

    pub async fn cleanup_processed_usage_counter_deltas(
        &self,
        cutoff_unix_secs: u64,
        batch_size: usize,
    ) -> Result<usize, DataLayerError> {
        cleanup_processed_usage_counter_deltas_with_pool(&self.pool, cutoff_unix_secs, batch_size)
            .await
    }

    pub async fn cleanup_stale_pending_requests(
        &self,
        cutoff_unix_secs: u64,
        now_unix_secs: u64,
        _timeout_minutes: u64,
        batch_size: usize,
    ) -> Result<PendingUsageCleanupSummary, DataLayerError> {
        if batch_size == 0 {
            return Ok(PendingUsageCleanupSummary::default());
        }

        let cutoff_timestamp = i64::try_from(cutoff_unix_secs).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "invalid stale pending usage cutoff: {cutoff_unix_secs}"
            ))
        })?;
        let now_timestamp = i64::try_from(now_unix_secs).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "invalid stale pending usage timestamp: {now_unix_secs}"
            ))
        })?;
        let cutoff = DateTime::<Utc>::from_timestamp(cutoff_timestamp, 0).ok_or_else(|| {
            DataLayerError::InvalidInput(format!(
                "invalid stale pending usage cutoff: {cutoff_unix_secs}"
            ))
        })?;
        let now = DateTime::<Utc>::from_timestamp(now_timestamp, 0).ok_or_else(|| {
            DataLayerError::InvalidInput(format!(
                "invalid stale pending usage timestamp: {now_unix_secs}"
            ))
        })?;
        let mut summary = PendingUsageCleanupSummary::default();
        let batch_size_i64 = i64::try_from(batch_size).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "invalid stale pending usage batch size: {batch_size}"
            ))
        })?;

        loop {
            let mut tx = self.pool.begin().await.map_postgres_err()?;
            let stale_rows = sqlx::query(SELECT_STALE_PENDING_USAGE_BATCH_SQL)
                .bind(cutoff)
                .bind(batch_size_i64)
                .fetch_all(&mut *tx)
                .await
                .map_postgres_err()?;

            if stale_rows.is_empty() {
                tx.rollback().await.map_postgres_err()?;
                break;
            }

            let stale_rows = stale_rows
                .iter()
                .map(|row| {
                    Ok(StalePendingUsageRow {
                        request_id: row.try_get("request_id").map_postgres_err()?,
                        billing_status: row.try_get("billing_status").map_postgres_err()?,
                    })
                })
                .collect::<Result<Vec<_>, DataLayerError>>()?;
            let request_ids = stale_rows
                .iter()
                .map(|row| row.request_id.clone())
                .collect::<Vec<_>>();
            let (completed_request_ids, failed_candidate_info) = if request_ids.is_empty() {
                (Vec::new(), std::collections::HashMap::new())
            } else {
                let completed = sqlx::query(SELECT_COMPLETED_PENDING_REQUEST_IDS_SQL)
                    .bind(&request_ids)
                    .fetch_all(&mut *tx)
                    .await
                    .map_postgres_err()?
                    .iter()
                    .map(|row| row.try_get("request_id").map_postgres_err())
                    .collect::<Result<Vec<String>, DataLayerError>>()?;
                let failed_rows =
                    sqlx::query(SELECT_LATEST_FAILED_CANDIDATE_FOR_STALE_REQUESTS_SQL)
                        .bind(&request_ids)
                        .fetch_all(&mut *tx)
                        .await
                        .map_postgres_err()?;
                let mut failed_map = std::collections::HashMap::new();
                for row in failed_rows {
                    let request_id: String = row.try_get("request_id").map_postgres_err()?;
                    let status_code = row
                        .try_get::<Option<i32>, _>("status_code")
                        .map_postgres_err()?
                        .and_then(|value| u16::try_from(value).ok());
                    failed_map.insert(request_id, FailedCandidateCleanupInfo { status_code });
                }
                (completed, failed_map)
            };

            for row in stale_rows {
                if completed_request_ids.contains(&row.request_id) {
                    sqlx::query(UPDATE_RECOVERED_STALE_USAGE_SQL)
                        .bind(&row.request_id)
                        .execute(&mut *tx)
                        .await
                        .map_postgres_err()?;
                    sqlx::query(UPDATE_RECOVERED_STREAMING_CANDIDATES_SQL)
                        .bind(&row.request_id)
                        .bind(now)
                        .execute(&mut *tx)
                        .await
                        .map_postgres_err()?;
                    summary.recovered += 1;
                    continue;
                }

                let candidate_info = failed_candidate_info.get(&row.request_id);
                let status_code = resolve_stale_pending_status_code(candidate_info);
                let error_category = usage_error_category_for_status_code(status_code);
                let status_code_i32 = i32::from(status_code);
                if row.billing_status == "pending" {
                    sqlx::query(UPDATE_FAILED_VOID_STALE_USAGE_SQL)
                        .bind(&row.request_id)
                        .bind(now)
                        .bind(status_code_i32)
                        .bind(error_category)
                        .execute(&mut *tx)
                        .await
                        .map_postgres_err()?;
                } else {
                    sqlx::query(UPDATE_FAILED_STALE_USAGE_SQL)
                        .bind(&row.request_id)
                        .bind(status_code_i32)
                        .bind(error_category)
                        .execute(&mut *tx)
                        .await
                        .map_postgres_err()?;
                }
                sqlx::query(UPDATE_FAILED_PENDING_CANDIDATES_SQL)
                    .bind(&row.request_id)
                    .bind(now)
                    .execute(&mut *tx)
                    .await
                    .map_postgres_err()?;
                summary.failed += 1;
            }

            tx.commit().await.map_postgres_err()?;
        }

        Ok(summary)
    }

    pub async fn read_usage_counter_health(
        &self,
    ) -> Result<UsageCounterHealthSnapshot, DataLayerError> {
        let row = sqlx::query(READ_USAGE_COUNTER_HEALTH_SQL)
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        let mut snapshot = UsageCounterHealthSnapshot {
            pending_rows: row
                .try_get::<i64, _>("pending_rows")
                .map_postgres_err()?
                .max(0) as u64,
            processed_rows: row
                .try_get::<i64, _>("processed_rows")
                .map_postgres_err()?
                .max(0) as u64,
            oldest_pending_created_at_unix_secs: row
                .try_get::<Option<i64>, _>("oldest_pending_created_at_unix_secs")
                .map_postgres_err()?
                .map(|value| value.max(0) as u64),
            latest_processed_at_unix_secs: row
                .try_get::<Option<i64>, _>("latest_processed_at_unix_secs")
                .map_postgres_err()?
                .map(|value| value.max(0) as u64),
            pending_by_kind: BTreeMap::new(),
        };

        let pending_by_kind_rows = sqlx::query(READ_PENDING_USAGE_COUNTER_DELTAS_BY_KIND_SQL)
            .fetch_all(&self.pool)
            .await
            .map_postgres_err()?;
        for row in pending_by_kind_rows {
            let kind = row.try_get::<String, _>("kind").map_postgres_err()?;
            let pending_rows = row
                .try_get::<i64, _>("pending_rows")
                .map_postgres_err()?
                .max(0) as u64;
            snapshot.pending_by_kind.insert(kind, pending_rows);
        }
        Ok(snapshot)
    }

    pub async fn read_usage_counter_pending_health(
        &self,
    ) -> Result<UsageCounterPendingHealthSnapshot, DataLayerError> {
        let rows = sqlx::query(READ_USAGE_COUNTER_PENDING_HEALTH_SQL)
            .fetch_all(&self.pool)
            .await
            .map_postgres_err()?;
        let mut snapshot = UsageCounterPendingHealthSnapshot::default();
        for row in rows {
            let kind = row.try_get::<String, _>("kind").map_postgres_err()?;
            let pending_rows = row
                .try_get::<i64, _>("pending_rows")
                .map_postgres_err()?
                .max(0) as u64;
            let oldest_pending_created_at_unix_secs = row
                .try_get::<Option<i64>, _>("oldest_pending_created_at_unix_secs")
                .map_postgres_err()?
                .map(|value| value.max(0) as u64);

            snapshot.pending_rows = snapshot.pending_rows.saturating_add(pending_rows);
            if let Some(oldest) = oldest_pending_created_at_unix_secs {
                snapshot.oldest_pending_created_at_unix_secs = Some(
                    snapshot
                        .oldest_pending_created_at_unix_secs
                        .map_or(oldest, |current| current.min(oldest)),
                );
            }
            snapshot.pending_by_kind.insert(kind, pending_rows);
        }
        Ok(snapshot)
    }
}
