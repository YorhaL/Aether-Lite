//! Users import: user groups, users with their API keys and wallets, standalone balance
//! keys, and the daily usage aggregates of the imported users and keys.
//!
//! Exports never carry credentials, so imported passwords and API keys are replaced by
//! unusable tombstones derived from the source identity (which also makes re-imports
//! idempotent), and imported keys start disabled.

use std::collections::{BTreeMap, BTreeSet};

use aether_db::repository::admission::{AdmissionPolicyDocument, AdmissionScopeKind};
use aether_db::repository::auth::{
    CreateStandaloneApiKeyRecord, CreateUserApiKeyRecord, UpdateStandaloneApiKeyBasicRecord,
    UpdateUserApiKeyBasicRecord,
};
use aether_db::repository::users::{normalize_user_group_name, UpsertUserGroupRecord};
use aether_db::usage_aggregates::{OnConflict, Totals, UsageAggregates, UserDailyRow};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::document::*;
use super::import_config::{invalid, merge, Merge};
use super::restore::{self, Before};
use super::{Run, Undo, WalletOwner, UNAVAILABLE};
use crate::api::admin::users::{
    normalize_admin_feature_settings, normalize_admin_list_policy_mode,
    normalize_admin_rate_limit_policy_mode, normalize_admin_user_api_formats,
    normalize_admin_user_ip_rules, normalize_admin_user_string_list,
};
use crate::api::http::{ApiError, ApiResult};
use crate::roles::{is_audit_admin_role, is_full_admin_role, normalize_assignable_user_role};
use crate::{AppState, GatewayError};

#[derive(Default, Serialize)]
struct Stats {
    user_groups: Counter,
    users: Counter,
    api_keys: Counter,
    standalone_keys: Counter,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_aggregates: Option<aether_db::usage_aggregates::ImportSummary>,
    errors: Vec<String>,
}

const TOMBSTONE_PREFIX: &str = "$aether-import-revoked$";

/// A 64-character placeholder hash no credential can match.
fn tombstone(identity: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(identity.as_bytes()));
    format!(
        "{TOMBSTONE_PREFIX}{}",
        &digest[..64 - TOMBSTONE_PREFIX.len()]
    )
}

fn bad(detail: String) -> ApiError {
    invalid(detail)
}

pub(super) struct UsersImport {
    root: Map<String, Value>,
    merge_mode: MergeMode,
    version: (u32, u32),
    operator: Option<String>,
}

impl UsersImport {
    pub(super) fn parse(root: Map<String, Value>, operator: Option<&str>) -> ApiResult<Self> {
        let merge_mode =
            MergeMode::parse(root.get("merge_mode")).map_err(|_| invalid(MERGE_MODE_INVALID))?;
        for field in ["users", "standalone_keys", "user_groups"] {
            Fields(&root).array(field).map_err(bad)?;
        }
        const MALFORMED: &str = "version 必须是 x.y 字符串";
        let raw = match root.get("version") {
            Some(Value::String(version)) if !version.trim().is_empty() => version.trim(),
            _ => return Err(invalid(MALFORMED)),
        };
        let mut parts = raw.split('.').map(str::parse::<u32>);
        let version = match (parts.next(), parts.next()) {
            (Some(Ok(major)), Some(Ok(minor))) => (major, minor),
            _ => return Err(invalid(MALFORMED)),
        };
        required_version(&root, USERS_VERSIONS, "用户数据")?;
        Ok(Self {
            root,
            merge_mode,
            version,
            operator: operator.map(ToOwned::to_owned),
        })
    }

    pub(super) async fn apply(&self, run: &mut Run<'_>) -> ApiResult<Value> {
        let state = run.state;
        if !state.has_auth_user_write_capability()
            || !state.has_auth_wallet_write_capability()
            || !state.has_auth_api_key_writer()
        {
            return Err(ApiError::unavailable(UNAVAILABLE));
        }
        let root = Fields(&self.root);
        let users = root.array("users").map_err(bad)?;
        let aggregates = usage_aggregates(&self.root, users).map_err(bad)?;
        let mut import = Import {
            run,
            doc: self,
            stats: Stats::default(),
            user_ids: BTreeMap::new(),
            api_key_ids: BTreeMap::new(),
            key_hashes: BTreeSet::new(),
        };
        let groups = import
            .groups(root.array("user_groups").map_err(bad)?)
            .await?;
        for (index, user) in users.iter().enumerate() {
            import.user(index, user, &groups).await?;
        }
        import
            .standalone_keys(root.array("standalone_keys").map_err(bad)?)
            .await?;
        import.usage_aggregates(&aggregates).await?;
        Ok(json!({ "message": "用户数据导入成功", "stats": import.stats }))
    }
}

/// Group ids by export id and by normalized name, for resolving user memberships.
#[derive(Default)]
struct GroupIds {
    by_export_id: BTreeMap<String, String>,
    by_name: BTreeMap<String, String>,
}

struct WalletTarget {
    balance: f64,
    limit_mode: String,
    currency: String,
    status: String,
    updated_at_unix_secs: Option<u64>,
}

/// An imported API key, user-owned or standalone.
struct ImportedKey<'a> {
    fields: Fields<'a>,
    hash: String,
    source_id: Option<String>,
    name: Option<String>,
    allowed_providers: Option<Vec<String>>,
    allowed_api_formats: Option<Vec<String>>,
    allowed_models: Option<Vec<String>>,
    ip_rules: Option<Vec<String>>,
    rate_limit: i32,
    daily_usage_limit_usd: Option<f64>,
    concurrent_limit: Option<i32>,
    force_capabilities: Option<Value>,
    expires_at_unix_secs: Option<u64>,
    auto_delete_on_expiry: bool,
    total_requests: Option<u64>,
    total_tokens: Option<u64>,
    total_cost_usd: Option<f64>,
    feature_settings: Option<Value>,
}

impl ImportedKey<'_> {
    fn has(&self, field: &str) -> bool {
        self.fields.has(field)
    }

    fn ip_rules_present(&self) -> bool {
        self.has("ip_rules") || self.has("allowed_ips")
    }

    fn daily_limit_update(&self) -> Option<Option<f64>> {
        self.has("daily_usage_limit_usd")
            .then_some(self.daily_usage_limit_usd)
    }

    fn has_totals(&self) -> bool {
        self.total_requests.is_some()
            || self.total_tokens.is_some()
            || self.total_cost_usd.is_some()
    }
}

struct Import<'r, 'a> {
    run: &'r mut Run<'a>,
    doc: &'r UsersImport,
    stats: Stats,
    user_ids: BTreeMap<String, String>,
    api_key_ids: BTreeMap<String, String>,
    key_hashes: BTreeSet<String>,
}

impl Import<'_, '_> {
    fn state(&self) -> &AppState {
        self.run.state
    }

    /// Writes for a created row: the row's id, or a placeholder in a dry run.
    async fn create(
        &mut self,
        write: impl std::future::Future<Output = Result<Option<String>, GatewayError>>,
    ) -> ApiResult<String> {
        match self.run.dry {
            true => Ok(self.run.placeholder()),
            false => write
                .await?
                .ok_or_else(|| ApiError::unavailable(UNAVAILABLE)),
        }
    }

