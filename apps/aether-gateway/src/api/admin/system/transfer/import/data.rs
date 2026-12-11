//! Aggregate (`data`) import and its compensating rollback journal.

use super::*;

impl AppState {
    pub(crate) async fn import_admin_system_data(
        &self,
        request_body: &Bytes,
        operator_id: Option<&str>,
    ) -> Result<Result<Value, (http::StatusCode, Value)>, GatewayError> {
        self.import_admin_system_data_with_mode(
            request_body,
            operator_id,
            SystemImportMode::InteractiveUpload,
        )
        .await
    }

    pub(super) async fn import_admin_system_data_with_mode(
        &self,
        request_body: &Bytes,
        operator_id: Option<&str>,
        mode: SystemImportMode,
    ) -> Result<Result<Value, (http::StatusCode, Value)>, GatewayError> {
        if !self.has_global_model_data_reader()
            || !self.has_global_model_data_writer()
            || !self.has_provider_catalog_data_reader()
            || !self.has_provider_catalog_data_writer()
            || !self.has_auth_user_write_capability()
            || !self.has_auth_wallet_write_capability()
            || !self.has_auth_api_key_writer()
        {
            return Ok(Err((
                http::StatusCode::SERVICE_UNAVAILABLE,
                json!({ "detail": "Admin system data unavailable" }),
            )));
        }

        let root = match serde_json::from_slice::<Value>(request_body) {
            Ok(Value::Object(map)) => map,
            _ => return Ok(Err(invalid_request("请求数据验证失败"))),
        };

        let version = root
            .get("version")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| invalid_request("version 为必填字段"));
        let version = match version {
            Ok(value) => value,
            Err(err) => return Ok(Err(err)),
        };
        if version != ADMIN_SYSTEM_DATA_EXPORT_VERSION {
            return Ok(Err(invalid_request(format!(
                "不支持的聚合数据版本: {version}，支持的版本: {ADMIN_SYSTEM_DATA_EXPORT_VERSION}"
            ))));
        }

        let merge_mode = match serde_json::from_value::<AdminImportMergeMode>(
            root.get("merge_mode").cloned().unwrap_or(Value::Null),
        ) {
            Ok(value) => value,
            Err(_) => {
                return Ok(Err(invalid_request(
                    "merge_mode 仅支持 skip / overwrite / error",
                )))
            }
        };

        let config_body =
            match build_admin_system_data_import_part_body(&root, "config_data", merge_mode) {
                Ok(value) => value,
                Err(err) => return Ok(Err(err)),
            };
        let users_body =
            match build_admin_system_data_import_part_body(&root, "user_data", merge_mode) {
                Ok(value) => value,
                Err(err) => return Ok(Err(err)),
            };

        match self
            .prevalidate_admin_system_config_import(&config_body, mode)
            .await?
        {
            Ok(()) => {}
            Err(err) => return Ok(Err(err)),
        }
        match self
            .prevalidate_admin_system_users_import(&users_body, operator_id, mode)
            .await?
        {
            Ok(()) => {}
            Err(err) => return Ok(Err(err)),
        }

        // The config and users repositories are intentionally exposed as independent write
        // handles, so this aggregate operation cannot share a database transaction across all
        // supported drivers. Capture both sides immediately before the first write. Interactive
        // imports use a redacted checkpoint. Recovery restores are authorized to
        // hold a credential-bearing checkpoint briefly in memory; otherwise a failed restore
        // could not put an overwritten secret back. The import lock held by the route serializes
        // other aggregate imports while this checkpoint is being applied.
        let checkpoint_export_mode = if mode == SystemImportMode::RecoveryBackup {
            SystemExportMode::RecoveryBackup
        } else {
            SystemExportMode::RollbackCheckpoint
        };
        let rollback_mode = if mode == SystemImportMode::RecoveryBackup {
            SystemImportMode::RecoveryRollbackCheckpoint
        } else {
            SystemImportMode::RollbackCheckpoint
        };
        let config_checkpoint = self
            .build_admin_system_config_export_payload(checkpoint_export_mode)
            .await?;
        let users_checkpoint = self
            .build_admin_system_users_export_payload(checkpoint_export_mode)
            .await?;

