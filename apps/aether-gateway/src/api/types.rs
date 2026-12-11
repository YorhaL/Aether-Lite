//! TypeScript types of the HTTP contract, generated from the Rust definitions
//! into `frontend/src/api/types/` (one file per type).
//!
//! `cargo test -p aether-gateway api_types` fails when the committed files are
//! stale; `AETHER_UPDATE_API_TYPES=1` rewrites them.

/// Exports one contract type and everything it references.
pub(crate) type Export = fn(&ts_rs::Config) -> Result<(), ts_rs::ExportError>;

#[cfg(test)]
fn all() -> Vec<Export> {
    [
        super::announcements::API_TYPES,
        super::admin::wallets::API_TYPES,
        super::wallet::API_TYPES,
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn read_dir(dir: &Path) -> BTreeMap<String, String> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ts"))
                    .map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        (name, std::fs::read_to_string(entry.path()).unwrap())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn api_types_match_the_rust_definitions() {
        let committed =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../frontend/src/api/types");
        let generated =
            std::env::temp_dir().join(format!("aether-api-types-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&generated);
        let config = ts_rs::Config::default()
            .with_large_int("number")
            .with_out_dir(&generated);
        for export in super::all() {
            export(&config).unwrap();
        }
        let (generated, current) = {
            let files = read_dir(&generated);
            let _ = std::fs::remove_dir_all(&generated);
            (files, read_dir(&committed))
        };
        if std::env::var_os("AETHER_UPDATE_API_TYPES").is_some() {
            let _ = std::fs::remove_dir_all(&committed);
            std::fs::create_dir_all(&committed).unwrap();
            for (name, content) in &generated {
                std::fs::write(committed.join(name), content).unwrap();
            }
            return;
        }
        assert!(
            generated == current,
            "frontend/src/api/types is stale; run `AETHER_UPDATE_API_TYPES=1 cargo test -p aether-gateway api_types`"
        );
    }
}
