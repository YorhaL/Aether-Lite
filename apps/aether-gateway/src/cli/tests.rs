use super::{
    copy_database_config, read_data_import_input_with_limit, resolve_database_mode,
    validate_gateway_data_encryption_key, write_atomic_private_export, DataCommand,
    DatabaseModeArg, DEFAULT_GATEWAY_HTTP_HEADER_MAX_BYTES,
    DEFAULT_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS, DEFAULT_GATEWAY_HTTP_MAX_HEADERS,
};
mod shutdown {
    include!("../shutdown_tests.rs");
}

use super::{
    automatic_gateway_request_concurrency_for_capacity,
    automatic_gateway_request_concurrency_for_parallelism, automatic_sql_pool_config,
    automatic_sql_pool_config_for_parallelism, automatic_usage_queue_workers_for_parallelism,
    ensure_database_backfills_are_current, ensure_database_schema_is_current,
    pending_backfills_error, pending_schema_error, resolve_healthcheck_url,
    usage_database_config_for_role, Args, DatabaseDriverArg, DeploymentTopologyArg,
    GatewayDataArgs, GatewayFrontdoorArgs, GatewayLogDestinationArg, GatewayLogFormatArg,
    GatewayLogRotationArg, GatewayLoggingArgs, GatewayRateLimitArgs, GatewayUsageArgs, NodeRoleArg,
    RuntimeBackendArg, DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS,
    DEFAULT_GATEWAY_LISTENER_SHARDS, DEFAULT_GATEWAY_LISTEN_BACKLOG,
    MAX_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS, MAX_GATEWAY_LISTENER_SHARDS,
    MAX_GATEWAY_LISTEN_BACKLOG, MIN_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS,
    MIN_GATEWAY_LISTEN_BACKLOG,
};
use aether_db::{DatabaseDriver, SqlDatabaseConfig, SqlPoolConfig};
use aether_gateway::AppState;
use bytes::Bytes;
use clap::Parser;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming as HyperIncoming;
use hyper::{Request as HyperRequest, Response as HyperResponse};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder as HyperServerBuilder;
use std::convert::Infallible;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn test_args() -> Args {
    Args {
        command: None,
        app_port: 8084,
        listen_backlog: DEFAULT_GATEWAY_LISTEN_BACKLOG,
        listener_shards: DEFAULT_GATEWAY_LISTENER_SHARDS,
        http2_max_concurrent_streams: DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS,
        http_header_read_timeout_ms: DEFAULT_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS,
        http_header_max_bytes: DEFAULT_GATEWAY_HTTP_HEADER_MAX_BYTES,
        http_max_headers: DEFAULT_GATEWAY_HTTP_MAX_HEADERS,
        http_shutdown_timeout_ms: 30_000,
        usage_shutdown_timeout_ms: 30_000,
        healthcheck: false,
        healthcheck_timeout_ms: 3_000,
        deployment_topology: DeploymentTopologyArg::SingleNode,
        node_role: NodeRoleArg::All,
        migrate: false,
        apply_backfills: false,
        database_mode: None,
        auto_prepare_database: None,
        static_dir: None,
        max_in_flight_requests: None,
        max_http_connections: None,
        max_websocket_connections: None,
        distributed_request_limit: None,
        distributed_websocket_connection_limit: None,
        distributed_request_redis_url: None,
        distributed_request_redis_key_prefix: None,
        distributed_request_lease_ttl_ms: 30_000,
        distributed_request_renew_interval_ms: 10_000,
        distributed_request_command_timeout_ms: 1_000,
        runtime_backend: None,
        runtime_redis_url: None,
        runtime_redis_key_prefix: None,
        runtime_command_timeout_ms: 1_000,
        data: GatewayDataArgs {
            database_driver: None,
            database_url: None,
            postgres_url: None,
            encryption_key: None,
            redis_url: None,
            redis_key_prefix: None,
            postgres_min_connections: None,
            postgres_max_connections: None,
            postgres_acquire_timeout_ms: None,
            postgres_idle_timeout_ms: None,
            postgres_max_lifetime_ms: None,
            postgres_statement_cache_capacity: None,
            postgres_require_ssl: false,
        },
        usage: GatewayUsageArgs {
            queue_terminal_events: true,
            queue_lifecycle_events: true,
            queue_workers: Some(4),
            queue_worker_autoscale_enabled: true,
            queue_worker_max_count: Some(32),
            worker_record_concurrency_limit: Some(32),
            queue_worker_scale_interval_ms: None,
            queue_worker_idle_scale_down_ticks: None,
            queue_stream_key: "usage:events".to_string(),
            queue_group: "usage_consumers".to_string(),
            queue_dlq_stream_key: "usage:events:dlq".to_string(),
            queue_stream_maxlen: 200_000,
            queue_payload_max_bytes: 1024 * 1024,
            queue_batch_size: 128,
            queue_block_ms: 500,
            queue_reclaim_idle_ms: 60_000,
            queue_reclaim_count: 128,
            queue_reclaim_interval_ms: 5_000,
            terminal_submission_max_in_flight: 1_024,
            terminal_enqueue_max_in_flight: 1_024,
            lifecycle_enqueue_max_in_flight: 512,
            lifecycle_enqueue_delay_ms: None,
            retry_deferred_lifecycle_events: true,
            enqueue_retry_buffer_capacity: 131_072,
            enqueue_retry_workers: 8,
            enqueue_retry_initial_backoff_ms: 3_000,
            enqueue_retry_max_backoff_ms: 10_000,
        },
        frontdoor: GatewayFrontdoorArgs {
            environment: "development".to_string(),
            cors_origins: None,
            cors_allow_credentials: true,
        },
        rate_limit: GatewayRateLimitArgs {
            bucket_seconds: 60,
            key_ttl_seconds: 120,
            fail_open: false,
        },
        logging: GatewayLoggingArgs {
            log_format: GatewayLogFormatArg::Pretty,
            log_destination: GatewayLogDestinationArg::Stdout,
            log_dir: None,
            log_rotation: GatewayLogRotationArg::Daily,
            log_retention_days: 7,
            log_max_files: 30,
        },
    }
}

