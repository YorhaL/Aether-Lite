use std::fs;
#[cfg(unix)]
use std::io::Write;
use std::io::{self, Read};
use std::path::Path;

use tracing::{info, warn};

use aether_db::lifecycle::export::{
    copy_database_records, export_database_jsonl, import_database_jsonl_with_options,
    DataCopyOptions, DataImportOptions, ExportDomain, MAX_JSONL_INPUT_BYTES,
};
use aether_db::{DatabaseDriver, SqlDatabaseConfig, SqlPoolConfig};
use aether_gateway::AppState;

use super::*;

pub(crate) async fn run_data_command(
    command: &DataCommand,
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        DataCommand::Export(args) => run_data_export(args, data).await,
        DataCommand::Import(args) => run_data_import(args, data).await,
        DataCommand::Copy(args) => run_data_copy(args).await,
        DataCommand::Db(args) => run_database_command(args, data).await,
    }
}

pub(crate) async fn run_database_command(
    args: &DatabaseCommandArgs,
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    match args.command {
        DatabaseCommand::Status => run_database_status(data).await,
        DatabaseCommand::Prepare => run_database_prepare(data).await,
    }
}

pub(crate) fn database_maintenance_state(
    data: &GatewayDataArgs,
) -> Result<(DatabaseDriver, AppState), Box<dyn std::error::Error>> {
    let database = required_sql_database_config(data)?;
    let driver = database.driver;
    let state = AppState::new()?.with_data_config(data.to_config())?;
    Ok((driver, state))
}

pub(crate) async fn run_database_status(
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let (driver, state) = database_maintenance_state(data)?;
    let pending_migrations = state
        .pending_database_migrations()
        .await?
        .unwrap_or_default();

    if let Some(next) = pending_migrations.first() {
        println!("database {driver}: preparation required");
        println!("pending migrations: {}", pending_migrations.len());
        println!("next migration: {} ({})", next.version, next.description);
        println!("pending backfills: not checked until migrations are current");
        println!("run `aether-gateway db prepare`");
        return Ok(());
    }

    let pending_backfills = state
        .pending_database_backfills()
        .await?
        .unwrap_or_default();
    if let Some(next) = pending_backfills.first() {
        println!("database {driver}: preparation required");
        println!("pending migrations: 0");
        println!("pending backfills: {}", pending_backfills.len());
        println!("next backfill: {} ({})", next.version, next.description);
        println!("run `aether-gateway db prepare`");
        return Ok(());
    }

    println!("database {driver}: ready (schema and backfills are current)");
    Ok(())
}

pub(crate) async fn run_database_prepare(
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let (driver, state) = database_maintenance_state(data)?;
    prepare_database_startup_requirements(&state, DatabaseModeArg::Auto).await?;
    println!("database {driver}: ready (schema and backfills are current)");
    Ok(())
}

pub(crate) fn required_sql_database_config(
    data: &GatewayDataArgs,
) -> Result<SqlDatabaseConfig, Box<dyn std::error::Error>> {
    data.effective_sql_database_config().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL, AETHER_GATEWAY_DATA_POSTGRES_URL, or DATABASE_URL is required",
        )
        .into()
    })
}

pub(crate) fn requested_export_domains(args: &DataExportArgs) -> Vec<ExportDomain> {
    requested_domains(&args.domains)
}

pub(crate) fn requested_domains(domains: &[ExportDomainArg]) -> Vec<ExportDomain> {
    domains.iter().copied().map(Into::into).collect::<Vec<_>>()
}

pub(crate) fn current_unix_secs() -> Result<u64, std::time::SystemTimeError> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs())
}

pub(crate) async fn run_data_export(
    args: &DataExportArgs,
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = required_sql_database_config(data)?;
    let driver = database.driver;
    let domains = requested_export_domains(args);
    let created_at_unix_secs = current_unix_secs()?;
    let encoded = export_database_jsonl(database, domains, created_at_unix_secs).await?;

    write_atomic_private_export(&args.output, encoded.as_bytes(), args.overwrite)?;
    info!(
        driver = %driver,
        output = %args.output.display(),
        bytes = encoded.len(),
        "database export complete"
    );
    println!(
        "exported {} bytes from {} to {}",
        encoded.len(),
        driver,
        args.output.display()
    );
    Ok(())
}

