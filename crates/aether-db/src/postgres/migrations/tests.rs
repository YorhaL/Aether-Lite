use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

use super::{pending_migrations, run_migrations, BASELINE_VERSION, POSTGRES_MIGRATOR};
use crate::lifecycle::postgres_test_support::ManagedPostgresServer;

const V0_3_3_FIXTURE: &str = include_str!("v0_3_3_fixture.sql");

#[test]
fn the_baseline_is_the_first_embedded_migration() {
    let versions = POSTGRES_MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .collect::<Vec<_>>();
    assert_eq!(versions.first(), Some(&BASELINE_VERSION));
    assert!(versions.windows(2).all(|pair| pair[0] < pair[1]));
}

async fn database(server: &ManagedPostgresServer, name: &str) -> PgPool {
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(server.database_url())
        .await
        .unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .unwrap();
    let url = server
        .database_url()
        .strip_suffix("/postgres")
        .unwrap()
        .to_owned()
        + "/"
        + name;
    PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .unwrap()
}

async fn load_v0_3_3(pool: &PgPool) {
    sqlx::raw_sql(V0_3_3_FIXTURE).execute(pool).await.unwrap();
}

/// Everything a schema consists of, by name and shape (expression texts are
/// left out: PostgreSQL may print equivalent CHECK/index predicates differently).
async fn fingerprint(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        r#"
SELECT 'column ' || table_name || '.' || column_name || ' ' || udt_name || ' '
    || is_nullable || ' ' || coalesce(column_default, '-')
FROM information_schema.columns WHERE table_schema = 'public'
UNION ALL
SELECT 'constraint ' || conrelid::regclass || '.' || conname || ' ' || contype::text
FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace WHERE n.nspname = 'public'
UNION ALL
SELECT 'index ' || tablename || '.' || indexname FROM pg_indexes WHERE schemaname = 'public'
UNION ALL
SELECT 'trigger ' || tgrelid::regclass || '.' || tgname FROM pg_trigger WHERE NOT tgisinternal
UNION ALL
SELECT 'function ' || p.proname || '(' || pg_get_function_identity_arguments(p.oid) || ')'
FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'public'
UNION ALL
SELECT 'type ' || t.typname || ' ' || string_agg(e.enumlabel, ',' ORDER BY e.enumsortorder)
FROM pg_type t JOIN pg_enum e ON e.enumtypid = t.oid GROUP BY t.typname
UNION ALL
SELECT 'schema ' || nspname FROM pg_namespace
WHERE nspname NOT LIKE 'pg\_%' AND nspname <> 'information_schema'
ORDER BY 1
"#,
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn applied_versions(pool: &PgPool) -> Vec<i64> {
    sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn fresh_and_upgraded_v0_3_3_databases_share_one_schema() {
    let Some(server) = ManagedPostgresServer::try_start().await.unwrap() else {
        return;
    };
    let fresh = database(&server, "fresh").await;
    run_migrations(&fresh).await.unwrap();
    assert!(pending_migrations(&fresh).await.unwrap().is_empty());
    run_migrations(&fresh).await.unwrap();
    let default_group: String = sqlx::query_scalar("SELECT name FROM user_groups")
        .fetch_one(&fresh)
        .await
        .unwrap();
    assert_eq!(default_group, "Default");

    let upgraded = database(&server, "upgraded").await;
    load_v0_3_3(&upgraded).await;
    sqlx::raw_sql(
        r#"
INSERT INTO users (id, email, username, email_verified) VALUES ('u1', 'kept@example.com', 'kept', TRUE);
INSERT INTO aether_lite.admission_policies (scope_kind, subject_id, document, schema_version)
VALUES ('user', 'u1', '{}', 1);
INSERT INTO system_configs (id, key, value) VALUES ('c1', 'site_name', '"Kept"');
"#,
    )
    .execute(&upgraded)
    .await
    .unwrap();
    assert!(!pending_migrations(&upgraded).await.unwrap().is_empty());

    run_migrations(&upgraded).await.unwrap();
    assert_eq!(applied_versions(&upgraded).await, [BASELINE_VERSION]);
    assert!(pending_migrations(&upgraded).await.unwrap().is_empty());
    assert_eq!(fingerprint(&upgraded).await, fingerprint(&fresh).await);

    let kept: (String, i64, String) = sqlx::query_as(
        "SELECT (SELECT email FROM users WHERE id = 'u1'), \
                (SELECT count(*) FROM admission_policies WHERE subject_id = 'u1'), \
                (SELECT value::text FROM system_configs WHERE key = 'site_name')",
    )
    .fetch_one(&upgraded)
    .await
    .unwrap();
    assert_eq!(kept, ("kept@example.com".into(), 1, "\"Kept\"".into()));

    run_migrations(&upgraded).await.unwrap();
    assert_eq!(applied_versions(&upgraded).await, [BASELINE_VERSION]);
}

#[tokio::test]
async fn databases_older_than_v0_3_3_are_refused() {
    let Some(server) = ManagedPostgresServer::try_start().await.unwrap() else {
        return;
    };
    let older = database(&server, "older").await;
    load_v0_3_3(&older).await;
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 20261208000000")
        .execute(&older)
        .await
        .unwrap();

    for error in [
        run_migrations(&older).await.unwrap_err().to_string(),
        pending_migrations(&older).await.unwrap_err().to_string(),
    ] {
        assert!(error.contains("upgrade it to v0.3.3 first"), "{error}");
    }
    assert_eq!(applied_versions(&older).await.len(), 84);
}
