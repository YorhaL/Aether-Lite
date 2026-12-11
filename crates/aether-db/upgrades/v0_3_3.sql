-- Upgrades a v0.3.3 database to the v0.5.0 baseline schema.
--
-- v0.3.3 applied 85 core migrations, one Lite migration and seven backfills;
-- the resulting schema equals the baseline plus the objects removed below.
-- Runs in one transaction together with the migration history rewrite.

-- Tables of features Aether Lite removed. No code reads or writes them.
DROP TABLE
    api_key_provider_mappings, auth_modules, billing_plans, billing_rules,
    dimension_collectors, entitlement_usage_ledgers, gemini_file_mappings, ldap_configs,
    payment_callbacks, payment_gateway_configs, payment_orders, pool_member_scores,
    provider_expenses, provider_usage_tracking, proxy_node_events, proxy_node_metrics_1h,
    proxy_node_metrics_1m, proxy_nodes, redeem_code_batches, redeem_codes,
    referral_rewards, refund_requests, usage_cost_reservations, usage_request_admissions,
    user_invite_codes, user_model_usage_counts, user_plan_entitlements, user_referrals,
    video_tasks, wallet_daily_usage_ledgers, wallet_transactions
CASCADE;
DROP TYPE proxynodestatus;

-- One schema: the Lite admission policies join the core tables.
ALTER TABLE aether_lite.admission_policies SET SCHEMA public;
DROP TABLE aether_lite._aether_lite_migrations;
DROP SCHEMA aether_lite;

-- Backfills ran once on every v0.3.3 database; their bookkeeping is obsolete.
DROP TABLE schema_backfills;