        let mut mutation_journal = AggregateMutationJournal::default();
        let config_result = match self
            .import_admin_system_config_with_mode(&config_body, mode, Some(&mut mutation_journal))
            .await
        {
            Ok(Ok(payload)) => payload,
            Ok(Err(original)) => {
                match self
                    .rollback_aggregate_config(&config_checkpoint, rollback_mode, &mutation_journal)
                    .await
                {
                    Ok(()) => return Ok(Err(original)),
                    Err(rollback_error) => {
                        return Err(aggregate_rollback_http_error(
                            "配置阶段",
                            &original,
                            rollback_error,
                        ));
                    }
                }
            }
            Err(error) => {
                let original_error = error.clone();
                self.rollback_aggregate_config(
                    &config_checkpoint,
                    rollback_mode,
                    &mutation_journal,
                )
                .await
                .map_err(|rollback_error| {
                    aggregate_rollback_error("配置阶段", original_error, rollback_error)
                })?;
                return Err(error);
            }
        };

        let users_result = match self
            .import_admin_system_users_with_mode(
                &users_body,
                operator_id,
                mode,
                Some(&mut mutation_journal),
            )
            .await
        {
            Ok(Ok(payload)) => payload,
            Ok(Err(original)) => {
                match self
                    .rollback_aggregate_import(
                        &config_checkpoint,
                        &users_checkpoint,
                        operator_id,
                        rollback_mode,
                        &mutation_journal,
                    )
                    .await
                {
                    Ok(()) => return Ok(Err(original)),
                    Err(rollback_error) => {
                        return Err(aggregate_rollback_http_error(
                            "用户阶段",
                            &original,
                            rollback_error,
                        ));
                    }
                }
            }
            Err(error) => {
                let original_error = error.clone();
                self.rollback_aggregate_import(
                    &config_checkpoint,
                    &users_checkpoint,
                    operator_id,
                    rollback_mode,
                    &mutation_journal,
                )
                .await
                .map_err(|rollback_error| {
                    aggregate_rollback_error("用户阶段", original_error, rollback_error)
                })?;
                return Err(error);
            }
        };

