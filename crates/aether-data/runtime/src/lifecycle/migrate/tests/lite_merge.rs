use super::{prepare_and_apply_clean_postgres_database, ManagedPostgresServer};
use aether_data_contracts::repository::{admission::*, wallet::*};
use aether_data_postgres::{PostgresAdmissionPolicyRepository, SqlxWalletRepository};
use sqlx::{query, PgPool};

async fn verify_batch(repository: &(impl WalletWriteRepository + WalletReadRepository)) {
    let input = PrepareAdminUserWalletBalanceBatchInput {
        admin_user_id: "admin".into(),
        idempotency_key: "batch".into(),
        request_fingerprint: "deduct-20".into(),
        target_user_ids: vec!["member".into()],
        missing_user_ids: vec![],
        warnings: vec![],
    };
    assert!(matches!(
        repository
            .prepare_admin_user_wallet_balance_batch(input.clone())
            .await
            .unwrap(),
        PrepareAdminUserWalletBalanceBatchOutcome::Ready(_)
    ));
    let mut conflict = input.clone();
    conflict.request_fingerprint = "other".into();
    assert_eq!(
        repository
            .prepare_admin_user_wallet_balance_batch(conflict)
            .await
            .unwrap(),
        PrepareAdminUserWalletBalanceBatchOutcome::Conflict
    );
    let adjustment = AdjustWalletBalanceInput {
        wallet_id: "wallet".into(),
        amount_usd: -20.0,
        clamp_deduction_to_available_balance: true,
        batch_context: Some(AdminUserWalletBalanceBatchContext {
            admin_user_id: "admin".into(),
            idempotency_key: "batch".into(),
            user_id: "member".into(),
        }),
    };
    let (one, two) = tokio::join!(
        repository.adjust_wallet_balance(adjustment.clone()),
        repository.adjust_wallet_balance(adjustment.clone())
    );
    assert_eq!(one.unwrap().unwrap().balance, 0.0);
    assert_eq!(two.unwrap().unwrap().balance, 0.0);
    repository
        .adjust_wallet_balance(AdjustWalletBalanceInput {
            wallet_id: "wallet".into(),
            amount_usd: 7.0,
            clamp_deduction_to_available_balance: false,
            batch_context: None,
        })
        .await
        .unwrap();
    // A replay after another operation credits the wallet must not deduct again.
    assert_eq!(
        repository
            .adjust_wallet_balance(adjustment.clone())
            .await
            .unwrap()
            .unwrap()
            .balance,
        7.0
    );
    assert_eq!(
        repository
            .record_admin_user_wallet_balance_batch_failure(
                "admin",
                "batch",
                "member",
                "late error"
            )
            .await
            .unwrap(),
        AdminUserWalletBalanceBatchUserOutcome::Succeeded
    );
    let mut wrong_owner = adjustment;
    wrong_owner.batch_context.as_mut().unwrap().user_id = "stranger".into();
    assert!(repository.adjust_wallet_balance(wrong_owner).await.is_err());
    assert_eq!(
        repository
            .find(WalletLookupKey::WalletId("wallet"))
            .await
            .unwrap()
            .unwrap()
            .balance,
        7.0
    );
}

#[tokio::test]
async fn lite_memory_batch_clamps_and_replays_without_double_debit() {
    let wallet = StoredWalletSnapshot::new(
        "wallet".into(),
        Some("member".into()),
        None,
        10.0,
        "finite".into(),
        "USD".into(),
        "active".into(),
        0.0,
        0,
    )
    .unwrap();
    verify_batch(&crate::repository::wallet::InMemoryWalletRepository::seed(
        [wallet],
    ))
    .await;
}