fn test_database(driver: DatabaseDriver, max_connections: u32) -> SqlDatabaseConfig {
    let url = match driver {
        DatabaseDriver::Postgres => "postgres://postgres:postgres@localhost/aether",
    };
    let max_connections = max_connections.max(1);
    SqlDatabaseConfig::new(
        driver,
        url,
        SqlPoolConfig {
            min_connections: 1,
            max_connections,
            ..SqlPoolConfig::default()
        },
    )
    .expect("test database config should build")
}

#[test]
fn resolves_healthcheck_url_from_app_port() {
    assert_eq!(
        resolve_healthcheck_url(8084).unwrap(),
        "http://127.0.0.1:8084/health"
    );
}

#[test]
fn rejects_zero_app_port() {
    let error = resolve_healthcheck_url(0).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn clamps_gateway_listen_backlog() {
    assert_eq!(
        super::gateway_listen_backlog(MIN_GATEWAY_LISTEN_BACKLOG - 1),
        MIN_GATEWAY_LISTEN_BACKLOG
    );
    assert_eq!(
        super::gateway_listen_backlog(DEFAULT_GATEWAY_LISTEN_BACKLOG),
        DEFAULT_GATEWAY_LISTEN_BACKLOG
    );
    assert_eq!(
        super::gateway_listen_backlog(MAX_GATEWAY_LISTEN_BACKLOG + 1),
        MAX_GATEWAY_LISTEN_BACKLOG
    );
}

#[test]
fn clamps_gateway_listener_shards() {
    let auto_shards = super::gateway_listener_shards(0);
    assert!((1..=MAX_GATEWAY_LISTENER_SHARDS).contains(&auto_shards));
    assert_eq!(super::gateway_listener_shards(1), 1);
    assert_eq!(
        super::gateway_listener_shards(DEFAULT_GATEWAY_LISTENER_SHARDS),
        auto_shards
    );
    assert_eq!(
        super::gateway_listener_shards(MAX_GATEWAY_LISTENER_SHARDS + 1),
        MAX_GATEWAY_LISTENER_SHARDS
    );
}

#[test]
fn clamps_gateway_http2_max_concurrent_streams() {
    assert_eq!(
        super::gateway_http2_max_concurrent_streams(MIN_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS - 1),
        MIN_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS
    );
    assert_eq!(
        super::gateway_http2_max_concurrent_streams(DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS),
        DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS
    );
    assert_eq!(
        super::gateway_http2_max_concurrent_streams(MAX_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS + 1),
        MAX_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS
    );
}

#[test]
fn clamps_http_header_security_settings_without_touching_stream_concurrency() {
    assert_eq!(
        super::gateway_http_header_read_timeout_ms(0),
        super::MIN_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS
    );
    assert_eq!(
        super::gateway_http_header_read_timeout_ms(u64::MAX),
        super::MAX_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS
    );
    assert_eq!(
        super::gateway_http_header_max_bytes(1),
        super::MIN_GATEWAY_HTTP_HEADER_MAX_BYTES
    );
    assert_eq!(
        super::gateway_http_header_max_bytes(usize::MAX),
        super::MAX_GATEWAY_HTTP_HEADER_MAX_BYTES
    );
    assert_eq!(
        super::gateway_http_max_headers(0),
        super::MIN_GATEWAY_HTTP_MAX_HEADERS
    );
    assert_eq!(
        super::gateway_http_max_headers(usize::MAX),
        super::MAX_GATEWAY_HTTP_MAX_HEADERS
    );
    assert_eq!(
        super::gateway_http2_max_concurrent_streams(
            super::DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS
        ),
        16_384
    );
}

#[test]
fn auto_gateway_request_concurrency_scales_and_clamps() {
    assert_eq!(
        automatic_gateway_request_concurrency_for_parallelism(1),
        1_024
    );
    assert_eq!(
        automatic_gateway_request_concurrency_for_parallelism(4),
        4_096
    );
    assert_eq!(
        automatic_gateway_request_concurrency_for_parallelism(64),
        65_536
    );
}

#[test]
fn auto_gateway_request_concurrency_respects_fd_budget() {
    assert_eq!(
        automatic_gateway_request_concurrency_for_capacity(64, Some(16_384)),
        8_064
    );
    assert_eq!(
        automatic_gateway_request_concurrency_for_capacity(64, Some(1_024)),
        384
    );
    assert_eq!(
        automatic_gateway_request_concurrency_for_capacity(64, None),
        65_536
    );
}

#[test]
fn explicit_migrate_runtime_config_enables_data_logs() {
    let mut args = test_args();
    args.migrate = true;
    let config = args.runtime_config().expect("runtime config should build");
    assert_eq!(
        config.default_log_filter,
        "aether_gateway=info,aether_db=info"
    );
}

#[test]
fn normal_runtime_config_includes_database_lifecycle_logs() {
    let config = test_args()
        .runtime_config()
        .expect("runtime config should build");
    assert_eq!(
        config.default_log_filter,
        "aether_gateway=info,aether_db=info"
    );
}

#[test]
fn apply_backfills_runtime_config_enables_data_logs() {
    let mut args = test_args();
    args.apply_backfills = true;
    let config = args.runtime_config().expect("runtime config should build");
    assert_eq!(
        config.default_log_filter,
        "aether_gateway=info,aether_db=info"
    );
}

#[test]
fn auto_prepare_database_runtime_config_enables_data_logs() {
    let mut args = test_args();
    args.auto_prepare_database = Some(true);
    let config = args.runtime_config().expect("runtime config should build");
    assert_eq!(
        config.default_log_filter,
        "aether_gateway=info,aether_db=info"
    );
}

#[test]
fn database_mode_defaults_to_auto_and_preserves_legacy_false() {
    assert_eq!(resolve_database_mode(None, None), DatabaseModeArg::Auto);
    assert_eq!(
        resolve_database_mode(None, Some(false)),
        DatabaseModeArg::VerifyOnly
    );
    assert_eq!(
        resolve_database_mode(Some(DatabaseModeArg::Auto), Some(false)),
        DatabaseModeArg::Auto
    );
}

#[test]
fn postgres_legacy_url_keeps_precedence_over_generic_database_url() {
    let url = super::resolve_database_url(
        Some(DatabaseDriver::Postgres),
        None,
        Some("postgres://legacy/aether".to_string()),
        Some("postgres://generic/aether".to_string()),
    );

    assert_eq!(url.as_deref(), Some("postgres://legacy/aether"));
}

#[test]
fn gateway_data_pool_auto_sizes_server_databases_from_runtime_cpu() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://postgres:postgres@localhost/aether".to_string());

    let database = args
        .data
        .effective_sql_database_config()
        .expect("postgres database config should build");
    let auto = automatic_sql_pool_config(DatabaseDriver::Postgres);

    assert_eq!(database.driver, DatabaseDriver::Postgres);
    assert_eq!(database.pool.min_connections, auto.min_connections);
    assert_eq!(database.pool.max_connections, auto.max_connections);
}