pub(crate) fn write_atomic_private_export(
    path: &Path,
    bytes: &[u8],
    overwrite: bool,
) -> io::Result<()> {
    #[cfg(not(unix))]
    {
        let _ = (path, bytes, overwrite);
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "private atomic database exports currently require Unix filesystem checks",
        ));
    }

    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "export path must name a file")
        })?;
        let input_parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent = open_private_export_directory(input_parent)?;
        let output_name = CString::new(file_name.as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "export path must not contain an embedded NUL byte",
            )
        })?;

        // Check the target through the already-open parent directory. The
        // later renameat/linkat calls use that same descriptor, so replacing a
        // writable ancestor cannot redirect the export to another directory.
        if let Some(stat) = private_export_stat_at(&parent, &output_name)? {
            let effective_uid = unsafe { libc::geteuid() };
            if stat.st_mode & libc::S_IFMT != libc::S_IFREG
                || stat.st_uid != effective_uid
                || stat.st_nlink != 1
            {
                return Err(io::Error::other(
                    "export output must be a regular, single-link file owned by the current user",
                ));
            }
            if !overwrite {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "export output already exists; pass --overwrite to replace it",
                ));
            }
        }

        let temporary_name = CString::new(format!(
            ".aether-data-export-{}-{}.tmp",
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
        .expect("generated temporary export name cannot contain NUL");
        // O_EXCL + O_NOFOLLOW makes creation of the temporary file independent
        // of any attacker-controlled directory entry with the same name.
        let descriptor = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                temporary_name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                0o600,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut file = unsafe { fs::File::from_raw_fd(descriptor) };
        let result = (|| -> io::Result<()> {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);

            if overwrite {
                // renameat replaces the directory entry and never dereferences
                // a destination symlink. No attacker-selected file is opened
                // or truncated even if the target changed after the check.
                private_export_rename_at(&parent, &temporary_name, &output_name)?;
            } else {
                private_export_link_at(&parent, &temporary_name, &output_name).map_err(
                    |error| {
                        if error.kind() == io::ErrorKind::AlreadyExists {
                            io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                "export output already exists; pass --overwrite to replace it",
                            )
                        } else {
                            error
                        }
                    },
                )?;
                private_export_unlink_at(&parent, &temporary_name)?;
            }
            parent.sync_all()
        })();
        if result.is_err() {
            let _ = private_export_unlink_at(&parent, &temporary_name);
        }
        result
    }
}

#[cfg(unix)]
pub(crate) fn open_private_export_directory(path: &Path) -> io::Result<fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;

    // Walk one component at a time and retain the final descriptor. We allow
    // trusted system symlink components (for example macOS `/var`), but
    // validate the directory reached by every open before continuing. The
    // descriptor remains pinned even if the symlink is exchanged later.
    let mut directory = fs::File::open(if path.is_absolute() { "/" } else { "." })?;
    validate_private_export_directory_fd(&directory, path)?;
    for component in path.components() {
        let name = match component {
            Component::RootDir | Component::CurDir => continue,
            Component::Normal(name) => name,
            Component::ParentDir => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "export path must not contain '..' components",
                ))
            }
            Component::Prefix(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "export path uses an unsupported prefix",
                ))
            }
        };
        let name = CString::new(name.as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "export directory path must not contain an embedded NUL byte",
            )
        })?;
        let descriptor = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_DIRECTORY,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        let next = unsafe { fs::File::from_raw_fd(descriptor) };
        validate_private_export_directory_fd(&next, path)?;
        directory = next;
    }
    Ok(directory)
}

