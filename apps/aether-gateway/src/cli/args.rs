use std::path::PathBuf;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};

use aether_common::crypto::warm_fernet_secret;
use aether_common::runtime::{
    FileLoggingConfig, LogDestination, LogFormat, LogRotation, ServiceRuntimeConfig,
};
use aether_db::lifecycle::export::ExportDomain;
use aether_db::{DatabaseDriver, SqlDatabaseConfig, SqlPoolConfig};
use aether_gateway::{
    FrontdoorCorsConfig, FrontdoorUserRpmConfig, GatewayDataConfig, UsageRuntimeConfig,
};
use aether_runtime_state::{RedisClientConfig, RuntimeStateBackendMode, RuntimeStateConfig};

use super::*;

pub(crate) const MIN_GATEWAY_DATA_ENCRYPTION_KEY_BYTES: usize = 32;
pub(crate) const INSECURE_GATEWAY_DATA_ENCRYPTION_KEYS: &[&str] = &[
    "change-this-to-another-secure-random-string",
    "change-this-to-a-secure-random-string",
    "dev-encryption-key-do-not-use-in-production",
];

pub(crate) fn validate_gateway_data_encryption_key(
    value: Option<&str>,
) -> Result<(), &'static str> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    if value.len() < MIN_GATEWAY_DATA_ENCRYPTION_KEY_BYTES {
        return Err("gateway data encryption key must contain at least 32 bytes");
    }
    if INSECURE_GATEWAY_DATA_ENCRYPTION_KEYS.contains(&value) {
        return Err(
            "gateway data encryption key must not use a published example or development value",
        );
    }
    Ok(())
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum DeploymentTopologyArg {
    SingleNode,
    MultiNode,
}