        Ok(Ok(json!({
            "message": "聚合数据导入成功",
            "config": config_result,
            "users": users_result,
        })))
    }

    /// Restore a config checkpoint using overwrite semantics. A redacted checkpoint preserves
    /// existing encrypted values; a recovery checkpoint carries the original credentials.
    pub(super) async fn rollback_aggregate_config(
        &self,
        checkpoint: &Value,
        rollback_mode: SystemImportMode,
        mutation_journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let cleanup_result = self.rollback_created_config(mutation_journal).await;
        let body = build_aggregate_rollback_body_with_options(checkpoint, true)?;
        let restore_result = match self
            .import_admin_system_config_with_mode(&body, rollback_mode, None)
            .await
        {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(_)) => Err(GatewayError::Internal(
                "aggregate config rollback rejected".to_string(),
            )),
            Err(error) => Err(error),
        };
        combine_rollback_results(cleanup_result, restore_result, "config")
    }

    pub(super) async fn rollback_created_config(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();

        for (provider_id, model_id) in &journal.provider_model_ids {
            if let Err(error) = self
                .delete_admin_provider_model(provider_id, model_id)
                .await
            {
                failures.push(error);
            }
        }
        for (_, key_id) in &journal.provider_key_ids {
            if let Err(error) = self.delete_provider_catalog_key(key_id).await {
                failures.push(error);
            }
        }
        for (_, endpoint_id) in &journal.provider_endpoint_ids {
            if let Err(error) = self.delete_provider_catalog_endpoint(endpoint_id).await {
                failures.push(error);
            }
        }
        for provider_id in &journal.provider_ids {
            let endpoint_ids = journal
                .provider_endpoint_ids
                .iter()
                .filter(|(owner_id, _)| owner_id == provider_id)
                .map(|(_, id)| id.clone())
                .collect::<Vec<_>>();
            let key_ids = journal
                .provider_key_ids
                .iter()
                .filter(|(owner_id, _)| owner_id == provider_id)
                .map(|(_, id)| id.clone())
                .collect::<Vec<_>>();
            if let Err(error) = self
                .cleanup_deleted_provider_catalog_refs(provider_id, true, &endpoint_ids, &key_ids)
                .await
            {
                failures.push(error);
            }
            if let Err(error) = self.delete_provider_catalog_provider(provider_id).await {
                failures.push(error);
            }
        }
        for global_model_id in &journal.global_model_ids {
            if let Err(error) = self.delete_admin_global_model(global_model_id).await {
                failures.push(error);
            }
        }
        for provider_type in &journal.oauth_provider_types {
            match self
                .delete_oauth_provider_config_if_unlinked(provider_type)
                .await
            {
                Ok(_) => {}
                Err(error) => failures.push(error.into()),
            }
        }
        for key in &journal.system_config_keys {
            if let Err(error) = self.delete_system_config_value(key).await {
                failures.push(error);
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "aggregate config mutation cleanup failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn rollback_created_users(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();
        let mut blocked_user_ids = BTreeSet::new();
        let mut blocked_api_key_ids = BTreeSet::new();

        // Remove wallets before their owning API keys/users. The owner predicate is part of the
        // delete operation, so a wallet cannot be detached and accidentally reclaimed by another
        // object between the journal lookup and compensation.
        for ((user_id, wallet_id), expected) in &journal.user_wallet_snapshots {
            match self
                .delete_wallet_if_snapshot_matches_and_unreferenced(
                    expected,
                    WalletLookupKey::UserId(user_id.as_str()),
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    blocked_user_ids.insert(user_id.clone());
                    failures.push(GatewayError::Internal(format!(
                        "import rollback could not delete wallet {wallet_id} for user {user_id}"
                    )));
                }
                Err(error) => {
                    blocked_user_ids.insert(user_id.clone());
                    failures.push(error);
                }
            }
        }
        for ((api_key_id, wallet_id), expected) in &journal.api_key_wallet_snapshots {
            match self
                .delete_wallet_if_snapshot_matches_and_unreferenced(
                    expected,
                    WalletLookupKey::ApiKeyId(api_key_id.as_str()),
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    blocked_api_key_ids.insert(api_key_id.clone());
                    if let Some((user_id, _)) = journal
                        .user_api_key_ids
                        .iter()
                        .find(|(_, candidate_api_key_id)| candidate_api_key_id == api_key_id)
                    {
                        // A failed API-key-wallet compensation also blocks
                        // deleting the owning user.  Otherwise the later
                        // user rollback can remove the key while leaving its
                        // funded wallet orphaned.
                        blocked_user_ids.insert(user_id.clone());
                    }
                    failures.push(GatewayError::Internal(format!(
                        "import rollback could not delete wallet {wallet_id} for API key {api_key_id}"
                    )));
                }
                Err(error) => {
                    blocked_api_key_ids.insert(api_key_id.clone());
                    if let Some((user_id, _)) = journal
                        .user_api_key_ids
                        .iter()
                        .find(|(_, candidate_api_key_id)| candidate_api_key_id == api_key_id)
                    {
                        blocked_user_ids.insert(user_id.clone());
                    }
                    failures.push(error);
                }
            }
        }
        for (user_id, api_key_id) in &journal.user_api_key_ids {
            if blocked_user_ids.contains(user_id) || blocked_api_key_ids.contains(api_key_id) {
                continue;
            }
            if let Err(error) = self.delete_user_api_key(user_id, api_key_id).await {
                failures.push(error);
            }
        }
        for api_key_id in &journal.standalone_api_key_ids {
            if blocked_api_key_ids.contains(api_key_id) {
                continue;
            }
            if let Err(error) = self.delete_standalone_api_key(api_key_id).await {
                failures.push(error);
            }
        }
        for user_id in &journal.user_ids {
            if blocked_user_ids.contains(user_id) {
                continue;
            }
            if let Err(error) = self
                .rollback_provisional_auth_user_with_wallet(user_id, None)
                .await
            {
                failures.push(error);
            }
        }
        for group_id in &journal.user_group_ids {
            if let Err(error) = self.delete_user_group(group_id).await {
                failures.push(error);
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "aggregate user mutation cleanup failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn rollback_existing_wallets(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();

        for ((user_id, wallet_id), mutation) in &journal.existing_user_wallets {
            let Some(after) = mutation.after.as_ref() else {
                failures.push(GatewayError::Internal(format!(
                    "import rollback has no verified post-state for existing user wallet {wallet_id} ({user_id})"
                )));
                continue;
            };
            match self
                .restore_wallet_if_snapshot_matches(
                    &mutation.before,
                    after,
                    WalletLookupKey::UserId(user_id.as_str()),
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => failures.push(GatewayError::Internal(format!(
                    "import rollback wallet CAS conflict for user {user_id}, wallet {wallet_id}"
                ))),
                Err(error) => failures.push(error),
            }
        }

        for ((api_key_id, wallet_id), mutation) in &journal.existing_api_key_wallets {
            let Some(after) = mutation.after.as_ref() else {
                failures.push(GatewayError::Internal(format!(
                    "import rollback has no verified post-state for existing API-key wallet {wallet_id} ({api_key_id})"
                )));
                continue;
            };
            match self
                .restore_wallet_if_snapshot_matches(
                    &mutation.before,
                    after,
                    WalletLookupKey::ApiKeyId(api_key_id.as_str()),
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => failures.push(GatewayError::Internal(format!(
                    "import rollback wallet CAS conflict for API key {api_key_id}, wallet {wallet_id}"
                ))),
                Err(error) => failures.push(error),
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "aggregate existing wallet rollback failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn capture_import_admission_policy(
        &self,
        journal: &mut AggregateMutationJournal,
        kind: AdmissionScopeKind,
        id: &str,
    ) -> Result<(), GatewayError> {
        let scope = AdmissionPolicyScope {
            kind,
            subject_id: id.to_string(),
        };
        let key = format!("{}:{}", kind.as_str(), id);
        if let std::collections::btree_map::Entry::Vacant(e) = journal.admission_policies.entry(key)
        {
            let before = self
                .data
                .get_admission_policy(&scope)
                .await
                .map_err(|e| GatewayError::Internal(e.to_string()))?;
            e.insert((scope, before.clone(), before));
        }
        Ok(())
    }

    pub(super) async fn refresh_import_admission_policy(
        &self,
        journal: &mut AggregateMutationJournal,
        kind: AdmissionScopeKind,
        id: &str,
    ) -> Result<(), GatewayError> {
        let key = format!("{}:{}", kind.as_str(), id);
        if let Some((scope, _, after)) = journal.admission_policies.get_mut(&key) {
            *after = self
                .data
                .get_admission_policy(scope)
                .await
                .map_err(|e| GatewayError::Internal(e.to_string()))?;
        }
        Ok(())
    }

    pub(super) async fn rollback_import_admission_policies(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = 0;
        for (scope, before, after) in journal.admission_policies.values() {
            if before == after {
                continue;
            }
            match self
                .data
                .compare_exchange_admission_policy(
                    scope,
                    after.as_ref().map(|p| &p.document),
                    before.as_ref().map(|p| &p.document),
                )
                .await
            {
                Ok(true) => {}
                Ok(false) => tracing::warn!(
                    scope_kind = scope.kind.as_str(),
                    subject_id = scope.subject_id,
                    "skipping concurrently changed admission policy rollback"
                ),
                Err(_) => failures += 1,
            }
        }
        if failures > 0 {
            return Err(GatewayError::Internal(format!(
                "admission policy rollback failed for {failures} object(s)"
            )));
        }
        Ok(())
    }

    pub(super) async fn capture_existing_user_mutation(
        &self,
        journal: &mut AggregateMutationJournal,
        user: &aether_db::repository::users::StoredUserAuthRecord,
    ) -> Result<(), GatewayError> {
        if journal.existing_users.contains_key(&user.id) {
            return Ok(());
        }
        self.capture_import_admission_policy(journal, AdmissionScopeKind::User, &user.id)
            .await?;
        let mut before_export = self.find_export_user_by_id(&user.id).await?;
        if let Some(row) = &mut before_export {
            row.rate_limit = None;
            row.rate_limit_mode = "inherit".into();
        }
        let before_model_capability_settings =
            self.read_user_model_capability_settings(&user.id).await?;
        let before_feature_settings = before_export
            .as_ref()
            .and_then(|record| record.feature_settings.clone())
            .or(self.read_user_feature_settings(&user.id).await?);
        #[cfg(test)]
        if before_export.is_none() {
            before_export = Some(synthetic_rollback_export_row(
                user,
                before_model_capability_settings.clone(),
                before_feature_settings.clone(),
            )?);
        }
        let mut before_group_ids = self
            .list_user_groups_for_user(&user.id)
            .await?
            .into_iter()
            .map(|group| group.id.clone())
            .collect::<Vec<_>>();
        before_group_ids.sort();
        before_group_ids.dedup();
        // A role/active-state update revokes every key owned by the user. Capture those keys before
        // the first user write so a later import failure can restore them through their own CAS
        // path instead of leaving an unrelated key permanently disabled.
        let existing_api_keys = self
            .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user.id))
            .await?;
        for record in existing_api_keys {
            if record.is_standalone || record.user_id != user.id {
                continue;
            }
            self.capture_import_admission_policy(
                journal,
                AdmissionScopeKind::ApiKey,
                &record.api_key_id,
            )
            .await?;
            let key = (user.id.clone(), record.api_key_id.clone());
            journal
                .existing_user_api_keys
                .entry(key)
                .or_insert_with(|| ExistingApiKeyMutation {
                    before: record.clone().into_stored(),
                    after: record.into_stored(),
                });
        }
        journal.existing_users.insert(
            user.id.clone(),
            ExistingUserMutation {
                before_auth: user.clone(),
                after_auth: user.clone(),
                before_export: before_export.clone(),
                after_export: before_export,
                before_model_capability_settings: before_model_capability_settings.clone(),
                after_model_capability_settings: before_model_capability_settings,
                before_feature_settings: before_feature_settings.clone(),
                after_feature_settings: before_feature_settings,
                before_group_ids: before_group_ids.clone(),
                after_group_ids: before_group_ids,
            },
        );
        Ok(())
    }

    /// Refresh a journal entry after each successful user mutation. Keeping the latest
    /// post-state lets compensation recover even when a later setter in the same user fails.
    pub(super) async fn refresh_existing_user_mutation(
        &self,
        mutation_journal: Option<&mut AggregateMutationJournal>,
        user_id: &str,
    ) -> Result<(), GatewayError> {
        let Some(journal) = mutation_journal else {
            return Ok(());
        };
        if !journal.existing_users.contains_key(user_id) {
            return Ok(());
        }
        let Some(auth) = self.find_user_auth_by_id(user_id).await? else {
            return Ok(());
        };
        let security_state_changed = journal.existing_users.get(user_id).is_some_and(|mutation| {
            mutation.after_auth.role != auth.role || mutation.after_auth.is_active != auth.is_active
        });
        let model_capability_settings = self.read_user_model_capability_settings(user_id).await?;
        self.refresh_import_admission_policy(journal, AdmissionScopeKind::User, user_id)
            .await?;
        let mut export = self.find_export_user_by_id(user_id).await?;
        if let Some(row) = &mut export {
            row.rate_limit = None;
            row.rate_limit_mode = "inherit".into();
        }
        let feature_settings = export
            .as_ref()
            .and_then(|record| record.feature_settings.clone())
            .or(self.read_user_feature_settings(user_id).await?);
        #[cfg(test)]
        if export.is_none() {
            export = Some(synthetic_rollback_export_row(
                &auth,
                model_capability_settings.clone(),
                feature_settings.clone(),
            )?);
        }
        let mut group_ids = self
            .list_user_groups_for_user(user_id)
            .await?
            .into_iter()
            .map(|group| group.id.clone())
            .collect::<Vec<_>>();
        group_ids.sort();
        group_ids.dedup();
        if let Some(mutation) = journal.existing_users.get_mut(user_id) {
            mutation.after_auth = auth;
            mutation.after_export = export;
            mutation.after_model_capability_settings = model_capability_settings;
            mutation.after_feature_settings = feature_settings;
            mutation.after_group_ids = group_ids;
        }
        if security_state_changed {
            // The user CAS revokes all active API keys in the same database transaction. Refresh
            // the post-state of every pre-captured key so the later key CAS can undo that exact
            // revocation while still refusing any key changed by another writer.
            for record in self
                .list_auth_api_key_export_records_by_user_ids(&[user_id.to_string()])
                .await?
            {
                if record.is_standalone || record.user_id != user_id {
                    continue;
                }
                if let Some(key_mutation) = journal
                    .existing_user_api_keys
                    .get_mut(&(user_id.to_string(), record.api_key_id.clone()))
                {
                    key_mutation.after = record.into_stored();
                }
            }
        }
        Ok(())
    }

    pub(super) async fn refresh_existing_api_key_mutation(
        &self,
        mutation_journal: Option<&mut AggregateMutationJournal>,
        user_id: Option<&str>,
        api_key_id: &str,
        standalone: bool,
    ) -> Result<(), GatewayError> {
        let Some(journal) = mutation_journal else {
            return Ok(());
        };
        self.refresh_import_admission_policy(journal, AdmissionScopeKind::ApiKey, api_key_id)
            .await?;
        let record = if standalone {
            self.find_auth_api_key_export_standalone_record_by_id(api_key_id)
                .await?
        } else {
            self.list_auth_api_key_export_records_by_ids(&[api_key_id.to_string()])
                .await?
                .into_iter()
                .find(|record| {
                    !record.is_standalone
                        && user_id.is_none_or(|expected| record.user_id == expected)
                })
        };
        let Some(record) = record else {
            return Ok(());
        };
        if standalone {
            if let Some(mutation) = journal.existing_standalone_api_keys.get_mut(api_key_id) {
                mutation.after = record.into_stored();
            }
        } else if let Some(user_id) = user_id {
            if let Some(mutation) = journal
                .existing_user_api_keys
                .get_mut(&(user_id.to_string(), api_key_id.to_string()))
            {
                mutation.after = record.into_stored();
            }
        }
        Ok(())
    }

    pub(super) async fn rollback_existing_user_groups(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();
        for (group_id, mutation) in &journal.existing_user_groups {
            if mutation.before == mutation.after {
                continue;
            }
            match self
                .restore_user_group_if_matches(&mutation.after, &mutation.before)
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    tracing::warn!(
                        group_id,
                        "skipping missing or concurrently changed user group rollback"
                    );
                }
                Err(error) => failures.push(error),
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "existing user group rollback failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn rollback_existing_users(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();
        for (user_id, mutation) in &journal.existing_users {
            let before = &mutation.before_auth;
            let after = &mutation.after_auth;
            // Passwords are intentionally excluded from the aggregate CAS because a nullable
            // password hash has its own compare-and-write operation below.
            let auth_state_changed = !before.matches_restore_state(after);
            let export_state_changed = match (&mutation.before_export, &mutation.after_export) {
                (Some(before_export), Some(after_export)) => {
                    !before_export.matches_restore_state(after_export)
                        || before_export.rate_limit != after_export.rate_limit
                        || before_export.rate_limit_mode != after_export.rate_limit_mode
                }
                (None, None) => false,
                _ => true,
            };
            let model_settings_changed = mutation.before_model_capability_settings
                != mutation.after_model_capability_settings;
            let feature_settings_changed =
                mutation.before_feature_settings != mutation.after_feature_settings;

            if auth_state_changed
                || export_state_changed
                || model_settings_changed
                || feature_settings_changed
            {
                let restore_result = match (&mutation.after_export, &mutation.before_export) {
                    (Some(expected_export), Some(restored_export)) => {
                        self.restore_local_auth_user_state_if_matches(
                            after,
                            before,
                            expected_export,
                            restored_export,
                            mutation.after_model_capability_settings.as_ref(),
                            mutation.before_model_capability_settings.clone(),
                            mutation.after_feature_settings.as_ref(),
                            mutation.before_feature_settings.clone(),
                        )
                        .await
                    }
                    _ => {
                        tracing::warn!(
                            user_id,
                            "skipping user state rollback because export snapshot is unavailable"
                        );
                        Ok(false)
                    }
                };
                match restore_result {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(
                            user_id,
                            "skipping concurrently changed user state rollback"
                        );
                    }
                    Err(error) => failures.push(error),
                }
            }

            if before.password_hash != after.password_hash {
                match self
                    .restore_local_auth_user_password_hash_if_matches(
                        user_id,
                        after.password_hash.as_deref(),
                        before.password_hash.clone(),
                        chrono::Utc::now(),
                    )
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(user_id, "skipping concurrently changed user password");
                    }
                    Err(error) => failures.push(error),
                }
            }
            if mutation.before_group_ids != mutation.after_group_ids {
                match self
                    .restore_user_groups_if_matches(
                        user_id,
                        &mutation.after_group_ids,
                        &mutation.before_group_ids,
                    )
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(
                            user_id,
                            "skipping concurrently changed user groups rollback"
                        );
                    }
                    Err(error) => failures.push(error),
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "existing user rollback failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn rollback_existing_api_keys(
        &self,
        journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let mut failures = Vec::new();
        for ((user_id, api_key_id), mutation) in &journal.existing_user_api_keys {
            self.rollback_one_existing_api_key(
                Some(user_id),
                api_key_id,
                false,
                mutation,
                &mut failures,
            )
            .await?;
        }
        for (api_key_id, mutation) in &journal.existing_standalone_api_keys {
            self.rollback_one_existing_api_key(None, api_key_id, true, mutation, &mut failures)
                .await?;
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(GatewayError::Internal(format!(
                "existing API key rollback failed for {} object(s)",
                failures.len()
            )))
        }
    }

    pub(super) async fn rollback_one_existing_api_key(
        &self,
        user_id: Option<&str>,
        api_key_id: &str,
        standalone: bool,
        mutation: &ExistingApiKeyMutation,
        failures: &mut Vec<GatewayError>,
    ) -> Result<(), GatewayError> {
        let _ = (user_id, standalone);
        if mutation.before == mutation.after {
            return Ok(());
        }

        match self
            .restore_api_key_if_matches(&mutation.after, &mutation.before)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(
                    api_key_id,
                    "skipping API key rollback after deletion, identity, or concurrent-state conflict"
                );
            }
            Err(error) => failures.push(error),
        }
        Ok(())
    }

    /// Compensate only objects touched by this import, then restore config. Replaying the whole
    /// user checkpoint is intentionally avoided because it could overwrite a concurrent admin
    /// change made after the import wrote a row.
    pub(super) async fn rollback_aggregate_import(
        &self,
        config_checkpoint: &Value,
        _users_checkpoint: &Value,
        _operator_id: Option<&str>,
        rollback_mode: SystemImportMode,
        mutation_journal: &AggregateMutationJournal,
    ) -> Result<(), GatewayError> {
        let cleanup_result = self.rollback_created_users(mutation_journal).await;
        let existing_wallet_result = self.rollback_existing_wallets(mutation_journal).await;
        let existing_users_result = self.rollback_existing_users(mutation_journal).await;
        let existing_groups_result = self.rollback_existing_user_groups(mutation_journal).await;
        let existing_api_keys_result = self.rollback_existing_api_keys(mutation_journal).await;
        let existing_policies_result = self
            .rollback_import_admission_policies(mutation_journal)
            .await;
        let existing_api_keys_result = combine_rollback_results(
            existing_api_keys_result,
            existing_policies_result,
            "API keys and admission policies",
        );
        let config_result = self
            .rollback_aggregate_config(config_checkpoint, rollback_mode, mutation_journal)
            .await;
        let restore_result = combine_rollback_results(
            existing_users_result,
            existing_groups_result,
            "aggregate existing users/groups",
        );
        let restore_result = combine_rollback_results(
            existing_api_keys_result,
            restore_result,
            "aggregate existing API keys",
        );
        let restore_result = combine_rollback_results(restore_result, config_result, "aggregate");
        let restore_result =
            combine_rollback_results(existing_wallet_result, restore_result, "aggregate wallets");
        combine_rollback_results(cleanup_result, restore_result, "aggregate")
    }
}