#[tokio::test]
async fn lite_postgres_upgrade_policy_cas_and_batch_replay() {
    let Some(server) = ManagedPostgresServer::try_start().await.unwrap() else {
        return;
    };
    let pool = PgPool::connect(server.database_url()).await.unwrap();
    prepare_and_apply_clean_postgres_database(&pool).await;
    crate::lifecycle::lite_migrate::run_postgres_migrations(&pool)
        .await
        .unwrap();
    query("INSERT INTO users (id,username,email_verified,role) VALUES ('admin','admin',true,'admin'),('member','member',true,'user')").execute(&pool).await.unwrap();
    query("INSERT INTO wallets (id,user_id,balance,created_at,updated_at) VALUES ('wallet','member',10,now(),now())").execute(&pool).await.unwrap();
    verify_batch(&SqlxWalletRepository::new(pool.clone())).await;
    let page = SqlxWalletRepository::new(pool.clone())
        .list_admin_wallets(&AdminWalletListQuery {
            user_id: Some("member".into()),
            status: None,
            owner_type: Some("user".into()),
            offset: 0,
            limit: 10,
        })
        .await
        .unwrap();
    assert_eq!(page.total, 1);
    verify_atomic_key_update(&pool).await;
    let policies = PostgresAdmissionPolicyRepository::new(pool.clone());
    let scope = AdmissionPolicyScope {
        kind: AdmissionScopeKind::User,
        subject_id: "member".into(),
    };
    let before = AdmissionPolicyDocument::default()
        .with_daily_usage_limit_usd(Some(12.5))
        .with_concurrent_requests(Some(4));
    let after = before.clone().with_requests_per_minute(Some(10));
    let concurrent = after.clone().with_daily_usage_limit_usd(Some(25.0));
    policies.put_policy(&scope, &before).await.unwrap();
    assert!(policies
        .compare_exchange_policy(&scope, Some(&before), Some(&after))
        .await
        .unwrap());
    policies.put_policy(&scope, &concurrent).await.unwrap();
    assert!(!policies
        .compare_exchange_policy(&scope, Some(&after), Some(&before))
        .await
        .unwrap());
    assert_eq!(
        policies.get_policy(&scope).await.unwrap().unwrap().document,
        concurrent
    );
    assert!(policies
        .compare_exchange_policy(&scope, Some(&concurrent), None)
        .await
        .unwrap());
    assert!(policies
        .compare_exchange_policy(&scope, None, Some(&before))
        .await
        .unwrap());
    assert!(!policies
        .compare_exchange_policy(&scope, None, Some(&after))
        .await
        .unwrap());
    // Only the two verified Lite checksums are accepted, without rewriting applied history.
    for (version, checksum) in [(20260403000000_i64, "b3c6abd54529f63c649b704797d8d979010824b434abe23083e7825d5002a35a3da90a962df555b9d4fafb2c15730900"), (20260528010000_i64, "9bd4f487ea21615154e6c31872070e10790ced8e7a55c0d9352a96caa569f75a2d2c355b09cab0114a1a66d4287b0090")] {
        query("UPDATE _sqlx_migrations SET checksum=decode($2,'hex') WHERE version=$1").bind(version).bind(checksum).execute(&pool).await.unwrap();
        super::super::run_migrations(&pool).await.unwrap();
        let stored: String = sqlx::query_scalar("SELECT encode(checksum,'hex') FROM _sqlx_migrations WHERE version=$1").bind(version).fetch_one(&pool).await.unwrap();
        assert_eq!(stored, checksum);
    }
    crate::lifecycle::lite_migrate::run_postgres_migrations(&pool)
        .await
        .unwrap();
    assert_eq!(
        policies.get_policy(&scope).await.unwrap().unwrap().document,
        before
    );
    query("UPDATE _sqlx_migrations SET checksum=decode(repeat('00',48),'hex') WHERE version=20260403000000").execute(&pool).await.unwrap();
    assert!(matches!(
        super::super::prepare_database_for_startup(&pool).await,
        Err(sqlx::migrate::MigrateError::VersionMismatch(20260403000000))
    ));
    pool.close().await;
}

async fn verify_atomic_key_update(pool: &PgPool) {
    use aether_data_contracts::repository::auth::*;
    use serde_json::json;
    let keys = aether_data_postgres::SqlxAuthApiKeySnapshotReadRepository::new(pool.clone());
    let created = keys
        .create_user_api_key(CreateUserApiKeyRecord {
            user_id: "member".into(),
            api_key_id: "key".into(),
            key_hash: "unique-key-hash".into(),
            key_encrypted: Some("encrypted".into()),
            name: Some("initial".into()),
            allowed_providers: None,
            allowed_api_formats: None,
            allowed_models: None,
            ip_rules: None,
            rate_limit: 100,
            concurrent_limit: None,
            force_capabilities: None,
            feature_settings: Some(json!({"routing_group_id":"old","custom_flag":true})),
            is_active: true,
            expires_at_unix_secs: None,
            auto_delete_on_expiry: false,
            total_requests: 0,
            total_tokens: 0,
            total_cost_usd: 0.0,
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        created.feature_settings.as_ref().unwrap()["custom_flag"],
        true
    );
    let patch = UpdateUserApiKeyBasicRecord {
        user_id: "member".into(),
        api_key_id: "key".into(),
        key_encrypted: None,
        key_encrypted_present: false,
        name: Some("updated".into()),
        name_present: true,
        rate_limit: None,
        rate_limit_present: false,
        concurrent_limit: None,
        concurrent_limit_present: false,
        ip_rules: None,
        feature_settings: None,
        routing_group_selection: Some(UpdateApiKeyRoutingGroupSelection {
            group_id: Some(Some("new".into())),
        }),
    };
    let document = AdmissionPolicyDocument::default()
        .with_concurrent_requests(Some(3))
        .with_daily_usage_limit_usd(Some(5.0));
    let updated = keys
        .update_user_api_key_with_admission_if_unlocked(patch.clone(), &document)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        updated.feature_settings.as_ref().unwrap()["routing_group_id"],
        "new"
    );
    assert_eq!(
        updated.feature_settings.as_ref().unwrap()["custom_flag"],
        true
    );
    assert_eq!(updated.key_encrypted.as_deref(), Some("encrypted"));
    let policies = PostgresAdmissionPolicyRepository::new(pool.clone());
    let scope = AdmissionPolicyScope {
        kind: AdmissionScopeKind::ApiKey,
        subject_id: "key".into(),
    };
    assert_eq!(
        policies.get_policy(&scope).await.unwrap().unwrap().document,
        document
    );
    query("UPDATE api_keys SET is_locked=true WHERE id='key'")
        .execute(pool)
        .await
        .unwrap();
    let mut blocked = patch.clone();
    blocked.name = Some("blocked".into());
    assert!(keys
        .update_user_api_key_with_admission_if_unlocked(
            blocked,
            &AdmissionPolicyDocument::default()
        )
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        policies.get_policy(&scope).await.unwrap().unwrap().document,
        document
    );
    let name: String = sqlx::query_scalar("SELECT name FROM api_keys WHERE id='key'")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(name, "updated");
    // Administrator edits intentionally remain allowed on locked keys.
    assert!(keys
        .update_user_api_key_basic(patch)
        .await
        .unwrap()
        .is_some());
}