impl DeploymentTopologyArg {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::SingleNode => "single-node",
            Self::MultiNode => "multi-node",
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum DatabaseDriverArg {
    Postgres,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum DatabaseModeArg {
    Auto,
    VerifyOnly,
}

pub(crate) fn resolve_database_mode(
    configured: Option<DatabaseModeArg>,
    legacy_auto_prepare: Option<bool>,
) -> DatabaseModeArg {
    if let Some(configured) = configured {
        return configured;
    }
    if let Some(legacy_auto_prepare) = legacy_auto_prepare {
        return if legacy_auto_prepare {
            DatabaseModeArg::Auto
        } else {
            DatabaseModeArg::VerifyOnly
        };
    }
    DatabaseModeArg::Auto
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum ExportDomainArg {
    Users,
    ApiKeys,
    Providers,
    ProviderKeys,
    Endpoints,
    Models,
    GlobalModels,
    AuthModules,
    OAuthProviders,
    UserOAuthLinks,
    UserGroups,
    UserGroupMembers,
    SystemConfigs,
    Wallets,
    Usage,
    Billing,
    Auxiliary,
}

impl From<ExportDomainArg> for ExportDomain {
    fn from(value: ExportDomainArg) -> Self {
        match value {
            ExportDomainArg::Users => ExportDomain::Users,
            ExportDomainArg::ApiKeys => ExportDomain::ApiKeys,
            ExportDomainArg::Providers => ExportDomain::Providers,
            ExportDomainArg::ProviderKeys => ExportDomain::ProviderKeys,
            ExportDomainArg::Endpoints => ExportDomain::Endpoints,
            ExportDomainArg::Models => ExportDomain::Models,
            ExportDomainArg::GlobalModels => ExportDomain::GlobalModels,
            ExportDomainArg::AuthModules => ExportDomain::AuthModules,
            ExportDomainArg::OAuthProviders => ExportDomain::OAuthProviders,
            ExportDomainArg::UserOAuthLinks => ExportDomain::UserOAuthLinks,
            ExportDomainArg::UserGroups => ExportDomain::UserGroups,
            ExportDomainArg::UserGroupMembers => ExportDomain::UserGroupMembers,
            ExportDomainArg::SystemConfigs => ExportDomain::SystemConfigs,
            ExportDomainArg::Wallets => ExportDomain::Wallets,
            ExportDomainArg::Usage => ExportDomain::Usage,
            ExportDomainArg::Billing => ExportDomain::Billing,
            ExportDomainArg::Auxiliary => ExportDomain::Auxiliary,
        }
    }
}

impl From<DatabaseDriverArg> for DatabaseDriver {
    fn from(value: DatabaseDriverArg) -> Self {
        match value {
            DatabaseDriverArg::Postgres => DatabaseDriver::Postgres,
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum NodeRoleArg {
    All,
    Frontdoor,
    Background,
}

impl NodeRoleArg {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Frontdoor => "frontdoor",
            Self::Background => "background",
        }
    }

    pub(crate) const fn spawns_background_tasks(self) -> bool {
        matches!(self, Self::All | Self::Background)
    }

    pub(crate) const fn isolates_background_database(self) -> bool {
        matches!(self, Self::All)
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum RuntimeBackendArg {
    Auto,
    Redis,
    Memory,
}

impl RuntimeBackendArg {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Redis => "redis",
            Self::Memory => "memory",
        }
    }

    pub(crate) const fn to_runtime_state_backend(self) -> RuntimeStateBackendMode {
        match self {
            Self::Auto => RuntimeStateBackendMode::Auto,
            Self::Redis => RuntimeStateBackendMode::Redis,
            Self::Memory => RuntimeStateBackendMode::Memory,
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum GatewayLogFormatArg {
    Pretty,
    Json,
}

impl From<GatewayLogFormatArg> for LogFormat {
    fn from(value: GatewayLogFormatArg) -> Self {
        match value {
            GatewayLogFormatArg::Pretty => LogFormat::Pretty,
            GatewayLogFormatArg::Json => LogFormat::Json,
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum GatewayLogDestinationArg {
    Stdout,
    File,
    Both,
}

impl GatewayLogDestinationArg {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::File => "file",
            Self::Both => "both",
        }
    }
}

impl From<GatewayLogDestinationArg> for LogDestination {
    fn from(value: GatewayLogDestinationArg) -> Self {
        match value {
            GatewayLogDestinationArg::Stdout => LogDestination::Stdout,
            GatewayLogDestinationArg::File => LogDestination::File,
            GatewayLogDestinationArg::Both => LogDestination::Both,
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum GatewayLogRotationArg {
    Hourly,
    Daily,
}

impl GatewayLogRotationArg {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Hourly => "hourly",
            Self::Daily => "daily",
        }
    }
}

impl From<GatewayLogRotationArg> for LogRotation {
    fn from(value: GatewayLogRotationArg) -> Self {
        match value {
            GatewayLogRotationArg::Hourly => LogRotation::Hourly,
            GatewayLogRotationArg::Daily => LogRotation::Daily,
        }
    }
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct GatewayDataArgs {
    #[arg(long, env = "AETHER_DATABASE_DRIVER", global = true)]
    pub(crate) database_driver: Option<DatabaseDriverArg>,

    #[arg(long, env = "AETHER_DATABASE_URL", global = true)]
    pub(crate) database_url: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_DATA_POSTGRES_URL", global = true)]
    pub(crate) postgres_url: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_DATA_ENCRYPTION_KEY", global = true)]
    pub(crate) encryption_key: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_DATA_REDIS_URL", global = true)]
    pub(crate) redis_url: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_DATA_REDIS_KEY_PREFIX", global = true)]
    pub(crate) redis_key_prefix: Option<String>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_MIN_CONNECTIONS",
        global = true
    )]
    pub(crate) postgres_min_connections: Option<u32>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_MAX_CONNECTIONS",
        global = true
    )]
    pub(crate) postgres_max_connections: Option<u32>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_ACQUIRE_TIMEOUT_MS",
        global = true
    )]
    pub(crate) postgres_acquire_timeout_ms: Option<u64>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_IDLE_TIMEOUT_MS",
        global = true
    )]
    pub(crate) postgres_idle_timeout_ms: Option<u64>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_MAX_LIFETIME_MS",
        global = true
    )]
    pub(crate) postgres_max_lifetime_ms: Option<u64>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_STATEMENT_CACHE_CAPACITY",
        global = true
    )]
    pub(crate) postgres_statement_cache_capacity: Option<usize>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DATA_POSTGRES_REQUIRE_SSL",
        default_value_t = false,
        global = true
    )]
    pub(crate) postgres_require_ssl: bool,
}