#[test]
fn gateway_data_pool_cpu_sizing_examples() {
    let two_cpu = automatic_sql_pool_config_for_parallelism(DatabaseDriver::Postgres, 2);
    assert_eq!(two_cpu.min_connections, 4);
    assert_eq!(two_cpu.max_connections, 32);

    let four_cpu = automatic_sql_pool_config_for_parallelism(DatabaseDriver::Postgres, 4);
    assert_eq!(four_cpu.min_connections, 4);
    assert_eq!(four_cpu.max_connections, 32);

    let eight_cpu = automatic_sql_pool_config_for_parallelism(DatabaseDriver::Postgres, 8);
    assert_eq!(eight_cpu.min_connections, 8);
    assert_eq!(eight_cpu.max_connections, 32);

    let sixteen_cpu = automatic_sql_pool_config_for_parallelism(DatabaseDriver::Postgres, 16);
    assert_eq!(sixteen_cpu.min_connections, 16);
    assert_eq!(sixteen_cpu.max_connections, 64);

    let many_cpu = automatic_sql_pool_config_for_parallelism(DatabaseDriver::Postgres, 32);
    assert_eq!(many_cpu.min_connections, 16);
    assert_eq!(many_cpu.max_connections, 100);
}

#[test]
fn gateway_database_pool_isolation_and_usage_capacity_follow_role() {
    assert!(NodeRoleArg::All.isolates_background_database());
    assert!(!NodeRoleArg::Frontdoor.isolates_background_database());
    assert!(!NodeRoleArg::Background.isolates_background_database());

    let database = test_database(DatabaseDriver::Postgres, 20);
    let isolated_background = test_database(DatabaseDriver::Postgres, 4);
    assert_eq!(
        usage_database_config_for_role(
            NodeRoleArg::All,
            Some(&database),
            Some(&isolated_background),
        )
        .expect("all-role usage database")
        .pool
        .max_connections,
        4
    );
    for role in [NodeRoleArg::Frontdoor, NodeRoleArg::Background] {
        assert_eq!(
            usage_database_config_for_role(role, Some(&database), Some(&isolated_background),)
                .expect("single-pool role usage database")
                .pool
                .max_connections,
            20
        );
    }
}

#[test]
fn gateway_usage_queue_payload_limit_preserves_cli_override_and_rejects_zero() {
    let command = <Args as clap::CommandFactory>::command();
    let argument = command
        .get_arguments()
        .find(|argument| argument.get_id() == "queue_payload_max_bytes")
        .expect("usage payload argument must be registered");
    assert_eq!(
        argument.get_env(),
        Some(std::ffi::OsStr::new(
            "AETHER_GATEWAY_USAGE_QUEUE_PAYLOAD_MAX_BYTES"
        ))
    );
    assert_eq!(argument.get_default_values()[0].to_str(), Some("1048576"));
    let args = Args::try_parse_from(["aether-gateway", "--queue-payload-max-bytes", "32768"])
        .expect("explicit usage payload limit should parse");
    let config = args.usage.to_config(8, Some(4));
    assert_eq!(config.queue_payload_max_bytes, 32_768);
    assert!(config.validate().is_ok());

    let mut args = test_args();
    assert_eq!(
        args.usage.to_config(8, Some(4)).queue_payload_max_bytes,
        1024 * 1024
    );
    args.usage.queue_payload_max_bytes = 0;
    let config = args.usage.to_config(8, Some(4));
    assert_eq!(config.queue_payload_max_bytes, 0);
    assert!(config.validate().is_err());
}