#[cfg(unix)]
pub(crate) fn validate_private_export_directory_fd(
    directory: &fs::File,
    display_path: &Path,
) -> io::Result<()> {
    use std::mem::MaybeUninit;
    use std::os::fd::AsRawFd;

    let mut stat = MaybeUninit::<libc::stat>::uninit();
    let result = unsafe { libc::fstat(directory.as_raw_fd(), stat.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    let effective_uid = unsafe { libc::geteuid() };
    let mode = stat.st_mode;
    if mode & libc::S_IFMT != libc::S_IFDIR
        || (stat.st_uid != effective_uid && stat.st_uid != 0)
        || (mode & 0o022 != 0 && mode & 0o1000 == 0)
    {
        return Err(io::Error::other(format!(
            "export output directory '{}' has unsafe ownership or permissions",
            display_path.display()
        )));
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn private_export_stat_at(
    parent: &fs::File,
    name: &std::ffi::CStr,
) -> io::Result<Option<libc::stat>> {
    use std::mem::MaybeUninit;
    use std::os::fd::AsRawFd;

    let mut stat = MaybeUninit::<libc::stat>::uninit();
    let result = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if result == 0 {
        return Ok(Some(unsafe { stat.assume_init() }));
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::NotFound {
        Ok(None)
    } else {
        Err(error)
    }
}

#[cfg(unix)]
pub(crate) fn private_export_link_at(
    parent: &fs::File,
    source: &std::ffi::CStr,
    destination: &std::ffi::CStr,
) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let result = unsafe {
        libc::linkat(
            parent.as_raw_fd(),
            source.as_ptr(),
            parent.as_raw_fd(),
            destination.as_ptr(),
            0,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(unix)]
pub(crate) fn private_export_rename_at(
    parent: &fs::File,
    source: &std::ffi::CStr,
    destination: &std::ffi::CStr,
) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let result = unsafe {
        libc::renameat(
            parent.as_raw_fd(),
            source.as_ptr(),
            parent.as_raw_fd(),
            destination.as_ptr(),
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(unix)]
pub(crate) fn private_export_unlink_at(parent: &fs::File, name: &std::ffi::CStr) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let result = unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(crate) async fn run_data_import(
    args: &DataImportArgs,
    data: &GatewayDataArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = required_sql_database_config(data)?;
    let driver = database.driver;
    let input_path = args.input.clone();
    let input = tokio::task::spawn_blocking(move || read_data_import_input(&input_path)).await??;
    if !args.preserve_credentials {
        warn!("identity credentials will be revoked; use --preserve-credentials only for trusted recovery or migration");
    }
    let imported = import_database_jsonl_with_options(
        database,
        &input,
        DataImportOptions {
            preserve_credentials: args.preserve_credentials,
        },
    )
    .await?;

    info!(
        driver = %driver,
        input = %args.input.display(),
        imported,
        preserve_credentials = args.preserve_credentials,
        "database import complete"
    );
    println!(
        "imported {} records into {} from {}",
        imported,
        driver,
        args.input.display()
    );
    Ok(())
}

/// Read a CLI JSONL import through a descriptor that cannot be redirected by a
/// later path replacement. The parser itself also enforces these limits, but
/// bounding the file read first prevents an oversized input from being held in
/// memory before validation starts.
pub(crate) fn read_data_import_input(path: &Path) -> io::Result<String> {
    read_data_import_input_with_limit(path, MAX_JSONL_INPUT_BYTES)
}

pub(crate) fn read_data_import_input_with_limit(path: &Path, limit: usize) -> io::Result<String> {
    let mut file = open_data_import_file(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "data import input '{}' must be a regular file",
                path.display()
            ),
        ));
    }

    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    if metadata.len() > limit_u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "data import input '{}' exceeds the {} byte limit",
                path.display(),
                limit
            ),
        ));
    }

    // A file can grow after metadata() returns. Reading one extra byte catches
    // that race without allowing the input buffer to exceed the configured
    // parser budget.
    let read_limit = limit.saturating_add(1);
    // Do not reserve the whole metadata length: sparse or concurrently grown
    // files can advertise a huge size while containing little data, and a
    // single capacity reservation would otherwise become a local DoS vector.
    pub(crate) const MAX_INITIAL_IMPORT_READ_CAPACITY: usize = 8 * 1024 * 1024;
    let initial_capacity = usize::try_from(metadata.len())
        .unwrap_or(limit)
        .min(limit)
        .min(MAX_INITIAL_IMPORT_READ_CAPACITY);
    let mut bytes = Vec::with_capacity(initial_capacity.min(read_limit));
    // Read in fixed-size chunks instead of `read_to_end`: the latter may use a
    // file's attacker-controlled size hint to reserve a large buffer before
    // the limit check runs. Reserve only the exact next chunk so capacity
    // stays close to the configured `limit + 1` budget.
    let mut chunk = [0_u8; 32 * 1024];
    while bytes.len() < read_limit {
        let remaining = read_limit - bytes.len();
        let chunk_len = remaining.min(chunk.len());
        let read = file.read(&mut chunk[..chunk_len])?;
        if read == 0 {
            break;
        }
        bytes.try_reserve_exact(read).map_err(|error| {
            io::Error::other(format!(
                "data import input buffer allocation failed: {error}"
            ))
        })?;
        bytes.extend_from_slice(&chunk[..read]);
    }
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "data import input '{}' exceeds the {} byte limit",
                path.display(),
                limit
            ),
        ));
    }

    String::from_utf8(bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "data import input '{}' is not valid UTF-8: {error}",
                path.display()
            ),
        )
    })
}