impl GatewayDataArgs {
    pub(crate) fn validate_encryption_key(&self) -> Result<(), std::io::Error> {
        validate_gateway_data_encryption_key(self.effective_encryption_key().as_deref())
            .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))
    }

    pub(crate) fn effective_database_driver(&self) -> Option<DatabaseDriver> {
        self.database_driver.map(Into::into).or_else(|| {
            self.database_url
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .and_then(DatabaseDriver::from_database_url)
        })
    }

    pub(crate) fn effective_database_url(&self) -> Option<String> {
        let configured_url = self
            .database_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let legacy_postgres_url = self
            .postgres_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let generic_database_url = std::env::var("DATABASE_URL")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        resolve_database_url(
            self.effective_database_driver(),
            configured_url,
            legacy_postgres_url,
            generic_database_url,
        )
    }

    pub(crate) fn effective_sql_database_config(&self) -> Option<SqlDatabaseConfig> {
        let url = self.effective_database_url()?;
        let driver = self
            .effective_database_driver()
            .or_else(|| DatabaseDriver::from_database_url(&url))
            .unwrap_or(DatabaseDriver::Postgres);

        Some(SqlDatabaseConfig {
            driver,
            url,
            pool: self.effective_sql_pool_config(driver),
        })
    }

    pub(crate) fn effective_sql_pool_config(&self, driver: DatabaseDriver) -> SqlPoolConfig {
        let auto = automatic_sql_pool_config(driver);
        let mut min_connections = self
            .postgres_min_connections
            .unwrap_or(auto.min_connections);
        let mut max_connections = self
            .postgres_max_connections
            .unwrap_or(auto.max_connections)
            .max(1);

        match (self.postgres_min_connections, self.postgres_max_connections) {
            (None, Some(_)) if min_connections > max_connections => {
                min_connections = max_connections;
            }
            (Some(_), None) if max_connections < min_connections => {
                max_connections = min_connections.max(1);
            }
            _ => {}
        }

        SqlPoolConfig {
            min_connections,
            max_connections,
            acquire_timeout_ms: self
                .postgres_acquire_timeout_ms
                .unwrap_or(auto.acquire_timeout_ms),
            idle_timeout_ms: self
                .postgres_idle_timeout_ms
                .unwrap_or(auto.idle_timeout_ms),
            max_lifetime_ms: self
                .postgres_max_lifetime_ms
                .unwrap_or(auto.max_lifetime_ms),
            statement_cache_capacity: self
                .postgres_statement_cache_capacity
                .unwrap_or(auto.statement_cache_capacity),
            require_ssl: self.postgres_require_ssl,
        }
    }

    pub(crate) fn effective_redis_url(&self) -> Option<String> {
        self.redis_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::env::var("REDIS_URL")
                    .ok()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            })
    }

    pub(crate) fn effective_encryption_key(&self) -> Option<String> {
        self.encryption_key
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::env::var("ENCRYPTION_KEY")
                    .ok()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            })
    }

    pub(crate) fn configured_encryption_key_mismatch(&self) -> bool {
        let gateway_value = std::env::var("AETHER_GATEWAY_DATA_ENCRYPTION_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let default_value = std::env::var("ENCRYPTION_KEY")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        matches!(
            (gateway_value, default_value),
            (Some(gateway_value), Some(default_value)) if gateway_value != default_value
        )
    }

    pub(crate) fn to_config(&self) -> GatewayDataConfig {
        let database = self.effective_sql_database_config();

        let config = match database {
            Some(database) => GatewayDataConfig::from_database_config(database),
            None => GatewayDataConfig::disabled(),
        };

        match self.effective_encryption_key() {
            Some(value) => {
                warm_fernet_secret(&value);
                config.with_encryption_key(value)
            }
            None => config,
        }
    }
}

pub(crate) fn resolve_database_url(
    driver: Option<DatabaseDriver>,
    configured_url: Option<String>,
    legacy_postgres_url: Option<String>,
    generic_database_url: Option<String>,
) -> Option<String> {
    if configured_url.is_some() {
        return configured_url;
    }

    match driver {
        Some(DatabaseDriver::Postgres) | None => legacy_postgres_url.or(generic_database_url),
    }
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct GatewayUsageArgs {
    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_TERMINAL_EVENTS",
        default_value_t = true
    )]
    pub(crate) queue_terminal_events: bool,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_LIFECYCLE_EVENTS",
        default_value_t = true
    )]
    pub(crate) queue_lifecycle_events: bool,

    #[arg(long, env = "AETHER_GATEWAY_USAGE_QUEUE_WORKERS", value_name = "COUNT")]
    pub(crate) queue_workers: Option<usize>,

    /// When false the consumer pool is sized by `queue_workers`; otherwise it is
    /// sized to the database-capped worker ceiling.
    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_WORKER_AUTOSCALE_ENABLED",
        default_value_t = true
    )]
    pub(crate) queue_worker_autoscale_enabled: bool,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_WORKER_MAX_COUNT",
        value_name = "COUNT",
        default_value = "32"
    )]
    pub(crate) queue_worker_max_count: Option<usize>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_WORKER_RECORD_CONCURRENCY_LIMIT",
        value_name = "COUNT",
        default_value = "32"
    )]
    pub(crate) worker_record_concurrency_limit: Option<usize>,

    /// Deprecated: accepted for compatibility and ignored.
    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_WORKER_SCALE_INTERVAL_MS",
        hide = true
    )]
    pub(crate) queue_worker_scale_interval_ms: Option<u64>,

    /// Deprecated: accepted for compatibility and ignored.
    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_WORKER_IDLE_SCALE_DOWN_TICKS",
        hide = true
    )]
    pub(crate) queue_worker_idle_scale_down_ticks: Option<u64>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_STREAM_KEY",
        default_value = "usage:events"
    )]
    pub(crate) queue_stream_key: String,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_GROUP",
        default_value = "usage_consumers"
    )]
    pub(crate) queue_group: String,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_DLQ_STREAM_KEY",
        default_value = "usage:events:dlq"
    )]
    pub(crate) queue_dlq_stream_key: String,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_STREAM_MAXLEN",
        default_value_t = 200_000
    )]
    pub(crate) queue_stream_maxlen: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_PAYLOAD_MAX_BYTES",
        default_value_t = 1024 * 1024
    )]
    pub(crate) queue_payload_max_bytes: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_BATCH_SIZE",
        default_value_t = 128
    )]
    pub(crate) queue_batch_size: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_BLOCK_MS",
        default_value_t = 500
    )]
    pub(crate) queue_block_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_RECLAIM_IDLE_MS",
        default_value_t = 60_000
    )]
    pub(crate) queue_reclaim_idle_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_RECLAIM_COUNT",
        default_value_t = 128
    )]
    pub(crate) queue_reclaim_count: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_QUEUE_RECLAIM_INTERVAL_MS",
        default_value_t = 5_000
    )]
    pub(crate) queue_reclaim_interval_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_TERMINAL_SUBMISSION_MAX_IN_FLIGHT",
        default_value_t = 1_024
    )]
    pub(crate) terminal_submission_max_in_flight: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_TERMINAL_ENQUEUE_MAX_IN_FLIGHT",
        default_value_t = 1_024
    )]
    pub(crate) terminal_enqueue_max_in_flight: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_LIFECYCLE_ENQUEUE_MAX_IN_FLIGHT",
        default_value_t = 512
    )]
    pub(crate) lifecycle_enqueue_max_in_flight: u64,

    /// Deprecated: accepted for compatibility and ignored.
    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_LIFECYCLE_ENQUEUE_DELAY_MS",
        hide = true
    )]
    pub(crate) lifecycle_enqueue_delay_ms: Option<u64>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_RETRY_DEFERRED_LIFECYCLE_EVENTS",
        default_value_t = true
    )]
    pub(crate) retry_deferred_lifecycle_events: bool,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_ENQUEUE_RETRY_BUFFER_CAPACITY",
        default_value_t = 131_072
    )]
    pub(crate) enqueue_retry_buffer_capacity: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_ENQUEUE_RETRY_WORKERS",
        default_value_t = 8
    )]
    pub(crate) enqueue_retry_workers: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_ENQUEUE_RETRY_INITIAL_BACKOFF_MS",
        default_value_t = 3_000
    )]
    pub(crate) enqueue_retry_initial_backoff_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_ENQUEUE_RETRY_MAX_BACKOFF_MS",
        default_value_t = 10_000
    )]
    pub(crate) enqueue_retry_max_backoff_ms: u64,
}