#[test]
fn gateway_usage_removed_autoscale_settings_are_accepted_and_reported() {
    let args = Args::try_parse_from([
        "aether-gateway",
        "--queue-worker-scale-interval-ms",
        "250",
        "--lifecycle-enqueue-delay-ms",
        "0",
    ])
    .expect("removed usage settings should still parse");
    assert_eq!(
        args.usage.ignored_deprecated_settings(),
        [
            "AETHER_GATEWAY_USAGE_QUEUE_WORKER_SCALE_INTERVAL_MS",
            "AETHER_GATEWAY_USAGE_LIFECYCLE_ENQUEUE_DELAY_MS",
        ]
    );
    assert!(test_args().usage.ignored_deprecated_settings().is_empty());
}

#[test]
fn gateway_usage_queue_workers_manual_override_wins_and_is_capped() {
    let mut args = test_args();
    args.usage.queue_workers = Some(72);
    let database = test_database(DatabaseDriver::Postgres, 100);

    let workers = args.usage.effective_queue_workers(
        NodeRoleArg::All,
        Some(10_000),
        None,
        Some(&database),
        false,
    );

    assert_eq!(workers, 64);
    assert_eq!(args.usage.to_config(workers, Some(8)).worker_count, 64);
}

#[test]
fn gateway_usage_queue_workers_auto_uses_cpu_default_without_concurrency_hint() {
    let database = test_database(DatabaseDriver::Postgres, 100);

    let workers = automatic_usage_queue_workers_for_parallelism(
        4,
        NodeRoleArg::All,
        None,
        None,
        Some(&database),
        false,
    );

    assert_eq!(workers, 4);
}

#[test]
fn gateway_usage_queue_worker_pool_uses_database_cap() {
    let mut args = test_args();
    args.usage.queue_workers = None;
    let database = test_database(DatabaseDriver::Postgres, 40);

    let workers = args.usage.effective_queue_workers(
        args.node_role,
        Some(1_024),
        None,
        Some(&database),
        false,
    );
    let max_workers = args.usage.effective_queue_worker_pool_size(
        args.node_role,
        Some(&database),
        workers,
        false,
    );

    assert_eq!(workers, 8);
    assert_eq!(max_workers, 10);
}

#[test]
fn gateway_usage_queue_worker_pool_respects_explicit_override() {
    let mut args = test_args();
    args.usage.queue_workers = None;
    args.usage.queue_worker_max_count = Some(32);
    let database = test_database(DatabaseDriver::Postgres, 200);

    let workers = args.usage.effective_queue_workers(
        args.node_role,
        Some(1_024),
        None,
        Some(&database),
        false,
    );
    let max_workers = args.usage.effective_queue_worker_pool_size(
        args.node_role,
        Some(&database),
        workers,
        false,
    );

    assert_eq!(workers, 8);
    assert_eq!(max_workers, 32);
}

#[test]
fn gateway_usage_worker_record_concurrency_defaults_to_pool_reserve_share() {
    let args = test_args();
    let database = test_database(DatabaseDriver::Postgres, 64);

    assert_eq!(
        args.usage.effective_worker_record_concurrency_limit(
            NodeRoleArg::All,
            Some(&database),
            false,
        ),
        Some(8)
    );
    assert_eq!(
        args.usage.effective_worker_record_concurrency_limit(
            NodeRoleArg::Background,
            Some(&database),
            false,
        ),
        Some(16)
    );
}

#[test]
fn gateway_usage_isolated_database_uses_dedicated_capacity_once() {
    let mut args = test_args();
    args.usage.queue_workers = None;
    let database = test_database(DatabaseDriver::Postgres, 64);
    let isolated_background = test_database(DatabaseDriver::Postgres, 8);
    let usage_database = usage_database_config_for_role(
        NodeRoleArg::All,
        Some(&database),
        Some(&isolated_background),
    )
    .expect("isolated usage database");

    let workers = args.usage.effective_queue_workers(
        NodeRoleArg::All,
        Some(5_000),
        None,
        Some(usage_database),
        true,
    );
    let max_workers = args.usage.effective_queue_worker_pool_size(
        NodeRoleArg::All,
        Some(usage_database),
        workers,
        true,
    );

    assert_eq!(usage_database.pool.max_connections, 8);
    assert_eq!(workers, 7);
    assert_eq!(max_workers, 7);
    assert_eq!(
        args.usage.effective_worker_record_concurrency_limit(
            NodeRoleArg::All,
            Some(usage_database),
            true,
        ),
        Some(7)
    );
}

#[test]
fn gateway_usage_worker_record_concurrency_can_be_explicitly_disabled() {
    let mut args = test_args();
    args.usage.worker_record_concurrency_limit = Some(0);
    let database = test_database(DatabaseDriver::Postgres, 64);

    assert_eq!(
        args.usage.effective_worker_record_concurrency_limit(
            NodeRoleArg::All,
            Some(&database),
            false,
        ),
        None
    );
}

#[test]
fn gateway_usage_queue_blocking_stream_lanes_only_expand_when_worker_can_spawn() {
    let database = test_database(DatabaseDriver::Postgres, 100);
    let args = test_args();

    assert_eq!(
        args.usage
            .runtime_state_blocking_stream_lanes(NodeRoleArg::All, Some(&database), 10,),
        Some(10)
    );
    assert_eq!(
        args.usage
            .runtime_state_blocking_stream_lanes(NodeRoleArg::Frontdoor, Some(&database), 10,),
        None
    );
    assert_eq!(
        args.usage
            .runtime_state_blocking_stream_lanes(NodeRoleArg::All, None, 10),
        None
    );

    let mut disabled_queue_args = args;
    disabled_queue_args.usage.queue_terminal_events = false;
    disabled_queue_args.usage.queue_lifecycle_events = false;
    assert_eq!(
        disabled_queue_args
            .usage
            .runtime_state_blocking_stream_lanes(NodeRoleArg::All, Some(&database), 10,),
        None
    );
}