#[cfg(unix)]
pub(crate) fn open_data_import_file(path: &Path) -> io::Result<fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;

    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "data import input path must name a file",
        )
    })?;
    let input_parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // Keep the directory descriptor alive through openat. This prevents a
    // concurrent rename of an ancestor from changing which directory is used.
    let parent = open_private_export_directory(input_parent)?;
    let file_name = CString::new(file_name.as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "data import input path must not contain an embedded NUL byte",
        )
    })?;

    // O_NONBLOCK is important even though imports require regular files:
    // opening a FIFO without it can block before fstat has a chance to reject
    // the special file. O_NOFOLLOW makes the final path component race-free.
    let descriptor = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            file_name.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
        )
    };
    if descriptor < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ELOOP) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "data import input '{}' must not be a symbolic link",
                    path.display()
                ),
            ));
        }
        return Err(error);
    }

    // SAFETY: openat returned a new descriptor owned by this function; no
    // other owner exists and File closes it on every return path.
    Ok(unsafe { fs::File::from_raw_fd(descriptor) })
}

#[cfg(not(unix))]
pub(crate) fn open_data_import_file(path: &Path) -> io::Result<fs::File> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "data import input '{}' must not be a symbolic link",
                path.display()
            ),
        ));
    }
    fs::OpenOptions::new().read(true).open(path)
}

pub(crate) fn copy_database_host_is_literal_loopback(host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let Ok(address) = host.parse::<std::net::IpAddr>() else {
        return false;
    };
    match address {
        std::net::IpAddr::V4(address) => address.is_loopback(),
        std::net::IpAddr::V6(address) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| mapped.is_loopback())
        }
    }
}

pub(crate) fn copy_database_url_is_literal_loopback(
    driver: DatabaseDriver,
    url: &str,
    label: &str,
) -> Result<bool, io::Error> {
    // Parse with the same SQLx driver that will open the pool. This preserves
    // query-parameter overrides such as PostgreSQL `host`/`hostaddr` and
    // PostgreSQL Unix `socket` paths, which URL authority inspection
    // alone would miss.
    match driver {
        DatabaseDriver::Postgres => {
            let options = url
                .parse::<sqlx::postgres::PgConnectOptions>()
                .map_err(|error| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{label} database URL is invalid: {error}"),
                    )
                })?;
            Ok(options.get_socket().is_some()
                || copy_database_host_is_literal_loopback(options.get_host()))
        }
    }
}