impl GatewayUsageArgs {
    pub(crate) fn effective_queue_workers(
        &self,
        node_role: NodeRoleArg,
        max_in_flight_requests: Option<usize>,
        distributed_request_limit: Option<usize>,
        database: Option<&SqlDatabaseConfig>,
        database_is_isolated: bool,
    ) -> usize {
        if let Some(queue_workers) = self.queue_workers {
            return queue_workers.clamp(1, MAX_USAGE_QUEUE_WORKERS);
        }
        if !self.queue_terminal_events && !self.queue_lifecycle_events {
            return 1;
        }
        automatic_usage_queue_workers(
            node_role,
            max_in_flight_requests,
            distributed_request_limit,
            database,
            database_is_isolated,
        )
    }

    /// Size of the fixed usage queue consumer pool.
    pub(crate) fn effective_queue_worker_pool_size(
        &self,
        node_role: NodeRoleArg,
        database: Option<&SqlDatabaseConfig>,
        worker_count: usize,
        database_is_isolated: bool,
    ) -> usize {
        if !self.queue_worker_autoscale_enabled {
            return worker_count.clamp(1, MAX_USAGE_QUEUE_WORKERS);
        }
        self.queue_worker_max_count
            .unwrap_or_else(|| {
                usage_queue_worker_database_cap(node_role, database, database_is_isolated)
            })
            .max(1)
            .min(usage_queue_worker_database_cap(
                node_role,
                database,
                database_is_isolated,
            ))
            .clamp(worker_count.max(1), MAX_USAGE_QUEUE_WORKERS)
    }

    pub(crate) fn runtime_state_blocking_stream_lanes(
        &self,
        node_role: NodeRoleArg,
        database: Option<&SqlDatabaseConfig>,
        worker_pool_size: usize,
    ) -> Option<usize> {
        if !node_role.spawns_background_tasks()
            || (!self.queue_terminal_events && !self.queue_lifecycle_events)
            || database.is_none()
        {
            return None;
        }
        Some(worker_pool_size.clamp(1, MAX_USAGE_QUEUE_WORKERS))
    }