#[test]
fn gateway_usage_queue_workers_auto_scales_from_request_concurrency() {
    let database = test_database(DatabaseDriver::Postgres, 100);

    let workers = automatic_usage_queue_workers_for_parallelism(
        8,
        NodeRoleArg::All,
        Some(1_536),
        None,
        Some(&database),
        false,
    );

    assert_eq!(workers, 12);
}

#[test]
fn gateway_usage_queue_workers_auto_respects_effective_request_limit() {
    let database = test_database(DatabaseDriver::Postgres, 100);

    let workers = automatic_usage_queue_workers_for_parallelism(
        8,
        NodeRoleArg::All,
        Some(2_048),
        Some(256),
        Some(&database),
        false,
    );

    assert_eq!(workers, 2);
}

#[test]
fn gateway_usage_queue_workers_auto_is_capped_by_database_pool() {
    let database = test_database(DatabaseDriver::Postgres, 20);

    let workers = automatic_usage_queue_workers_for_parallelism(
        16,
        NodeRoleArg::All,
        Some(5_000),
        None,
        Some(&database),
        false,
    );

    assert_eq!(workers, 5);
}

#[test]
fn gateway_usage_queue_workers_auto_gives_background_nodes_more_pool_budget() {
    let database = test_database(DatabaseDriver::Postgres, 20);

    let workers = automatic_usage_queue_workers_for_parallelism(
        16,
        NodeRoleArg::Background,
        Some(5_000),
        None,
        Some(&database),
        false,
    );

    assert_eq!(workers, 10);
}

#[test]
fn gateway_data_pool_explicit_values_override_auto_sizing() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://localhost/aether".to_string());
    args.data.postgres_min_connections = Some(2);
    args.data.postgres_max_connections = Some(8);
    args.data.postgres_acquire_timeout_ms = Some(2_000);

    let database = args
        .data
        .effective_sql_database_config()
        .expect("postgres database config should build");

    assert_eq!(database.pool.min_connections, 2);
    assert_eq!(database.pool.max_connections, 8);
    assert_eq!(database.pool.acquire_timeout_ms, 2_000);
}

#[test]
fn gateway_data_pool_partial_max_override_clamps_auto_minimum() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://postgres:postgres@localhost/aether".to_string());
    args.data.postgres_max_connections = Some(2);

    let database = args
        .data
        .effective_sql_database_config()
        .expect("postgres database config should build");

    assert_eq!(database.pool.min_connections, 2);
    assert_eq!(database.pool.max_connections, 2);
}

#[test]
fn gateway_data_pool_partial_min_override_raises_auto_maximum() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://postgres:postgres@localhost/aether".to_string());
    args.data.postgres_min_connections = Some(128);

    let database = args
        .data
        .effective_sql_database_config()
        .expect("postgres database config should build");

    assert_eq!(database.pool.min_connections, 128);
    assert_eq!(database.pool.max_connections, 128);
}

#[test]
fn memory_runtime_data_config_keeps_redis_out_of_data_layer() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://localhost/aether".to_string());
    args.data.redis_url = Some("redis://127.0.0.1/0".to_string());

    let config = args.data.to_config();

    assert_eq!(
        config
            .database()
            .expect("database should be configured")
            .driver,
        DatabaseDriver::Postgres
    );
}

#[test]
fn gateway_data_encryption_key_rejects_weak_and_published_values() {
    assert!(validate_gateway_data_encryption_key(None).is_ok());
    assert!(validate_gateway_data_encryption_key(Some("0123456789abcdef0123456789abcdef")).is_ok());

    for insecure in [
        "short-secret",
        "change-this-to-another-secure-random-string",
        "change-this-to-a-secure-random-string",
        "dev-encryption-key-do-not-use-in-production",
    ] {
        assert!(
            validate_gateway_data_encryption_key(Some(insecure)).is_err(),
            "accepted insecure key: {insecure}"
        );
    }
}

#[test]
fn data_copy_requires_tls_for_remote_sql_but_preserves_loopback_compatibility() {
    let remote_postgres = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres://user:pass@db.example/aether",
        "source",
        false,
    )
    .expect("remote postgres config should build");
    assert!(remote_postgres.pool.require_ssl);

    for url in [
        "postgres://user:pass@localhost/aether",
        "postgres://user:pass@127.42.17.9/aether",
        "postgres://user:pass@[::1]/aether",
        "postgres://user:pass@[::ffff:127.0.0.1]/aether",
    ] {
        let config = copy_database_config(DatabaseDriverArg::Postgres, url, "source", false)
            .expect("literal loopback config should build");
        assert!(
            !config.pool.require_ssl,
            "loopback URL unexpectedly requires TLS: {url}"
        );
    }

    let explicitly_insecure = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres://user:pass@db.example/aether",
        "source",
        true,
    )
    .expect("explicit insecure opt-out should build");
    assert!(!explicitly_insecure.pool.require_ssl);
}

#[test]
fn data_copy_tls_policy_is_conservative_for_non_loopback_and_query_hosts() {
    let query_remote = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres:///aether?host=db.example",
        "source",
        false,
    )
    .expect("query-host postgres config should build");
    assert!(query_remote.pool.require_ssl);

    let authority_loopback_query_remote = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres://user:pass@localhost/aether?host=db.example",
        "source",
        false,
    )
    .expect("query-host override config should build");
    assert!(authority_loopback_query_remote.pool.require_ssl);

    let authority_loopback_hostaddr_remote = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres://user:pass@localhost/aether?hostaddr=192.0.2.10",
        "source",
        false,
    )
    .expect("hostaddr override config should build");
    assert!(authority_loopback_hostaddr_remote.pool.require_ssl);

    let query_loopback = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres://user:pass@db.example/aether?host=127.0.0.1",
        "source",
        false,
    )
    .expect("query-loopback config should build");
    assert!(!query_loopback.pool.require_ssl);

    let hostless = copy_database_config(
        DatabaseDriverArg::Postgres,
        "postgres:///aether",
        "source",
        false,
    )
    .expect("hostless postgres config should build");
    // SQLx resolves a hostless PostgreSQL URL to its local socket or
    // localhost default; that path is safe to keep plaintext for local
    // development, just like an explicit loopback URL.
    assert!(!hostless.pool.require_ssl);
}