pub(crate) fn copy_database_config(
    driver: DatabaseDriverArg,
    url: &str,
    label: &str,
    allow_insecure: bool,
) -> Result<SqlDatabaseConfig, Box<dyn std::error::Error>> {
    let url = url.trim();
    if url.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} database URL must not be empty"),
        )
        .into());
    }
    let driver = DatabaseDriver::from(driver);
    // A loopback exception preserves the existing local-development workflow,
    // while every named/remote SQL host defaults to an encrypted connection.
    // `allow_insecure` is deliberately endpoint-specific so a local source
    // does not silently downgrade a remote target (or vice versa).
    let literal_loopback = copy_database_url_is_literal_loopback(driver, url, label)?;
    let require_ssl = !allow_insecure && !literal_loopback;
    Ok(SqlDatabaseConfig::new(
        driver,
        url,
        SqlPoolConfig {
            require_ssl,
            ..SqlPoolConfig::default()
        },
    )?)
}

pub(crate) async fn run_data_copy(args: &DataCopyArgs) -> Result<(), Box<dyn std::error::Error>> {
    let source = copy_database_config(
        args.source_driver,
        &args.source_url,
        "source",
        args.source_allow_insecure,
    )?;
    let target = copy_database_config(
        args.target_driver,
        &args.target_url,
        "target",
        args.target_allow_insecure,
    )?;
    let source_driver = source.driver;
    let target_driver = target.driver;
    let domains = requested_domains(&args.domains);
    let created_at_unix_secs = current_unix_secs()?;
    if !args.preserve_credentials {
        warn!("identity credentials will be revoked; use --preserve-credentials only for trusted recovery or migration");
    }
    let imported = copy_database_records(
        source,
        target,
        domains,
        created_at_unix_secs,
        DataCopyOptions {
            omit_request_body_details: args.omit_request_body_details,
            preserve_credentials: args.preserve_credentials,
        },
    )
    .await?;

    info!(
        source_driver = %source_driver,
        target_driver = %target_driver,
        imported,
        preserve_credentials = args.preserve_credentials,
        "database copy complete"
    );
    println!(
        "copied {} records from {} to {} without a JSONL file",
        imported, source_driver, target_driver
    );
    Ok(())
}

pub(crate) async fn run_explicit_migrations(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    if args.data.effective_sql_database_config().is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL, AETHER_GATEWAY_DATA_POSTGRES_URL, or DATABASE_URL is required when running --migrate",
        )
        .into());
    }

    if args.data.configured_encryption_key_mismatch() {
        warn!(
            "AETHER_GATEWAY_DATA_ENCRYPTION_KEY differs from ENCRYPTION_KEY; aether-gateway will prefer the gateway-specific value"
        );
    }

    args.data.validate_encryption_key()?;
    let state = AppState::new()?.with_data_config(args.data.to_config())?;
    let pending = state
        .pending_database_migrations()
        .await?
        .unwrap_or_default();
    if pending.is_empty() {
        info!(
            pending_migrations = 0,
            "database migrations already up to date"
        );
        return Ok(());
    }

    let next = pending
        .first()
        .expect("pending migrations should have a first element");
    info!(
        pending_migrations = pending.len(),
        next_version = next.version,
        next_description = %next.description,
        pending_versions = %format_pending_migrations(&pending),
        "running database migrations by explicit request..."
    );
    if state.run_database_migrations().await? {
        info!("database migrations complete");
    }
    Ok(())
}

pub(crate) async fn run_explicit_backfills(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let database = args.data.effective_sql_database_config().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "AETHER_DATABASE_DRIVER/AETHER_DATABASE_URL, AETHER_GATEWAY_DATA_POSTGRES_URL, or DATABASE_URL is required when running --apply-backfills",
        )
    })?;
    args.data.validate_encryption_key()?;
    let state = AppState::new()?.with_data_config(args.data.to_config())?;
    ensure_database_schema_is_current(&state).await?;

    let pending = state
        .pending_database_backfills()
        .await?
        .unwrap_or_default();
    if pending.is_empty() {
        info!(
            driver = %database.driver,
            pending_backfills = 0,
            "database backfills already up to date"
        );
        return Ok(());
    }

    let next = pending
        .first()
        .expect("pending backfills should have a first element");
    info!(
        pending_backfills = pending.len(),
        next_version = next.version,
        next_description = %next.description,
        pending_versions = %format_pending_backfills(&pending),
        "running database backfills by explicit request..."
    );
    if state.run_database_backfills().await? {
        info!("database backfills complete");
    }
    Ok(())
}