    /// Logs a user's before-image, with its API keys and admission policies, ahead of an
    /// overwrite: user updates can also revoke the user's keys.
    async fn capture_user(&mut self, id: &str) -> ApiResult<()> {
        let state = self.run.state;
        if self.run.dry {
            return Ok(());
        }
        let ids = [id.to_string()];
        for key in state
            .list_auth_api_key_export_records_by_user_ids(&ids)
            .await?
        {
            if !key.is_standalone {
                self.capture_key(key.into_stored()).await?;
            }
        }
        let policy = restore::admission(state, AdmissionScopeKind::User, id).await?;
        self.run.overwriting(policy);
        if let Some(user) = restore::user(state, id).await? {
            self.run.overwriting(Before::User(user));
        }
        Ok(())
    }

    async fn capture_key(
        &mut self,
        key: aether_db::repository::auth::StoredAuthApiKeyExportRecord,
    ) -> ApiResult<()> {
        let state = self.run.state;
        let policy = restore::admission(state, AdmissionScopeKind::ApiKey, &key.api_key_id).await?;
        self.run.overwriting(policy);
        self.run.overwriting(Before::ApiKey(key));
        Ok(())
    }

    fn map_id(
        map: &mut BTreeMap<String, String>,
        source: Option<String>,
        target: &str,
        field: &str,
    ) -> ApiResult<()> {
        let Some(source) = source else {
            return Ok(());
        };
        if map.insert(source.clone(), target.to_string()).is_some() {
            return Err(invalid(format!("{field} 在导入文档中重复: {source}")));
        }
        Ok(())
    }

    async fn groups(&mut self, groups: &[Value]) -> ApiResult<GroupIds> {
        let state = self.run.state;
        let default_group = state.effective_default_user_group_id().await?;
        let mut existing = state
            .list_user_groups()
            .await?
            .into_iter()
            .map(|group| {
                let key = normalize_user_group_name(&group.name).to_ascii_lowercase();
                (key, (group.id.clone(), group.name.clone()))
            })
            .collect::<BTreeMap<_, _>>();
        let mut ids = GroupIds::default();
        for (index, raw) in groups.iter().enumerate() {
            let path = format!("user_groups[{index}]");
            let group = Fields::object(raw, &path).map_err(bad)?;
            let (export_id, name, record, policy) = group_record(&group, &path).map_err(bad)?;
            if name == "default"
                || default_group.is_some() && export_id.as_deref() == default_group.as_deref()
            {
                if let Some(default_group) = &default_group {
                    if let Some(export_id) = export_id {
                        ids.by_export_id.insert(export_id, default_group.clone());
                    }
                    ids.by_name.insert(name, default_group.clone());
                }
                self.stats.user_groups.skipped += 1;
                continue;
            }
            let found = existing.get(&name).cloned();
            let conflict = || {
                format!(
                    "用户组 '{}' 已存在",
                    found.as_ref().map_or("", |(_, name)| name)
                )
            };
            let id = match merge(
                self.doc.merge_mode,
                found.clone(),
                &mut self.stats.user_groups,
                conflict,
            )? {
                Merge::Skip((id, _)) => id,
                Merge::Overwrite((id, _)) => {
                    if !self.run.dry {
                        let ids = std::slice::from_ref(&id);
                        if let Some(group) = state.list_user_groups_by_ids(ids).await?.pop() {
                            let before = restore::group(state, group.into_stored()).await?;
                            self.run.overwriting(before);
                        }
                    }
                    self.run
                        .exec(state.update_user_group(&id, record, policy))
                        .await?;
                    self.stats.user_groups.updated += 1;
                    id
                }
                Merge::Create => {
                    let display = record.name.clone();
                    let created = async {
                        Ok(state
                            .create_user_group(record, policy)
                            .await?
                            .map(|group| group.id.clone()))
                    };
                    let id = self.create(created).await?;
                    self.run.created(Undo::Group(id.clone()));
                    existing.insert(name.clone(), (id.clone(), display));
                    self.stats.user_groups.created += 1;
                    id
                }
            };
            if let Some(export_id) = export_id {
                ids.by_export_id.insert(export_id, id.clone());
            }
            ids.by_name.insert(name, id);
        }
        for (name, (id, _)) in existing {
            ids.by_name.entry(name).or_insert(id);
        }
        Ok(ids)
    }

