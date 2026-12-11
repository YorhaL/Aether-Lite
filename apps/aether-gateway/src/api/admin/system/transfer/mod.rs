//! System data transfer: `/api/admin/system/{config,users,data}/{export,import}`.
//!
//! Exports are redacted and never cacheable. Imports are serialized cluster-wide by a
//! runtime lease and run twice through the same code: a dry run that validates the whole
//! document against the current data without writing, then the real run, which keeps an
//! undo log so a failure part-way through removes every row it created and restores the
//! wallets it changed.

mod document;
mod export;
mod import_config;
mod import_users;
mod restore;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use aether_db::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use aether_runtime_state::{RuntimeLockLease, RuntimeState};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};
use uuid::Uuid;

pub(crate) use self::document::serialize_admin_system_users_export_wallet;
use self::document::{parse_root, required_version, MergeMode, DATA_VERSION};
use self::import_config::ConfigImport;
use self::import_users::UsersImport;
use super::super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::api::http::{ApiError, ApiResult, Json};
use crate::handlers::shared::attach_admin_audit_response;
use crate::{AppState, GatewayError};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

#[derive(Clone, Copy)]
enum Kind {
    Config,
    Users,
    Data,
}

/// Paths, route kinds and audit `(event, action, object type[, object id])` per document.
type Transfer = (
    Kind,
    [&'static str; 2],
    [&'static str; 2],
    [&'static str; 4],
    [&'static str; 3],
);

const TRANSFERS: [Transfer; 3] = [
    (
        Kind::Config,
        [
            "/api/admin/system/config/export",
            "/api/admin/system/config/import",
        ],
        ["config_export", "config_import"],
        [
            "admin_system_config_exported",
            "export_system_config",
            "system_config_export",
            "global",
        ],
        [
            "admin_system_config_imported",
            "import_system_config",
            "system_config_import",
        ],
    ),
    (
        Kind::Users,
        [
            "/api/admin/system/users/export",
            "/api/admin/system/users/import",
        ],
        ["users_export", "users_import"],
        [
            "admin_system_users_exported",
            "export_system_users",
            "user_export",
            "all_users",
        ],
        [
            "admin_system_users_imported",
            "import_system_users",
            "system_users_import",
        ],
    ),
    (
        Kind::Data,
        [
            "/api/admin/system/data/export",
            "/api/admin/system/data/import",
        ],
        ["data_export", "data_import"],
        [
            "admin_system_data_exported",
            "export_system_data",
            "system_data_export",
            "global",
        ],
        [
            "admin_system_data_imported",
            "import_system_data",
            "system_data_import",
        ],
    ),
];

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    TRANSFERS.into_iter().fold(
        routes,
        |routes, (kind, [export_path, import_path], [export_kind, import_kind], exported, imported)| {
            routes
                .get(
                    export_path,
                    spec(export_kind),
                    move |State(state): State<AppState>| export(state, kind, exported),
                )
                .post(
                    import_path,
                    spec(import_kind),
                    move |State(state): State<AppState>, admin: AdminContext, body: Bytes| {
                        import(state, admin, body, kind, imported)
                    },
                )
        },
    )
}

async fn export(state: AppState, kind: Kind, audit: [&'static str; 4]) -> ApiResult<Response> {
    let payload = match kind {
        Kind::Config => export::export_config(&state).await?,
        Kind::Users => export::export_users(&state).await?,
        Kind::Data => export::export_data(&state).await?,
    };
    let [event, action, object_type, object_id] = audit;
    let mut response = attach_admin_audit_response(
        Json(payload).into_response(),
        event,
        action,
        object_type,
        object_id,
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

async fn import(
    state: AppState,
    admin: AdminContext,
    body: Bytes,
    kind: Kind,
    audit: [&'static str; 3],
) -> ApiResult<Response> {
    let operator = admin.principal().map(|principal| principal.user_id.clone());
    let import = run_import(&state, kind, &body, operator.as_deref());
    let payload = exclusively(&state, import).await??;
    let [event, action, object_type] = audit;
    Ok(attach_admin_audit_response(
        Json(payload).into_response(),
        event,
        action,
        object_type,
        "global",
    ))
}

async fn run_import(
    state: &AppState,
    kind: Kind,
    body: &[u8],
    operator: Option<&str>,
) -> ApiResult<Value> {
    let root = parse_root(body)?;
    let (config, users) = match kind {
        Kind::Config => (Some(ConfigImport::parse(root)?), None),
        Kind::Users => (None, Some(UsersImport::parse(root, operator)?)),
        Kind::Data => {
            required_version(&root, &[DATA_VERSION], "聚合数据")?;
            let merge_mode = json!(MergeMode::parse(root.get("merge_mode"))?);
            let part = |field: &str| match root.get(field) {
                Some(Value::Object(part)) => {
                    let mut part = part.clone();
                    part.insert("merge_mode".into(), merge_mode.clone());
                    Ok(part)
                }
                Some(_) => Err(ApiError::bad_request(format!("{field} 必须是对象"))),
                None => Err(ApiError::bad_request(format!("{field} 为必填字段"))),
            };
            let config = ConfigImport::parse(part("config_data")?)?;
            (
                Some(config),
                Some(UsersImport::parse(part("user_data")?, operator)?),
            )
        }
    };

    let mut dry_run = Run::new(state, true);
    apply(config.as_ref(), users.as_ref(), &mut dry_run).await?;
    let mut run = Run::new(state, false);
    let result = apply(config.as_ref(), users.as_ref(), &mut run).await;
    Ok(match run.finish(result).await? {
        (Some(config), Some(users)) => {
            json!({ "message": "聚合数据导入成功", "config": config, "users": users })
        }
        (config, users) => config.or(users).unwrap_or(Value::Null),
    })
}

async fn apply(
    config: Option<&ConfigImport>,
    users: Option<&UsersImport>,
    run: &mut Run<'_>,
) -> ApiResult<(Option<Value>, Option<Value>)> {
    let config = match config {
        Some(config) => Some(config.apply(run).await?),
        None => None,
    };
    let users = match users {
        Some(users) => Some(users.apply(run).await?),
        None => None,
    };
    Ok((config, users))
}

pub(super) const UNAVAILABLE: &str = "Admin system data unavailable";

/// A row an import created or changed, undone newest-first on failure.
pub(super) enum Undo {
    /// An overwritten record's before-image.
    Restore(Box<restore::Before>),
    GlobalModel(String),
    Provider(String),
    Endpoint {
        provider_id: String,
        id: String,
    },
    ProviderKey {
        provider_id: String,
        id: String,
    },
    ProviderModel {
        provider_id: String,
        id: String,
    },
    OAuth(String),
    Config(String),
    Group(String),
    User(String),
    UserKey {
        user_id: String,
        id: String,
    },
    StandaloneKey(String),
    /// A wallet the import created; deleted only while it still matches this snapshot.
    NewWallet(WalletOwner, StoredWalletSnapshot),
    /// A pre-existing wallet; restored only while it still holds the imported values.
    ChangedWallet {
        owner: WalletOwner,
        before: StoredWalletSnapshot,
        after: StoredWalletSnapshot,
    },
}

#[derive(Clone)]
pub(super) enum WalletOwner {
    User(String),
    ApiKey(String),
}

impl WalletOwner {
    pub(super) fn id(&self) -> &str {
        match self {
            Self::User(id) | Self::ApiKey(id) => id,
        }
    }

    fn lookup(&self) -> WalletLookupKey<'_> {
        match self {
            Self::User(id) => WalletLookupKey::UserId(id),
            Self::ApiKey(id) => WalletLookupKey::ApiKeyId(id),
        }
    }
}

/// One pass over an import document. A dry run reads but never writes: every write is
/// replaced by its simulated result and new rows get placeholder ids.
pub(super) struct Run<'a> {
    pub(super) state: &'a AppState,
    pub(super) dry: bool,
    undo: Vec<Undo>,
    placeholders: BTreeSet<String>,
}

impl<'a> Run<'a> {
    fn new(state: &'a AppState, dry: bool) -> Self {
        Self {
            state,
            dry,
            undo: Vec::new(),
            placeholders: BTreeSet::new(),
        }
    }

    /// Awaits `write` (no row back is a 503), or returns `simulated()` in a dry run,
    /// where the never-polled future does nothing.
    pub(super) async fn write<T>(
        &self,
        write: impl Future<Output = Result<Option<T>, GatewayError>>,
        simulated: impl FnOnce() -> T,
    ) -> ApiResult<T> {
        if self.dry {
            return Ok(simulated());
        }
        write
            .await?
            .ok_or_else(|| ApiError::unavailable(UNAVAILABLE))
    }

    /// [`Self::write`] for a write whose result is not needed.
    pub(super) async fn exec<T>(
        &self,
        write: impl Future<Output = Result<Option<T>, GatewayError>>,
    ) -> ApiResult<()> {
        self.write(async { Ok(write.await?.map(drop)) }, || ())
            .await
    }

    /// The id of a row the dry run pretends to create.
    pub(super) fn placeholder(&mut self) -> String {
        let id = format!("dry-run-{}", Uuid::new_v4());
        self.placeholders.insert(id.clone());
        id
    }

    pub(super) fn is_placeholder(&self, id: &str) -> bool {
        self.placeholders.contains(id)
    }

    /// Logs the before-image of a record about to be overwritten.
    pub(super) fn overwriting(&mut self, before: restore::Before) {
        self.created(Undo::Restore(Box::new(before)));
    }

    pub(super) fn created(&mut self, undo: Undo) {
        if !self.dry {
            self.undo.push(undo);
        }
    }

    async fn finish<T>(self, result: ApiResult<T>) -> ApiResult<T> {
        let Err(error) = result else {
            return result;
        };
        match self.rollback().await {
            0 => Err(error),
            failures => {
                tracing::error!(
                    failures,
                    "system import failed and its compensation was incomplete"
                );
                Err(GatewayError::Internal(format!(
                    "system import compensation failed for {failures} object(s)"
                ))
                .into())
            }
        }
    }

    /// Undoes the log newest-first and counts failed steps. An owner whose wallet could
    /// not be compensated is kept, so a funded wallet is never orphaned.
    async fn rollback(self) -> usize {
        let state = self.state;
        let mut children = BTreeMap::<&str, (Vec<String>, Vec<String>)>::new();
        for undo in &self.undo {
            match undo {
                Undo::Endpoint { provider_id, id } => {
                    children.entry(provider_id).or_default().0.push(id.clone())
                }
                Undo::ProviderKey { provider_id, id } => {
                    children.entry(provider_id).or_default().1.push(id.clone())
                }
                _ => {}
            }
        }
        let mut kept = BTreeSet::<String>::new();
        let mut failures = 0;
        for undo in self.undo.iter().rev() {
            let done = match undo {
                Undo::Restore(before) => match restore::apply(state, before).await {
                    Ok(restored) => {
                        if !restored {
                            tracing::warn!(
                                "system import rollback kept a concurrently changed record"
                            );
                        }
                        true
                    }
                    Err(_) => false,
                },
                Undo::GlobalModel(id) => state.delete_admin_global_model(id).await.is_ok(),
                Undo::Provider(id) => {
                    let (endpoints, keys) = children.get(id.as_str()).cloned().unwrap_or_default();
                    let refs = state
                        .cleanup_deleted_provider_catalog_refs(id, true, &endpoints, &keys)
                        .await;
                    let deleted = state.delete_provider_catalog_provider(id).await;
                    refs.is_ok() && deleted.is_ok()
                }
                Undo::Endpoint { id, .. } => {
                    state.delete_provider_catalog_endpoint(id).await.is_ok()
                }
                Undo::ProviderKey { id, .. } => state.delete_provider_catalog_key(id).await.is_ok(),
                Undo::ProviderModel { provider_id, id } => state
                    .delete_admin_provider_model(provider_id, id)
                    .await
                    .is_ok(),
                Undo::OAuth(provider_type) => state
                    .data
                    .delete_oauth_provider_config_if_unlinked(provider_type)
                    .await
                    .is_ok(),
                Undo::Config(key) => state.delete_system_config_value(key).await.is_ok(),
                Undo::Group(id) => state.delete_user_group(id).await.is_ok(),
                Undo::User(id) => {
                    kept.contains(id)
                        || state
                            .rollback_provisional_auth_user_with_wallet(id, None)
                            .await
                            .is_ok()
                }
                Undo::UserKey { user_id, id } if kept.contains(id) => {
                    kept.insert(user_id.clone());
                    true
                }
                Undo::UserKey { user_id, id } => {
                    state.delete_user_api_key(user_id, id).await.is_ok()
                }
                Undo::StandaloneKey(id) => {
                    kept.contains(id) || state.delete_standalone_api_key(id).await.is_ok()
                }
                Undo::NewWallet(owner, snapshot) => {
                    let deleted = state
                        .delete_wallet_if_snapshot_matches_and_unreferenced(
                            snapshot,
                            owner.lookup(),
                        )
                        .await;
                    let done = matches!(deleted, Ok(true));
                    if !done {
                        kept.insert(owner.id().to_string());
                    }
                    done
                }
                Undo::ChangedWallet {
                    owner,
                    before,
                    after,
                } => matches!(
                    state
                        .restore_wallet_if_snapshot_matches(before, after, owner.lookup())
                        .await,
                    Ok(true)
                ),
            };
            failures += usize::from(!done);
        }
        failures
    }
}

const LOCK_KEY: &str = "admin:system:import";
const LOCK_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const LOCK_HEARTBEAT: Duration = Duration::from_secs(5 * 60);
const LOCK_LOST: &str =
    "系统数据导入锁已丢失，操作已停止；可能存在部分已提交变更，请检查运行状态后重试";

/// Releases the lease if the import future is dropped before it finishes.
struct LeaseGuard {
    runtime: Arc<RuntimeState>,
    lease: Option<RuntimeLockLease>,
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        let (Some(lease), Ok(handle)) = (self.lease.take(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        let runtime = self.runtime.clone();
        drop(handle.spawn(async move {
            if !matches!(runtime.lock_release(&lease).await, Ok(true)) {
                tracing::warn!(lock_key = %lease.key, "admin system import lock release failed");
            }
        }));
    }
}

/// Runs `operation` holding the cluster-wide import lease, renewed on a heartbeat;
/// losing the lease cancels the operation.
async fn exclusively<T>(state: &AppState, operation: impl Future<Output = T>) -> ApiResult<T> {
    let runtime = state.runtime_state.clone();
    let owner = Uuid::new_v4().to_string();
    let lease = match runtime.lock_try_acquire(LOCK_KEY, &owner, LOCK_TTL).await {
        Ok(Some(lease)) => lease,
        Ok(None) => {
            return Err(ApiError::Detail(
                StatusCode::CONFLICT,
                "已有系统数据导入正在执行，请等待当前导入完成后再试".into(),
            ))
        }
        Err(error) => {
            tracing::warn!(error = %error, "admin system import lock acquisition failed");
            return Err(ApiError::unavailable("系统数据导入服务暂时不可用"));
        }
    };
    let mut guard = LeaseGuard {
        runtime: runtime.clone(),
        lease: Some(lease.clone()),
    };
    let heartbeat = async {
        let mut ticks = tokio::time::interval(LOCK_HEARTBEAT);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticks.tick().await;
        loop {
            ticks.tick().await;
            if !matches!(runtime.lock_renew(&lease, LOCK_TTL).await, Ok(true)) {
                tracing::warn!(lock_key = %lease.key, "admin system import lock lost; cancelling");
                return;
            }
        }
    };
    let result = tokio::select! {
        biased;
        () = heartbeat => return Err(ApiError::unavailable(LOCK_LOST)),
        result = operation => result,
    };
    let released = runtime.lock_release(&lease).await;
    if released.is_ok() {
        guard.lease = None;
    }
    match released {
        Ok(true) => Ok(result),
        _ => {
            tracing::warn!(lock_key = %lease.key, "admin system import lock was lost at release");
            Err(ApiError::unavailable(LOCK_LOST))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn import_lease_rejects_concurrent_imports_and_is_released_afterwards() {
        let state = AppState::new().expect("app state should build");
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let holder = exclusively(&state, async {
            let _ = released.await;
        });
        let contender = async {
            tokio::task::yield_now().await;
            let outcome = exclusively(&state, async {}).await;
            let _ = release.send(());
            outcome
        };
        let (held, contended) = tokio::join!(holder, contender);
        assert!(held.is_ok());
        let rejected = contended.expect_err("a concurrent import must be rejected");
        assert_eq!(rejected.into_response().status(), StatusCode::CONFLICT);
        assert!(exclusively(&state, async {}).await.is_ok());
    }
}
