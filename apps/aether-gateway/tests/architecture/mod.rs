use std::fs;
use std::path::{Path, PathBuf};

fn collect_rust_files(root: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(root).expect("directory should be readable") {
        let entry = entry.expect("directory entry should be readable");
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, files);
            continue;
        }
        if path.extension().and_then(|value| value.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}

fn production_workspace_source(path: &Path) -> String {
    let source = fs::read_to_string(path).expect("source file should be readable");
    source
        .split("#[cfg(test)]")
        .next()
        .unwrap_or(&source)
        .to_string()
}

fn workspace_file_exists(root_relative_path: &str) -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(root_relative_path)
        .exists()
}

fn collect_workspace_rust_files(root_relative_path: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(root_relative_path);
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);
    files.sort();
    files
}

fn read_workspace_file(path: &str) -> String {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve");
    fs::read_to_string(workspace_root.join(path))
        .unwrap_or_else(|error| panic!("source file {path} should be readable: {error}"))
}

fn assert_no_sensitive_log_patterns(root_relative_path: &str, patterns: &[&str]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(root_relative_path);
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);

    let violations = files
        .into_iter()
        .filter_map(|path| {
            let source = fs::read_to_string(&path).expect("source file should be readable");
            let hits = patterns
                .iter()
                .filter(|pattern| source.contains(**pattern))
                .copied()
                .collect::<Vec<_>>();
            if hits.is_empty() {
                None
            } else {
                Some(format!("{} -> {}", path.display(), hits.join(", ")))
            }
        })
        .collect::<Vec<_>>();

    assert!(
        violations.is_empty(),
        "disallowed sensitive logging patterns:\n{}",
        violations.join("\n")
    );
}

#[test]
fn admin_system_build_version_contract_uses_explicit_lite_release_version() {
    let build_rs = read_workspace_file("apps/aether-gateway/build.rs");
    for pattern in [
        "cargo:rerun-if-env-changed=AETHER_BUILD_VERSION",
        "env::var(\"AETHER_BUILD_VERSION\")",
    ] {
        assert!(
            build_rs.contains(pattern),
            "apps/aether-gateway/build.rs should consume explicit build version pattern {pattern}"
        );
    }

    let workflow = read_workspace_file(".github/workflows/lite-docker.yml");
    for pattern in [
        "AETHER_BUILD_VERSION: ${{ needs.preflight.outputs.build_version }}",
        "AETHER_BUILD_TYPE: release",
    ] {
        assert!(
            workflow.contains(pattern),
            "lite-docker.yml should pass explicit build version pattern {pattern}"
        );
    }

    let vite_config = read_workspace_file("frontend/vite.config.ts");
    for pattern in [
        "process.env.AETHER_BUILD_VERSION",
        "process.env.AETHER_VERSION",
        "git describe --tags --match \"v[0-9]*\" --always --dirty",
    ] {
        assert!(
            vite_config.contains(pattern),
            "frontend/vite.config.ts should consume local build version pattern {pattern}"
        );
    }

    let core_api =
        read_workspace_file("apps/aether-gateway/src/api/admin/system/settings/payloads.rs");
    for pattern in [
        "option_env!(\"AETHER_BUILD_VERSION\")",
        "pub(crate) fn current_aether_version()",
    ] {
        assert!(
            core_api.contains(pattern),
            "system settings payloads should expose build version pattern {pattern}"
        );
    }
}

#[test]
fn gateway_production_body_collection_stays_bounded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);
    let forbidden = [
        "to_bytes(body, usize::MAX)",
        "to_bytes(request.into_body(), usize::MAX)",
        "to_bytes(response.into_body(), usize::MAX)",
        "into_body(),\n        usize::MAX",
    ];
    let violations = files
        .into_iter()
        .filter(|path| {
            !path
                .components()
                .any(|component| component.as_os_str() == "tests")
        })
        .filter_map(|path| {
            let source = production_workspace_source(&path);
            let hits = forbidden
                .iter()
                .filter(|pattern| source.contains(**pattern))
                .copied()
                .collect::<Vec<_>>();
            if hits.is_empty() {
                None
            } else {
                Some(format!("{} -> {}", path.display(), hits.join(", ")))
            }
        })
        .collect::<Vec<_>>();

    assert!(
        violations.is_empty(),
        "production body collection must use explicit limits:\n{}",
        violations.join("\n")
    );
}

#[test]
fn aether_db_stays_free_of_redis_runtime_backends() {
    let cargo = read_workspace_file("crates/aether-db/Cargo.toml");
    assert!(
        !cargo.contains("redis.workspace"),
        "aether-db should not depend on redis; runtime Redis belongs to aether-runtime-state"
    );

    for path in collect_workspace_rust_files("crates/aether-db/src") {
        let source = production_workspace_source(&path);
        for forbidden in [
            "pub mod redis",
            "driver::redis",
            "RedisBackend",
            "DataLockBackends",
            "DataWorkerBackends",
            "redis::cmd",
            "use redis::",
        ] {
            assert!(
                !source.contains(forbidden),
                "{} should not keep Redis runtime backend surface {forbidden}",
                path.display()
            );
        }
    }
}

#[test]
fn usage_reporting_does_not_log_raw_report_context() {
    let source = read_workspace_file("apps/aether-gateway/src/usage/reporting/mod.rs");
    assert!(
        !source.contains("report_context = ?payload.report_context"),
        "usage/reporting/mod.rs should not log raw report_context"
    );
}

#[test]
fn hotspot_modules_do_not_log_sensitive_payload_like_fields() {
    let patterns = [
        "report_context = ?",
        "payload = ?",
        "headers = ?",
        "original_request_body = ?",
        "provider_request_body = ?",
        "request_body = ?",
        "response_body = ?",
    ];

    for root in ["src/ai_serving", "src/execution_runtime", "src/usage"] {
        assert_no_sensitive_log_patterns(root, &patterns);
    }
}

#[test]
fn testkit_postgres_helpers_are_opt_in() {
    let testkit_bin = "crates/aether-testing/testkit/src/bin";
    assert!(
        !workspace_file_exists(testkit_bin) || collect_workspace_rust_files(testkit_bin).is_empty(),
        "aether-testkit must not own benchmark binaries"
    );

    let testkit_manifest = read_workspace_file("crates/aether-testing/testkit/Cargo.toml");
    assert!(
        testkit_manifest.contains("default = []"),
        "aether-testkit should keep the default feature set dependency-light"
    );
    assert!(
        testkit_manifest.contains("postgres = [\"dep:aether-db\", \"dep:sqlx\"]"),
        "Postgres schema helpers should be behind the explicit postgres feature"
    );

    let testkit_lib =
        read_workspace_file("crates/aether-testing/testkit/src/lib.rs").replace("\r\n", "\n");
    assert!(
        testkit_lib.contains("#[cfg(feature = \"postgres\")]\nmod postgres;"),
        "the Postgres helper should be feature-gated"
    );
}