    pub(crate) fn ignored_deprecated_settings(&self) -> Vec<&'static str> {
        [
            (
                "AETHER_GATEWAY_USAGE_QUEUE_WORKER_SCALE_INTERVAL_MS",
                self.queue_worker_scale_interval_ms.is_some(),
            ),
            (
                "AETHER_GATEWAY_USAGE_QUEUE_WORKER_IDLE_SCALE_DOWN_TICKS",
                self.queue_worker_idle_scale_down_ticks.is_some(),
            ),
            (
                "AETHER_GATEWAY_USAGE_LIFECYCLE_ENQUEUE_DELAY_MS",
                self.lifecycle_enqueue_delay_ms.is_some(),
            ),
        ]
        .into_iter()
        .filter_map(|(name, set)| set.then_some(name))
        .collect()
    }

    pub(crate) fn effective_worker_record_concurrency_limit(
        &self,
        node_role: NodeRoleArg,
        database: Option<&SqlDatabaseConfig>,
        database_is_isolated: bool,
    ) -> Option<usize> {
        if let Some(limit) = self.worker_record_concurrency_limit {
            if limit == 0 {
                return None;
            }
            return Some(
                limit
                    .min(MAX_USAGE_QUEUE_WORKERS)
                    .min(
                        usage_worker_record_concurrency_database_cap(
                            node_role,
                            database,
                            database_is_isolated,
                        )
                        .unwrap_or(MAX_USAGE_QUEUE_WORKERS),
                    )
                    .max(1),
            );
        }
        if !node_role.spawns_background_tasks()
            || (!self.queue_terminal_events && !self.queue_lifecycle_events)
        {
            return None;
        }
        usage_worker_record_concurrency_database_cap(node_role, database, database_is_isolated)
    }

    pub(crate) fn to_config(
        &self,
        worker_pool_size: usize,
        worker_record_concurrency_limit: Option<usize>,
    ) -> UsageRuntimeConfig {
        UsageRuntimeConfig {
            enabled: true,
            queue_terminal_events: self.queue_terminal_events,
            queue_lifecycle_events: self.queue_lifecycle_events,
            worker_count: worker_pool_size.clamp(1, MAX_USAGE_QUEUE_WORKERS),
            worker_record_concurrency_limit,
            stream_key: self.queue_stream_key.trim().to_string(),
            consumer_group: self.queue_group.trim().to_string(),
            dlq_stream_key: self.queue_dlq_stream_key.trim().to_string(),
            stream_maxlen: self.queue_stream_maxlen.max(1),
            queue_payload_max_bytes: self.queue_payload_max_bytes,
            consumer_batch_size: self.queue_batch_size.max(1),
            consumer_block_ms: self.queue_block_ms.max(1),
            reclaim_idle_ms: self.queue_reclaim_idle_ms.max(1),
            reclaim_count: self.queue_reclaim_count.max(1),
            reclaim_interval_ms: self.queue_reclaim_interval_ms.max(1),
            terminal_submission_max_in_flight: self.terminal_submission_max_in_flight.max(1),
            terminal_enqueue_max_in_flight: self.terminal_enqueue_max_in_flight.max(1),
            lifecycle_enqueue_max_in_flight: self.lifecycle_enqueue_max_in_flight.max(1),
            retry_deferred_lifecycle_events: self.retry_deferred_lifecycle_events,
            enqueue_retry_buffer_capacity: self.enqueue_retry_buffer_capacity.max(1),
            enqueue_retry_workers: self.enqueue_retry_workers.clamp(1, 64),
            enqueue_retry_initial_backoff_ms: self.enqueue_retry_initial_backoff_ms.max(1),
            enqueue_retry_max_backoff_ms: self
                .enqueue_retry_max_backoff_ms
                .max(self.enqueue_retry_initial_backoff_ms.max(1)),
        }
    }
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct GatewayFrontdoorArgs {
    #[arg(long, env = "ENVIRONMENT", default_value = "development")]
    pub(crate) environment: String,

    #[arg(long, env = "CORS_ORIGINS")]
    pub(crate) cors_origins: Option<String>,

    #[arg(long, env = "CORS_ALLOW_CREDENTIALS", default_value_t = true)]
    pub(crate) cors_allow_credentials: bool,
}

impl GatewayFrontdoorArgs {
    pub(crate) fn cors_config(&self) -> Option<FrontdoorCorsConfig> {
        FrontdoorCorsConfig::from_environment(
            self.environment.trim(),
            self.cors_origins.as_deref(),
            self.cors_allow_credentials,
        )
    }
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct GatewayRateLimitArgs {
    #[arg(long, env = "RPM_BUCKET_SECONDS", default_value_t = 60)]
    pub(crate) bucket_seconds: u64,

    #[arg(long, env = "RPM_KEY_TTL_SECONDS", default_value_t = 120)]
    pub(crate) key_ttl_seconds: u64,

    /// Explicitly allow requests when the shared RPM backend is unavailable.
    /// Keep the secure fail-closed behavior as the production default.
    #[arg(long, env = "RATE_LIMIT_FAIL_OPEN", default_value_t = false)]
    pub(crate) fail_open: bool,
}

impl GatewayRateLimitArgs {
    pub(crate) fn config(&self) -> FrontdoorUserRpmConfig {
        FrontdoorUserRpmConfig::new(self.bucket_seconds, self.key_ttl_seconds, self.fail_open)
    }
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct GatewayLoggingArgs {
    #[arg(long, env = "AETHER_LOG_FORMAT", value_enum, default_value = "pretty")]
    pub(crate) log_format: GatewayLogFormatArg,

    #[arg(
        long,
        env = "AETHER_LOG_DESTINATION",
        value_enum,
        default_value = "stdout"
    )]
    pub(crate) log_destination: GatewayLogDestinationArg,

