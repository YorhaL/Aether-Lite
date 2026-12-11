//! System data transfer: `/api/admin/system/{config,users,data}/{export,import}`.
//!
//! Exports return credentials and are never cacheable; imports are serialized
//! cluster-wide through the system import lease.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;

use super::super::support::{detail_response, AdminResult};
use super::super::{AdminContext, AdminRouteSpec, AdminRoutes};
use crate::admin_api::{
    execute_admin_system_import_exclusively, export_system_data, import_system_data,
    AdminSystemImportLockError, SystemTransferKind,
};
use crate::handlers::shared::attach_admin_audit_response;
use crate::AppState;

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("system_manage", kind, "admin:system")
}

/// Per-kind route and audit metadata.
struct Transfer {
    kind: SystemTransferKind,
    export_path: &'static str,
    import_path: &'static str,
    export_spec: AdminRouteSpec,
    import_spec: AdminRouteSpec,
    /// `(event, action, object type, object id)` for exports.
    export_audit: (&'static str, &'static str, &'static str, &'static str),
    /// `(event, action, object type)` for imports; the object id is always `global`.
    import_audit: (&'static str, &'static str, &'static str),
}

const TRANSFERS: [Transfer; 3] = [
    Transfer {
        kind: SystemTransferKind::Config,
        export_path: "/api/admin/system/config/export",
        import_path: "/api/admin/system/config/import",
        export_spec: spec("config_export"),
        import_spec: spec("config_import"),
        export_audit: (
            "admin_system_config_exported",
            "export_system_config",
            "system_config_export",
            "global",
        ),
        import_audit: (
            "admin_system_config_imported",
            "import_system_config",
            "system_config_import",
        ),
    },
    Transfer {
        kind: SystemTransferKind::Users,
        export_path: "/api/admin/system/users/export",
        import_path: "/api/admin/system/users/import",
        export_spec: spec("users_export"),
        import_spec: spec("users_import"),
        export_audit: (
            "admin_system_users_exported",
            "export_system_users",
            "user_export",
            "all_users",
        ),
        import_audit: (
            "admin_system_users_imported",
            "import_system_users",
            "system_users_import",
        ),
    },
    Transfer {
        kind: SystemTransferKind::Data,
        export_path: "/api/admin/system/data/export",
        import_path: "/api/admin/system/data/import",
        export_spec: spec("data_export"),
        import_spec: spec("data_import"),
        export_audit: (
            "admin_system_data_exported",
            "export_system_data",
            "system_data_export",
            "global",
        ),
        import_audit: (
            "admin_system_data_imported",
            "import_system_data",
            "system_data_import",
        ),
    },
];

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    TRANSFERS.iter().fold(routes, |routes, transfer| {
        let (kind, export_audit, import_audit) =
            (transfer.kind, transfer.export_audit, transfer.import_audit);
        routes
            .get(
                transfer.export_path,
                transfer.export_spec,
                move |State(state): State<AppState>| export(state, kind, export_audit),
            )
            .post(
                transfer.import_path,
                transfer.import_spec,
                move |State(state): State<AppState>, admin: AdminContext, body: Bytes| {
                    import(state, admin, body, kind, import_audit)
                },
            )
    })
}

async fn export(
    state: AppState,
    kind: SystemTransferKind,
    (event, action, object_type, object_id): (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ),
) -> AdminResult {
    let payload = export_system_data(&state, kind).await?;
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
    kind: SystemTransferKind,
    (event, action, object_type): (&'static str, &'static str, &'static str),
) -> AdminResult {
    let operator_id = admin.principal().map(|principal| principal.user_id.clone());
    let outcome = execute_admin_system_import_exclusively(
        &state,
        import_system_data(&state, kind, &body, operator_id.as_deref()),
    )
    .await;
    let outcome = match outcome {
        Ok(outcome) => outcome?,
        Err(lock_error) => return Ok(import_lock_error_response(lock_error)),
    };
    Ok(match outcome {
        Ok(payload) => attach_admin_audit_response(
            Json(payload).into_response(),
            event,
            action,
            object_type,
            "global",
        ),
        Err((status, payload)) => (status, Json(payload)).into_response(),
    })
}

fn import_lock_error_response(error: AdminSystemImportLockError) -> Response {
    match error {
        AdminSystemImportLockError::Conflict => detail_response(
            StatusCode::CONFLICT,
            "已有系统数据导入正在执行，请等待当前导入完成后再试",
        ),
        AdminSystemImportLockError::Unavailable => detail_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "系统数据导入服务暂时不可用",
        ),
        AdminSystemImportLockError::Lost => detail_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "系统数据导入锁已丢失，操作已停止；可能存在部分已提交变更，请检查运行状态后重试",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::import_lock_error_response;
    use crate::admin_api::{
        release_admin_system_import_lease, try_acquire_admin_system_import_lease,
    };
    use axum::http::StatusCode;

    #[tokio::test]
    async fn admin_system_import_lock_serializes_and_releases_imports() {
        let app = crate::AppState::new().expect("app state should build");
        let first = try_acquire_admin_system_import_lease(&app)
            .await
            .expect("first import should acquire the lock");
        let conflict = try_acquire_admin_system_import_lease(&app)
            .await
            .map_err(import_lock_error_response)
            .expect_err("concurrent import must be rejected");
        assert_eq!(conflict.status(), StatusCode::CONFLICT);
        release_admin_system_import_lease(&app, &first).await;
        let second = try_acquire_admin_system_import_lease(&app)
            .await
            .expect("lock should be reusable after release");
        release_admin_system_import_lease(&app, &second).await;
    }
}