    async fn user(&mut self, index: usize, raw: &Value, groups: &GroupIds) -> ApiResult<()> {
        let state = self.run.state;
        let user = Fields::object(raw, &format!("users[{index}]")).map_err(bad)?;
        let source_id = user.string("id").map_err(bad)?;
        let email = user
            .string("email")
            .map_err(bad)?
            .map(|email| email.to_ascii_lowercase());
        let raw_username = user.string("username").map_err(bad)?;
        let raw_role = user
            .string("role")
            .map_err(bad)?
            .unwrap_or_else(|| "user".into());
        let role = normalize_assignable_user_role(&raw_role)
            .ok_or_else(|| invalid(format!("不支持的用户角色: {raw_role}")))?;
        if is_full_admin_role(role) || is_audit_admin_role(role) {
            let label = email
                .or(raw_username)
                .unwrap_or_else(|| format!("users[{index}]"));
            self.stats.users.skipped += 1;
            self.stats
                .errors
                .push(format!("跳过受保护的管理员用户: {label}"));
            return Ok(());
        }
        let username = raw_username
            .or_else(|| {
                email
                    .as_deref()
                    .and_then(|email| email.split('@').next())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| format!("imported-user-{index}"));
        let label = email.clone().unwrap_or_else(|| username.clone());
        let email_verified = user.bool("email_verified").map_err(bad)?.unwrap_or(true);
        if self.doc.version >= (1, 6) && user.has("password_hash") {
            return Err(invalid("用户数据 1.6+ 不允许包含 password_hash 凭据字段"));
        }
        let password_hash = user
            .string("password_hash")
            .map_err(bad)?
            .map(|_| tombstone(&format!("password:{}", Uuid::new_v4())));
        let policy = UserPolicy::read(&user).map_err(bad)?;
        let group_ids = match user.has("group_ids") || user.has("group_names") {
            true => Some(self.user_groups(&user, groups, &label).await?),
            false => None,
        };
        let is_active = user.bool("is_active").map_err(bad)?.unwrap_or(true);
        let capabilities = user.json_object("model_capability_settings").map_err(bad)?;
        let features = user
            .json_object("feature_settings")
            .and_then(normalize_admin_feature_settings)
            .map_err(bad)?;
        let wallet = wallet_target(&user, false).map_err(bad)?;

        let mut existing = match &email {
            Some(email) => state.find_user_auth_by_identifier(email).await?,
            None => None,
        };
        if existing.is_none() {
            existing = state.find_user_auth_by_identifier(&username).await?;
        }
        if let Some(existing) = &existing {
            if is_full_admin_role(&existing.role) || is_audit_admin_role(&existing.role) {
                self.stats.users.skipped += 1;
                self.stats
                    .errors
                    .push(format!("跳过受保护的管理员用户记录: {label}"));
                return Ok(());
            }
        }
        let conflict = || format!("用户 '{label}' 已存在");
        let (user_id, existed) = match merge(
            self.doc.merge_mode,
            existing,
            &mut self.stats.users,
            conflict,
        )? {
            Merge::Skip(_) => return Ok(()),
            Merge::Overwrite(existing) => {
                let id = existing.id.clone();
                self.capture_user(&id).await?;
                if let Some(email) = &email {
                    if state.is_other_user_auth_email_taken(email, &id).await? {
                        return Err(invalid(format!("邮箱已存在: {email}")));
                    }
                }
                if state
                    .is_other_user_auth_username_taken(&username, &id)
                    .await?
                {
                    return Err(invalid(format!("用户名已存在: {username}")));
                }
                let email_changed = email.as_deref().is_some_and(|email| {
                    existing
                        .email
                        .as_deref()
                        .is_none_or(|current| !current.trim().eq_ignore_ascii_case(email.trim()))
                });
                let profile = state.update_local_auth_user_profile(
                    &id,
                    email.is_some(),
                    email.clone(),
                    email_changed.then_some(email_verified),
                    Some(username.clone()),
                );
                self.run.exec(profile).await?;
                if let Some(hash) = &password_hash {
                    if !self.run.dry
                        && !state
                            .reset_local_auth_user_password_and_revoke_sessions(
                                &id,
                                hash.clone(),
                                chrono::Utc::now(),
                            )
                            .await?
                    {
                        return Err(ApiError::unavailable(UNAVAILABLE));
                    }
                }
                let admin_fields = state.update_local_auth_user_admin_fields(
                    &id,
                    Some(role.to_string()),
                    user.has("allowed_providers"),
                    policy.allowed_providers.clone(),
                    user.has("allowed_api_formats"),
                    policy.allowed_api_formats.clone(),
                    user.has("allowed_models"),
                    policy.allowed_models.clone(),
                    user.has("rate_limit"),
                    policy.rate_limit,
                    Some(is_active),
                );
                self.run.exec(admin_fields).await?;
                if user.has("email_verified") {
                    self.stats.errors.push(format!(
                        "用户 '{label}' 的 email_verified 当前不会覆盖已有值"
                    ));
                }
                (id, true)
            }
            Merge::Create => {
                let created = async {
                    let user = state
                        .create_local_auth_user_with_settings(
                            email.clone(),
                            email_verified,
                            username.clone(),
                            password_hash.clone().unwrap_or_else(|| {
                                tombstone(&format!("password:{}", Uuid::new_v4()))
                            }),
                            role.to_string(),
                            policy.allowed_providers.clone(),
                            policy.allowed_api_formats.clone(),
                            policy.allowed_models.clone(),
                            policy.rate_limit,
                        )
                        .await?;
                    Ok(user.map(|user| user.id))
                };
                let id = self.create(created).await?;
                self.run.created(Undo::User(id.clone()));
                (id, false)
            }
        };

        if !self.run.dry {
            if user.has("model_capability_settings") {
                let updated = state
                    .update_user_model_capability_settings(&user_id, capabilities.clone())
                    .await?;
                if capabilities.is_some() && updated.is_none() {
                    return Err(ApiError::unavailable(UNAVAILABLE));
                }
            }
            if user.has("feature_settings") {
                let updated = state
                    .update_user_feature_settings(&user_id, features.clone())
                    .await?;
                if features.is_some() && updated.is_none() {
                    return Err(ApiError::unavailable(UNAVAILABLE));
                }
            }
        }
        if policy.has_modes() {
            let modes = state.update_local_auth_user_policy_modes(
                &user_id,
                policy.allowed_providers_mode.clone(),
                policy.allowed_api_formats_mode.clone(),
                policy.allowed_models_mode.clone(),
                policy.rate_limit_mode.clone(),
            );
            self.run.exec(modes).await?;
        }
        if let Some(group_ids) = &group_ids {
            if !self.run.dry
                && state
                    .replace_user_groups_for_user(&user_id, group_ids)
                    .await?
                    .len()
                    != group_ids.len()
            {
                return Err(invalid(format!("用户 '{label}' 的用户组未能完整写入")));
            }
        }
        if let Some(wallet) = &wallet {
            self.sync_wallet(WalletOwner::User(user_id.clone()), wallet, &label)
                .await?;
        }
        self.stats.users.record(existed);
        Self::map_id(&mut self.user_ids, source_id, &user_id, "users[].id")?;

        let mut keys = BTreeMap::new();
        if !self.run.is_placeholder(&user_id) {
            for key in state
                .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
                .await?
            {
                if !key.is_standalone {
                    keys.insert(key.key_hash.clone(), key);
                }
            }
        }
        for (key_index, raw) in user.array("api_keys").map_err(bad)?.iter().enumerate() {
            let path = format!("users[{index}].api_keys[{key_index}]");
            let Some(key) = self.key(raw, &path)? else {
                self.stats.api_keys.skipped += 1;
                self.stats
                    .errors
                    .push(format!("跳过无效 API Key: 用户 '{label}'"));
                continue;
            };
            let existing = keys.get(&key.hash).cloned();
            if existing.is_none() {
                self.check_foreign_key(&key.hash, "API Key 已存在且属于其他用户或独立余额 Key")
                    .await?;
            }
            let conflict = || format!("用户 '{label}' 的 API Key 已存在");
            let id = match merge(
                self.doc.merge_mode,
                existing,
                &mut self.stats.api_keys,
                conflict,
            )? {
                Merge::Skip(_) => continue,
                Merge::Overwrite(existing) => {
                    let id = existing.api_key_id.clone();
                    let update = UpdateUserApiKeyBasicRecord {
                        user_id: user_id.clone(),
                        api_key_id: id.clone(),
                        key_encrypted: None,
                        key_encrypted_present: false,
                        name: key.name.clone(),
                        name_present: key.name.is_some(),
                        rate_limit: Some(key.rate_limit),
                        rate_limit_present: true,
                        concurrent_limit: key
                            .concurrent_limit
                            .filter(|_| key.has("concurrent_limit")),
                        concurrent_limit_present: key.has("concurrent_limit"),
                        ip_rules: key.ip_rules_present().then(|| key.ip_rules.clone()),
                        feature_settings: key
                            .has("feature_settings")
                            .then(|| key.feature_settings.clone()),
                        routing_group_selection: None,
                    };
                    self.run
                        .exec(state.update_user_api_key_basic(update, key.daily_limit_update()))
                        .await?;
                    let providers = state.set_user_api_key_allowed_providers(
                        &user_id,
                        &id,
                        key.allowed_providers.clone(),
                    );
                    self.run.exec(providers).await?;
                    let capabilities = state.set_user_api_key_force_capabilities(
                        &user_id,
                        &id,
                        key.force_capabilities.clone(),
                    );
                    self.run.exec(capabilities).await?;
                    self.run
                        .exec(state.set_user_api_key_active(&user_id, &id, false))
                        .await?;
                    self.set_totals(&key, &existing).await?;
                    if [
                        "allowed_api_formats",
                        "allowed_models",
                        "expires_at",
                        "auto_delete_on_expiry",
                    ]
                    .iter()
                    .any(|field| key.has(field))
                    {
                        self.stats.errors.push(format!(
                            "用户 '{label}' 的现有 API Key 仅覆盖基础字段；高级导入字段保持原值"
                        ));
                    }
                    self.stats.api_keys.updated += 1;
                    id
                }
                Merge::Create => {
                    let record = CreateUserApiKeyRecord {
                        feature_settings: key.feature_settings.clone(),
                        user_id: user_id.clone(),
                        api_key_id: Uuid::new_v4().to_string(),
                        key_hash: key.hash.clone(),
                        key_encrypted: None,
                        name: key.name.clone(),
                        allowed_providers: key.allowed_providers.clone(),
                        allowed_api_formats: key.allowed_api_formats.clone(),
                        allowed_models: key.allowed_models.clone(),
                        ip_rules: key.ip_rules.clone(),
                        rate_limit: key.rate_limit,
                        concurrent_limit: key.concurrent_limit,
                        force_capabilities: key.force_capabilities.clone(),
                        is_active: false,
                        expires_at_unix_secs: key.expires_at_unix_secs,
                        auto_delete_on_expiry: key.auto_delete_on_expiry,
                        total_requests: key.total_requests.unwrap_or(0),
                        total_tokens: key.total_tokens.unwrap_or(0),
                        total_cost_usd: key.total_cost_usd.unwrap_or(0.0),
                    };
                    let created = async {
                        let key = state
                            .create_user_api_key(record, key.daily_usage_limit_usd)
                            .await?;
                        Ok(key.map(|key| key.api_key_id.clone()))
                    };
                    let id = self.create(created).await?;
                    self.run.created(Undo::UserKey {
                        user_id: user_id.clone(),
                        id: id.clone(),
                    });
                    self.stats.api_keys.created += 1;
                    id
                }
            };
            Self::map_id(&mut self.api_key_ids, key.source_id, &id, "api_key_id")?;
        }
        Ok(())
    }

    /// Resolves a user's groups (by export id or name, plus the default group) and checks
    /// that each exists.
    async fn user_groups(
        &self,
        user: &Fields<'_>,
        groups: &GroupIds,
        label: &str,
    ) -> ApiResult<Vec<String>> {
        let state = self.state();
        let mut ids = BTreeSet::new();
        for id in user.strings("group_ids").map_err(bad)?.unwrap_or_default() {
            ids.insert(groups.by_export_id.get(&id).cloned().unwrap_or(id));
        }
        for name in user
            .strings("group_names")
            .map_err(bad)?
            .unwrap_or_default()
        {
            let name = normalize_user_group_name(&name).to_ascii_lowercase();
            if let Some(id) = groups.by_name.get(&name) {
                ids.insert(id.clone());
            }
        }
        let ids = state
            .include_default_user_group_ids(&ids.into_iter().collect::<Vec<_>>())
            .await?;
        let persisted = ids
            .iter()
            .filter(|id| !self.run.is_placeholder(id))
            .cloned()
            .collect::<Vec<_>>();
        if !persisted.is_empty()
            && state.list_user_groups_by_ids(&persisted).await?.len() != persisted.len()
        {
            return Err(invalid(format!("用户 '{label}' 的用户组不存在")));
        }
        Ok(ids)
    }

    /// Reads an API key entry; `None` when it carries no usable identity (legacy documents).
    fn key<'v>(&mut self, raw: &'v Value, path: &str) -> ApiResult<Option<ImportedKey<'v>>> {
        let fields = Fields::object(raw, path).map_err(bad)?;
        let source_id = fields.string("api_key_id").map_err(bad)?;
        let identity = if self.doc.version >= (1, 6) {
            if ["key", "key_hash", "key_encrypted"]
                .iter()
                .any(|field| fields.has(field))
            {
                return Err(invalid(
                    "用户数据 1.6+ 不允许包含 key、key_hash 或 key_encrypted 凭据字段",
                ));
            }
            if fields.string("credential_state").map_err(bad)?.as_deref() != Some(NOT_EXPORTED) {
                return Err(invalid(
                    "用户数据 1.6+ API Key 必须标记 credential_state=not_exported",
                ));
            }
            let id = source_id
                .clone()
                .ok_or_else(|| invalid("用户数据 1.6+ API Key 必须包含 api_key_id"))?;
            format!("api-key-id:{id}")
        } else {
            let legacy = [
                ("api-key-id", source_id.clone()),
                ("legacy-key-hash", fields.string("key_hash").map_err(bad)?),
                ("legacy-key", fields.string("key").map_err(bad)?),
                (
                    "legacy-key-encrypted",
                    fields.string("key_encrypted").map_err(bad)?,
                ),
            ];
            match legacy
                .into_iter()
                .find_map(|(kind, value)| Some(format!("{kind}:{}", value?)))
            {
                Some(identity) => identity,
                None => return Ok(None),
            }
        };
        let hash = tombstone(&identity);
        if !self.key_hashes.insert(hash.clone()) {
            return Err(invalid("API Key 在导入文档中重复"));
        }
        let ip_field = match fields.has("ip_rules") {
            true => "ip_rules",
            false => "allowed_ips",
        };
        let daily_usage_limit_usd = fields
            .money("daily_usage_limit_usd", "daily_usage_limit_usd")
            .map_err(bad)?;
        if daily_usage_limit_usd.is_some_and(|value| value < 0.0) {
            return Err(invalid("daily_usage_limit_usd 必须大于等于 0"));
        }
        let concurrent_limit = fields.i32("concurrent_limit").map_err(bad)?;
        if concurrent_limit.is_some_and(|value| value < 0) {
            return Err(invalid("concurrent_limit 必须是非负整数"));
        }
        Ok(Some(ImportedKey {
            hash,
            source_id,
            name: fields.string("name").map_err(bad)?,
            allowed_providers: normalize_admin_user_string_list(
                fields.strings("allowed_providers").map_err(bad)?,
                "allowed_providers",
            )
            .map_err(bad)?,
            allowed_api_formats: normalize_admin_user_api_formats(
                fields.strings("allowed_api_formats").map_err(bad)?,
            )
            .map_err(bad)?,
            allowed_models: normalize_admin_user_string_list(
                fields.strings("allowed_models").map_err(bad)?,
                "allowed_models",
            )
            .map_err(bad)?,
            ip_rules: normalize_admin_user_ip_rules(fields.strings(ip_field).map_err(bad)?)
                .map_err(bad)?,
            rate_limit: fields.i32("rate_limit").map_err(bad)?.unwrap_or(0),
            daily_usage_limit_usd,
            concurrent_limit,
            force_capabilities: fields
                .0
                .get("force_capabilities")
                .filter(|value| !value.is_null())
                .cloned(),
            expires_at_unix_secs: fields.unix_secs("expires_at", "expires_at").map_err(bad)?,
            auto_delete_on_expiry: fields
                .bool("auto_delete_on_expiry")
                .map_err(bad)?
                .unwrap_or(false),
            total_requests: fields.count("total_requests").map_err(bad)?,
            total_tokens: fields.count("total_tokens").map_err(bad)?,
            total_cost_usd: fields
                .money("total_cost_usd", "total_cost_usd")
                .map_err(bad)?,
            feature_settings: fields
                .json_object("feature_settings")
                .and_then(normalize_admin_feature_settings)
                .map_err(bad)?,
            fields,
        }))
    }

    /// A key hash not owned where the import expects it must not exist anywhere else.
    async fn check_foreign_key(&self, hash: &str, detail: &'static str) -> ApiResult<()> {
        let now = u64::try_from(chrono::Utc::now().timestamp()).unwrap_or_default();
        let found = self
            .state()
            .data
            .read_auth_api_key_snapshot_by_key_hash_strong(hash, now)
            .await
            .map_err(|error| GatewayError::Internal(error.to_string()))?;
        match found {
            Some(_) => Err(invalid(detail)),
            None => Ok(()),
        }
    }

    async fn set_totals(
        &mut self,
        key: &ImportedKey<'_>,
        existing: &aether_db::repository::auth::StoredAuthApiKeyExportRecord,
    ) -> ApiResult<()> {
        if !key.has_totals() {
            return Ok(());
        }
        let totals = self.state().set_api_key_usage_totals(
            &existing.api_key_id,
            key.total_requests.unwrap_or(existing.total_requests),
            key.total_tokens.unwrap_or(existing.total_tokens),
            key.total_cost_usd.unwrap_or(existing.total_cost_usd),
        );
        self.run.exec(totals).await
    }

    async fn standalone_keys(&mut self, raw_keys: &[Value]) -> ApiResult<()> {
        let state = self.run.state;
        if raw_keys.is_empty() {
            return Ok(());
        }
        let owner = match &self.doc.operator {
            Some(operator) => state
                .find_user_auth_by_id(operator)
                .await?
                .filter(|user| is_full_admin_role(&user.role))
                .map(|user| user.id),
            None => None,
        };
        let Some(owner) = owner else {
            self.stats.standalone_keys.skipped += raw_keys.len() as u64;
            self.stats
                .errors
                .push("无法导入独立余额 Key: 当前管理员用户记录不存在".into());
            return Ok(());
        };
        let mut keys = state
            .list_auth_api_key_export_standalone_records()
            .await?
            .into_iter()
            .map(|key| (key.key_hash.clone(), key))
            .collect::<BTreeMap<_, _>>();
        for (index, raw) in raw_keys.iter().enumerate() {
            let path = format!("standalone_keys[{index}]");
            let Some(key) = self.key(raw, &path)? else {
                self.stats.standalone_keys.skipped += 1;
                self.stats
                    .errors
                    .push(format!("跳过无效独立余额 Key: {path}"));
                continue;
            };
            let unlimited = key.fields.bool("unlimited").map_err(bad)?.unwrap_or(false);
            let wallet = wallet_target(&key.fields, unlimited).map_err(bad)?;
            let existing = keys.get(&key.hash).cloned();
            if existing.is_none() {
                self.check_foreign_key(&key.hash, "独立余额 Key 已存在且属于普通用户")
                    .await?;
            }
            let conflict = || "独立余额 Key 已存在".to_string();
            let (id, label) = match merge(
                self.doc.merge_mode,
                existing,
                &mut self.stats.standalone_keys,
                conflict,
            )? {
                Merge::Skip(_) => continue,
                Merge::Overwrite(existing) => {
                    let id = existing.api_key_id.clone();
                    if !self.run.dry {
                        self.capture_key(existing.clone().into_stored()).await?;
                    }
                    let update = UpdateStandaloneApiKeyBasicRecord {
                        api_key_id: id.clone(),
                        key_encrypted: None,
                        key_encrypted_present: false,
                        name: key.name.clone(),
                        name_present: key.name.is_some(),
                        force_capabilities: None,
                        rate_limit_present: true,
                        rate_limit: Some(key.rate_limit),
                        concurrent_limit_present: key.has("concurrent_limit"),
                        concurrent_limit: key.concurrent_limit,
                        allowed_providers: Some(key.allowed_providers.clone()),
                        allowed_api_formats: Some(key.allowed_api_formats.clone()),
                        allowed_models: Some(key.allowed_models.clone()),
                        ip_rules: key.ip_rules_present().then(|| key.ip_rules.clone()),
                        expires_at_present: false,
                        expires_at_unix_secs: None,
                        auto_delete_on_expiry_present: false,
                        auto_delete_on_expiry: false,
                    };
                    self.run
                        .exec(
                            state.update_standalone_api_key_basic(update, key.daily_limit_update()),
                        )
                        .await?;
                    self.run
                        .exec(state.set_standalone_api_key_active(&id, false))
                        .await?;
                    if key.has("feature_settings") {
                        let features = state.set_standalone_api_key_feature_settings(
                            &id,
                            key.feature_settings.clone(),
                        );
                        self.run.exec(features).await?;
                    }
                    self.set_totals(&key, &existing).await?;
                    if ["expires_at", "auto_delete_on_expiry", "force_capabilities"]
                        .iter()
                        .any(|field| key.has(field))
                    {
                        self.stats
                            .errors
                            .push("现有独立余额 Key 仅覆盖基础字段；高级导入字段保持原值".into());
                    }
                    self.stats.standalone_keys.updated += 1;
                    let label = key
                        .fields
                        .0
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("独立余额 Key");
                    (id, label.to_string())
                }
                Merge::Create => {
                    let record = CreateStandaloneApiKeyRecord {
                        user_id: owner.clone(),
                        api_key_id: Uuid::new_v4().to_string(),
                        key_hash: key.hash.clone(),
                        key_encrypted: None,
                        name: key.name.clone(),
                        allowed_providers: key.allowed_providers.clone(),
                        allowed_api_formats: key.allowed_api_formats.clone(),
                        allowed_models: key.allowed_models.clone(),
                        ip_rules: key.ip_rules.clone(),
                        rate_limit: Some(key.rate_limit),
                        concurrent_limit: key.concurrent_limit,
                        force_capabilities: key.force_capabilities.clone(),
                        is_active: false,
                        expires_at_unix_secs: key.expires_at_unix_secs,
                        auto_delete_on_expiry: key.auto_delete_on_expiry,
                        total_requests: key.total_requests.unwrap_or(0),
                        total_tokens: key.total_tokens.unwrap_or(0),
                        total_cost_usd: key.total_cost_usd.unwrap_or(0.0),
                    };
                    let created = async {
                        let key = state
                            .create_standalone_api_key(record, key.daily_usage_limit_usd)
                            .await?;
                        Ok(key.map(|key| key.api_key_id.clone()))
                    };
                    let id = self.create(created).await?;
                    self.run.created(Undo::StandaloneKey(id.clone()));
                    if key.has("feature_settings") {
                        let features = state.set_standalone_api_key_feature_settings(
                            &id,
                            key.feature_settings.clone(),
                        );
                        self.run.exec(features).await?;
                    }
                    self.stats.standalone_keys.created += 1;
                    (
                        id,
                        key.name.clone().unwrap_or_else(|| "独立余额 Key".into()),
                    )
                }
            };
            if let Some(wallet) = &wallet {
                self.sync_wallet(WalletOwner::ApiKey(id.clone()), wallet, &label)
                    .await?;
            }
            Self::map_id(&mut self.api_key_ids, key.source_id, &id, "api_key_id")?;
        }
        Ok(())
    }

    /// Initializes the owner's wallet and writes the imported snapshot, logging the undo.
    async fn sync_wallet(
        &mut self,
        owner: WalletOwner,
        target: &WalletTarget,
        label: &str,
    ) -> ApiResult<()> {
        let state = self.run.state;
        if self.run.dry {
            return Ok(());
        }
        let failed = |what: &str| GatewayError::Internal(format!("{what} for {label}"));
        let initialized = match &owner {
            WalletOwner::User(id) => {
                state
                    .initialize_auth_user_wallet_with_outcome(id, 0.0, false)
                    .await?
            }
            WalletOwner::ApiKey(id) => {
                state
                    .initialize_auth_api_key_wallet_with_outcome(id, 0.0, false)
                    .await?
            }
        }
        .ok_or_else(|| failed("failed to initialize imported wallet"))?;
        let wallet = &initialized.wallet;
        let owned = match &owner {
            WalletOwner::User(id) => {
                wallet.user_id.as_deref() == Some(id) && wallet.api_key_id.is_none()
            }
            WalletOwner::ApiKey(id) => {
                wallet.api_key_id.as_deref() == Some(id) && wallet.user_id.is_none()
            }
        };
        if !owned {
            return Err(failed("imported wallet owner does not match").into());
        }
        if initialized.created {
            self.run
                .created(Undo::NewWallet(owner.clone(), wallet.clone()));
        }
        let (balance, mode, currency, status) = (
            target.balance,
            &target.limit_mode,
            &target.currency,
            &target.status,
        );
        let synced = match &owner {
            WalletOwner::User(id) => {
                state
                    .update_auth_user_wallet_snapshot(
                        id,
                        balance,
                        mode,
                        currency,
                        status,
                        0.0,
                        target.updated_at_unix_secs,
                    )
                    .await?
            }
            WalletOwner::ApiKey(id) => {
                state
                    .update_auth_api_key_wallet_snapshot(
                        id,
                        balance,
                        mode,
                        currency,
                        status,
                        0.0,
                        target.updated_at_unix_secs,
                    )
                    .await?
            }
        }
        .ok_or_else(|| failed("failed to persist imported wallet snapshot"))?;
        match self.run.undo.last_mut() {
            Some(Undo::NewWallet(_, snapshot)) if initialized.created => *snapshot = synced.clone(),
            _ => self.run.created(Undo::ChangedWallet {
                owner,
                before: initialized.wallet.clone(),
                after: synced.clone(),
            }),
        }
        let matches = (synced.balance - target.balance).abs() <= 1e-8
            && synced.limit_mode == target.limit_mode
            && synced.currency == target.currency
            && synced.status == target.status
            && target
                .updated_at_unix_secs
                .is_none_or(|expected| synced.updated_at_unix_secs == expected);
        if !matches {
            return Err(failed("persisted imported wallet snapshot changed during sync").into());
        }
        Ok(())
    }

    async fn usage_aggregates(&mut self, aggregates: &UsageAggregates) -> ApiResult<()> {
        if aggregates.is_empty() {
            return Ok(());
        }
        check_aggregate_keys(aggregates, &self.user_ids, &self.api_key_ids).map_err(bad)?;
        let on_conflict = match self.doc.merge_mode {
            MergeMode::Skip => OnConflict::Skip,
            MergeMode::Overwrite => OnConflict::Overwrite,
            MergeMode::Error => OnConflict::Error,
        };
        if self.run.dry && on_conflict != OnConflict::Error {
            return Ok(());
        }
        // A dry run can only check rows of users and keys that already exist.
        let persisted = |ids: &BTreeMap<String, String>| {
            ids.iter()
                .filter(|(_, target)| !self.run.is_placeholder(target))
                .map(|(source, target)| (source.clone(), target.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let (user_ids, api_key_ids) = (persisted(&self.user_ids), persisted(&self.api_key_ids));
        let summary = self
            .state()
            .db()?
            .usage_aggregates()
            .import(
                aggregates,
                &user_ids,
                &api_key_ids,
                on_conflict,
                self.run.dry,
            )
            .await
            .map_err(|error| match error {
                aether_db::DataLayerError::InvalidInput(_) => {
                    invalid("usage aggregate import payload is invalid")
                }
                other => other.into(),
            })?;
        self.stats.usage_aggregates = Some(summary);
        Ok(())
    }
}

/// Access-policy fields shared by the create and overwrite paths.
struct UserPolicy {
    allowed_providers: Option<Vec<String>>,
    allowed_api_formats: Option<Vec<String>>,
    allowed_models: Option<Vec<String>>,
    rate_limit: Option<i32>,
    allowed_providers_mode: Option<String>,
    allowed_api_formats_mode: Option<String>,
    allowed_models_mode: Option<String>,
    rate_limit_mode: Option<String>,
}

impl UserPolicy {
    fn read(user: &Fields<'_>) -> Result<Self, String> {
        let allowed_providers = normalize_admin_user_string_list(
            user.strings("allowed_providers")?,
            "allowed_providers",
        )?;
        let allowed_api_formats =
            normalize_admin_user_api_formats(user.strings("allowed_api_formats")?)?;
        let allowed_models =
            normalize_admin_user_string_list(user.strings("allowed_models")?, "allowed_models")?;
        let rate_limit = user.i32("rate_limit")?;
        // Documents without explicit modes derive them from the values that are present.
        let list_mode = |mode: &str, field: &str, values: &Option<Vec<String>>| {
            Ok::<_, String>(
                list_policy_mode(user, mode)?
                    .or_else(|| user.has(field).then(|| legacy_list_mode(values))),
            )
        };
        Ok(Self {
            allowed_providers_mode: list_mode(
                "allowed_providers_mode",
                "allowed_providers",
                &allowed_providers,
            )?,
            allowed_api_formats_mode: list_mode(
                "allowed_api_formats_mode",
                "allowed_api_formats",
                &allowed_api_formats,
            )?,
            allowed_models_mode: list_mode(
                "allowed_models_mode",
                "allowed_models",
                &allowed_models,
            )?,
            rate_limit_mode: rate_policy_mode(user, "rate_limit_mode")?
                .or_else(|| user.has("rate_limit").then(|| legacy_rate_mode(rate_limit))),
            allowed_providers,
            allowed_api_formats,
            allowed_models,
            rate_limit,
        })
    }

    fn has_modes(&self) -> bool {
        self.allowed_providers_mode.is_some()
            || self.allowed_api_formats_mode.is_some()
            || self.allowed_models_mode.is_some()
            || self.rate_limit_mode.is_some()
    }
}

fn list_policy_mode(fields: &Fields<'_>, field: &str) -> Result<Option<String>, String> {
    fields
        .string(field)?
        .map(|mode| normalize_admin_list_policy_mode(&mode).map_err(|_| format!("{field} 不合法")))
        .transpose()
}

fn rate_policy_mode(fields: &Fields<'_>, field: &str) -> Result<Option<String>, String> {
    fields
        .string(field)?
        .map(|mode| {
            normalize_admin_rate_limit_policy_mode(&mode).map_err(|_| format!("{field} 不合法"))
        })
        .transpose()
}

fn legacy_list_mode(values: &Option<Vec<String>>) -> String {
    match values.as_ref().is_some_and(|values| !values.is_empty()) {
        true => "specific".into(),
        false => "unrestricted".into(),
    }
}

fn legacy_rate_mode(value: Option<i32>) -> String {
    match value {
        Some(_) => "custom".into(),
        None => "system".into(),
    }
}

/// `(export id, normalized lowercase name, record, admission policy)` of a group entry.
fn group_record(
    group: &Fields<'_>,
    path: &str,
) -> Result<
    (
        Option<String>,
        String,
        UpsertUserGroupRecord,
        AdmissionPolicyDocument,
    ),
    String,
> {
    let name = normalize_user_group_name(&group.string("name")?.unwrap_or_default());
    if name.is_empty() {
        return Err(format!("{path}.name 不能为空"));
    }
    let allowed_providers =
        normalize_admin_user_string_list(group.strings("allowed_providers")?, "allowed_providers")?;
    let allowed_api_formats =
        normalize_admin_user_api_formats(group.strings("allowed_api_formats")?)?;
    let allowed_models =
        normalize_admin_user_string_list(group.strings("allowed_models")?, "allowed_models")?;
    let rate_limit = group.i32("rate_limit")?;
    if rate_limit.is_some_and(|value| value < 0) {
        return Err(format!("{path}.rate_limit 必须大于等于 0"));
    }
    let daily_limit = group.money("daily_usage_limit_usd", "daily_usage_limit_usd")?;
    if daily_limit.is_some_and(|value| value < 0.0) {
        return Err(format!("{path}.daily_usage_limit_usd 必须大于等于 0"));
    }
    let concurrent_limit = group
        .count("concurrent_limit")?
        .map(|value| u32::try_from(value).map_err(|_| "concurrent_limit 超出范围".to_string()))
        .transpose()?;
    // Unlike users, a group without a value inherits.
    let list_mode = |mode: &str, field: &str, values: &Option<Vec<String>>| {
        Ok::<_, String>(
            list_policy_mode(group, mode)?.unwrap_or_else(|| match group.has(field) {
                true => legacy_list_mode(values),
                false => "inherit".into(),
            }),
        )
    };
    let rate_mode = |mode: &str, present: bool, legacy: &str| {
        Ok::<_, String>(
            rate_policy_mode(group, mode)?.unwrap_or_else(|| match present {
                true => legacy.into(),
                false => "inherit".into(),
            }),
        )
    };
    let rate_limit_mode = rate_mode(
        "rate_limit_mode",
        group.has("rate_limit"),
        &legacy_rate_mode(rate_limit),
    )?;
    let daily_mode = rate_mode("daily_usage_limit_mode", daily_limit.is_some(), "custom")?;
    let concurrent_mode = rate_mode(
        "concurrent_limit_mode",
        concurrent_limit.is_some(),
        "custom",
    )?;
    let policy = AdmissionPolicyDocument::default()
        .with_requests_per_minute(
            (rate_limit_mode == "custom").then_some(rate_limit.unwrap_or(0).max(0) as u32),
        )
        .with_daily_usage_limit_usd(
            (daily_mode == "custom").then_some(daily_limit.unwrap_or(0.0).max(0.0)),
        )
        .with_concurrent_requests(
            (concurrent_mode == "custom").then_some(concurrent_limit.unwrap_or(0)),
        );
    let record = UpsertUserGroupRecord {
        name: name.clone(),
        description: group.string("description")?,
        priority: 0,
        allowed_providers_mode: list_mode(
            "allowed_providers_mode",
            "allowed_providers",
            &allowed_providers,
        )?,
        allowed_api_formats_mode: list_mode(
            "allowed_api_formats_mode",
            "allowed_api_formats",
            &allowed_api_formats,
        )?,
        allowed_models_mode: list_mode("allowed_models_mode", "allowed_models", &allowed_models)?,
        allowed_providers,
        allowed_api_formats,
        allowed_models,
        rate_limit,
        rate_limit_mode,
    };
    Ok((
        group.string("id")?,
        name.to_ascii_lowercase(),
        record,
        policy,
    ))
}

fn wallet_target(owner: &Fields<'_>, unlimited: bool) -> Result<Option<WalletTarget>, String> {
    let wallet = match owner.0.get("wallet") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(wallet)) => Fields(wallet),
        Some(_) => return Err("wallet 必须是对象".into()),
    };
    let limit_mode = match wallet.string("limit_mode")? {
        Some(mode) => match mode.to_ascii_lowercase().as_str() {
            mode @ ("finite" | "unlimited") => mode.to_string(),
            _ => return Err("wallet.limit_mode 仅支持 finite / unlimited".into()),
        },
        None if wallet.bool("unlimited")?.unwrap_or(unlimited) => "unlimited".into(),
        None => "finite".into(),
    };
    Ok(Some(WalletTarget {
        balance: wallet.money("balance", "wallet.balance")?.unwrap_or(0.0),
        limit_mode,
        currency: wallet.string("currency")?.unwrap_or_else(|| "USD".into()),
        status: wallet.string("status")?.unwrap_or_else(|| "active".into()),
        updated_at_unix_secs: wallet.unix_secs("updated_at", "wallet.updated_at")?,
    }))
}