    #[arg(long, env = "AETHER_LOG_DIR")]
    pub(crate) log_dir: Option<String>,

    #[arg(long, env = "AETHER_LOG_ROTATION", value_enum, default_value = "daily")]
    pub(crate) log_rotation: GatewayLogRotationArg,

    #[arg(long, env = "AETHER_LOG_RETENTION_DAYS", default_value_t = 7)]
    pub(crate) log_retention_days: u64,

    #[arg(long, env = "AETHER_LOG_MAX_FILES", default_value_t = 30)]
    pub(crate) log_max_files: usize,
}

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum DataCommand {
    /// Export persistent SQL data to database-neutral JSONL.
    Export(DataExportArgs),
    /// Import database-neutral JSONL into the selected SQL database.
    Import(DataImportArgs),
    /// Copy persistent SQL data directly between two databases without a JSONL file.
    Copy(DataCopyArgs),
    /// Inspect or prepare the configured database.
    Db(DatabaseCommandArgs),
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct DatabaseCommandArgs {
    #[command(subcommand)]
    pub(crate) command: DatabaseCommand,
}

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum DatabaseCommand {
    /// Show whether schema migrations and data backfills are current.
    Status,
    /// Apply pending schema migrations and data backfills.
    Prepare,
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct DataExportArgs {
    #[arg(long)]
    pub(crate) output: PathBuf,

    /// Atomically replace an existing regular output owned by the current user.
    #[arg(long)]
    pub(crate) overwrite: bool,

    #[arg(long, value_enum, value_delimiter = ',')]
    pub(crate) domains: Vec<ExportDomainArg>,
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct DataImportArgs {
    #[arg(long)]
    pub(crate) input: PathBuf,
    #[arg(
        long,
        help = "Preserve passwords and API/management credentials from a trusted import; imported sessions remain revoked. Without this flag identity credentials are revoked."
    )]
    pub(crate) preserve_credentials: bool,
}

#[derive(ClapArgs, Debug, Clone)]
pub(crate) struct DataCopyArgs {
    #[arg(long, value_enum)]
    pub(crate) source_driver: DatabaseDriverArg,

    #[arg(long)]
    pub(crate) source_url: String,

    /// Permit a cleartext source connection for a non-loopback database.
    /// Leave unset to require TLS for remote Postgres URLs.
    #[arg(long)]
    pub(crate) source_allow_insecure: bool,

    #[arg(long, value_enum)]
    pub(crate) target_driver: DatabaseDriverArg,

    #[arg(long)]
    pub(crate) target_url: String,

    /// Permit a cleartext target connection for a non-loopback database.
    /// Leave unset to require TLS for remote Postgres URLs.
    #[arg(long)]
    pub(crate) target_allow_insecure: bool,

    #[arg(long, value_enum, value_delimiter = ',')]
    pub(crate) domains: Vec<ExportDomainArg>,

    #[arg(long)]
    pub(crate) omit_request_body_details: bool,
    #[arg(
        long,
        help = "Preserve passwords and API/management credentials from the trusted source; imported sessions remain revoked. The target must use the source encryption key."
    )]
    pub(crate) preserve_credentials: bool,
}

impl GatewayLoggingArgs {
    pub(crate) fn apply_to_runtime_config(
        &self,
        mut config: ServiceRuntimeConfig,
    ) -> Result<ServiceRuntimeConfig, std::io::Error> {
        config = config
            .with_log_format(self.log_format.into())
            .with_log_destination(self.log_destination.into());
        if matches!(
            self.log_destination,
            GatewayLogDestinationArg::File | GatewayLogDestinationArg::Both
        ) {
            let log_dir = self
                .log_dir
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "AETHER_LOG_DIR is required when AETHER_LOG_DESTINATION=file|both",
                    )
                })?;
            config = config.with_file_logging(FileLoggingConfig::new(
                log_dir,
                self.log_rotation.into(),
                self.log_retention_days,
                self.log_max_files,
            ));
        }
        Ok(config)
    }
}

#[derive(Parser, Debug)]
#[command(name = "aether-gateway", about = "Aether Lite AI gateway")]
pub(crate) struct Args {
    #[command(subcommand)]
    pub(crate) command: Option<DataCommand>,

    #[arg(long, env = "APP_PORT", default_value_t = 8084)]
    pub(crate) app_port: u16,

