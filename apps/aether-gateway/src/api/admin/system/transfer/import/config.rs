//! Configuration import: global models, providers, endpoints, keys, OAuth and system configs.

use super::*;

impl AppState {
    pub(crate) async fn import_admin_system_config(
        &self,
        request_body: &Bytes,
    ) -> Result<Result<Value, (http::StatusCode, Value)>, GatewayError> {
        self.import_admin_system_config_with_mode(
            request_body,
            SystemImportMode::InteractiveUpload,
            None,
        )
        .await
    }

    pub(super) async fn import_admin_system_config_with_mode(
        &self,
        request_body: &Bytes,
        mode: SystemImportMode,
        mut mutation_journal: Option<&mut AggregateMutationJournal>,
    ) -> Result<Result<Value, (http::StatusCode, Value)>, GatewayError> {
        macro_rules! invalid {
            ($expr:expr) => {
                match $expr {
                    Ok(value) => value,
                    Err(detail) => return Ok(Err(invalid_request(detail))),
                }
            };
        }
        macro_rules! routed {
            ($expr:expr) => {
                match $expr {
                    Ok(value) => value,
                    Err(err) => return Ok(Err(err)),
                }
            };
        }

        if !self.has_global_model_data_reader()
            || !self.has_global_model_data_writer()
            || !self.has_provider_catalog_data_reader()
            || !self.has_provider_catalog_data_writer()
        {
            return Ok(Err((
                http::StatusCode::SERVICE_UNAVAILABLE,
                json!({ "detail": "Admin system data unavailable" }),
            )));
        }
        match self
            .prevalidate_admin_system_config_import(request_body, mode)
            .await?
        {
            Ok(()) => {}
            Err(err) => return Ok(Err(err)),
        }
        let parsed = routed!(parse_admin_system_config_import_request(request_body));
        let source_version = parsed.request.document.version.clone();
        let root = parsed.root;
        let credentials_not_exported = invalid!(imported_config_credentials_not_exported(&root));
        let merge_mode = parsed.request.merge_mode;

        let imported_global_models = routed!(
            parse_admin_system_config_array::<ImportedGlobalModel>(&root, "global_models")
        );
        let imported_providers = routed!(parse_admin_system_config_array::<ImportedProvider>(
            &root,
            "providers"
        ));
        let imported_oauth_providers = routed!(parse_admin_system_config_array::<
            ImportedOAuthProvider,
        >(&root, "oauth_providers",));
        let imported_system_configs = routed!(parse_admin_system_config_array::<
            ImportedSystemConfig,
        >(&root, "system_configs",));

        let mut stats = AdminSystemConfigImportStats::default();

        let existing_system_configs = self.list_system_config_entries().await?;
        let mut existing_system_config_keys =
            crate::api::admin::system::settings::configs::merge_admission_system_config_entries(
                self,
                &existing_system_configs,
            )
            .await?
            .into_iter()
            .map(|entry| normalize_imported_system_config_key(&entry.key))
            .collect::<BTreeSet<_>>();

        let mut global_models_by_name = self
            .list_all_admin_global_models_for_system_transfer()
            .await?
            .into_iter()
            .map(|model| (model.name.clone(), model))
            .collect::<BTreeMap<_, _>>();

        for imported_model in imported_global_models {
            let (_, model) = imported_model.into_parts();
            let name = invalid!(trim_required(&model.name, "name"));
            let display_name = invalid!(trim_required(&model.display_name, "display_name"));
            let default_price_per_request = invalid!(normalize_optional_price(
                model.default_price_per_request,
                "default_price_per_request",
            ));
            let existing_model = global_models_by_name.get(&name);
            let default_tiered_pricing = invalid!(normalize_json_object(
                prepare_imported_secret_safe_json(
                    existing_model.and_then(|model| model.default_tiered_pricing.as_ref()),
                    model.default_tiered_pricing,
                    credentials_not_exported,
                ),
                "default_tiered_pricing",
            ));
            let supported_capabilities =
                normalize_supported_capabilities(model.supported_capabilities);
            let config = invalid!(normalize_json_object(
                prepare_imported_secret_safe_json(
                    existing_model.and_then(|model| model.config.as_ref()),
                    model.config,
                    credentials_not_exported,
                ),
                "config",
            ));

            if let Some(existing) = global_models_by_name.get(&name).cloned() {
                match merge_mode {
                    AdminImportMergeMode::Skip => {
                        stats.global_models.skipped += 1;
                    }
                    AdminImportMergeMode::Error => {
                        return Ok(Err(invalid_request(format!("GlobalModel '{name}' 已存在"))));
                    }
                    AdminImportMergeMode::Overwrite => {
                        let mut record = invalid!(UpdateAdminGlobalModelRecord::new(
                            existing.id.clone(),
                            display_name,
                            model.is_active,
                            default_price_per_request,
                            default_tiered_pricing,
                            supported_capabilities,
                            config,
                        )
                        .map_err(|err| err.to_string()));
                        record.usage_count = model.usage_count;
                        let Some(updated) = self.update_admin_global_model(&record).await? else {
                            return Ok(Err(invalid_request(format!(
                                "更新 GlobalModel '{name}' 失败"
                            ))));
                        };
                        global_models_by_name.insert(name, updated);
                        stats.global_models.updated += 1;
                    }
                }
                continue;
            }

            let mut record = invalid!(CreateAdminGlobalModelRecord::new(
                Uuid::new_v4().to_string(),
                name.clone(),
                display_name,
                model.is_active,
                default_price_per_request,
                default_tiered_pricing,
                supported_capabilities,
                config,
            )
            .map_err(|err| err.to_string()));
            record.usage_count = model.usage_count;
            let Some(created) = self.create_admin_global_model(&record).await? else {
                return Ok(Err(invalid_request(format!(
                    "创建 GlobalModel '{name}' 失败"
                ))));
            };
            let created_global_model_id = created.id.clone();
            global_models_by_name.insert(name, created);
            stats.global_models.created += 1;
            if let Some(journal) = mutation_journal.as_deref_mut() {
                journal.global_model_ids.insert(created_global_model_id);
            }
        }

        let mut providers_by_name = self
            .list_provider_catalog_providers(false)
            .await?
            .into_iter()
            .map(|provider| (provider.name.clone(), provider))
            .collect::<BTreeMap<_, _>>();

        for imported_provider_item in imported_providers {
            let (raw_provider, imported_provider) = imported_provider_item.into_parts();
            let provider_name = invalid!(trim_required(&imported_provider.name, "name"));
            let existing_provider = providers_by_name.get(&provider_name).cloned();

            let provider = if let Some(existing) = existing_provider {
                match merge_mode {
                    AdminImportMergeMode::Skip => {
                        stats.providers.skipped += 1;
                        existing
                    }
                    AdminImportMergeMode::Error => {
                        return Ok(Err(invalid_request(format!(
                            "Provider '{provider_name}' 已存在"
                        ))));
                    }
                    AdminImportMergeMode::Overwrite => {
                        let patch =
                            match AdminProviderUpdatePatch::from_object(raw_provider.clone()) {
                                Ok(patch) => patch,
                                Err(_) => {
                                    return Ok(Err(invalid_request(format!(
                                        "Provider '{provider_name}' 配置格式无效"
                                    ))));
                                }
                            };
                        let mut updated = invalid!(
                            self.build_admin_update_provider_record(&existing, patch)
                                .await
                        );
                        updated.config = invalid!(prepare_lite_imported_provider_config(
                            existing.config.as_ref(),
                            imported_provider.config.clone(),
                            credentials_not_exported,
                        ));
                        let Some(persisted) =
                            self.update_provider_catalog_provider(&updated).await?
                        else {
                            return Ok(Err(invalid_request(format!(
                                "更新 Provider '{provider_name}' 失败"
                            ))));
                        };
                        providers_by_name.insert(provider_name.clone(), persisted.clone());
                        stats.providers.updated += 1;
                        persisted
                    }
                }
            } else {
                let payload = match serde_json::from_value::<AdminProviderCreateRequest>(
                    Value::Object(raw_provider.clone()),
                ) {
                    Ok(payload) => payload,
                    Err(_) => {
                        return Ok(Err(invalid_request(format!(
                            "Provider '{provider_name}' 配置格式无效"
                        ))));
                    }
                };
                let (mut record, shift_existing_priorities_from) =
                    invalid!(self.build_admin_create_provider_record(payload).await);
                record.config = invalid!(prepare_lite_imported_provider_config(
                    None,
                    imported_provider.config.clone(),
                    credentials_not_exported,
                ));
                let Some(created) = self
                    .create_provider_catalog_provider(&record, shift_existing_priorities_from)
                    .await?
                else {
                    return Ok(Err(invalid_request(format!(
                        "创建 Provider '{provider_name}' 失败"
                    ))));
                };
                providers_by_name.insert(provider_name.clone(), created.clone());
                stats.providers.created += 1;
                if let Some(journal) = mutation_journal.as_deref_mut() {
                    journal.provider_ids.insert(created.id.clone());
                }
                created
            };

            let imported_endpoints = routed!(parse_admin_system_config_nested_array::<
                ImportedEndpoint,
            >(&raw_provider, "endpoints"));
            let mut existing_endpoints_by_format = self
                .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
                .await?
                .into_iter()
                .map(|endpoint| (endpoint.api_format.clone(), endpoint))
                .collect::<BTreeMap<_, _>>();

            for imported_endpoint_item in imported_endpoints {
                let (raw_endpoint, imported_endpoint) = imported_endpoint_item.into_parts();
                let normalized_api_format = invalid!(normalize_import_endpoint_format(
                    &imported_endpoint.api_format
                ));
                let existing_endpoint = existing_endpoints_by_format
                    .get(&normalized_api_format)
                    .cloned();

                if let Some(existing_endpoint) = existing_endpoint {
                    match merge_mode {
                        AdminImportMergeMode::Skip => {
                            stats.endpoints.skipped += 1;
                        }
                        AdminImportMergeMode::Error => {
                            return Ok(Err(invalid_request(format!(
                                "Endpoint '{normalized_api_format}' 已存在于 Provider '{provider_name}'"
                            ))));
                        }
                        AdminImportMergeMode::Overwrite => {
                            let Some((normalized_signature, api_family, endpoint_kind)) =
                                admin_endpoint_signature_parts(&normalized_api_format)
                            else {
                                return Ok(Err(invalid_request(format!(
                                    "无效的 api_format: {}",
                                    imported_endpoint.api_format
                                ))));
                            };
                            let patch = match AdminProviderEndpointUpdatePatch::from_object(
                                raw_endpoint.clone(),
                            ) {
                                Ok(patch) => patch,
                                Err(_) => {
                                    return Ok(Err(invalid_request(
                                        "Provider Endpoint 配置格式无效",
                                    )));
                                }
                            };
                            let (fields, payload) = patch.into_parts();
                            let normalized_base_url = match payload.base_url.as_deref() {
                                Some(base_url) => {
                                    Some(invalid!(normalize_admin_base_url(base_url)))
                                }
                                None => None,
                            };
                            let update_fields =
                                admin_provider_endpoints_pure::AdminProviderEndpointUpdateFields {
                                    base_url: normalized_base_url,
                                    custom_path: payload.custom_path,
                                    header_rules: prepare_imported_secret_safe_header_rules(
                                        existing_endpoint.header_rules.as_ref(),
                                        payload.header_rules,
                                        credentials_not_exported,
                                    ),
                                    body_rules: prepare_imported_secret_safe_body_rules(
                                        existing_endpoint.body_rules.as_ref(),
                                        payload.body_rules,
                                        credentials_not_exported,
                                    ),
                                    max_retries: payload.max_retries,
                                    is_active: payload.is_active,
                                    config: payload.config,
                                };
                            let mut updated = invalid!(
                                admin_provider_endpoints_pure::apply_admin_provider_endpoint_update_fields(
                                    &existing_endpoint,
                                    |field| fields.contains(field),
                                    |field| fields.is_null(field),
                                    &update_fields,
                                )
                            );
                            updated.api_format = normalized_signature.to_string();
                            updated.api_family = Some(api_family.to_string());
                            updated.endpoint_kind = Some(endpoint_kind.to_string());
                            updated.updated_at_unix_secs = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .ok()
                                .map(|duration| duration.as_secs());
                            let Some(persisted) =
                                self.update_provider_catalog_endpoint(&updated).await?
                            else {
                                return Ok(Err(invalid_request(format!(
                                    "更新 Endpoint '{normalized_api_format}' 失败"
                                ))));
                            };
                            existing_endpoints_by_format
                                .insert(normalized_api_format.clone(), persisted);
                            stats.endpoints.updated += 1;
                        }
                    }
                    continue;
                }

                let Some((normalized_signature, api_family, endpoint_kind)) =
                    admin_endpoint_signature_parts(&normalized_api_format)
                else {
                    return Ok(Err(invalid_request(format!(
                        "无效的 api_format: {}",
                        imported_endpoint.api_format
                    ))));
                };
                let now_unix_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                let mut record = invalid!(
                    admin_provider_endpoints_pure::build_admin_provider_endpoint_record(
                        Uuid::new_v4().to_string(),
                        provider.id.clone(),
                        normalized_signature.to_string(),
                        api_family.to_string(),
                        endpoint_kind.to_string(),
                        invalid!(normalize_admin_base_url(&imported_endpoint.base_url)),
                        imported_endpoint.custom_path.clone(),
                        prepare_imported_secret_safe_header_rules(
                            None,
                            imported_endpoint.header_rules.clone(),
                            credentials_not_exported,
                        ),
                        prepare_imported_secret_safe_body_rules(
                            None,
                            imported_endpoint.body_rules.clone(),
                            credentials_not_exported,
                        ),
                        imported_endpoint.max_retries.unwrap_or(2),
                        imported_endpoint.config.clone(),
                        now_unix_secs,
                    )
                );
                record = record.with_health_score(1.0);
                record.is_active = imported_endpoint.is_active;
                let Some(created) = self.create_provider_catalog_endpoint(&record).await? else {
                    return Ok(Err(invalid_request(format!(
                        "创建 Endpoint '{normalized_api_format}' 失败"
                    ))));
                };
                let created_endpoint_id = created.id.clone();
                existing_endpoints_by_format.insert(normalized_api_format.clone(), created);
                stats.endpoints.created += 1;
                if let Some(journal) = mutation_journal.as_deref_mut() {
                    journal
                        .provider_endpoint_ids
                        .insert((provider.id.clone(), created_endpoint_id));
                }
            }

            let provider_endpoint_formats = existing_endpoints_by_format
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>();
            let now_unix_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|duration| duration.as_secs())
                .unwrap_or(0);

            let imported_keys = routed!(parse_admin_system_config_nested_array::<
                ImportedProviderKey,
            >(&raw_provider, "api_keys"));
            let mut existing_keys = self
                .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
                .await?;

            for imported_key_item in imported_keys {
                let (raw_key, imported_key) = imported_key_item.into_parts();
                let (normalized_api_formats, missing_formats) =
                    normalize_import_key_formats(&imported_key, &provider_endpoint_formats);
                if !missing_formats.is_empty() {
                    stats.errors.push(format!(
                        "Key (Provider: {provider_name}) 的 api_formats 未配置对应 Endpoint，已跳过: {:?}",
                        missing_formats
                    ));
                }
                if normalized_api_formats.is_empty() {
                    stats.keys.skipped += 1;
                    continue;
                }

                let auth_type = imported_key_auth_type(&imported_key);
                if !matches!(auth_type.as_str(), "api_key" | "bearer") {
                    stats.keys.skipped += 1;
                    continue;
                }
                let key_credentials_not_exported = invalid!(
                    validate_imported_provider_key_credential_state(&imported_key)
                );
                let normalized_raw_key = normalize_import_key_raw_payload(
                    &raw_key,
                    &auth_type,
                    &normalized_api_formats,
                    key_credentials_not_exported,
                );
                let existing_key_index = if key_credentials_not_exported {
                    build_import_key_match_name(&imported_key).and_then(|target_name| {
                        existing_keys.iter().position(|existing_key| {
                            existing_key
                                .auth_type
                                .trim()
                                .eq_ignore_ascii_case(&auth_type)
                                && existing_key.name == target_name
                        })
                    })
                } else {
                    invalid!(find_imported_provider_key_index(
                        self,
                        &imported_key,
                        &auth_type,
                        &existing_keys,
                    ))
                };

                if key_credentials_not_exported && existing_key_index.is_none() {
                    stats.keys.skipped += 1;
                    continue;
                }

                if let Some(existing_index) = existing_key_index {
                    let existing_key = existing_keys[existing_index].clone();
                    match merge_mode {
                        AdminImportMergeMode::Skip => {
                            stats.keys.skipped += 1;
                        }
                        AdminImportMergeMode::Error => {
                            return Ok(Err(invalid_request(format!(
                                "Provider '{provider_name}' 中存在重复 Key"
                            ))));
                        }
                        AdminImportMergeMode::Overwrite => {
                            let patch = match AdminProviderKeyUpdatePatch::from_object(
                                normalized_raw_key.clone(),
                            ) {
                                Ok(patch) => patch,
                                Err(_) => {
                                    return Ok(Err(invalid_request("Provider Key 配置格式无效")));
                                }
                            };
                            let mut updated = invalid!(
                                self.build_admin_update_provider_key_record(
                                    &provider,
                                    &existing_key,
                                    patch,
                                )
                                .await
                            );
                            updated.fingerprint = invalid!(normalize_json_object(
                                prepare_imported_secret_safe_json(
                                    existing_key.fingerprint.as_ref(),
                                    imported_key.fingerprint.clone(),
                                    credentials_not_exported || key_credentials_not_exported,
                                ),
                                "fingerprint",
                            ));
                            self.update_provider_catalog_key(&updated).await?;
                            let Some(mut persisted) = self
                                .read_provider_catalog_keys_by_ids(std::slice::from_ref(
                                    &updated.id,
                                ))
                                .await?
                                .into_iter()
                                .next()
                            else {
                                return Ok(Err(invalid_request(format!(
                                    "更新 Provider '{provider_name}' 的 Key 失败"
                                ))));
                            };
                            if updated.learned_rpm_limit != existing_key.learned_rpm_limit {
                                let Some(reloaded) = self
                                    .set_provider_catalog_key_learned_rpm_limit(
                                        &updated.id,
                                        updated.learned_rpm_limit,
                                        updated.updated_at_unix_secs,
                                    )
                                    .await?
                                else {
                                    return Ok(Err(invalid_request(format!(
                                        "更新 Provider '{provider_name}' 的 Key 失败"
                                    ))));
                                };
                                persisted = reloaded;
                            }
                            existing_keys[existing_index] = persisted;
                            stats.keys.updated += 1;
                        }
                    }
                    continue;
                }

                let payload = match serde_json::from_value::<AdminProviderKeyCreateRequest>(
                    Value::Object(normalized_raw_key.clone()),
                ) {
                    Ok(payload) => payload,
                    Err(_) => return Ok(Err(invalid_request("Provider Key 配置格式无效"))),
                };
                let mut record = invalid!(
                    self.build_admin_create_provider_key_record(&provider, payload)
                        .await
                );
                record.is_active = imported_key.is_active;
                record.global_priority_by_format = invalid!(normalize_json_object(
                    imported_key.global_priority_by_format.clone(),
                    "global_priority_by_format",
                ));
                record.fingerprint = invalid!(normalize_json_object(
                    prepare_imported_secret_safe_json(
                        None,
                        imported_key.fingerprint.clone(),
                        credentials_not_exported || key_credentials_not_exported,
                    ),
                    "fingerprint",
                ));
                let Some(created) = self.create_provider_catalog_key(&record).await? else {
                    return Ok(Err(invalid_request(format!(
                        "创建 Provider '{provider_name}' 的 Key 失败"
                    ))));
                };
                if let Some(journal) = mutation_journal.as_deref_mut() {
                    journal
                        .provider_key_ids
                        .insert((provider.id.clone(), created.id.clone()));
                }
                existing_keys.push(created);
                stats.keys.created += 1;
            }

            let imported_models = routed!(parse_admin_system_config_nested_array::<
                ImportedProviderModel,
            >(&raw_provider, "models"));
            let mut existing_models_by_name = self
                .list_all_admin_provider_models_for_system_transfer(&provider.id)
                .await?
                .into_iter()
                .map(|model| (model.provider_model_name.clone(), model))
                .collect::<BTreeMap<_, _>>();

            for imported_model_item in imported_models {
                let (_, imported_model) = imported_model_item.into_parts();
                let Some(global_model_name) = imported_model
                    .global_model_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                else {
                    stats.errors.push(format!(
                        "跳过无 global_model_name 的模型 (Provider: {provider_name})"
                    ));
                    continue;
                };
                let Some(global_model_id) = global_models_by_name
                    .get(global_model_name)
                    .map(|model| model.id.clone())
                else {
                    stats.errors.push(format!(
                        "GlobalModel '{global_model_name}' 不存在，跳过模型"
                    ));
                    continue;
                };

                let provider_model_name = invalid!(trim_required(
                    &imported_model.provider_model_name,
                    "provider_model_name"
                ));
                let existing_model = existing_models_by_name.get(&provider_model_name).cloned();

                if let Some(existing_model) = existing_model {
                    match merge_mode {
                        AdminImportMergeMode::Skip => {
                            stats.models.skipped += 1;
                        }
                        AdminImportMergeMode::Error => {
                            return Ok(Err(invalid_request(format!(
                                "Model '{provider_model_name}' 已存在于 Provider '{provider_name}'"
                            ))));
                        }
                        AdminImportMergeMode::Overwrite => {
                            let record = invalid!(build_import_provider_model_record(
                                &provider.id,
                                Some(&existing_model.id),
                                Some(&existing_model),
                                &global_model_id,
                                &imported_model,
                                credentials_not_exported,
                            ));
                            let Some(updated) = self.update_admin_provider_model(&record).await?
                            else {
                                return Ok(Err(invalid_request(format!(
                                    "更新 Provider '{provider_name}' 的模型 '{provider_model_name}' 失败"
                                ))));
                            };
                            existing_models_by_name.insert(provider_model_name, updated);
                            stats.models.updated += 1;
                        }
                    }
                    continue;
                }

                let record = invalid!(build_import_provider_model_record(
                    &provider.id,
                    None,
                    None,
                    &global_model_id,
                    &imported_model,
                    credentials_not_exported,
                ));
                let Some(created) = self.create_admin_provider_model(&record).await? else {
                    return Ok(Err(invalid_request(format!(
                        "创建 Provider '{provider_name}' 的模型 '{provider_model_name}' 失败"
                    ))));
                };
                if let Some(journal) = mutation_journal.as_deref_mut() {
                    journal
                        .provider_model_ids
                        .insert((provider.id.clone(), created.id.clone()));
                }
                existing_models_by_name.insert(provider_model_name, created);
                stats.models.created += 1;
            }
        }

