//! Characterization tests for system configuration / user export and import.
//!
//! They pin the observable behavior of `/api/admin/system/{config,users}/*`
//! (merge modes, cross-database restore, credential placeholders, validation)
//! so the transfer engine can be restructured safely.

mod common;

use common::{AdminFixture, Reply};
use http::{Method, StatusCode};
use serde_json::{json, Value};

fn with_merge_mode(mut document: Value, merge_mode: &str) -> Value {
    document["merge_mode"] = json!(merge_mode);
    document
}

fn counter(reply: &Reply, section: &str, field: &str) -> u64 {
    reply.body["stats"][section][field]
        .as_u64()
        .unwrap_or_else(|| {
            panic!("missing stats.{section}.{field} in {}", reply.body);
        })
}

/// Seeds a provider with an endpoint and key, a global model and a system config.
async fn seed_config(fixture: &AdminFixture) -> String {
    let provider = fixture
        .admin(
            Method::POST,
            "/api/admin/providers",
            Some(json!({ "name": "transfer-provider", "description": "seeded" })),
        )
        .await;
    assert!(provider.status.is_success(), "{}", provider.body);
    let provider_id = provider.body["id"]
        .as_str()
        .expect("provider id")
        .to_string();

    let endpoint = fixture
        .admin(
            Method::POST,
            &format!("/api/admin/endpoints/providers/{provider_id}/endpoints"),
            Some(json!({
                "provider_id": provider_id,
                "api_format": "openai:chat",
                "base_url": "https://transfer.example.com",
            })),
        )
        .await;
    assert!(endpoint.status.is_success(), "{}", endpoint.body);

    let key = fixture
        .admin(
            Method::POST,
            &format!("/api/admin/endpoints/providers/{provider_id}/keys"),
            Some(json!({
                "name": "transfer-key",
                "api_key": "sk-transfer-secret-0123456789",
                "api_formats": ["openai:chat"],
            })),
        )
        .await;
    assert!(key.status.is_success(), "{}", key.body);

    let model = fixture
        .admin(
            Method::POST,
            "/api/admin/models/global",
            Some(json!({ "name": "transfer-model", "display_name": "Transfer Model" })),
        )
        .await;
    assert!(model.status.is_success(), "{}", model.body);

    let config = fixture
        .admin(
            Method::PUT,
            "/api/admin/system/configs/site_name",
            Some(json!({ "value": "Transfer Gateway" })),
        )
        .await;
    assert!(config.status.is_success(), "{}", config.body);
    provider_id
}

#[tokio::test]
async fn config_export_restores_into_fresh_database_and_honours_merge_modes() {
    let Some(source) = AdminFixture::start().await else {
        return;
    };
    seed_config(&source).await;
    let exported = source
        .admin(Method::GET, "/api/admin/system/config/export", None)
        .await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.body);
    assert_eq!(exported.body["version"], "2.3");
    let document = exported.body.clone();
    let exported_text = document.to_string();
    assert!(
        !exported_text.contains("sk-transfer-secret-0123456789"),
        "interactive exports must not contain plaintext provider keys"
    );
    source.cleanup().await;

    let Some(target) = AdminFixture::start().await else {
        return;
    };
    let created = target
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(with_merge_mode(document.clone(), "skip")),
        )
        .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.body);
    assert_eq!(created.body["message"], "配置导入成功");
    assert_eq!(counter(&created, "providers", "created"), 1);
    assert_eq!(counter(&created, "endpoints", "created"), 1);
    assert_eq!(counter(&created, "global_models", "created"), 1);
    assert!(counter(&created, "system_configs", "created") >= 1);

    let providers = target
        .admin(Method::GET, "/api/admin/providers", None)
        .await;
    assert!(providers.body.to_string().contains("transfer-provider"));
    let site_name = target
        .admin(Method::GET, "/api/admin/system/configs/site_name", None)
        .await;
    assert_eq!(site_name.body["value"], "Transfer Gateway");

    // Re-importing with `skip` leaves every existing record alone.
    let skipped = target
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(with_merge_mode(document.clone(), "skip")),
        )
        .await;
    assert_eq!(skipped.status, StatusCode::OK, "{}", skipped.body);
    assert_eq!(counter(&skipped, "providers", "created"), 0);
    assert_eq!(counter(&skipped, "providers", "skipped"), 1);
    assert_eq!(counter(&skipped, "global_models", "skipped"), 1);

    // `error` refuses to touch an existing record.
    let conflict = target
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(with_merge_mode(document.clone(), "error")),
        )
        .await;
    assert_eq!(
        conflict.status,
        StatusCode::BAD_REQUEST,
        "{}",
        conflict.body
    );
    assert!(conflict.body["detail"]
        .as_str()
        .is_some_and(|detail| detail.contains("已存在")));

    // `overwrite` updates in place without duplicating.
    let overwritten = target
        .admin(
            Method::POST,
            "/api/admin/system/config/import",
            Some(with_merge_mode(document, "overwrite")),
        )
        .await;
    assert_eq!(overwritten.status, StatusCode::OK, "{}", overwritten.body);
    assert_eq!(counter(&overwritten, "providers", "created"), 0);
    assert_eq!(counter(&overwritten, "providers", "updated"), 1);
    let summary = target
        .admin(Method::GET, "/api/admin/providers/summary", None)
        .await;
    assert_eq!(summary.status, StatusCode::OK, "{}", summary.body);
    assert_eq!(summary.body["total"], 1, "{}", summary.body);

    target.cleanup().await;
}