#[test]
fn data_copy_cli_accepts_independent_insecure_opt_outs() {
    let parsed = Args::try_parse_from([
        "aether-gateway",
        "copy",
        "--source-driver",
        "postgres",
        "--source-url",
        "postgres://user:pass@db.example/aether",
        "--source-allow-insecure",
        "--target-driver",
        "postgres",
        "--target-url",
        "postgres://user:pass@db.example/aether",
    ])
    .expect("copy command should parse endpoint-specific TLS flags");

    let Some(DataCommand::Copy(copy)) = parsed.command else {
        panic!("expected copy command");
    };
    assert!(copy.source_allow_insecure);
    assert!(!copy.target_allow_insecure);
    assert!(!copy.preserve_credentials);
}

#[test]
fn data_import_and_copy_require_explicit_credential_preservation() {
    for preserve in [false, true] {
        let mut import_args = vec!["aether-gateway", "import", "--input", "trusted.jsonl"];
        let mut copy_args = vec![
            "aether-gateway",
            "copy",
            "--source-driver",
            "postgres",
            "--source-url",
            "postgres://localhost/source",
            "--target-driver",
            "postgres",
            "--target-url",
            "postgres://localhost/target",
        ];
        if preserve {
            import_args.push("--preserve-credentials");
            copy_args.push("--preserve-credentials");
        }
        let Some(DataCommand::Import(import)) = Args::try_parse_from(import_args).unwrap().command
        else {
            panic!("expected import command");
        };
        let Some(DataCommand::Copy(copy)) = Args::try_parse_from(copy_args).unwrap().command else {
            panic!("expected copy command");
        };
        assert_eq!(import.preserve_credentials, preserve);
        assert_eq!(copy.preserve_credentials, preserve);
    }
}

#[cfg(unix)]
#[test]
fn database_export_output_is_private_atomic_and_no_clobber_by_default() {
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

    let root = std::env::temp_dir().join(format!(
        "aether-data-export-output-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = root.join("export.jsonl");

    write_atomic_private_export(&output, b"first\n", false).unwrap();
    let metadata = std::fs::symlink_metadata(&output).unwrap();
    assert_eq!(metadata.mode() & 0o777, 0o600);
    assert_eq!(metadata.nlink(), 1);
    assert!(write_atomic_private_export(&output, b"second\n", false).is_err());
    assert_eq!(std::fs::read(&output).unwrap(), b"first\n");

    write_atomic_private_export(&output, b"second\n", true).unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), b"second\n");

    let victim = root.join("victim");
    std::fs::write(&victim, b"known-good").unwrap();
    std::fs::remove_file(&output).unwrap();
    symlink(&victim, &output).unwrap();
    assert!(write_atomic_private_export(&output, b"replace\n", true).is_err());
    assert_eq!(std::fs::read(&victim).unwrap(), b"known-good");

    std::fs::remove_file(&output).unwrap();
    std::fs::hard_link(&victim, &output).unwrap();
    assert!(write_atomic_private_export(&output, b"replace\n", true).is_err());
    assert_eq!(std::fs::read(&victim).unwrap(), b"known-good");

    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn database_export_rejects_an_unsafe_symbolic_link_parent_target() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let root = std::env::temp_dir().join(format!(
        "aether-data-export-parent-link-test-{}",
        uuid::Uuid::new_v4()
    ));
    let real_parent = root.join("real");
    let linked_parent = root.join("linked");
    std::fs::create_dir_all(&real_parent).unwrap();
    // A symlink into a directory writable by other users must not become
    // an escape hatch for the private export.
    std::fs::set_permissions(&real_parent, std::fs::Permissions::from_mode(0o777)).unwrap();
    symlink(&real_parent, &linked_parent).unwrap();

    let output = linked_parent.join("export.jsonl");
    assert!(write_atomic_private_export(&output, b"must not be written", false).is_err());
    assert!(!real_parent.join("export.jsonl").exists());

    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn database_import_input_is_bounded_and_rejects_final_symlinks() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let root = std::env::temp_dir().join(format!(
        "aether-data-import-input-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();

    let input = root.join("input.jsonl");
    std::fs::write(&input, b"0123456789").unwrap();
    let error = read_data_import_input_with_limit(&input, 4)
        .expect_err("an input larger than the configured limit must be rejected");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("4 byte limit"));

    let target = root.join("target.jsonl");
    std::fs::write(&target, b"safe\n").unwrap();
    let link = root.join("input-link.jsonl");
    symlink(&target, &link).unwrap();
    let error = read_data_import_input_with_limit(&link, 1024)
        .expect_err("a final symbolic link must not be followed");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("must not be a symbolic link"));

    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn database_import_input_rejects_fifo_without_blocking() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    let root = std::env::temp_dir().join(format!(
        "aether-data-import-fifo-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let fifo = root.join("input.fifo");
    let fifo_name = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    let result = unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) };
    assert_eq!(
        result,
        0,
        "mkfifo failed: {}",
        std::io::Error::last_os_error()
    );

    // O_NONBLOCK in open_data_import_file means this call reaches the
    // regular-file check immediately even when no FIFO writer exists.
    let error = read_data_import_input_with_limit(&fifo, 1024)
        .expect_err("FIFO input must be rejected before reading");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("regular file"));

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn redis_runtime_config_owns_redis_connection() {
    let mut args = test_args();
    args.data.database_driver = Some(DatabaseDriverArg::Postgres);
    args.data.database_url = Some("postgres://postgres:postgres@localhost/aether".to_string());
    args.data.redis_url = Some("redis://127.0.0.1/0".to_string());

    let config = args.runtime_state_config(
        RuntimeBackendArg::Redis,
        args.data.effective_redis_url().as_deref(),
        Some(7),
    );

    assert_eq!(config.blocking_stream_lanes, Some(7));
    assert_eq!(
        config
            .redis
            .as_ref()
            .expect("redis should be configured for runtime state")
            .url,
        "redis://127.0.0.1/0"
    );
}