    #[arg(
        long,
        env = "AETHER_GATEWAY_LISTEN_BACKLOG",
        default_value_t = DEFAULT_GATEWAY_LISTEN_BACKLOG
    )]
    pub(crate) listen_backlog: i32,

    #[arg(
        long,
        env = "AETHER_GATEWAY_LISTENER_SHARDS",
        default_value_t = DEFAULT_GATEWAY_LISTENER_SHARDS
    )]
    /// Number of SO_REUSEPORT listener shards. 0 selects a high-concurrency default.
    pub(crate) listener_shards: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS",
        default_value_t = DEFAULT_GATEWAY_HTTP2_MAX_CONCURRENT_STREAMS
    )]
    pub(crate) http2_max_concurrent_streams: u32,

    #[arg(
        long,
        env = "AETHER_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS",
        default_value_t = DEFAULT_GATEWAY_HTTP_HEADER_READ_TIMEOUT_MS
    )]
    /// Maximum time allowed to receive one complete HTTP request header block.
    pub(crate) http_header_read_timeout_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_HTTP_HEADER_MAX_BYTES",
        default_value_t = DEFAULT_GATEWAY_HTTP_HEADER_MAX_BYTES
    )]
    /// Maximum HTTP request header bytes (HTTP/2 uses decompressed list size).
    pub(crate) http_header_max_bytes: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_HTTP_MAX_HEADERS",
        default_value_t = DEFAULT_GATEWAY_HTTP_MAX_HEADERS
    )]
    /// Maximum number of HTTP/1 request header fields.
    pub(crate) http_max_headers: usize,

    #[arg(
        long,
        env = "AETHER_GATEWAY_HTTP_SHUTDOWN_TIMEOUT_MS",
        default_value_t = 30_000
    )]
    /// Grace period for HTTP requests and upgraded connections before forced close.
    pub(crate) http_shutdown_timeout_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_USAGE_SHUTDOWN_TIMEOUT_MS",
        default_value_t = 30_000
    )]
    /// Additional time for request finalizers and local usage buffers to persist.
    pub(crate) usage_shutdown_timeout_ms: u64,

    /// 容器内健康检查入口：根据当前 bind 端口探测本地 /health。
    #[arg(long, hide = true, default_value_t = false)]
    pub(crate) healthcheck: bool,

    #[arg(
        long,
        hide = true,
        env = "AETHER_GATEWAY_HEALTHCHECK_TIMEOUT_MS",
        default_value_t = 3_000
    )]
    pub(crate) healthcheck_timeout_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DEPLOYMENT_TOPOLOGY",
        value_enum,
        default_value = "single-node"
    )]
    pub(crate) deployment_topology: DeploymentTopologyArg,

    #[arg(
        long,
        env = "AETHER_GATEWAY_NODE_ROLE",
        value_enum,
        default_value = "all"
    )]
    pub(crate) node_role: NodeRoleArg,

    #[arg(long, hide = true, default_value_t = false)]
    pub(crate) migrate: bool,

    #[arg(long, hide = true, default_value_t = false)]
    pub(crate) apply_backfills: bool,

    /// Database startup policy. Defaults to auto when neither this nor the legacy setting is set.
    #[arg(long, env = "AETHER_GATEWAY_DATABASE_MODE", value_enum)]
    pub(crate) database_mode: Option<DatabaseModeArg>,

    /// Legacy compatibility switch. Prefer --database-mode.
    #[arg(
        long,
        env = "AETHER_GATEWAY_AUTO_PREPARE_DATABASE",
        hide = true,
        num_args = 0..=1,
        default_missing_value = "true"
    )]
    pub(crate) auto_prepare_database: Option<bool>,

    /// Path to frontend static files directory (SPA). When set, the gateway
    /// serves the frontend directly without nginx.
    #[arg(long, env = "AETHER_GATEWAY_STATIC_DIR")]
    pub(crate) static_dir: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_MAX_IN_FLIGHT_REQUESTS")]
    pub(crate) max_in_flight_requests: Option<usize>,

    /// Maximum accepted HTTP TCP connections across all listener shards, including upgrades.
    /// Unset or 0 follows request plus WebSocket capacity, bounded by the FD allowance.
    #[arg(long, env = "AETHER_GATEWAY_MAX_HTTP_CONNECTIONS")]
    pub(crate) max_http_connections: Option<usize>,

    /// Maximum number of long-lived public WebSocket connections. When unset,
    /// this follows `max_in_flight_requests` while remaining an independent
    /// gate.
    #[arg(long, env = "AETHER_GATEWAY_MAX_WEBSOCKET_CONNECTIONS")]
    pub(crate) max_websocket_connections: Option<usize>,

    #[arg(long, env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_LIMIT")]
    pub(crate) distributed_request_limit: Option<usize>,

    /// Optional distributed limit for long-lived WebSocket connections. When
    /// omitted, the distributed request limit is reused; set it to 0 to keep
    /// WebSocket admission local-only.
    #[arg(long, env = "AETHER_GATEWAY_DISTRIBUTED_WEBSOCKET_CONNECTION_LIMIT")]
    pub(crate) distributed_websocket_connection_limit: Option<usize>,

    #[arg(long, env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_REDIS_URL")]
    pub(crate) distributed_request_redis_url: Option<String>,

    #[arg(long, env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_REDIS_KEY_PREFIX")]
    pub(crate) distributed_request_redis_key_prefix: Option<String>,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_LEASE_TTL_MS",
        default_value_t = 30_000
    )]
    pub(crate) distributed_request_lease_ttl_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_RENEW_INTERVAL_MS",
        default_value_t = 10_000
    )]
    pub(crate) distributed_request_renew_interval_ms: u64,

    #[arg(
        long,
        env = "AETHER_GATEWAY_DISTRIBUTED_REQUEST_COMMAND_TIMEOUT_MS",
        default_value_t = 1_000
    )]
    pub(crate) distributed_request_command_timeout_ms: u64,

    #[arg(long, env = "AETHER_RUNTIME_BACKEND", value_enum)]
    pub(crate) runtime_backend: Option<RuntimeBackendArg>,

    #[arg(long, env = "AETHER_RUNTIME_REDIS_URL")]
    pub(crate) runtime_redis_url: Option<String>,

    #[arg(long, env = "AETHER_RUNTIME_REDIS_KEY_PREFIX")]
    pub(crate) runtime_redis_key_prefix: Option<String>,

    #[arg(
        long,
        env = "AETHER_RUNTIME_COMMAND_TIMEOUT_MS",
        default_value_t = 2_000
    )]
    pub(crate) runtime_command_timeout_ms: u64,

    #[command(flatten)]
    pub(crate) data: GatewayDataArgs,

    #[command(flatten)]
    pub(crate) usage: GatewayUsageArgs,

    #[command(flatten)]
    pub(crate) frontdoor: GatewayFrontdoorArgs,

    #[command(flatten)]
    pub(crate) rate_limit: GatewayRateLimitArgs,

    #[command(flatten)]
    pub(crate) logging: GatewayLoggingArgs,
}

