//! Static SQL contract regression tests guarding PostgreSQL adapter queries against
//! column, placeholder, and upsert regressions even when live-DB integration tests are ignored.

#[test]
fn provider_catalog_map_key_row_does_not_decode_removed_columns() {
    let source = include_str!("provider_catalog.rs");
    assert!(
        !source.contains("auth_type_by_format"),
        "provider_catalog.rs must not reference removed column auth_type_by_format"
    );
    assert!(
        !source.contains("allow_auth_channel_mismatch_formats"),
        "provider_catalog.rs must not reference removed column allow_auth_channel_mismatch_formats"
    );
}

#[test]
fn candidate_selection_sql_contains_no_unexpanded_placeholders() {
    let source = include_str!("candidate_selection.rs");
    assert!(
        !source.contains("__AETHER_PROVIDER_MODEL_MAPPING_API_FORMAT_MATCH__"),
        "candidate_selection.rs must expand all API-format mapping placeholders"
    );
}

#[test]
fn usage_counter_delta_insert_sql_matches_column_and_bind_counts() {
    let source = include_str!("usage/mod.rs");
    assert!(
        source
            .contains("$1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17"),
        "INSERT_USAGE_COUNTER_DELTA_SQL must bind all 17 columns"
    );
    assert!(
        source.contains("const USAGE_COUNTER_DELTA_INSERT_BINDS_PER_ROW: usize = 17;"),
        "USAGE_COUNTER_DELTA_INSERT_BINDS_PER_ROW must match 17 binds per row"
    );
}

#[test]
fn users_sql_placeholders_match_bind_counts() {
    let source = include_str!("users.rs");
    assert!(
        source.contains("$1, $2, $3, $4, NULL, 'user'::userrole, 'oauth'::authsource"),
        "create_oauth_auth_user must bind email_verified ($3) and username ($4)"
    );
    assert!(
        source.contains("TRUE, FALSE, $5, $5, $5"),
        "create_oauth_auth_user must bind created_at to $5"
    );
    assert!(
        source.contains(
            "security_version = security_version + CASE WHEN $15::BOOLEAN THEN 1 ELSE 0 END"
        ),
        "update_local_auth_user_admin_fields must reference $15::BOOLEAN"
    );
    assert!(
        !source.contains("$18::BOOLEAN"),
        "update_local_auth_user_admin_fields must not retain unrenumbered $18::BOOLEAN"
    );
}

#[test]
fn auth_sql_retains_ip_rules_owner_guards_and_standalone_force_capabilities() {
    let source = include_str!("auth.rs");
    let force_cap_start = source
        .find("const SET_USER_API_KEY_FORCE_CAPABILITIES_SQL")
        .expect("SET_USER_API_KEY_FORCE_CAPABILITIES_SQL should exist");
    let force_cap_end = source[force_cap_start..]
        .find("\"#;")
        .expect("SQL const should terminate");
    let force_cap_sql = &source[force_cap_start..force_cap_start + force_cap_end];
    assert!(
        force_cap_sql.contains("ip_rules,"),
        "SET_USER_API_KEY_FORCE_CAPABILITIES_SQL RETURNING must include ip_rules"
    );

    let standalone_upd_start = source
        .find("const UPDATE_STANDALONE_API_KEY_BASIC_SQL")
        .expect("UPDATE_STANDALONE_API_KEY_BASIC_SQL should exist");
    let standalone_upd_end = source[standalone_upd_start..]
        .find("\"#;")
        .expect("SQL const should terminate");
    let standalone_upd_sql =
        &source[standalone_upd_start..standalone_upd_start + standalone_upd_end];
    assert!(
        standalone_upd_sql.contains(
            "force_capabilities = CASE WHEN $18 THEN $19::json ELSE force_capabilities END"
        ),
        "UPDATE_STANDALONE_API_KEY_BASIC_SQL must update force_capabilities"
    );

    assert!(
        !source.contains("SELECT id FROM users WHERE id = $1 AND is_deleted = FALSE AND is_active = TRUE FOR UPDATE"),
        "create_user_api_key must allow inactive owners for administrative restore/import"
    );
    assert_eq!(
        source
            .matches("SELECT id FROM users WHERE id = $1 AND is_deleted = FALSE FOR UPDATE")
            .count(),
        2,
        "both create_user_api_key and create_standalone_api_key must guard against deleted owners"
    );
}

#[test]
fn settlement_sql_upserts_snapshots_updates_usage_wallet_id_and_marks_allocation_complete() {
    let source = include_str!("settlement.rs");
    assert!(
        !source.contains("ON CONFLICT (request_id) DO NOTHING"),
        "settlement snapshot upsert must update existing pricing snapshot rows"
    );
    assert!(
        source.contains("ON CONFLICT (request_id) DO UPDATE SET"),
        "settlement snapshot upsert must use ON CONFLICT DO UPDATE"
    );
    assert!(
        source.contains("wallet_id = COALESCE($3, wallet_id)"),
        "UPDATE usage during settlement must record wallet_id"
    );
    assert!(
        source.contains("allocation_status = 'complete'"),
        "settled requests must mark usage_settlement_snapshots allocation_status complete"
    );
}
