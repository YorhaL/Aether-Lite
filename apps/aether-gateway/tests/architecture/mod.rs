use std::fs;
use std::path::{Path, PathBuf};

// 架构守卫在独立 integration test 中是顶层模块；helper 统一 pub(crate)，
// 子模块经 `use super::*` / `use super::{...}` 访问（与原 lib 内布局一致）。
pub(crate) fn collect_rust_files(root: &Path, files: &mut Vec<PathBuf>) {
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

fn source_contains_sql_pattern(source: &str, pattern: &str) -> bool {
    if pattern == "PostgresPool" {
        source
            .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .any(|identifier| identifier == pattern)
    } else {
        source.contains(pattern)
    }
}

#[test]
fn sql_pool_scan_distinguishes_pool_types_from_repository_names() {
    assert!(source_contains_sql_pattern(
        "pool: PostgresPool",
        "PostgresPool"
    ));
    assert!(source_contains_sql_pattern(
        "PostgresPool::connect(url)",
        "PostgresPool"
    ));
    assert!(!source_contains_sql_pattern(
        "PostgresPoolMemberScoreRepository::new(pool)",
        "PostgresPool"
    ));
}

pub(crate) fn assert_no_sensitive_log_patterns(root_relative_path: &str, patterns: &[&str]) {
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

pub(crate) fn workspace_file_exists(root_relative_path: &str) -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(root_relative_path)
        .exists()
}

pub(crate) fn collect_workspace_rust_files(root_relative_path: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(root_relative_path);
    let mut files = Vec::new();
    collect_rust_files(&root, &mut files);
    files.sort();
    files
}

pub(crate) fn read_workspace_file(path: &str) -> String {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve");
    fs::read_to_string(workspace_root.join(path))
        .unwrap_or_else(|error| panic!("source file {path} should be readable: {error}"))
}

pub(crate) fn read_workspace_module_tree(path: &str) -> String {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve");
    let root_path = workspace_root.join(path);
    let mut contents =
        vec![fs::read_to_string(&root_path).expect("source file should be readable")];

    let module_dir = if root_path.file_name().and_then(|value| value.to_str()) == Some("mod.rs") {
        root_path
            .parent()
            .expect("mod.rs should have parent module directory")
            .to_path_buf()
    } else if root_path.extension().and_then(|value| value.to_str()) == Some("rs") {
        root_path.with_extension("")
    } else {
        root_path.clone()
    };
    if module_dir.is_dir() {
        let mut files = Vec::new();
        collect_rust_files(&module_dir, &mut files);
        files.sort();
        for file in files {
            contents.push(fs::read_to_string(file).expect("source file should be readable"));
        }
    }

    contents.join("\n")
}

mod admin_billing;
mod admin_model;
mod admin_observability;
mod admin_shared;
mod admin_system;
mod admin_users;
mod runtime_and_security;
mod usage;
mod workspace_tiers;