#[test]
fn redis_url_defaults_to_redis_runtime_backend_for_server_database() {
    let args = test_args();
    let database = SqlDatabaseConfig::new(
        DatabaseDriver::Postgres,
        "postgres://postgres:postgres@localhost/aether".to_string(),
        SqlPoolConfig::default(),
    )
    .expect("postgres config should build");

    assert_eq!(
        args.effective_runtime_backend(Some(&database), Some("redis://127.0.0.1/0")),
        RuntimeBackendArg::Redis
    );
}

#[test]
fn multi_node_rejects_memory_runtime_backend() {
    let mut args = test_args();
    args.deployment_topology = DeploymentTopologyArg::MultiNode;
    args.node_role = NodeRoleArg::Frontdoor;
    let database = SqlDatabaseConfig::new(
        DatabaseDriver::Postgres,
        "postgres://postgres:postgres@localhost/aether".to_string(),
        SqlPoolConfig::default(),
    )
    .expect("postgres config should build");

    let error = super::validate_deployment_topology(
        &args,
        Some(&database),
        Some("redis://127.0.0.1/0"),
        RuntimeBackendArg::Memory,
    )
    .expect_err("multi-node memory runtime should be rejected");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("AETHER_RUNTIME_BACKEND=memory"));
}

#[test]
fn multi_node_rejects_missing_redis_runtime_backend() {
    let mut args = test_args();
    args.deployment_topology = DeploymentTopologyArg::MultiNode;
    args.node_role = NodeRoleArg::Frontdoor;
    let database = SqlDatabaseConfig::new(
        DatabaseDriver::Postgres,
        "postgres://postgres:postgres@localhost/aether".to_string(),
        SqlPoolConfig::default(),
    )
    .expect("postgres config should build");

    let error =
        super::validate_deployment_topology(&args, Some(&database), None, RuntimeBackendArg::Redis)
            .expect_err("multi-node should require redis");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("REDIS_URL"));
}

#[test]
fn pending_schema_error_mentions_database_prepare_command() {
    let error = pending_schema_error(2, 20260413020000, "squash usage schema split");
    let message = error.to_string();
    assert!(message.contains("database schema is behind by 2 migration(s)"));
    assert!(message.contains("20260413020000"));
    assert!(message.contains("squash usage schema split"));
    assert!(message.contains("aether-gateway db prepare"));
}

#[test]
fn pending_backfills_error_mentions_database_prepare_command() {
    let message = pending_backfills_error(
        1,
        20260422110000,
        "backfill stats aggregate read path support",
    )
    .to_string();
    assert!(message.contains("database backfills are behind by 1 backfill(s)"));
    assert!(message.contains("20260422110000"));
    assert!(message.contains("backfill stats aggregate read path support"));
    assert!(message.contains("aether-gateway db prepare"));
    assert!(message.contains("before starting the service"));
}

#[tokio::test]
async fn ensure_database_schema_is_current_is_noop_without_database_pool() {
    let state = AppState::new().expect("state should build");
    ensure_database_schema_is_current(&state)
        .await
        .expect("disabled data backend should not block startup");
}

#[tokio::test]
async fn ensure_database_backfills_are_current_is_noop_without_database_pool() {
    let state = AppState::new().expect("state should build");
    ensure_database_backfills_are_current(&state)
        .await
        .expect("disabled data backend should not block startup");
}

#[tokio::test]
async fn auto_prepare_database_is_noop_without_database_pool() {
    let state = AppState::new().expect("state should build");
    super::prepare_database_startup_requirements(&state, DatabaseModeArg::Auto)
        .await
        .expect("disabled data backend should not block startup");
}

#[tokio::test]
async fn database_prepare_requires_database_url() {
    let data = test_args().data;
    let error = super::run_database_prepare(&data)
        .await
        .expect_err("missing database URL should fail");
    assert!(error
        .to_string()
        .contains("AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL"));
}

#[tokio::test]
async fn explicit_migrate_requires_database_url() {
    let args = test_args();
    let error = super::run_explicit_migrations(&args)
        .await
        .expect_err("missing database URL should fail");
    let message = error.to_string();
    assert!(message.contains("AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL"));
    assert!(message.contains("--migrate"));
}

#[tokio::test]
async fn explicit_migrate_does_not_depend_on_app_port_validation() {
    let mut args = test_args();
    args.app_port = 0;

    let error = super::run_explicit_migrations(&args)
        .await
        .expect_err("missing database URL should fail before any app port validation");
    let message = error.to_string();
    assert!(message.contains("AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL"));
    assert!(!message.contains("APP_PORT"));
}

#[tokio::test]
async fn explicit_backfills_require_database_url() {
    let args = test_args();
    let error = super::run_explicit_backfills(&args)
        .await
        .expect_err("missing database URL should fail");
    let message = error.to_string();
    assert!(message.contains("AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL"));
    assert!(message.contains("--apply-backfills"));
}

