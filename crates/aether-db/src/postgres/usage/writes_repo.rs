//! Usage upserts: full records, pending batches and first-byte transitions.

use super::*;

impl SqlxUsageReadRepository {
    pub async fn upsert(
        &self,
        usage: UpsertUsageRecord,
    ) -> Result<StoredRequestUsageAudit, DataLayerError> {
        usage.validate()?;
        // Move the event before cloning or compressing captures, and do not hold a connection
        // while preparing them. Stale lifecycle updates still ignore preparation errors below.
        let (usage, prepared) =
            prepare_usage_in_background(move || Ok(prepare_usage_for_persistence(usage))).await?;
        self.tx_runner
            .run_read_write(|tx| {
                Box::pin(async move {
                    lock_usage_request_id_in_tx(tx, &usage.request_id).await?;

                    let previous_usage =
                        find_usage_by_request_id_in_tx(tx, &usage.request_id).await?;
                    if let Some(previous) = previous_usage.as_ref() {
                        if !usage_lifecycle_update_allowed(
                            &previous.status,
                            &previous.billing_status,
                            previous.updated_at_unix_secs,
                            previous.finalized_at_unix_secs,
                            &usage.status,
                            &usage.billing_status,
                            usage.updated_at_unix_secs,
                            usage.finalized_at_unix_secs,
                        ) {
                            return Ok(previous.clone());
                        }
                    }
                    let recovers_terminal_failure =
                        previous_usage.as_ref().is_some_and(|previous| {
                            usage_can_recover_terminal_failure(
                                &previous.status,
                                &previous.billing_status,
                                &usage.status,
                                &usage.billing_status,
                            )
                        });
                    if recovers_terminal_failure {
                        sqlx::query(RESET_STALE_VOID_USAGE_SQL)
                            .bind(&usage.request_id)
                            .execute(&mut **tx)
                            .await
                            .map_postgres_err()?;
                        sqlx::query(RESET_STALE_VOID_USAGE_SETTLEMENT_SNAPSHOT_SQL)
                            .bind(&usage.request_id)
                            .execute(&mut **tx)
                            .await
                            .map_postgres_err()?;
                    }

                    let PreparedUsageUpsert {
                        request_headers_json,
                        provider_request_headers_json,
                        response_headers_json,
                        client_response_headers_json,
                        request_body_storage,
                        provider_request_body_storage,
                        response_body_storage,
                        client_response_body_storage,
                        http_audit_refs,
                        http_audit_states,
                        http_audit_capture_mode,
                        routing_snapshot,
                        settlement_pricing_snapshot,
                        mut request_metadata_value,
                        mut request_metadata_json,
                        replace_client_request_body_facts,
                        replace_provider_request_body_facts,
                        clear_request_body,
                        clear_provider_request_body,
                        clear_response_body,
                        clear_client_response_body,
                    } = prepared?;
                    let capture_update_allowed = recovers_terminal_failure
                        || usage_capture_update_allowed(
                            previous_usage.as_ref().map(|stored| {
                                (stored.status.as_str(), stored.billing_status.as_str())
                            }),
                            usage.status.as_str(),
                        );
                    let replace_terminal_snapshots =
                        matches!(usage.status.as_str(), "completed" | "failed" | "cancelled");
                    if capture_update_allowed
                        && request_metadata_value.is_none()
                        && (replace_terminal_snapshots
                            || replace_client_request_body_facts
                            || replace_provider_request_body_facts)
                    {
                        let previous_metadata = previous_usage
                            .as_ref()
                            .and_then(|stored| stored.request_metadata.as_ref());
                        let preserve_empty_tombstone = !replace_terminal_snapshots
                            && (replace_client_request_body_facts
                                || replace_provider_request_body_facts);
                        let previous_metadata = if replace_terminal_snapshots {
                            retain_previous_request_audit_metadata(
                                previous_metadata,
                                !replace_client_request_body_facts,
                            )
                        } else {
                            clear_previous_request_body_facts(
                                previous_metadata,
                                replace_client_request_body_facts,
                                replace_provider_request_body_facts,
                            )
                        };
                        request_metadata_value = Some(
                            project_usage_request_metadata(
                                Some(previous_metadata),
                                preserve_empty_tombstone,
                            )
                            .unwrap_or_else(|| Value::Object(Map::new())),
                        );
                        request_metadata_json = json_bind_text(request_metadata_value.as_ref())?;
                    }
                    if capture_update_allowed {
                        request_metadata_value = preserve_usage_routing_group_snapshot(
                            request_metadata_value,
                            previous_usage
                                .as_ref()
                                .and_then(|stored| stored.request_metadata.as_ref()),
                        );
                        request_metadata_json = json_bind_text(request_metadata_value.as_ref())?;
                    }
                    let _row = sqlx::query(UPSERT_SQL)
                        .bind(Uuid::new_v4().to_string())
                        .bind(&usage.request_id)
                        .bind(&usage.user_id)
                        .bind(&usage.api_key_id)
                        .bind(&usage.username)
                        .bind(&usage.api_key_name)
                        .bind(&usage.provider_name)
                        .bind(&usage.model)
                        .bind(&usage.target_model)
                        .bind(&usage.provider_id)
                        .bind(&usage.provider_endpoint_id)
                        .bind(&usage.provider_api_key_id)
                        .bind(&usage.request_type)
                        .bind(&usage.api_format)
                        .bind(&usage.api_family)
                        .bind(&usage.endpoint_kind)
                        .bind(&usage.endpoint_api_format)
                        .bind(&usage.provider_api_family)
                        .bind(&usage.provider_endpoint_kind)
                        .bind(usage.is_stream)
                        .bind(usage.input_tokens.map(to_i32).transpose()?)
                        .bind(usage.output_tokens.map(to_i32).transpose()?)
                        .bind(usage.total_tokens.map(to_i32).transpose()?)
                        .bind(usage.cache_creation_input_tokens.map(to_i32).transpose()?)
                        .bind(
                            usage
                                .cache_creation_ephemeral_5m_input_tokens
                                .map(to_i32)
                                .transpose()?,
                        )
                        .bind(
                            usage
                                .cache_creation_ephemeral_1h_input_tokens
                                .map(to_i32)
                                .transpose()?,
                        )
                        .bind(usage.cache_read_input_tokens.map(to_i32).transpose()?)
                        .bind(usage.cache_creation_cost_usd)
                        .bind(usage.cache_read_cost_usd)
                        .bind(None::<f64>)
                        .bind(usage.total_cost_usd)
                        .bind(usage.actual_total_cost_usd)
                        .bind(usage.status_code.map(i32::from))
                        .bind(&usage.error_message)
                        .bind(&usage.error_category)
                        .bind(usage.response_time_ms.map(to_i32).transpose()?)
                        .bind(usage.first_byte_time_ms.map(to_i32).transpose()?)
                        .bind(&usage.status)
                        .bind(&usage.billing_status)
                        .bind(None::<String>)
                        .bind(&request_body_storage.inline_json)
                        .bind(None::<Vec<u8>>)
                        .bind(None::<String>)
                        .bind(&provider_request_body_storage.inline_json)
                        .bind(None::<Vec<u8>>)
                        .bind(None::<String>)
                        .bind(&response_body_storage.inline_json)
                        .bind(None::<Vec<u8>>)
                        .bind(None::<String>)
                        .bind(&client_response_body_storage.inline_json)
                        .bind(None::<Vec<u8>>)
                        .bind(&request_metadata_json)
                        .bind(usage.finalized_at_unix_secs.map(|value| value as f64))
                        .bind(usage.created_at_unix_ms.map(|value| value as f64))
                        .bind(i64::try_from(usage.updated_at_unix_secs).map_err(|_| {
                            DataLayerError::InvalidInput(format!(
                                "usage.updated_at_unix_secs out of range: {}",
                                usage.updated_at_unix_secs
                            ))
                        })?)
                        .bind(request_body_storage.has_detached_blob() || clear_request_body)
                        .bind(
                            provider_request_body_storage.has_detached_blob()
                                || clear_provider_request_body,
                        )
                        .bind(response_body_storage.has_detached_blob() || clear_response_body)
                        .bind(
                            client_response_body_storage.has_detached_blob()
                                || clear_client_response_body,
                        )
                        .bind(capture_update_allowed)
                        .fetch_one(&mut **tx)
                        .await
                        .map_postgres_err()?;
                    if capture_update_allowed {
                        sync_usage_body_blob_storage(
                            &mut **tx,
                            &usage.request_id,
                            UsageBodyField::RequestBody,
                            usage.request_body.as_ref(),
                            &request_body_storage,
                            clear_request_body,
                        )
                        .await?;
                        sync_usage_body_blob_storage(
                            &mut **tx,
                            &usage.request_id,
                            UsageBodyField::ProviderRequestBody,
                            usage.provider_request_body.as_ref(),
                            &provider_request_body_storage,
                            clear_provider_request_body,
                        )
                        .await?;
                        sync_usage_body_blob_storage(
                            &mut **tx,
                            &usage.request_id,
                            UsageBodyField::ResponseBody,
                            usage.response_body.as_ref(),
                            &response_body_storage,
                            clear_response_body,
                        )
                        .await?;
                        sync_usage_body_blob_storage(
                            &mut **tx,
                            &usage.request_id,
                            UsageBodyField::ClientResponseBody,
                            usage.client_response_body.as_ref(),
                            &client_response_body_storage,
                            clear_client_response_body,
                        )
                        .await?;
                        let http_audit_headers = UsageHttpAuditHeaders {
                            request_headers_json: request_headers_json.as_deref(),
                            provider_request_headers_json: provider_request_headers_json.as_deref(),
                            response_headers_json: response_headers_json.as_deref(),
                            client_response_headers_json: client_response_headers_json.as_deref(),
                        };
                        sync_usage_http_audit_storage(
                            &mut **tx,
                            &usage.request_id,
                            &http_audit_headers,
                            &http_audit_refs,
                            &http_audit_states,
                            http_audit_capture_mode,
                        )
                        .await?;
                    }
                    if capture_update_allowed {
                        sync_usage_routing_snapshot_storage(
                            &mut **tx,
                            &usage.request_id,
                            &routing_snapshot,
                            replace_terminal_snapshots,
                        )
                        .await?;
                        sync_usage_settlement_pricing_snapshot_storage(
                            &mut **tx,
                            &usage.request_id,
                            &settlement_pricing_snapshot,
                            replace_terminal_snapshots,
                        )
                        .await?;
                    }

                    let mut stored = find_usage_by_request_id_in_tx(tx, &usage.request_id)
                        .await?
                        .ok_or_else(|| {
                            DataLayerError::UnexpectedValue(format!(
                                "usage row missing after upsert: {}",
                                usage.request_id
                            ))
                        })?;
                    if capture_update_allowed {
                        if request_body_storage.has_detached_blob() {
                            stored.request_body = usage.request_body.clone();
                        }
                        stored.request_headers = usage.request_headers.clone();
                        stored.provider_request_headers = usage.provider_request_headers.clone();
                        if provider_request_body_storage.has_detached_blob() {
                            stored.provider_request_body = usage.provider_request_body.clone();
                        }
                        stored.response_headers = usage.response_headers.clone();
                        if response_body_storage.has_detached_blob() {
                            stored.response_body = usage.response_body.clone();
                        }
                        stored.client_response_headers = usage.client_response_headers.clone();
                        if client_response_body_storage.has_detached_blob() {
                            stored.client_response_body = usage.client_response_body.clone();
                        }
                        stored.request_body_ref = if clear_request_body {
                            None
                        } else {
                            resolved_write_usage_body_ref(
                                usage.request_body_ref.as_deref(),
                                &usage.request_id,
                                UsageBodyField::RequestBody,
                                request_body_storage.has_detached_blob(),
                                http_audit_refs.request_body_ref.as_deref(),
                            )
                        };
                        stored.provider_request_body_ref = if clear_provider_request_body {
                            None
                        } else {
                            resolved_write_usage_body_ref(
                                usage.provider_request_body_ref.as_deref(),
                                &usage.request_id,
                                UsageBodyField::ProviderRequestBody,
                                provider_request_body_storage.has_detached_blob(),
                                http_audit_refs.provider_request_body_ref.as_deref(),
                            )
                        };
                        stored.response_body_ref = if clear_response_body {
                            None
                        } else {
                            resolved_write_usage_body_ref(
                                usage.response_body_ref.as_deref(),
                                &usage.request_id,
                                UsageBodyField::ResponseBody,
                                response_body_storage.has_detached_blob(),
                                http_audit_refs.response_body_ref.as_deref(),
                            )
                        };
                        stored.client_response_body_ref = if clear_client_response_body {
                            None
                        } else {
                            resolved_write_usage_body_ref(
                                usage.client_response_body_ref.as_deref(),
                                &usage.request_id,
                                UsageBodyField::ClientResponseBody,
                                client_response_body_storage.has_detached_blob(),
                                http_audit_refs.client_response_body_ref.as_deref(),
                            )
                        };
                        stored.request_body_state =
                            usage.request_body_state.or(stored.request_body_state);
                        stored.provider_request_body_state = usage
                            .provider_request_body_state
                            .or(stored.provider_request_body_state);
                        stored.response_body_state =
                            usage.response_body_state.or(stored.response_body_state);
                        stored.client_response_body_state = usage
                            .client_response_body_state
                            .or(stored.client_response_body_state);
                        stored.request_metadata = request_metadata_value;
                    }

                    let before_api_key_contribution =
                        previous_usage.as_ref().and_then(api_key_usage_contribution);
                    let after_api_key_contribution = api_key_usage_contribution(&stored);
                    match (
                        before_api_key_contribution.as_ref(),
                        after_api_key_contribution.as_ref(),
                    ) {
                        (Some(before), Some(after)) if before.api_key_id == after.api_key_id => {
                            let delta = ApiKeyUsageDelta::between(before, after);
                            enqueue_api_key_usage_delta_in_tx(
                                tx,
                                &usage.request_id,
                                before.api_key_id.as_str(),
                                &delta,
                            )
                            .await?;
                        }
                        _ => {
                            if let Some(before) = before_api_key_contribution.as_ref() {
                                let delta = ApiKeyUsageDelta::removal(before);
                                enqueue_api_key_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    before.api_key_id.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                            if let Some(after) = after_api_key_contribution.as_ref() {
                                let delta = ApiKeyUsageDelta::addition(after);
                                enqueue_api_key_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    after.api_key_id.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                        }
                    }

                    let before_model_contribution =
                        previous_usage.as_ref().and_then(model_usage_contribution);
                    let after_model_contribution = model_usage_contribution(&stored);
                    match (
                        before_model_contribution.as_ref(),
                        after_model_contribution.as_ref(),
                    ) {
                        (Some(before), Some(after)) if before.model == after.model => {
                            let delta = ModelUsageDelta::between(before, after);
                            enqueue_model_usage_delta_in_tx(
                                tx,
                                &usage.request_id,
                                before.model.as_str(),
                                &delta,
                            )
                            .await?;
                        }
                        _ => {
                            if let Some(before) = before_model_contribution.as_ref() {
                                let delta = ModelUsageDelta::removal(before);
                                enqueue_model_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    before.model.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                            if let Some(after) = after_model_contribution.as_ref() {
                                let delta = ModelUsageDelta::addition(after);
                                enqueue_model_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    after.model.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                        }
                    }

                    let before_provider_contribution = previous_usage
                        .as_ref()
                        .and_then(provider_api_key_usage_contribution);
                    let after_provider_contribution = provider_api_key_usage_contribution(&stored);
                    match (
                        before_provider_contribution.as_ref(),
                        after_provider_contribution.as_ref(),
                    ) {
                        (Some(before), Some(after)) if before.key_id == after.key_id => {
                            let delta = ProviderApiKeyUsageDelta::between(before, after);
                            enqueue_provider_api_key_usage_delta_in_tx(
                                tx,
                                &usage.request_id,
                                before.key_id.as_str(),
                                &delta,
                            )
                            .await?;
                        }
                        _ => {
                            if let Some(before) = before_provider_contribution.as_ref() {
                                let delta = ProviderApiKeyUsageDelta::removal(before);
                                enqueue_provider_api_key_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    before.key_id.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                            if let Some(after) = after_provider_contribution.as_ref() {
                                let delta = ProviderApiKeyUsageDelta::addition(after);
                                enqueue_provider_api_key_usage_delta_in_tx(
                                    tx,
                                    &usage.request_id,
                                    after.key_id.as_str(),
                                    &delta,
                                )
                                .await?;
                            }
                        }
                    }

                    Ok(stored)
                }) as BoxFuture<'_, Result<StoredRequestUsageAudit, DataLayerError>>
            })
            .await
    }

    pub async fn upsert_pending_many(
        &self,
        usages: Vec<UpsertUsageRecord>,
    ) -> Result<(), DataLayerError> {
        if usages.is_empty() {
            return Ok(());
        }

        let (batch_rows, mut fallback_rows) = prepare_usage_in_background(move || {
            let mut request_id_counts = BTreeMap::<String, usize>::new();
            for usage in &usages {
                *request_id_counts
                    .entry(usage.request_id.clone())
                    .or_default() += 1;
            }

            // Duplicate request IDs must retain the caller's exact sequential merge order.
            let mut batch_rows = Vec::<(usize, PreparedPendingUsage)>::new();
            let mut fallback_rows = Vec::<(usize, UpsertUsageRecord)>::new();
            for (sequence, usage) in usages.into_iter().enumerate() {
                let duplicate = request_id_counts
                    .get(&usage.request_id)
                    .copied()
                    .unwrap_or_default()
                    > 1;
                let original_usage = duplicate.then(|| usage.clone());
                let prepared = PreparedPendingUsage::try_from_usage(usage)?;
                if let Some(original_usage) = original_usage {
                    // Preserve capture markers for the canonical fallback, including validation
                    // of every row before starting the batch transaction.
                    fallback_rows.push((sequence, original_usage));
                } else {
                    batch_rows.push((sequence, prepared));
                }
            }
            Ok((batch_rows, fallback_rows))
        })
        .await?;

        let mut inserted_request_ids = BTreeSet::<String>::new();
        if !batch_rows.is_empty() {
            let mut tx = self.pool.begin().await.map_postgres_err()?;
            let request_ids = batch_rows
                .iter()
                .map(|(_, row)| row.usage.request_id.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            lock_usage_request_ids_in_tx(&mut tx, &request_ids).await?;
            for chunk in batch_rows.chunks(PENDING_USAGE_BATCH_SIZE) {
                let rows = chunk.iter().map(|(_, row)| row).collect::<Vec<_>>();
                let inserted = Self::insert_pending_usage_batch(&mut tx, &rows).await?;
                if inserted.is_empty() {
                    continue;
                }
                let chunk_inserted_ids = inserted
                    .iter()
                    .map(|row| row.request_id.as_str())
                    .collect::<BTreeSet<_>>();
                let inserted_rows = rows
                    .into_iter()
                    .filter(|row| chunk_inserted_ids.contains(row.usage.request_id.as_str()))
                    .collect::<Vec<_>>();

                Self::insert_pending_usage_body_blobs_batch(&mut tx, &inserted_rows).await?;
                Self::insert_pending_usage_http_audits_batch(&mut tx, &inserted_rows).await?;
                Self::insert_pending_usage_routing_snapshots_batch(&mut tx, &inserted_rows).await?;
                Self::insert_pending_usage_settlement_snapshots_batch(&mut tx, &inserted_rows)
                    .await?;
                Self::insert_pending_usage_counter_deltas_batch(&mut tx, &inserted).await?;

                inserted_request_ids.extend(inserted.into_iter().map(|row| row.request_id));
            }
            tx.commit().await.map_postgres_err()?;
        }

        // ON CONFLICT is intentionally DO NOTHING: an existing row can be streaming, terminal, or
        // settled and therefore needs every guard in the canonical upsert transaction. Retrying
        // those rare rows here avoids maintaining a second conflict-merge implementation.
        for (sequence, row) in batch_rows {
            if !inserted_request_ids.contains(&row.usage.request_id) {
                fallback_rows.push((sequence, row.usage));
            }
        }
        fallback_rows.sort_by_key(|(sequence, _)| *sequence);
        for (_, usage) in fallback_rows {
            self.upsert(usage).await?;
        }

        Ok(())
    }

    pub(super) async fn insert_pending_usage_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedPendingUsage],
    ) -> Result<Vec<InsertedPendingUsage>, DataLayerError> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new(INSERT_PENDING_USAGE_BATCH_PREFIX_SQL);
        builder.push_values(rows, |mut values, row| {
            values
                .push_bind(Uuid::new_v4().to_string())
                .push_bind(row.usage.request_id.clone())
                .push_bind(row.usage.user_id.clone())
                .push_bind(row.usage.api_key_id.clone())
                .push_bind(None::<String>)
                .push_bind(None::<String>)
                .push_bind(row.usage.provider_name.clone())
                .push_bind(row.usage.model.clone())
                .push_bind(row.usage.target_model.clone())
                .push_bind(row.usage.provider_id.clone())
                .push_bind(row.usage.provider_endpoint_id.clone())
                .push_bind(row.usage.provider_api_key_id.clone())
                .push_bind(row.usage.request_type.clone())
                .push_bind(row.usage.api_format.clone())
                .push_bind(row.usage.api_family.clone())
                .push_bind(row.usage.endpoint_kind.clone())
                .push_bind(row.usage.endpoint_api_format.clone())
                .push_bind(row.usage.provider_api_family.clone())
                .push_bind(row.usage.provider_endpoint_kind.clone())
                .push_bind(row.usage.is_stream.unwrap_or(false))
                .push("COALESCE(CASE WHEN (CAST(")
                .push_bind_unseparated(row.prepared.request_metadata_json.clone())
                .push_unseparated(
                    " AS json)->>'upstream_is_stream') IN ('true', 'false') THEN (CAST(",
                )
                .push_bind_unseparated(row.prepared.request_metadata_json.clone())
                .push_unseparated(" AS json)->>'upstream_is_stream')::boolean ELSE NULL END, ")
                .push_bind_unseparated(row.usage.is_stream.unwrap_or(false))
                .push_unseparated(")")
                .push_bind(row.input_tokens)
                .push_bind(row.output_tokens)
                .push_bind(row.total_tokens)
                .push_bind(row.input_output_total_tokens)
                .push_bind(row.input_context_tokens)
                .push_bind(row.cache_creation_input_tokens)
                .push_bind(row.cache_creation_ephemeral_5m_input_tokens)
                .push_bind(row.cache_creation_ephemeral_1h_input_tokens)
                .push_bind(row.cache_read_input_tokens)
                .push_bind(row.usage.cache_creation_cost_usd.unwrap_or_default())
                .push_bind(row.usage.cache_read_cost_usd)
                .push_bind(0.0_f64)
                .push_bind(row.usage.total_cost_usd.unwrap_or_default())
                .push_bind(row.usage.actual_total_cost_usd)
                .push_bind(row.usage.status_code.map(i32::from))
                .push_bind(row.usage.error_message.clone())
                .push_bind(row.usage.error_category.clone())
                .push_bind(row.response_time_ms)
                .push_bind(row.first_byte_time_ms)
                .push_bind(row.usage.status.clone())
                .push_bind(row.usage.billing_status.clone())
                .push("CAST(NULL AS json)")
                .push("CAST(")
                .push_bind_unseparated(row.prepared.request_body_storage.inline_json.clone())
                .push_unseparated(" AS json)")
                .push_bind(None::<Vec<u8>>)
                .push("CAST(NULL AS json)")
                .push("CAST(")
                .push_bind_unseparated(
                    row.prepared
                        .provider_request_body_storage
                        .inline_json
                        .clone(),
                )
                .push_unseparated(" AS json)")
                .push_bind(None::<Vec<u8>>)
                .push("CAST(NULL AS json)")
                .push("CAST(")
                .push_bind_unseparated(row.prepared.response_body_storage.inline_json.clone())
                .push_unseparated(" AS json)")
                .push_bind(None::<Vec<u8>>)
                .push("CAST(NULL AS json)")
                .push("CAST(")
                .push_bind_unseparated(
                    row.prepared
                        .client_response_body_storage
                        .inline_json
                        .clone(),
                )
                .push_unseparated(" AS json)")
                .push_bind(None::<Vec<u8>>)
                .push("CAST(")
                .push_bind_unseparated(row.prepared.request_metadata_json.clone())
                .push_unseparated(" AS json)")
                .push("CASE WHEN ")
                .push_bind_unseparated(row.finalized_at_unix_secs)
                .push_unseparated("::double precision IS NULL THEN NULL ELSE TO_TIMESTAMP(")
                .push_bind_unseparated(row.finalized_at_unix_secs)
                .push_unseparated("::double precision) END")
                .push("COALESCE(TO_TIMESTAMP(")
                .push_bind_unseparated(row.created_at_unix_ms)
                .push_unseparated("::double precision), NOW())")
                .push("COALESCE(NULLIF(")
                .push_bind_unseparated(row.updated_at_unix_secs)
                .push_unseparated("::bigint, 0), CAST(EXTRACT(EPOCH FROM COALESCE(TO_TIMESTAMP(")
                .push_bind_unseparated(row.created_at_unix_ms)
                .push_unseparated("::double precision), NOW())) AS BIGINT))");
        });
        builder.push(
            r#"
ON CONFLICT (request_id) DO NOTHING
RETURNING
  request_id,
  provider_api_key_id,
  CAST(EXTRACT(EPOCH FROM created_at) AS BIGINT) AS created_at_unix_secs
"#,
        );

        let rows = builder
            .build()
            .fetch_all(&mut **tx)
            .await
            .map_postgres_err()?;
        rows.into_iter()
            .map(|row| {
                let created_at_unix_secs = row
                    .try_get::<i64, _>("created_at_unix_secs")
                    .map_postgres_err()?;
                Ok(InsertedPendingUsage {
                    request_id: row.try_get("request_id").map_postgres_err()?,
                    provider_api_key_id: row.try_get("provider_api_key_id").map_postgres_err()?,
                    created_at_unix_secs: u64::try_from(created_at_unix_secs).map_err(|_| {
                        DataLayerError::UnexpectedValue(format!(
                            "pending usage created_at is negative: {created_at_unix_secs}"
                        ))
                    })?,
                })
            })
            .collect()
    }

    pub(super) async fn insert_pending_usage_body_blobs_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedPendingUsage],
    ) -> Result<(), DataLayerError> {
        let mut blobs = Vec::<(String, String, &'static str, Vec<u8>)>::new();
        for row in rows {
            for (field, storage) in [
                (
                    UsageBodyField::RequestBody,
                    &row.prepared.request_body_storage,
                ),
                (
                    UsageBodyField::ProviderRequestBody,
                    &row.prepared.provider_request_body_storage,
                ),
                (
                    UsageBodyField::ResponseBody,
                    &row.prepared.response_body_storage,
                ),
                (
                    UsageBodyField::ClientResponseBody,
                    &row.prepared.client_response_body_storage,
                ),
            ] {
                if let Some(payload) = storage.detached_blob_bytes.as_ref() {
                    blobs.push((
                        usage_body_ref(&row.usage.request_id, field),
                        row.usage.request_id.clone(),
                        field.as_storage_field(),
                        payload.clone(),
                    ));
                }
            }
        }
        if blobs.is_empty() {
            return Ok(());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            "INSERT INTO usage_body_blobs (body_ref, request_id, body_field, payload_gzip) ",
        );
        builder.push_values(&blobs, |mut values, row| {
            values
                .push_bind(row.0.clone())
                .push_bind(row.1.clone())
                .push_bind(row.2)
                .push_bind(row.3.clone());
        });
        builder.push(
            " ON CONFLICT (body_ref) DO UPDATE SET payload_gzip = EXCLUDED.payload_gzip, updated_at = NOW()",
        );
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
        Ok(())
    }

    pub(super) async fn insert_pending_usage_http_audits_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedPendingUsage],
    ) -> Result<(), DataLayerError> {
        let rows = rows
            .iter()
            .copied()
            .filter(|row| {
                row.prepared.request_headers_json.is_some()
                    || row.prepared.provider_request_headers_json.is_some()
                    || row.prepared.response_headers_json.is_some()
                    || row.prepared.client_response_headers_json.is_some()
                    || row.prepared.http_audit_refs.any_present()
                    || row.prepared.http_audit_states.any_present()
                    || row.prepared.http_audit_capture_mode != "none"
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Ok(());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"INSERT INTO usage_http_audits (
request_id, request_headers, provider_request_headers, response_headers,
client_response_headers, request_body_ref, provider_request_body_ref,
response_body_ref, client_response_body_ref, request_body_state,
provider_request_body_state, response_body_state, client_response_body_state,
body_capture_mode
) "#,
        );
        builder.push_values(&rows, |mut values, row| {
            values
                .push_bind(row.usage.request_id.clone())
                .push("CAST(")
                .push_bind_unseparated(row.prepared.request_headers_json.clone())
                .push_unseparated(" AS json)")
                .push("CAST(")
                .push_bind_unseparated(row.prepared.provider_request_headers_json.clone())
                .push_unseparated(" AS json)")
                .push("CAST(")
                .push_bind_unseparated(row.prepared.response_headers_json.clone())
                .push_unseparated(" AS json)")
                .push("CAST(")
                .push_bind_unseparated(row.prepared.client_response_headers_json.clone())
                .push_unseparated(" AS json)")
                .push_bind(row.prepared.http_audit_refs.request_body_ref.clone())
                .push_bind(
                    row.prepared
                        .http_audit_refs
                        .provider_request_body_ref
                        .clone(),
                )
                .push_bind(row.prepared.http_audit_refs.response_body_ref.clone())
                .push_bind(
                    row.prepared
                        .http_audit_refs
                        .client_response_body_ref
                        .clone(),
                )
                .push_bind(usage_body_capture_state_bind_text(
                    row.prepared.http_audit_states.request_body_state,
                ))
                .push_bind(usage_body_capture_state_bind_text(
                    row.prepared.http_audit_states.provider_request_body_state,
                ))
                .push_bind(usage_body_capture_state_bind_text(
                    row.prepared.http_audit_states.response_body_state,
                ))
                .push_bind(usage_body_capture_state_bind_text(
                    row.prepared.http_audit_states.client_response_body_state,
                ))
                .push_bind(row.prepared.http_audit_capture_mode);
        });
        builder.push(
            r#"
ON CONFLICT (request_id) DO UPDATE SET
  request_headers = COALESCE(EXCLUDED.request_headers, usage_http_audits.request_headers),
  provider_request_headers = COALESCE(EXCLUDED.provider_request_headers, usage_http_audits.provider_request_headers),
  response_headers = COALESCE(EXCLUDED.response_headers, usage_http_audits.response_headers),
  client_response_headers = COALESCE(EXCLUDED.client_response_headers, usage_http_audits.client_response_headers),
  request_body_ref = CASE WHEN EXCLUDED.request_body_state = 'none' THEN NULL ELSE COALESCE(EXCLUDED.request_body_ref, usage_http_audits.request_body_ref) END,
  provider_request_body_ref = CASE WHEN EXCLUDED.provider_request_body_state = 'none' THEN NULL ELSE COALESCE(EXCLUDED.provider_request_body_ref, usage_http_audits.provider_request_body_ref) END,
  response_body_ref = CASE WHEN EXCLUDED.response_body_state = 'none' THEN NULL ELSE COALESCE(EXCLUDED.response_body_ref, usage_http_audits.response_body_ref) END,
  client_response_body_ref = CASE WHEN EXCLUDED.client_response_body_state = 'none' THEN NULL ELSE COALESCE(EXCLUDED.client_response_body_ref, usage_http_audits.client_response_body_ref) END,
  request_body_state = COALESCE(EXCLUDED.request_body_state, usage_http_audits.request_body_state),
  provider_request_body_state = COALESCE(EXCLUDED.provider_request_body_state, usage_http_audits.provider_request_body_state),
  response_body_state = COALESCE(EXCLUDED.response_body_state, usage_http_audits.response_body_state),
  client_response_body_state = COALESCE(EXCLUDED.client_response_body_state, usage_http_audits.client_response_body_state),
  body_capture_mode = CASE
    WHEN EXCLUDED.body_capture_mode = 'none' AND (
      EXCLUDED.request_body_state = 'none' OR EXCLUDED.provider_request_body_state = 'none'
      OR EXCLUDED.response_body_state = 'none' OR EXCLUDED.client_response_body_state = 'none'
    ) THEN 'none'
    ELSE COALESCE(NULLIF(EXCLUDED.body_capture_mode, 'none'), usage_http_audits.body_capture_mode, 'none')
  END,
  updated_at = NOW()
"#,
        );
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
        Ok(())
    }