impl Args {
    pub(crate) fn effective_database_mode(&self) -> DatabaseModeArg {
        resolve_database_mode(self.database_mode, self.auto_prepare_database)
    }

    pub(crate) fn effective_runtime_backend(
        &self,
        _database: Option<&SqlDatabaseConfig>,
        data_redis_url: Option<&str>,
    ) -> RuntimeBackendArg {
        if let Some(runtime_backend) = self.runtime_backend {
            if !matches!(runtime_backend, RuntimeBackendArg::Auto) {
                return runtime_backend;
            }
        }
        if matches!(self.deployment_topology, DeploymentTopologyArg::MultiNode) {
            return RuntimeBackendArg::Redis;
        }
        if data_redis_url.is_some() {
            RuntimeBackendArg::Redis
        } else {
            RuntimeBackendArg::Memory
        }
    }

    pub(crate) fn effective_runtime_redis_url(
        &self,
        data_redis_url: Option<&str>,
    ) -> Option<String> {
        self.runtime_redis_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| data_redis_url.map(ToOwned::to_owned))
    }

    pub(crate) fn effective_runtime_redis_key_prefix(&self) -> Option<String> {
        self.runtime_redis_key_prefix
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                self.data
                    .redis_key_prefix
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
            })
    }

    pub(crate) fn runtime_state_config(
        &self,
        runtime_backend: RuntimeBackendArg,
        data_redis_url: Option<&str>,
        blocking_stream_lanes: Option<usize>,
    ) -> RuntimeStateConfig {
        let redis = self
            .effective_runtime_redis_url(data_redis_url)
            .map(|url| RedisClientConfig {
                url,
                key_prefix: self.effective_runtime_redis_key_prefix(),
            });
        RuntimeStateConfig {
            backend: runtime_backend.to_runtime_state_backend(),
            redis,
            command_timeout_ms: Some(self.runtime_command_timeout_ms.max(1)),
            blocking_stream_lanes,
            ..RuntimeStateConfig::default()
        }
    }

    pub(crate) fn runtime_config(&self) -> Result<ServiceRuntimeConfig, std::io::Error> {
        let default_log_filter = "aether_gateway=info,aether_db=info";
        let config = self
            .logging
            .apply_to_runtime_config(ServiceRuntimeConfig::new(
                "aether-gateway",
                default_log_filter,
            ))?;
        Ok(config
            .with_node_role(self.node_role.as_str())
            .with_instance_id(resolve_gateway_log_instance_id()))
    }
}

pub(crate) fn resolve_gateway_log_instance_id() -> String {
    env_var_trimmed("AETHER_GATEWAY_INSTANCE_ID")
        .or_else(|| env_var_trimmed("HOSTNAME"))
        .unwrap_or_else(|| "local".to_string())
}