/// The document's aggregates, plus per-user rows (dated on the export day) for request and
/// token counts the user records carry beyond what the aggregates already cover.
fn usage_aggregates(root: &Map<String, Value>, users: &[Value]) -> Result<UsageAggregates, String> {
    let mut aggregates = match root.get("usage_aggregates") {
        None | Some(Value::Null) => UsageAggregates::default(),
        Some(value) => serde_json::from_value::<UsageAggregates>(value.clone())
            .map_err(|error| format!("usage_aggregates 格式无效: {error}"))?,
    };
    let exported = Fields(root).string("exported_at").ok().flatten();
    let day = exported
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
        .map_or_else(|| chrono::Utc::now().timestamp(), |value| value.timestamp())
        .max(0);
    let day = day - day % 86_400;

    let mut covered = BTreeMap::<String, (i64, i64)>::new();
    for row in &aggregates.stats_user_daily {
        let totals = &row.totals;
        let tokens = [
            totals.input_tokens,
            totals.output_tokens,
            totals.cache_creation_tokens,
            totals.cache_read_tokens,
        ]
        .into_iter()
        .fold(0i64, i64::saturating_add);
        let entry = covered.entry(row.user_id.clone()).or_default();
        *entry = (
            entry.0.saturating_add(totals.total_requests),
            entry.1.saturating_add(tokens),
        );
    }
    for (index, raw) in users.iter().enumerate() {
        let user = Fields::object(raw, &format!("users[{index}]"))?;
        let Some(user_id) = user.string("id")? else {
            continue;
        };
        let requests = user.count("request_count")?.unwrap_or(0) as i64;
        let tokens = user.count("total_tokens")?.unwrap_or(0) as i64;
        let (seen_requests, seen_tokens) = covered.get(&user_id).copied().unwrap_or_default();
        let (requests, tokens) = (
            (requests - seen_requests).max(0),
            (tokens - seen_tokens).max(0),
        );
        if requests == 0 && tokens == 0 {
            continue;
        }
        match aggregates
            .stats_user_daily
            .iter_mut()
            .rev()
            .find(|row| row.user_id == user_id)
        {
            Some(row) => {
                row.totals.total_requests = row.totals.total_requests.saturating_add(requests);
                row.totals.success_requests = row.totals.success_requests.saturating_add(requests);
                row.totals.input_tokens = row.totals.input_tokens.saturating_add(tokens);
            }
            None => aggregates.stats_user_daily.push(UserDailyRow {
                username: user.string("username")?,
                user_id,
                date_unix_secs: day,
                totals: Totals {
                    total_requests: requests,
                    success_requests: requests,
                    input_tokens: tokens,
                    ..Totals::default()
                },
            }),
        }
    }
    check_aggregate_storage(&aggregates)?;
    Ok(aggregates)
}