pub(crate) async fn prepare_database_startup_requirements(
    state: &AppState,
    database_mode: DatabaseModeArg,
) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(database_mode, DatabaseModeArg::VerifyOnly) {
        ensure_database_schema_is_current(state).await?;
        ensure_database_backfills_are_current(state).await?;
        return Ok(());
    }

    info!("database preparation enabled; applying pending migrations and backfills");

    let Some(pending_migrations) = state.prepare_database_for_startup().await? else {
        return Ok(());
    };
    if !pending_migrations.is_empty() {
        let next = pending_migrations
            .first()
            .expect("pending migrations should have a first element");
        info!(
            pending_migrations = pending_migrations.len(),
            next_version = next.version,
            next_description = %next.description,
            pending_versions = %format_pending_migrations(&pending_migrations),
            "running database migrations during database preparation..."
        );
        if state.run_database_migrations().await? {
            info!("database migrations complete");
        }
    }

    let Some(pending_backfills) = state.pending_database_backfills().await? else {
        return Ok(());
    };
    if pending_backfills.is_empty() {
        return Ok(());
    }

    let next = pending_backfills
        .first()
        .expect("pending backfills should have a first element");
    info!(
        pending_backfills = pending_backfills.len(),
        next_version = next.version,
        next_description = %next.description,
        pending_versions = %format_pending_backfills(&pending_backfills),
        "running database backfills during database preparation..."
    );
    if state.run_database_backfills().await? {
        info!("database backfills complete");
    }

    Ok(())
}

pub(crate) fn format_pending_migrations(
    pending: &[aether_db::lifecycle::migrate::PendingMigrationInfo],
) -> String {
    pending
        .iter()
        .map(|migration| format!("{} ({})", migration.version, migration.description))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn format_pending_backfills(
    pending: &[aether_db::lifecycle::backfill::PendingBackfillInfo],
) -> String {
    pending
        .iter()
        .map(|backfill| format!("{} ({})", backfill.version, backfill.description))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) async fn ensure_database_backfills_are_current(
    state: &AppState,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(pending) = state.pending_database_backfills().await? else {
        return Ok(());
    };
    if pending.is_empty() {
        return Ok(());
    }

    let next = pending
        .first()
        .expect("pending backfills should have a first element");
    Err(pending_backfills_error(pending.len(), next.version, &next.description).into())
}

pub(crate) async fn ensure_database_schema_is_current(
    state: &AppState,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(pending) = state.pending_database_migrations().await? else {
        return Ok(());
    };
    if pending.is_empty() {
        return Ok(());
    }

    let next = pending
        .first()
        .expect("pending migrations should have a first element");
    Err(pending_schema_error(pending.len(), next.version, &next.description).into())
}

pub(crate) fn pending_schema_error(
    pending_count: usize,
    next_version: i64,
    next_description: &str,
) -> std::io::Error {
    std::io::Error::other(format!(
        "database schema is behind by {} migration(s); next pending migration is {} ({})\nrun `aether-gateway db prepare` before starting the service",
        pending_count, next_version, next_description
    ))
}

pub(crate) fn pending_backfills_error(
    pending_count: usize,
    next_version: i64,
    next_description: &str,
) -> std::io::Error {
    std::io::Error::other(format!(
        "database backfills are behind by {} backfill(s); next pending backfill is {} ({})\nrun `aether-gateway db prepare` before starting the service",
        pending_count, next_version, next_description
    ))
}