#[tokio::test]
async fn config_import_rejects_invalid_documents_without_side_effects() {
    let Some(fixture) = AdminFixture::start().await else {
        return;
    };

    let cases = [
        (json!({}), "version 为必填字段"),
        (json!({ "version": "1.0" }), "不支持的配置版本"),
        (json!("not-an-object"), "请求数据验证失败"),
        (
            json!({ "version": "2.3", "merge_mode": "sideways" }),
            "merge_mode",
        ),
        (
            json!({ "version": "2.3", "providers": [{ "name": 42 }] }),
            "providers",
        ),
    ];
    for (document, expected) in cases {
        let reply = fixture
            .admin(
                Method::POST,
                "/api/admin/system/config/import",
                Some(document.clone()),
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::BAD_REQUEST,
            "{document}: {}",
            reply.body
        );
        assert!(
            reply.body["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains(expected)),
            "{document}: expected detail containing {expected:?}, got {}",
            reply.body
        );
    }

    let providers = fixture
        .admin(Method::GET, "/api/admin/providers/summary", None)
        .await;
    assert_eq!(providers.body["total"], 0, "{}", providers.body);
    fixture.cleanup().await;
}

#[tokio::test]
async fn users_export_restores_users_groups_and_keys_into_fresh_database() {
    let Some(source) = AdminFixture::start().await else {
        return;
    };
    let group = source
        .admin(
            Method::POST,
            "/api/admin/user-groups",
            Some(json!({ "name": "transfer-group" })),
        )
        .await;
    assert!(group.status.is_success(), "{}", group.body);
    let groups = source
        .admin(Method::GET, "/api/admin/user-groups", None)
        .await;
    let group_id = groups.body["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["name"] == "transfer-group"))
        .and_then(|item| item["id"].as_str())
        .expect("group id")
        .to_string();
    let user = source
        .admin(
            Method::POST,
            "/api/admin/users",
            Some(json!({
                "username": "transfer_user",
                "password": "TransferUser#2026",
                "email": "transfer.user@transfer.local",
                "group_ids": [group_id],
            })),
        )
        .await;
    assert!(user.status.is_success(), "{}", user.body);
    let user_id = user.body["id"].as_str().expect("user id").to_string();
    let key = source
        .admin(
            Method::POST,
            &format!("/api/admin/users/{user_id}/api-keys"),
            Some(json!({ "name": "transfer-user-key" })),
        )
        .await;
    assert!(key.status.is_success(), "{}", key.body);

    let exported = source
        .admin(Method::GET, "/api/admin/system/users/export", None)
        .await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.body);
    let document = exported.body.clone();
    source.cleanup().await;

    let Some(target) = AdminFixture::start().await else {
        return;
    };
    let imported = target
        .admin(
            Method::POST,
            "/api/admin/system/users/import",
            Some(with_merge_mode(document.clone(), "skip")),
        )
        .await;
    assert_eq!(imported.status, StatusCode::OK, "{}", imported.body);
    assert_eq!(imported.body["message"], "用户数据导入成功");

    let users = target
        .admin(Method::GET, "/api/admin/users?limit=100", None)
        .await;
    assert!(
        users.body.to_string().contains("transfer_user"),
        "{}",
        users.body
    );
    let groups = target
        .admin(Method::GET, "/api/admin/user-groups", None)
        .await;
    assert!(
        groups.body.to_string().contains("transfer-group"),
        "{}",
        groups.body
    );

    let again = target
        .admin(
            Method::POST,
            "/api/admin/system/users/import",
            Some(with_merge_mode(document, "skip")),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    let users_after = target
        .admin(Method::GET, "/api/admin/users?limit=100", None)
        .await;
    assert_eq!(
        users.body["total"], users_after.body["total"],
        "re-import with skip must not duplicate users"
    );

    target.cleanup().await;
}

async fn provider_total(fixture: &AdminFixture) -> Value {
    let summary = fixture
        .admin(Method::GET, "/api/admin/providers/summary", None)
        .await;
    summary.body["total"].clone()
}

#[tokio::test]
async fn data_export_round_trips_and_failed_imports_leave_no_rows_behind() {
    let Some(source) = AdminFixture::start().await else {
        return;
    };
    seed_config(&source).await;
    let exported = source
        .admin(Method::GET, "/api/admin/system/data/export", None)
        .await;
    assert_eq!(exported.status, StatusCode::OK, "{}", exported.body);
    assert_eq!(exported.body["version"], "1.0");
    assert_eq!(exported.body["user_data"]["version"], "1.6");
    let document = exported.body.clone();
    source.cleanup().await;

    let Some(target) = AdminFixture::start().await else {
        return;
    };
    // A user part rejected by validation stops the import before the config part writes.
    let mut invalid = document.clone();
    invalid["user_data"]["users"] = json!([{ "username": "bad", "role": "nonsense" }]);
    let rejected = target
        .admin(Method::POST, "/api/admin/system/data/import", Some(invalid))
        .await;
    assert_eq!(
        rejected.status,
        StatusCode::BAD_REQUEST,
        "{}",
        rejected.body
    );
    assert_eq!(provider_total(&target).await, 0);

    // A conflict only the real run sees is rolled back: rows it created are removed and the
    // existing config it overwrote is restored. The third user matches the second by email
    // only once the second exists, and then wants the username of an existing user.
    let site_name = |value: &str| json!({ "value": value });
    let original = target
        .admin(
            Method::PUT,
            "/api/admin/system/configs/site_name",
            Some(site_name("Original")),
        )
        .await;
    assert!(original.status.is_success(), "{}", original.body);
    let bob = target
        .admin(
            Method::POST,
            "/api/admin/users",
            Some(json!({ "username": "bob", "password": "TransferUser#2026", "email": "bob@transfer.local" })),
        )
        .await;
    assert!(bob.status.is_success(), "{}", bob.body);
    let user =
        |id: &str, name: &str, email: &str| json!({ "id": id, "username": name, "email": email });
    let mut duplicated = with_merge_mode(document.clone(), "overwrite");
    duplicated["user_data"]["users"] = json!([
        user("a", "twice", "twice@transfer.local"),
        user("b", "bob", "twice@transfer.local"),
    ]);
    let rolled_back = target
        .admin(
            Method::POST,
            "/api/admin/system/data/import",
            Some(duplicated),
        )
        .await;
    assert_eq!(
        rolled_back.status,
        StatusCode::BAD_REQUEST,
        "{}",
        rolled_back.body
    );
    assert_eq!(provider_total(&target).await, 0);
    let users = target
        .admin(Method::GET, "/api/admin/users?limit=100", None)
        .await;
    assert!(!users.body.to_string().contains("twice"), "{}", users.body);
    let restored = target
        .admin(Method::GET, "/api/admin/system/configs/site_name", None)
        .await;
    assert_eq!(restored.body["value"], "Original", "{}", restored.body);

    let imported = target
        .admin(
            Method::POST,
            "/api/admin/system/data/import",
            Some(document),
        )
        .await;
    assert_eq!(imported.status, StatusCode::OK, "{}", imported.body);
    assert_eq!(imported.body["message"], "聚合数据导入成功");
    assert_eq!(imported.body["config"]["stats"]["providers"]["created"], 1);
    assert_eq!(provider_total(&target).await, 1);
    target.cleanup().await;
}