    pub(super) async fn insert_pending_usage_routing_snapshots_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedPendingUsage],
    ) -> Result<(), DataLayerError> {
        let rows = rows
            .iter()
            .copied()
            .filter(|row| row.prepared.routing_snapshot.any_present())
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Ok(());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"INSERT INTO usage_routing_snapshots (
request_id, candidate_id, candidate_index, key_name, planner_kind, route_family,
route_kind, execution_path, local_execution_runtime_miss_reason,
selected_provider_id, selected_endpoint_id, selected_provider_api_key_id
) "#,
        );
        builder.push_values(&rows, |mut values, row| {
            let snapshot = &row.prepared.routing_snapshot;
            values
                .push_bind(row.usage.request_id.clone())
                .push_bind(snapshot.candidate_id.clone())
                .push_bind(row.routing_candidate_index)
                .push_bind(snapshot.key_name.clone())
                .push_bind(snapshot.planner_kind.clone())
                .push_bind(snapshot.route_family.clone())
                .push_bind(snapshot.route_kind.clone())
                .push_bind(snapshot.execution_path.clone())
                .push_bind(snapshot.local_execution_runtime_miss_reason.clone())
                .push_bind(snapshot.selected_provider_id.clone())
                .push_bind(snapshot.selected_endpoint_id.clone())
                .push_bind(snapshot.selected_provider_api_key_id.clone());
        });
        builder.push(
            r#"
ON CONFLICT (request_id) DO UPDATE SET
  candidate_id = COALESCE(EXCLUDED.candidate_id, usage_routing_snapshots.candidate_id),
  candidate_index = COALESCE(EXCLUDED.candidate_index, usage_routing_snapshots.candidate_index),
  key_name = COALESCE(EXCLUDED.key_name, usage_routing_snapshots.key_name),
  planner_kind = COALESCE(EXCLUDED.planner_kind, usage_routing_snapshots.planner_kind),
  route_family = COALESCE(EXCLUDED.route_family, usage_routing_snapshots.route_family),
  route_kind = COALESCE(EXCLUDED.route_kind, usage_routing_snapshots.route_kind),
  execution_path = COALESCE(EXCLUDED.execution_path, usage_routing_snapshots.execution_path),
  local_execution_runtime_miss_reason = COALESCE(EXCLUDED.local_execution_runtime_miss_reason, usage_routing_snapshots.local_execution_runtime_miss_reason),
  selected_provider_id = COALESCE(EXCLUDED.selected_provider_id, usage_routing_snapshots.selected_provider_id),
  selected_endpoint_id = COALESCE(EXCLUDED.selected_endpoint_id, usage_routing_snapshots.selected_endpoint_id),
  selected_provider_api_key_id = COALESCE(EXCLUDED.selected_provider_api_key_id, usage_routing_snapshots.selected_provider_api_key_id),
  updated_at = NOW()
"#,
        );
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
        Ok(())
    }

    pub(super) async fn insert_pending_usage_settlement_snapshots_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedPendingUsage],
    ) -> Result<(), DataLayerError> {
        let rows = rows
            .iter()
            .copied()
            .filter(|row| row.prepared.settlement_pricing_snapshot.any_present())
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Ok(());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"INSERT INTO usage_settlement_snapshots (
request_id, billing_status, billing_snapshot_schema_version, billing_snapshot_status,
settlement_snapshot_schema_version, settlement_snapshot, billing_dimensions,
billing_input_tokens, billing_effective_input_tokens, billing_output_tokens,
billing_cache_creation_tokens, billing_cache_creation_5m_tokens,
billing_cache_creation_1h_tokens, billing_cache_read_tokens,
billing_total_input_context, billing_cache_creation_cost_usd,
billing_cache_read_cost_usd, billing_total_cost_usd, billing_actual_total_cost_usd,
billing_pricing_source, billing_rule_id, billing_rule_version, rate_multiplier,
input_price_per_1m, output_price_per_1m,
cache_creation_price_per_1m, cache_read_price_per_1m, price_per_request
) "#,
        );
        builder.push_values(&rows, |mut values, row| {
            let snapshot = &row.prepared.settlement_pricing_snapshot;
            values
                .push_bind(row.usage.request_id.clone())
                .push_bind(
                    snapshot
                        .billing_status
                        .clone()
                        .unwrap_or_else(|| "pending".to_string()),
                )
                .push_bind(snapshot.billing_snapshot_schema_version.clone())
                .push_bind(snapshot.billing_snapshot_status.clone())
                .push_bind(snapshot.settlement_snapshot_schema_version.clone())
                .push_bind(snapshot.settlement_snapshot.clone())
                .push_bind(snapshot.billing_dimensions.clone())
                .push_bind(snapshot.billing_input_tokens)
                .push_bind(snapshot.billing_effective_input_tokens)
                .push_bind(snapshot.billing_output_tokens)
                .push_bind(snapshot.billing_cache_creation_tokens)
                .push_bind(snapshot.billing_cache_creation_5m_tokens)
                .push_bind(snapshot.billing_cache_creation_1h_tokens)
                .push_bind(snapshot.billing_cache_read_tokens)
                .push_bind(snapshot.billing_total_input_context)
                .push_bind(snapshot.billing_cache_creation_cost_usd)
                .push_bind(snapshot.billing_cache_read_cost_usd)
                .push_bind(snapshot.billing_total_cost_usd)
                .push_bind(snapshot.billing_actual_total_cost_usd)
                .push_bind(snapshot.billing_pricing_source.clone())
                .push_bind(snapshot.billing_rule_id.clone())
                .push_bind(snapshot.billing_rule_version.clone())
                .push_bind(snapshot.rate_multiplier)
                .push_bind(snapshot.input_price_per_1m)
                .push_bind(snapshot.output_price_per_1m)
                .push_bind(snapshot.cache_creation_price_per_1m)
                .push_bind(snapshot.cache_read_price_per_1m)
                .push_bind(snapshot.price_per_request);
        });
        builder.push(
            r#"
ON CONFLICT (request_id) DO UPDATE SET
  billing_status = usage_settlement_snapshots.billing_status,
  billing_snapshot_schema_version = COALESCE(EXCLUDED.billing_snapshot_schema_version, usage_settlement_snapshots.billing_snapshot_schema_version),
  billing_snapshot_status = COALESCE(EXCLUDED.billing_snapshot_status, usage_settlement_snapshots.billing_snapshot_status),
  settlement_snapshot_schema_version = COALESCE(EXCLUDED.settlement_snapshot_schema_version, usage_settlement_snapshots.settlement_snapshot_schema_version),
  settlement_snapshot = COALESCE(EXCLUDED.settlement_snapshot, usage_settlement_snapshots.settlement_snapshot),
  billing_dimensions = COALESCE(EXCLUDED.billing_dimensions, usage_settlement_snapshots.billing_dimensions),
  billing_input_tokens = COALESCE(EXCLUDED.billing_input_tokens, usage_settlement_snapshots.billing_input_tokens),
  billing_effective_input_tokens = COALESCE(EXCLUDED.billing_effective_input_tokens, usage_settlement_snapshots.billing_effective_input_tokens),
  billing_output_tokens = COALESCE(EXCLUDED.billing_output_tokens, usage_settlement_snapshots.billing_output_tokens),
  billing_cache_creation_tokens = COALESCE(EXCLUDED.billing_cache_creation_tokens, usage_settlement_snapshots.billing_cache_creation_tokens),
  billing_cache_creation_5m_tokens = COALESCE(EXCLUDED.billing_cache_creation_5m_tokens, usage_settlement_snapshots.billing_cache_creation_5m_tokens),
  billing_cache_creation_1h_tokens = COALESCE(EXCLUDED.billing_cache_creation_1h_tokens, usage_settlement_snapshots.billing_cache_creation_1h_tokens),
  billing_cache_read_tokens = COALESCE(EXCLUDED.billing_cache_read_tokens, usage_settlement_snapshots.billing_cache_read_tokens),
  billing_total_input_context = COALESCE(EXCLUDED.billing_total_input_context, usage_settlement_snapshots.billing_total_input_context),
  billing_cache_creation_cost_usd = COALESCE(EXCLUDED.billing_cache_creation_cost_usd, usage_settlement_snapshots.billing_cache_creation_cost_usd),
  billing_cache_read_cost_usd = COALESCE(EXCLUDED.billing_cache_read_cost_usd, usage_settlement_snapshots.billing_cache_read_cost_usd),
  billing_total_cost_usd = COALESCE(EXCLUDED.billing_total_cost_usd, usage_settlement_snapshots.billing_total_cost_usd),
  billing_actual_total_cost_usd = COALESCE(EXCLUDED.billing_actual_total_cost_usd, usage_settlement_snapshots.billing_actual_total_cost_usd),
  billing_pricing_source = COALESCE(EXCLUDED.billing_pricing_source, usage_settlement_snapshots.billing_pricing_source),
  billing_rule_id = COALESCE(EXCLUDED.billing_rule_id, usage_settlement_snapshots.billing_rule_id),
  billing_rule_version = COALESCE(EXCLUDED.billing_rule_version, usage_settlement_snapshots.billing_rule_version),
  rate_multiplier = COALESCE(EXCLUDED.rate_multiplier, usage_settlement_snapshots.rate_multiplier),
  input_price_per_1m = COALESCE(EXCLUDED.input_price_per_1m, usage_settlement_snapshots.input_price_per_1m),
  output_price_per_1m = COALESCE(EXCLUDED.output_price_per_1m, usage_settlement_snapshots.output_price_per_1m),
  cache_creation_price_per_1m = COALESCE(EXCLUDED.cache_creation_price_per_1m, usage_settlement_snapshots.cache_creation_price_per_1m),
  cache_read_price_per_1m = COALESCE(EXCLUDED.cache_read_price_per_1m, usage_settlement_snapshots.cache_read_price_per_1m),
  price_per_request = COALESCE(EXCLUDED.price_per_request, usage_settlement_snapshots.price_per_request),
  updated_at = NOW()
"#,
        );
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
        Ok(())
    }

    pub(super) async fn insert_pending_usage_counter_deltas_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[InsertedPendingUsage],
    ) -> Result<(), DataLayerError> {
        let rows = rows
            .iter()
            .filter(|row| {
                row.provider_api_key_id
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Ok(());
        }

        let mut builder = QueryBuilder::<Postgres>::new(
            r#"INSERT INTO usage_counter_deltas (
id, request_id, kind, target_id, request_count_delta, total_requests_delta,
success_count_delta, error_count_delta,
total_tokens_delta, total_cost_usd_delta, total_response_time_ms_delta,
last_used_at_unix_secs, last_used_ip, candidate_last_used_at_unix_secs,
removed_last_used_at_unix_secs, usage_created_at_unix_secs
) "#,
        );
        builder.push_values(&rows, |mut values, row| {
            let created_at_unix_secs = i64::try_from(row.created_at_unix_secs).unwrap_or(i64::MAX);
            values
                .push_bind(Uuid::new_v4().to_string())
                .push_bind(row.request_id.clone())
                .push_bind(USAGE_COUNTER_KIND_PROVIDER_API_KEY)
                .push_bind(
                    row.provider_api_key_id
                        .as_deref()
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                )
                .push_bind(1_i64)
                .push_bind(0_i64)
                .push_bind(0_i64)
                .push_bind(0_i64)
                .push_bind(0_i64)
                .push_bind(0.0_f64)
                .push_bind(0_i64)
                .push_bind(None::<i64>)
                .push_bind(None::<String>)
                .push_bind(Some(created_at_unix_secs))
                .push_bind(None::<i64>)
                .push_bind(Some(created_at_unix_secs));
        });
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_postgres_err()?;
        Ok(())
    }

    pub async fn upsert_first_byte(&self, usage: UpsertUsageRecord) -> Result<(), DataLayerError> {
        usage.validate()?;
        if usage.status != "streaming" || usage.billing_status != "pending" {
            return Err(DataLayerError::InvalidInput(
                "first-byte usage upsert requires streaming status with pending billing"
                    .to_string(),
            ));
        }

        let usage = sanitize_usage_for_persistence(usage);
        let request_metadata_json = json_bind_text(usage.request_metadata.as_ref())?;
        let response_time_ms = usage.response_time_ms.map(to_i32).transpose()?;
        let first_byte_time_ms = usage.first_byte_time_ms.map(to_i32).transpose()?;
        let updated_at_unix_secs = i64::try_from(usage.updated_at_unix_secs).map_err(|_| {
            DataLayerError::InvalidInput(format!(
                "usage.updated_at_unix_secs out of range: {}",
                usage.updated_at_unix_secs
            ))
        })?;

        let mut tx = self.pool.begin().await.map_postgres_err()?;
        let request_ids = vec![usage.request_id.clone()];
        let mut before =
            lock_and_find_usage_provider_contributions_in_tx(&mut tx, &request_ids).await?;
        let before = before.remove(&usage.request_id);
        let stored = sqlx::query(UPSERT_FIRST_BYTE_SQL)
            .bind(Uuid::new_v4().to_string())
            .bind(&usage.request_id)
            .bind(&usage.user_id)
            .bind(&usage.api_key_id)
            .bind(&usage.provider_name)
            .bind(&usage.model)
            .bind(&usage.target_model)
            .bind(&usage.provider_id)
            .bind(&usage.provider_endpoint_id)
            .bind(&usage.provider_api_key_id)
            .bind(&usage.request_type)
            .bind(&usage.api_format)
            .bind(&usage.api_family)
            .bind(&usage.endpoint_kind)
            .bind(&usage.endpoint_api_format)
            .bind(&usage.provider_api_family)
            .bind(&usage.provider_endpoint_kind)
            .bind(usage.status_code.map(i32::from))
            .bind(response_time_ms)
            .bind(first_byte_time_ms)
            .bind(&request_metadata_json)
            .bind(usage.created_at_unix_ms.map(|value| value as f64))
            .bind(updated_at_unix_secs)
            .fetch_optional(&mut *tx)
            .await
            .map_postgres_err()?;
        if let Some(stored) = stored {
            let after = map_inserted_pending_usage(stored, "first-byte usage")?;
            enqueue_first_byte_provider_contribution_transition_in_tx(
                &mut tx,
                before.as_ref(),
                &after,
            )
            .await?;
        }
        tx.commit().await.map_postgres_err()?;
        Ok(())
    }

    pub async fn upsert_first_byte_many(
        &self,
        usages: Vec<UpsertUsageRecord>,
    ) -> Result<(), DataLayerError> {
        if usages.is_empty() {
            return Ok(());
        }

        // PostgreSQL rejects a multi-row UPSERT when the same conflict key occurs twice in one
        // statement. Preserve exact single-row merge semantics by replaying duplicate IDs in the
        // caller's input order; the normal unique-ID hot path remains batched.
        let (batch_rows, mut fallback_rows) = partition_first_byte_usages(usages)?;

        if !batch_rows.is_empty() {
            let request_ids = batch_rows
                .iter()
                .map(|row| row.usage.request_id.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let mut tx = self.pool.begin().await.map_postgres_err()?;
            let before =
                lock_and_find_usage_provider_contributions_in_tx(&mut tx, &request_ids).await?;
            let mut updated = Vec::new();
            for chunk in batch_rows.iter().collect::<Vec<_>>().chunks(128) {
                updated.extend(Self::execute_first_byte_batch(&mut tx, chunk).await?);
            }
            let counter_deltas =
                prepare_first_byte_provider_contribution_transitions(&before, &updated)?;
            insert_usage_counter_deltas_batch_in_tx(&mut tx, &counter_deltas).await?;
            tx.commit().await.map_postgres_err()?;
        }

        fallback_rows.sort_by_key(|(sequence, _)| *sequence);
        for (_, usage) in fallback_rows {
            self.upsert_first_byte(usage).await?;
        }
        Ok(())
    }

    pub(super) async fn execute_first_byte_batch(
        tx: &mut sqlx::Transaction<'_, Postgres>,
        rows: &[&PreparedFirstByteUsage],
    ) -> Result<Vec<InsertedPendingUsage>, DataLayerError> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::<Postgres>::new(UPSERT_FIRST_BYTE_BATCH_PREFIX_SQL);
        builder.push_values(rows, |mut values, row| {
            values
                .push_bind(Uuid::new_v4().to_string())
                .push_bind(row.usage.request_id.clone())
                .push_bind(row.usage.user_id.clone())
                .push_bind(row.usage.api_key_id.clone())
                .push_bind(row.usage.provider_name.clone())
                .push_bind(row.usage.model.clone())
                .push_bind(row.usage.target_model.clone())
                .push_bind(row.usage.provider_id.clone())
                .push_bind(row.usage.provider_endpoint_id.clone())
                .push_bind(row.usage.provider_api_key_id.clone())
                .push_bind(row.usage.request_type.clone())
                .push_bind(row.usage.api_format.clone())
                .push_bind(row.usage.api_family.clone())
                .push_bind(row.usage.endpoint_kind.clone())
                .push_bind(row.usage.endpoint_api_format.clone())
                .push_bind(row.usage.provider_api_family.clone())
                .push_bind(row.usage.provider_endpoint_kind.clone())
                .push("TRUE")
                .push("COALESCE(CASE WHEN (CAST(")
                .push_bind_unseparated(row.request_metadata_json.clone())
                .push_unseparated(
                    " AS json)->>'upstream_is_stream') IN ('true', 'false') THEN (CAST(",
                )
                .push_bind_unseparated(row.request_metadata_json.clone())
                .push_unseparated(" AS json)->>'upstream_is_stream')::boolean ELSE NULL END, TRUE)")
                .push_bind(row.usage.status_code.map(i32::from))
                .push_bind(row.response_time_ms)
                .push_bind(row.first_byte_time_ms)
                .push("'streaming'")
                .push("'pending'")
                .push("CAST(")
                .push_bind_unseparated(row.request_metadata_json.clone())
                .push_unseparated(" AS json)")
                .push("COALESCE(TO_TIMESTAMP(")
                .push_bind_unseparated(row.created_at_unix_ms)
                .push_unseparated("::double precision), NOW())")
                .push("COALESCE(NULLIF(")
                .push_bind_unseparated(row.updated_at_unix_secs)
                .push_unseparated("::bigint, 0), CAST(EXTRACT(EPOCH FROM COALESCE(TO_TIMESTAMP(")
                .push_bind_unseparated(row.created_at_unix_ms)
                .push_unseparated("::double precision), NOW())) AS BIGINT))");
        });
        builder.push(
            r#"
ON CONFLICT (request_id)
DO UPDATE SET
  user_id = COALESCE(EXCLUDED.user_id, "usage".user_id),
  api_key_id = COALESCE(EXCLUDED.api_key_id, "usage".api_key_id),
  provider_name = EXCLUDED.provider_name,
  model = EXCLUDED.model,
  target_model = COALESCE(EXCLUDED.target_model, "usage".target_model),
  provider_id = COALESCE(EXCLUDED.provider_id, "usage".provider_id),
  provider_endpoint_id = COALESCE(EXCLUDED.provider_endpoint_id, "usage".provider_endpoint_id),
  provider_api_key_id = COALESCE(EXCLUDED.provider_api_key_id, "usage".provider_api_key_id),
  request_type = COALESCE(EXCLUDED.request_type, "usage".request_type),
  api_format = COALESCE(EXCLUDED.api_format, "usage".api_format),
  api_family = COALESCE(EXCLUDED.api_family, "usage".api_family),
  endpoint_kind = COALESCE(EXCLUDED.endpoint_kind, "usage".endpoint_kind),
  endpoint_api_format = COALESCE(EXCLUDED.endpoint_api_format, "usage".endpoint_api_format),
  provider_api_family = COALESCE(EXCLUDED.provider_api_family, "usage".provider_api_family),
  provider_endpoint_kind = COALESCE(EXCLUDED.provider_endpoint_kind, "usage".provider_endpoint_kind)
"#,
        );
        builder.push(
            r#",
  is_stream = TRUE,
  upstream_is_stream = COALESCE(
    CASE
      WHEN (EXCLUDED.request_metadata->>'upstream_is_stream') IN ('true', 'false')
      THEN (EXCLUDED.request_metadata->>'upstream_is_stream')::boolean
      ELSE NULL
    END,
    "usage".upstream_is_stream,
    "usage".is_stream,
    TRUE
  ),
  status_code = COALESCE(EXCLUDED.status_code, "usage".status_code),
  response_time_ms = CASE
    WHEN EXCLUDED.response_time_ms IS NULL OR EXCLUDED.response_time_ms = 0
      THEN "usage".response_time_ms
    ELSE EXCLUDED.response_time_ms
  END,
  first_byte_time_ms = CASE
    WHEN "usage".first_byte_time_ms IS NOT NULL AND "usage".first_byte_time_ms <> 0
      THEN "usage".first_byte_time_ms
    WHEN EXCLUDED.first_byte_time_ms IS NULL OR EXCLUDED.first_byte_time_ms = 0
      THEN "usage".first_byte_time_ms
    ELSE EXCLUDED.first_byte_time_ms
  END,
  status = 'streaming',
  request_metadata = COALESCE("usage".request_metadata, EXCLUDED.request_metadata),
  updated_at_unix_secs = GREATEST(
    COALESCE(NULLIF("usage".updated_at_unix_secs, 0), 0),
    COALESCE(NULLIF(EXCLUDED.updated_at_unix_secs, 0), 0),
    CAST(EXTRACT(EPOCH FROM "usage".created_at) AS BIGINT)
  )
  WHERE "usage".billing_status = 'pending'
  AND "usage".status IN ('pending', 'streaming')
  AND "usage".finalized_at IS NULL
  AND EXCLUDED.updated_at_unix_secs >= COALESCE(
    NULLIF("usage".updated_at_unix_secs, 0),
    CAST(EXTRACT(EPOCH FROM "usage".created_at) AS BIGINT)
  )
RETURNING
  request_id,
  provider_api_key_id,
  CAST(EXTRACT(EPOCH FROM created_at) AS BIGINT) AS created_at_unix_secs
"#,
        );
        builder
            .build()
            .fetch_all(&mut **tx)
            .await
            .map_postgres_err()?
            .into_iter()
            .map(|row| map_inserted_pending_usage(row, "first-byte usage"))
            .collect()
    }
}
