//! Usage record lookups, listings and request/response body resolution.

use super::*;

impl SqlxUsageReadRepository {
    pub async fn find_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        let row = sqlx::query(FIND_BY_REQUEST_ID_SQL)
            .bind(request_id)
            .fetch_optional(&self.pool)
            .await
            .map_postgres_err()?;
        let usage = row
            .as_ref()
            .map(|row| map_usage_row(row, true))
            .transpose()?;
        match usage {
            Some(usage) => self.hydrate_usage_body_refs(usage).await.map(Some),
            None => Ok(None),
        }
    }

    pub async fn find_by_request_id_shallow(
        &self,
        request_id: &str,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        let sql = shallow_usage_body_projection_sql(FIND_BY_REQUEST_ID_SQL);
        let row = sqlx::query(&sql)
            .bind(request_id)
            .fetch_optional(&self.pool)
            .await
            .map_postgres_err()?;
        row.as_ref()
            .map(|row| map_usage_row(row, false))
            .transpose()
    }

    pub async fn find_by_id(
        &self,
        id: &str,
    ) -> Result<Option<StoredRequestUsageAudit>, DataLayerError> {
        let sql = FIND_BY_REQUEST_ID_SQL.replacen(
            "WHERE \"usage\".request_id = $1",
            "WHERE \"usage\".id = $1",
            1,
        );
        let row = sqlx::query(&sql)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_postgres_err()?;
        row.as_ref()
            .map(|row| map_usage_row(row, false))
            .transpose()
    }

    pub async fn list_by_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let sql = FIND_BY_REQUEST_ID_SQL.replacen(
            "WHERE \"usage\".request_id = $1\nLIMIT 1",
            "WHERE \"usage\".id = ANY($1::TEXT[])\nORDER BY \"usage\".created_at DESC, \"usage\".id ASC",
            1,
        );
        let mut rows = sqlx::query(&sql).bind(ids.to_vec()).fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(map_usage_row(&row, false)?);
        }
        Ok(items)
    }

    pub async fn read_body_payload(
        &self,
        body_ref: &str,
    ) -> Result<Option<StoredUsageBodyPayload>, DataLayerError> {
        let json_limit =
            crate::contracts::repository::usage::MAX_DECOMPRESSED_USAGE_JSON_BYTES as i64;
        let encoded_limit = json_limit + 1024 * 1024;
        let Some((request_id, field)) = parse_usage_body_ref(body_ref) else {
            return Ok(None);
        };
        let canonical_ref = usage_body_ref(&request_id, field);
        let row = sqlx::query(FIND_USAGE_BODY_BLOB_BY_REF_SQL)
            .bind(&canonical_ref)
            .bind(&request_id)
            .bind(field.as_storage_field())
            .bind(encoded_limit)
            .fetch_optional(&self.pool)
            .await
            .map_postgres_err()?;
        if let Some(row) = row {
            return row
                .try_get::<Option<Vec<u8>>, _>("payload_gzip")
                .map_postgres_err()?
                .map(|bytes| Some(StoredUsageBodyPayload::Gzip(bytes)))
                .ok_or_else(|| {
                    DataLayerError::UnexpectedValue(format!(
                        "encoded usage json exceeds {encoded_limit} bytes"
                    ))
                });
        }
        let (inline_column, compressed_column) = usage_body_sql_columns(field);
        let row = sqlx::query(&format!(
            "SELECT CASE WHEN octet_length({inline_column}::text) <= $2 THEN {inline_column}::text END AS inline_body, CASE WHEN octet_length({compressed_column}) <= $3 THEN {compressed_column} END AS compressed_body, (COALESCE(octet_length({inline_column}::text) > $2, false) OR ({inline_column} IS NULL AND COALESCE(octet_length({compressed_column}) > $3, false))) AS too_large FROM \"usage\" WHERE request_id = $1 LIMIT 1"
        ))
        .bind(request_id)
        .bind(json_limit)
        .bind(encoded_limit)
        .fetch_optional(&self.pool)
        .await
        .map_postgres_err()?;
        let Some(row) = row else {
            return Ok(None);
        };
        if row.try_get::<bool, _>("too_large").map_postgres_err()? {
            return Err(DataLayerError::UnexpectedValue(
                "encoded usage json exceeds preview limit".to_string(),
            ));
        }
        if let Some(body) = row
            .try_get::<Option<String>, _>("inline_body")
            .map_postgres_err()?
        {
            return Ok(Some(StoredUsageBodyPayload::Json(body.into_bytes())));
        }
        Ok(row
            .try_get::<Option<Vec<u8>>, _>("compressed_body")
            .map_postgres_err()?
            .map(StoredUsageBodyPayload::Gzip))
    }

    pub async fn resolve_body_ref(&self, body_ref: &str) -> Result<Option<Value>, DataLayerError> {
        let Some(payload) = self.read_body_payload(body_ref).await? else {
            return Ok(None);
        };
        decode_usage_body_in_background(move || match payload {
            StoredUsageBodyPayload::Gzip(bytes) => inflate_usage_json_value(&bytes).map(Some),
            StoredUsageBodyPayload::Json(bytes) => {
                let bytes = read_decompressed_usage_json(std::io::Cursor::new(bytes))?;
                serde_json::from_slice(&bytes).map(Some).map_err(|error| {
                    DataLayerError::UnexpectedValue(format!(
                        "failed to parse decompressed usage json: {error}"
                    ))
                })
            }
        })
        .await
    }

    pub(super) async fn hydrate_usage_body_refs(
        &self,
        mut usage: StoredRequestUsageAudit,
    ) -> Result<StoredRequestUsageAudit, DataLayerError> {
        if usage.request_body.is_none() {
            usage.request_body = self
                .resolve_usage_body_ref(&usage, UsageBodyField::RequestBody)
                .await?;
        }
        if usage.provider_request_body.is_none() {
            usage.provider_request_body = self
                .resolve_usage_body_ref(&usage, UsageBodyField::ProviderRequestBody)
                .await?;
        }
        if usage.response_body.is_none() {
            usage.response_body = self
                .resolve_usage_body_ref(&usage, UsageBodyField::ResponseBody)
                .await?;
        }
        if usage.client_response_body.is_none() {
            usage.client_response_body = self
                .resolve_usage_body_ref(&usage, UsageBodyField::ClientResponseBody)
                .await?;
        }
        Ok(usage)
    }

    pub(super) async fn resolve_usage_body_ref(
        &self,
        usage: &StoredRequestUsageAudit,
        field: UsageBodyField,
    ) -> Result<Option<Value>, DataLayerError> {
        let body_ref = usage
            .body_ref(field)
            .and_then(|body_ref| canonical_usage_body_ref_for(body_ref, &usage.request_id, field));
        match body_ref.as_deref() {
            Some(body_ref) => self.resolve_body_ref(body_ref).await,
            None => Ok(None),
        }
    }

    pub(super) fn push_usage_audit_list_filters(
        builder: &mut QueryBuilder<'_, Postgres>,
        has_where: &mut bool,
        query: &UsageAuditListQuery,
    ) {
        if let Some(ts) = query.created_from_unix_secs {
            push_usage_where_ts_gte(builder, has_where, ts);
        }
        if let Some(ts) = query.created_until_unix_secs {
            push_usage_where_ts_lt(builder, has_where, ts);
        }
        push_usage_analytics_drilldown(
            builder,
            has_where,
            UsageAnalyticsDrilldown {
                provider_id: query.provider_id.as_deref(),
                api_key_id: query.api_key_id.as_deref(),
                request_id: query.request_id.as_deref(),
                attribution_kind: query.attribution_kind.as_deref(),
                actor_user_id: query.actor_user_id.as_deref(),
                endpoint_kind: query.endpoint_kind.as_deref(),
                request_type: query.request_type.as_deref(),
                slow_threshold_ms: query.slow_threshold_ms,
                has_format_conversion: query.has_format_conversion,
            },
        );
        for (column, value) in [
            ("\"usage\".user_id", query.user_id.as_deref()),
            ("\"usage\".provider_name", query.provider_name.as_deref()),
            ("\"usage\".model", query.model.as_deref()),
            ("\"usage\".api_format", query.api_format.as_deref()),
        ] {
            push_usage_where_opt_eq(builder, has_where, column, value);
        }
        push_postgres_usage_client_family_filter(
            builder,
            has_where,
            query.client_family.as_deref(),
        );
        push_postgres_usage_exclude_unknown_filter(
            builder,
            has_where,
            query.exclude_unknown_model_or_provider,
        );
        if let Some(statuses) = query.statuses.as_deref().filter(|s| !s.is_empty()) {
            push_postgres_usage_where(builder, has_where);
            builder.push("\"usage\".status IN (");
            let mut separated = builder.separated(", ");
            for status in statuses {
                separated.push_bind(status.to_string());
            }
            separated.push_unseparated(")");
        }
        push_postgres_usage_excluded_status_codes(builder, has_where, &query.exclude_status_codes);
        if let Some(is_stream) = query.is_stream {
            push_postgres_usage_where(builder, has_where);
            builder.push("\"usage\".is_stream = ").push_bind(is_stream);
        }
        push_postgres_usage_websocket_filter(builder, has_where, query.is_websocket);
        if query.error_only {
            push_postgres_usage_where(builder, has_where);
            builder.push(
                "(\"usage\".status = 'failed' \
OR COALESCE(\"usage\".status_code, 0) >= 400 \
OR (\"usage\".error_message IS NOT NULL AND BTRIM(\"usage\".error_message) <> ''))",
            );
        }
    }

    pub(super) fn push_usage_audit_keyword_search_filters(
        builder: &mut QueryBuilder<'_, Postgres>,
        has_where: &mut bool,
        query: &UsageAuditKeywordSearchQuery,
    ) {
        let base = UsageAuditListQuery {
            slow_threshold_ms: query.slow_threshold_ms,
            endpoint_kind: query.endpoint_kind.clone(),
            request_type: query.request_type.clone(),
            has_format_conversion: query.has_format_conversion,
            provider_id: query.provider_id.clone(),
            api_key_id: query.api_key_id.clone(),
            request_id: query.request_id.clone(),
            attribution_kind: query.attribution_kind.clone(),
            actor_user_id: query.actor_user_id.clone(),
            created_from_unix_secs: query.created_from_unix_secs,
            created_until_unix_secs: query.created_until_unix_secs,
            user_id: query.user_id.clone(),
            provider_name: query.provider_name.clone(),
            model: query.model.clone(),
            api_format: query.api_format.clone(),
            client_family: query.client_family.clone(),
            exclude_unknown_model_or_provider: query.exclude_unknown_model_or_provider,
            statuses: query.statuses.clone(),
            exclude_status_codes: query.exclude_status_codes.clone(),
            is_stream: query.is_stream,
            is_websocket: query.is_websocket,
            error_only: query.error_only,
            newest_first: query.newest_first,
            limit: query.limit,
            offset: query.offset,
        };
        Self::push_usage_audit_list_filters(builder, has_where, &base);
        for (index, keyword) in query.keywords.iter().enumerate() {
            let keyword = keyword.trim();
            if keyword.is_empty() {
                continue;
            }
            let pattern = format!("%{}%", keyword.to_ascii_lowercase());
            push_postgres_usage_where(builder, has_where);
            builder
                .push("(LOWER(COALESCE(\"usage\".model, '')) LIKE ")
                .push_bind(pattern.clone())
                .push(" OR LOWER(COALESCE(\"usage\".provider_name, '')) LIKE ")
                .push_bind(pattern.clone());
            if query.auth_user_reader_available {
                if let Some(matched) = query
                    .matched_user_ids_by_keyword
                    .get(index)
                    .filter(|ids| !ids.is_empty())
                {
                    builder.push(" OR \"usage\".user_id IN (");
                    let mut separated = builder.separated(", ");
                    for user_id in matched {
                        separated.push_bind(user_id.clone());
                    }
                    separated.push_unseparated(")");
                }
            } else {
                builder
                    .push(" OR LOWER(COALESCE(\"usage\".username, '')) LIKE ")
                    .push_bind(pattern.clone());
            }
            if query.auth_api_key_reader_available {
                if let Some(matched) = query
                    .matched_api_key_ids_by_keyword
                    .get(index)
                    .filter(|ids| !ids.is_empty())
                {
                    builder.push(" OR \"usage\".api_key_id IN (");
                    let mut separated = builder.separated(", ");
                    for api_key_id in matched {
                        separated.push_bind(api_key_id.clone());
                    }
                    separated.push_unseparated(")");
                }
            } else {
                builder
                    .push(" OR LOWER(COALESCE(\"usage\".api_key_name, '')) LIKE ")
                    .push_bind(pattern);
            }
            builder.push(")");
        }
        if let Some(username_keyword) = query
            .username_keyword
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            push_postgres_usage_where(builder, has_where);
            if query.auth_user_reader_available {
                if query.matched_user_ids_for_username.is_empty() {
                    builder.push("FALSE");
                } else {
                    builder.push("\"usage\".user_id IN (");
                    let mut separated = builder.separated(", ");
                    for user_id in &query.matched_user_ids_for_username {
                        separated.push_bind(user_id.clone());
                    }
                    separated.push_unseparated(")");
                }
            } else {
                builder
                    .push("LOWER(COALESCE(\"usage\".username, '')) LIKE ")
                    .push_bind(format!("%{}%", username_keyword.to_ascii_lowercase()));
            }
        }
    }

    pub(super) async fn fetch_usage_audit_list_rows(
        &self,
        mut builder: QueryBuilder<'_, Postgres>,
        newest_first: bool,
        limit: Option<usize>,
        offset: Option<usize>,
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        if newest_first {
            builder.push(" ORDER BY \"usage\".created_at DESC, \"usage\".id ASC");
        } else {
            builder.push(" ORDER BY \"usage\".created_at ASC, \"usage\".request_id ASC");
        }
        if let Some(limit) = limit {
            builder.push(" LIMIT ").push_bind(limit as i64);
        }
        if let Some(offset) = offset {
            builder.push(" OFFSET ").push_bind(offset as i64);
        }
        let mut rows = builder.build().fetch(&self.pool);
        let mut items = Vec::new();
        while let Some(row) = rows.try_next().await.map_postgres_err()? {
            items.push(map_usage_row(&row, false)?);
        }
        Ok(items)
    }

    pub async fn list_usage_audits(
        &self,
        query: &UsageAuditListQuery,
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(LIST_USAGE_AUDITS_PREFIX);
        let mut has_where = false;
        Self::push_usage_audit_list_filters(&mut builder, &mut has_where, query);
        self.fetch_usage_audit_list_rows(builder, query.newest_first, query.limit, query.offset)
            .await
    }

    pub async fn list_usage_audits_by_keyword_search(
        &self,
        query: &UsageAuditKeywordSearchQuery,
    ) -> Result<Vec<StoredRequestUsageAudit>, DataLayerError> {
        let mut builder = QueryBuilder::<Postgres>::new(LIST_USAGE_AUDITS_PREFIX);
        let mut has_where = false;
        Self::push_usage_audit_keyword_search_filters(&mut builder, &mut has_where, query);
        self.fetch_usage_audit_list_rows(builder, query.newest_first, query.limit, query.offset)
            .await
    }

    pub async fn count_usage_audits(
        &self,
        query: &UsageAuditListQuery,
    ) -> Result<u64, DataLayerError> {
        let mut builder =
            QueryBuilder::<Postgres>::new(r#"SELECT COUNT(*)::BIGINT AS total FROM "usage""#);
        let mut has_where = false;
        Self::push_usage_audit_list_filters(&mut builder, &mut has_where, query);
        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        pg_u64(&row, "total")
    }

    pub async fn count_usage_audits_by_keyword_search(
        &self,
        query: &UsageAuditKeywordSearchQuery,
    ) -> Result<u64, DataLayerError> {
        let mut builder =
            QueryBuilder::<Postgres>::new(r#"SELECT COUNT(*)::BIGINT AS total FROM "usage""#);
        let mut has_where = false;
        Self::push_usage_audit_keyword_search_filters(&mut builder, &mut has_where, query);
        let row = builder
            .build()
            .fetch_one(&self.pool)
            .await
            .map_postgres_err()?;
        pg_u64(&row, "total")
    }
}