fn check_totals(totals: &Totals, date: i64, prefix: &str) -> Result<(), String> {
    if chrono::DateTime::from_timestamp(date, 0).is_none() || date < 0 {
        return Err(format!("{prefix}.date_unix_secs 超出数据库时间范围"));
    }
    for (field, value) in [
        ("total_requests", totals.total_requests),
        ("success_requests", totals.success_requests),
        ("error_requests", totals.error_requests),
    ] {
        if i32::try_from(value).is_err() || value < 0 {
            return Err(format!("{prefix}.{field} 超出数据库请求计数范围"));
        }
    }
    for (field, value) in [
        ("input_tokens", totals.input_tokens),
        ("output_tokens", totals.output_tokens),
        ("cache_creation_tokens", totals.cache_creation_tokens),
        ("cache_read_tokens", totals.cache_read_tokens),
    ] {
        if value < 0 {
            return Err(format!("{prefix}.{field} 超出数据库整数范围"));
        }
    }
    check_money(totals.total_cost, &format!("{prefix}.total_cost"))
}

fn check_aggregate_storage(aggregates: &UsageAggregates) -> Result<(), String> {
    for (index, row) in aggregates.stats_daily.iter().enumerate() {
        let prefix = format!("usage_aggregates.stats_daily[{index}]");
        check_totals(&row.totals, row.date_unix_secs, &prefix)?;
        check_money(
            row.actual_total_cost,
            &format!("{prefix}.actual_total_cost"),
        )?;
        if row
            .aggregated_at_unix_secs
            .is_some_and(|at| at < 0 || chrono::DateTime::from_timestamp(at, 0).is_none())
        {
            return Err(format!(
                "{prefix}.aggregated_at_unix_secs 超出数据库时间范围"
            ));
        }
    }
    for (index, row) in aggregates.stats_user_daily.iter().enumerate() {
        check_totals(
            &row.totals,
            row.date_unix_secs,
            &format!("usage_aggregates.stats_user_daily[{index}]"),
        )?;
    }
    for (index, row) in aggregates.stats_daily_api_key.iter().enumerate() {
        check_totals(
            &row.totals,
            row.date_unix_secs,
            &format!("usage_aggregates.stats_daily_api_key[{index}]"),
        )?;
    }
    Ok(())
}