#[tokio::test]
async fn first_request_gate_closes_a_connection_that_never_reaches_service() {
    let gate = super::GatewayFirstRequestGate::new();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        super::drive_gateway_connection(
            std::future::pending::<Result<(), ()>>(),
            gate,
            std::time::Duration::from_millis(5),
        ),
    )
    .await
    .expect("first-request deadline should fire promptly");
    assert!(result.is_ok());
}

#[tokio::test]
async fn first_request_gate_does_not_deadline_a_streaming_connection() {
    let gate = super::GatewayFirstRequestGate::new();
    gate.mark_seen();
    // Model a body that remains active after request headers arrive.
    let connection = async {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        Ok::<(), ()>(())
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), async move {
        super::drive_gateway_connection(connection, gate, std::time::Duration::from_millis(5)).await
    })
    .await
    .expect("streaming connection should finish");
    assert!(result.is_ok());
}

#[tokio::test]
async fn first_request_deadline_covers_partial_http1_and_h2_preface() {
    let prefixes: &[&[u8]] = &[
        b"G",
        b"GET / HTTP/1.1\r\nHost: localhost\r\n",
        b"PRI * HTTP/2.0\r\n\r\nSM\r\n",
    ];
    for prefix in prefixes {
        let (mut client, server) = tokio::io::duplex(16 * 1024);
        client
            .write_all(prefix)
            .await
            .expect("fixture prefix should be writable");
        let gate = super::GatewayFirstRequestGate::new();
        let service = tower::service_fn(|_request: HyperRequest<HyperIncoming>| async {
            Ok::<_, Infallible>(HyperResponse::new(Full::new(Bytes::from_static(b"ok"))))
        });
        let mut builder = HyperServerBuilder::new(TokioExecutor::new());
        builder
            .http1()
            .timer(TokioTimer::new())
            // Keep hyper's own header timeout far from the 5ms first-request
            // deadline: when a slow runner lets both expire before the next
            // poll, `select!` may pick the connection branch and surface
            // hyper's header-timeout error instead of the clean deadline close.
            .header_read_timeout(std::time::Duration::from_secs(30))
            .max_buf_size(super::MIN_GATEWAY_HTTP_HEADER_MAX_BYTES)
            .max_headers(super::MIN_GATEWAY_HTTP_MAX_HEADERS);
        builder
            .http2()
            .timer(TokioTimer::new())
            .max_concurrent_streams(super::DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS)
            .max_header_list_size(super::MIN_GATEWAY_HTTP_HEADER_MAX_BYTES as u32);

        let result = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            super::drive_gateway_connection(
                builder.serve_connection_with_upgrades(
                    TokioIo::new(server),
                    hyper_util::service::TowerToHyperService::new(
                        super::GatewayFirstRequestService {
                            inner: service,
                            gate: gate.clone(),
                        },
                    ),
                ),
                gate,
                std::time::Duration::from_millis(5),
            ),
        )
        .await
        .expect("partial protocol input should hit the first-request deadline");
        assert!(
            result.is_ok(),
            "deadline should close without a parser error"
        );

        let mut byte = [0u8; 1];
        let read = tokio::time::timeout(std::time::Duration::from_secs(1), client.read(&mut byte))
            .await
            .expect("timed-out connection should close its peer");
        assert!(matches!(read, Ok(0) | Err(_)));
    }
}

#[tokio::test]
async fn first_request_deadline_does_not_cut_off_a_delayed_http1_body() {
    let (mut client, server) = tokio::io::duplex(16 * 1024);
    let gate = super::GatewayFirstRequestGate::new();
    let (headers_seen_tx, mut headers_seen_rx) = tokio::sync::mpsc::unbounded_channel();
    let service = tower::service_fn(move |request: HyperRequest<HyperIncoming>| {
        let _ = headers_seen_tx.send(());
        async move {
            let body = request
                .into_body()
                .collect()
                .await
                .expect("test body should decode")
                .to_bytes();
            Ok::<_, Infallible>(HyperResponse::new(Full::new(body)))
        }
    });
    let mut builder = HyperServerBuilder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(std::time::Duration::from_millis(20))
        .max_buf_size(super::MIN_GATEWAY_HTTP_HEADER_MAX_BYTES)
        .max_headers(super::MIN_GATEWAY_HTTP_MAX_HEADERS);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(super::DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS)
        .max_header_list_size(super::MIN_GATEWAY_HTTP_HEADER_MAX_BYTES as u32);

    let server_task = tokio::spawn(async move {
        super::drive_gateway_connection(
            builder.serve_connection_with_upgrades(
                TokioIo::new(server),
                hyper_util::service::TowerToHyperService::new(super::GatewayFirstRequestService {
                    inner: service,
                    gate: gate.clone(),
                }),
            ),
            gate,
            std::time::Duration::from_millis(20),
        )
        .await
    });
    client
        .write_all(
            b"POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 5\r\n\r\n",
        )
        .await
        .expect("request headers should be writable");
    tokio::time::timeout(std::time::Duration::from_secs(1), headers_seen_rx.recv())
        .await
        .expect("request headers should reach the service")
        .expect("service notification should remain available");
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    client
        .write_all(b"hello")
        .await
        .expect("body should remain writable after the header deadline");
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        client.read_to_end(&mut response),
    )
    .await
    .expect("streaming response should complete")
    .expect("response should be readable");
    let result = server_task
        .await
        .expect("server connection task should join");
    assert!(result.is_ok());
    assert!(response
        .windows(b"hello".len())
        .any(|window| window == b"hello"));
}