        if !imported_oauth_providers.is_empty() {
            let imported_oauth_provider_count = imported_oauth_providers.len();
            let mut oauth_by_type = self
                .list_oauth_provider_configs()
                .await?
                .into_iter()
                .map(|provider| (provider.provider_type.clone(), provider))
                .collect::<BTreeMap<_, _>>();

            for (index, imported_oauth_item) in imported_oauth_providers.into_iter().enumerate() {
                let (_, oauth_provider) = imported_oauth_item.into_parts();
                let original_provider_type = oauth_provider.provider_type.clone();
                let original_enabled = oauth_provider.is_enabled;
                let oauth_provider = invalid!(normalize_legacy_imported_oauth_provider(
                    oauth_provider,
                    &source_version,
                ));
                let provider_type = invalid!(trim_required(
                    &oauth_provider.provider_type,
                    "provider_type",
                ));
                let existed = oauth_by_type.contains_key(&provider_type);
                if existed {
                    match merge_mode {
                        AdminImportMergeMode::Skip => {
                            stats.oauth.skipped += 1;
                            continue;
                        }
                        AdminImportMergeMode::Error => {
                            return Ok(Err(invalid_request(format!(
                                "OAuth Provider '{provider_type}' 已存在"
                            ))));
                        }
                        AdminImportMergeMode::Overwrite => {}
                    }
                }

                let display_name =
                    invalid!(trim_required(&oauth_provider.display_name, "display_name"));
                let client_id = invalid!(trim_required(&oauth_provider.client_id, "client_id"));
                let redirect_uri =
                    invalid!(trim_required(&oauth_provider.redirect_uri, "redirect_uri"));
                let frontend_callback_url = invalid!(trim_required(
                    &oauth_provider.frontend_callback_url,
                    "frontend_callback_url",
                ));
                let mut record = invalid!(build_imported_oauth_provider_record(
                    &oauth_provider,
                    EncryptedSecretUpdate::Preserve,
                ));
                record.provider_type = provider_type.clone();
                record.display_name = display_name;
                record.client_id = client_id;
                record.redirect_uri = redirect_uri;
                record.frontend_callback_url = frontend_callback_url;

                // Bind imported plaintext to the final normalized record, including all
                // endpoint and redirect fields.  Never seal using provider_type alone.
                record.client_secret_encrypted =
                    match oauth_provider.client_secret.as_deref().map(str::trim) {
                        Some(secret) if is_imported_redacted_secret(secret) => {
                            EncryptedSecretUpdate::Preserve
                        }
                        Some(secret) if !secret.is_empty() => EncryptedSecretUpdate::Set(routed!(
                            crate::handlers::shared::seal_identity_oauth_provider_client_secret(
                                self, &record, secret,
                            )
                            .map_err(|message| invalid_request(message))
                        )),
                        _ => EncryptedSecretUpdate::Preserve,
                    };

                // A redacted/omitted secret may preserve an existing value only when the
                // complete OAuth binding is unchanged.  Otherwise the old secret would be
                // replayed against a different client or endpoint after an overwrite import.
                if matches!(
                    &record.client_secret_encrypted,
                    EncryptedSecretUpdate::Preserve
                ) {
                    if let Some(existing) = oauth_by_type.get(&provider_type) {
                        if existing
                            .client_secret_encrypted
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty())
                        {
                            let binding_matches = invalid!(
                                crate::handlers::shared::identity_oauth_provider_secret_binding_matches(
                                    existing,
                                    &record,
                                )
                            );
                            if !binding_matches {
                                return Ok(Err(invalid_request(
                                    "导入 OAuth Provider 时修改了 Client ID、端点或 redirect_uri，必须提供 client_secret",
                                )));
                            }
                        }
                    }
                }

                let Some(persisted) = self.upsert_oauth_provider_config(&record).await? else {
                    stats.oauth.skipped += (imported_oauth_provider_count - index) as u64;
                    stats.errors.push(
                        "当前运行环境不支持 OAuth Provider 配置读写，已跳过 oauth_providers"
                            .to_string(),
                    );
                    break;
                };
                oauth_by_type.insert(provider_type.clone(), persisted);
                if original_enabled && !oauth_provider.is_enabled {
                    stats.errors.push(format!(
                        "旧版 OAuth Provider '{original_provider_type}' 已安全迁移并停用，请复核域名白名单后重新启用"
                    ));
                }
                if existed {
                    stats.oauth.updated += 1;
                } else {
                    stats.oauth.created += 1;
                    if let Some(journal) = mutation_journal.as_deref_mut() {
                        journal.oauth_provider_types.insert(provider_type.clone());
                    }
                }
            }
        }

        for imported_config_item in imported_system_configs {
            let (_, system_config) = imported_config_item.into_parts();
            let ImportedSystemConfig {
                key,
                value,
                description,
            } = system_config;
            let normalized_key = normalize_imported_system_config_key(&key);
            if credentials_not_exported
                && (is_sensitive_admin_system_config_key(&normalized_key)
                    || is_interactive_export_private_system_config_key(&normalized_key))
            {
                stats.system_configs.skipped += 1;
                continue;
            }
            let exists = existing_system_config_keys.contains(&normalized_key);
            match (exists, merge_mode) {
                (true, AdminImportMergeMode::Skip) => {
                    stats.system_configs.skipped += 1;
                    continue;
                }
                (true, AdminImportMergeMode::Error) => {
                    return Ok(Err(invalid_request(format!(
                        "SystemConfig '{normalized_key}' 已存在"
                    ))));
                }
                _ => {}
            }

            let request_bytes = Bytes::from(
                serde_json::to_vec(&json!({
                    "value": value,
                    "description": description,
                }))
                .map_err(|err| GatewayError::Internal(err.to_string()))?,
            );

            let update_result =
                apply_admin_system_config_update(self, &key, &request_bytes).await?;
            match update_result {
                Ok(_) => {
                    if exists {
                        stats.system_configs.updated += 1;
                    } else {
                        stats.system_configs.created += 1;
                        existing_system_config_keys.insert(normalized_key.clone());
                        if let Some(journal) = mutation_journal.as_deref_mut() {
                            journal.system_config_keys.insert(normalized_key);
                        }
                    }
                }
                Err((status, payload)) => return Ok(Err((status, payload))),
            }
        }

        // A valid imported rule group must not depend on JSON field ordering.
        // The same transaction and dependency check also apply during checkpoint restoration.

        Ok(Ok(json!({
            "message": "配置导入成功",
            "stats": stats,
        })))
    }
}