/// Two document rows must not land on the same `(target, day)`.
fn check_aggregate_keys(
    aggregates: &UsageAggregates,
    user_ids: &BTreeMap<String, String>,
    api_key_ids: &BTreeMap<String, String>,
) -> Result<(), String> {
    let duplicate = |table: &str, date: i64| {
        format!("{table} aggregate already exists for date_unix_secs={date}")
    };
    let mut seen = BTreeSet::new();
    for row in &aggregates.stats_daily {
        if !seen.insert((String::new(), row.date_unix_secs)) {
            return Err(duplicate("stats_daily", row.date_unix_secs));
        }
    }
    let mut seen = BTreeSet::new();
    for row in &aggregates.stats_user_daily {
        if let Some(target) = user_ids.get(&row.user_id) {
            if !seen.insert((target, row.date_unix_secs)) {
                return Err(duplicate("stats_user_daily", row.date_unix_secs));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for row in &aggregates.stats_daily_api_key {
        if let Some(target) = api_key_ids.get(&row.api_key_id) {
            if !seen.insert((target, row.date_unix_secs)) {
                return Err(duplicate("stats_daily_api_key", row.date_unix_secs));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tombstones_are_unusable_64_char_hashes_stable_per_identity() {
        let hash = tombstone("api-key-id:abc");
        assert_eq!(hash.len(), 64);
        assert!(hash.starts_with(TOMBSTONE_PREFIX));
        assert_eq!(hash, tombstone("api-key-id:abc"));
        assert_ne!(hash, tombstone("api-key-id:abd"));
    }

    #[test]
    fn user_counters_beyond_aggregates_become_export_day_rows() {
        let root = json!({
            "exported_at": "2026-03-04T05:06:07Z",
            "usage_aggregates": { "stats_user_daily": [{
                "user_id": "u1", "username": "one", "date_unix_secs": 0,
                "total_requests": 2, "success_requests": 2, "error_requests": 0,
                "input_tokens": 10, "output_tokens": 0, "cache_creation_tokens": 0,
                "cache_read_tokens": 0, "total_cost": 0.5
            }]},
        });
        let users = [
            json!({ "id": "u1", "request_count": 5, "total_tokens": 10 }),
            json!({ "id": "u2", "username": "two", "request_count": 3 }),
            json!({ "id": "u3" }),
        ];
        let aggregates = usage_aggregates(root.as_object().unwrap(), &users).unwrap();
        let rows = &aggregates.stats_user_daily;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].totals.total_requests, 5);
        assert_eq!(rows[1].user_id, "u2");
        assert_eq!(rows[1].date_unix_secs % 86_400, 0);
        assert_eq!(rows[1].totals.total_requests, 3);
    }

    #[test]
    fn aggregate_rows_may_not_collide_after_remapping() {
        let row = |user: &str| UserDailyRow {
            user_id: user.into(),
            username: None,
            date_unix_secs: 86_400,
            totals: Totals::default(),
        };
        let aggregates = UsageAggregates {
            stats_user_daily: vec![row("a"), row("b")],
            ..UsageAggregates::default()
        };
        let ids = BTreeMap::from([
            ("a".to_string(), "t".to_string()),
            ("b".to_string(), "t".to_string()),
        ]);
        assert!(check_aggregate_keys(&aggregates, &ids, &BTreeMap::new()).is_err());
        assert!(check_aggregate_keys(&aggregates, &BTreeMap::new(), &BTreeMap::new()).is_ok());
    }
}
