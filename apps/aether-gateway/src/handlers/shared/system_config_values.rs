use super::catalog::decrypt_catalog_secret_with_fallbacks;
use super::runtime_secret::{open_runtime_secret_payload, seal_runtime_secret_payload};
use crate::{AppState, GatewayError};
use aether_common::crypto::looks_like_fernet_ciphertext;
use std::future::Future;

const SYSTEM_CONFIG_SECRET_MIGRATION_RETRIES: usize = 8;

const SYSTEM_CONFIG_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-system-config-secret-";
const SYSTEM_CONFIG_SECRET_V2_PREFIX: &str = "aether-system-config-secret-v2:";
const SYSTEM_CONFIG_SECRET_BOUND_PURPOSE_VERSION: &str = "system-config-secret-bound-v2";
const SMTP_PASSWORD_V3_PREFIX: &str = "aether-smtp-password-v3:";
const SMTP_PASSWORD_BOUND_PURPOSE_V3: &str = "smtp-password-bound-v3";

const RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-runtime-secret-";

fn system_config_secret_purpose(key: &str) -> String {
    let key = crate::api::admin::system::settings::normalize_key(&key.trim().to_ascii_lowercase());
    format!(
        "{SYSTEM_CONFIG_SECRET_BOUND_PURPOSE_VERSION}\0key-bytes={}\0{key}",
        key.len()
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SmtpPasswordBinding {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) user: String,
    pub(crate) use_tls: bool,
    pub(crate) use_ssl: bool,
}

pub(crate) fn smtp_password_binding(
    host: &str,
    port: u16,
    user: Option<&str>,
    use_tls: bool,
    use_ssl: bool,
) -> Option<SmtpPasswordBinding> {
    let host = host.trim();
    let user = user.unwrap_or("").trim();
    if host.is_empty()
        || user.is_empty()
        || host.contains('\0')
        || user.contains('\0')
        || host.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
        || user.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
    {
        return None;
    }
    Some(SmtpPasswordBinding {
        host: host.to_ascii_lowercase(),
        port,
        user: user.to_string(),
        use_tls,
        use_ssl,
    })
}

fn smtp_password_purpose(binding: &SmtpPasswordBinding) -> String {
    format!(
        "{SMTP_PASSWORD_BOUND_PURPOSE_V3}\0host-bytes={}\0{}\0port={}\0user-bytes={}\0{}\0tls={}\0ssl={}\0field-bytes={}\0smtp_password",
        binding.host.len(),
        binding.host,
        binding.port,
        binding.user.len(),
        binding.user,
        if binding.use_tls { 1 } else { 0 },
        if binding.use_ssl { 1 } else { 0 },
        "smtp_password".len(),
    )
}

pub(crate) fn encrypt_smtp_password(
    state: &AppState,
    binding: &SmtpPasswordBinding,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    seal_runtime_secret_payload(state, &smtp_password_purpose(binding), plaintext)
        .map(|sealed| format!("{SMTP_PASSWORD_V3_PREFIX}{sealed}"))
}

fn decrypt_smtp_password_v3(
    state: &AppState,
    binding: &SmtpPasswordBinding,
    stored: &str,
) -> Option<String> {
    let sealed = stored.strip_prefix(SMTP_PASSWORD_V3_PREFIX)?;
    open_runtime_secret_payload(state, &smtp_password_purpose(binding), sealed)
        .filter(|plaintext| !plaintext.contains('\0'))
}

pub(crate) async fn decrypt_or_migrate_smtp_password(
    state: &AppState,
    binding: &SmtpPasswordBinding,
    stored: String,
) -> Result<String, GatewayError> {
    if let Some(plaintext) = decrypt_smtp_password_v3(state, binding, stored.trim()) {
        return Ok(plaintext);
    }
    if stored.trim().starts_with(SMTP_PASSWORD_V3_PREFIX)
        || stored.trim().starts_with("aether-smtp-password-")
    {
        return Err(system_config_secret_error(
            "stored SMTP password cannot be decrypted",
        ));
    }
    let plaintext = decrypt_system_config_secret(state, "smtp_password", stored.trim())
        .or_else(|| {
            if stored_secret_uses_known_envelope_family(stored.trim()) {
                return None;
            }
            decrypt_catalog_secret_with_fallbacks(state.encryption_key(), stored.trim()).or_else(
                || {
                    (!stored.trim().is_empty() && !looks_like_fernet_ciphertext(stored.trim()))
                        .then(|| stored.trim().to_string())
                },
            )
        })
        .ok_or_else(|| system_config_secret_error("stored SMTP password cannot be decrypted"))?;
    if plaintext.contains('\0') {
        return Err(system_config_secret_error(
            "stored SMTP password contains reserved secret framing",
        ));
    }
    let replacement = encrypt_smtp_password(state, binding, &plaintext)
        .ok_or_else(|| system_config_secret_error("SMTP password migration is unavailable"))?;
    if state
        .compare_and_set_system_config_string_value("smtp_password", stored.trim(), &replacement)
        .await?
    {
        return Ok(plaintext);
    }
    let current = state
        .read_system_config_json_value_strong("smtp_password")
        .await?
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .ok_or_else(|| system_config_secret_error("stored SMTP password is unavailable"))?;
    decrypt_smtp_password_v3(state, binding, current.trim())
        .ok_or_else(|| system_config_secret_error("stored SMTP password changed during migration"))
}

pub(crate) fn encrypt_system_config_secret(
    state: &AppState,
    key: &str,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    let purpose = system_config_secret_purpose(key);
    seal_runtime_secret_payload(state, &purpose, plaintext)
        .map(|sealed| format!("{SYSTEM_CONFIG_SECRET_V2_PREFIX}{sealed}"))
}

pub(crate) fn decrypt_system_config_secret(
    state: &AppState,
    key: &str,
    stored: &str,
) -> Option<String> {
    let sealed = stored.strip_prefix(SYSTEM_CONFIG_SECRET_V2_PREFIX)?;
    let purpose = system_config_secret_purpose(key);
    open_runtime_secret_payload(state, &purpose, sealed)
        .filter(|plaintext| !plaintext.contains('\0'))
}

fn stored_secret_uses_known_envelope_family(value: &str) -> bool {
    value.starts_with(SYSTEM_CONFIG_SECRET_ENVELOPE_FAMILY_PREFIX)
        || value.starts_with(RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX)
        || value.starts_with("aether-")
}

pub(crate) fn system_config_bool(value: Option<&serde_json::Value>, default: bool) -> bool {
    match value {
        Some(serde_json::Value::Bool(value)) => *value,
        Some(serde_json::Value::Number(value)) => {
            value.as_i64().map(|value| value != 0).unwrap_or(default)
        }
        Some(serde_json::Value::String(value)) => {
            match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => default,
            }
        }
        _ => default,
    }
}

pub(crate) fn system_config_string(value: Option<&serde_json::Value>) -> Option<String> {
    match value {
        Some(serde_json::Value::String(value)) => {
            let value = value.trim();
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        }
        _ => None,
    }
}

pub(crate) async fn decrypt_or_migrate_system_config_secret(
    state: &AppState,
    key: &str,
    stored_value: String,
) -> Result<String, GatewayError> {
    decrypt_or_migrate_system_config_secret_with_before_compare(
        state,
        key,
        stored_value,
        || async {},
    )
    .await
}

async fn decrypt_or_migrate_system_config_secret_with_before_compare<BeforeCompare, CompareFuture>(
    state: &AppState,
    key: &str,
    stored_value: String,
    before_compare: BeforeCompare,
) -> Result<String, GatewayError>
where
    BeforeCompare: Fn() -> CompareFuture,
    CompareFuture: Future<Output = ()>,
{
    let mut observed_raw = stored_value;
    for _ in 0..SYSTEM_CONFIG_SECRET_MIGRATION_RETRIES {
        let current_raw = read_strong_system_config_secret(state, key).await?;
        if current_raw != observed_raw {
            observed_raw = current_raw;
            continue;
        }
        let observed = observed_raw.trim();

        if observed.starts_with(SYSTEM_CONFIG_SECRET_V2_PREFIX) {
            let plaintext =
                decrypt_system_config_secret(state, key, observed).ok_or_else(|| {
                    system_config_secret_error(
                        "stored system configuration secret cannot be decrypted",
                    )
                })?;
            return Ok(plaintext);
        }
        if stored_secret_uses_known_envelope_family(observed) {
            return Err(system_config_secret_error(
                "stored system configuration secret cannot be decrypted",
            ));
        }
        let plaintext =
            match decrypt_catalog_secret_with_fallbacks(state.encryption_key(), observed) {
                Some(plaintext) => plaintext,
                None if looks_like_fernet_ciphertext(observed) => {
                    return Err(system_config_secret_error(
                        "stored system configuration secret cannot be decrypted",
                    ));
                }
                None => observed.to_string(),
            };
        if plaintext.contains('\0') {
            return Err(system_config_secret_error(
                "stored system configuration secret contains reserved secret framing",
            ));
        }
        let encrypted = encrypt_system_config_secret(state, key, &plaintext).ok_or_else(|| {
            system_config_secret_error("system configuration secret migration is unavailable")
        })?;

        before_compare().await;
        if state
            .compare_and_set_system_config_string_value(key, &observed_raw, &encrypted)
            .await?
        {
            return Ok(plaintext);
        }
        observed_raw = read_strong_system_config_secret(state, key).await?;
    }

    Err(system_config_secret_error(
        "system configuration secret migration did not stabilize",
    ))
}

async fn read_strong_system_config_secret(
    state: &AppState,
    key: &str,
) -> Result<String, GatewayError> {
    state
        .read_system_config_json_value_strong(key)
        .await?
        .and_then(|value| {
            value
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(ToOwned::to_owned)
        })
        .ok_or_else(|| {
            system_config_secret_error("stored system configuration secret is unavailable")
        })
}

fn system_config_secret_error(message: &str) -> GatewayError {
    GatewayError::Internal(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GatewayDataState;
    use aether_common::crypto::{encrypt_fernet_plaintext, DEVELOPMENT_ENCRYPTION_KEY};
    use futures_util::future::join_all;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tokio::sync::Barrier;

    const KEY: &str = "smtp_password";
    const SECRET: &str = "legacy-plaintext-password";

    fn state_with(key: &str, value: &str) -> AppState {
        let data = GatewayDataState::disabled()
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
            .with_system_config_values_for_tests([(key.to_string(), json!(value))]);
        let mut state = AppState::new().expect("gateway state should build");
        state.replace_data_state(Arc::new(data));
        state
    }

    fn fernet(key: &str, plaintext: &str) -> String {
        encrypt_fernet_plaintext(key, plaintext).expect("fixture should encrypt")
    }

    async fn stored(state: &AppState, key: &str) -> String {
        let value = state
            .read_system_config_json_value_strong(key)
            .await
            .expect("config reads");
        value
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("string value")
    }

    fn binding(host: &str, port: u16, user: &str, tls: bool, ssl: bool) -> SmtpPasswordBinding {
        smtp_password_binding(host, port, Some(user), tls, ssl).expect("binding builds")
    }

    fn ops_binding() -> SmtpPasswordBinding {
        binding("smtp.example.com", 587, "ops@example.com", true, false)
    }

    #[tokio::test]
    async fn smtp_password_migrates_legacy_formats_to_bound_v3() {
        let v2 =
            encrypt_system_config_secret(&state_with(KEY, SECRET), KEY, SECRET).expect("v2 seals");
        for legacy in [
            SECRET.to_string(),
            fernet(DEVELOPMENT_ENCRYPTION_KEY, SECRET),
            v2,
        ] {
            let state = state_with(KEY, &legacy);
            let plaintext =
                decrypt_or_migrate_smtp_password(&state, &ops_binding(), legacy.clone()).await;
            assert_eq!(plaintext.expect("legacy password migrates"), SECRET);
            let migrated = stored(&state, KEY).await;
            assert!(migrated.starts_with(SMTP_PASSWORD_V3_PREFIX) && migrated != legacy);
            let reopened =
                decrypt_or_migrate_smtp_password(&state, &ops_binding(), migrated.clone()).await;
            assert_eq!(reopened.expect("v3 opens"), SECRET);
            assert_eq!(stored(&state, KEY).await, migrated, "v3 is not rewritten");
        }
    }

    #[tokio::test]
    async fn smtp_password_rejects_invalid_ciphertext_without_rewriting() {
        let mut tampered = fernet(DEVELOPMENT_ENCRYPTION_KEY, SECRET);
        tampered.replace_range(tampered.len() - 2.., "AA");
        let wrong_purpose =
            encrypt_system_config_secret(&state_with(KEY, SECRET), "other_secret", SECRET);
        let invalid = [
            tampered,
            fernet("unavailable-historical-key", SECRET),
            wrong_purpose.expect("seals"),
            "aether-system-config-secret-v2:invalid".into(),
            "aether-smtp-password-v3:invalid".into(),
            "aether-runtime-secret-v1:invalid".into(),
            "aether-unknown-secret-v4:invalid".into(),
        ];
        for value in invalid {
            let state = state_with(KEY, &value);
            let error =
                decrypt_or_migrate_smtp_password(&state, &ops_binding(), value.clone()).await;
            let error = error.expect_err("invalid ciphertext must not become a password");
            assert_eq!(
                error.into_message(),
                "stored SMTP password cannot be decrypted"
            );
            assert_eq!(stored(&state, KEY).await, value);
        }
    }

    #[tokio::test]
    async fn smtp_password_v3_rejects_changed_transport_binding() {
        let sealed =
            encrypt_smtp_password(&state_with(KEY, SECRET), &ops_binding(), SECRET).expect("seals");
        let state = state_with(KEY, &sealed);
        for changed in [
            binding("other.example.com", 587, "ops@example.com", true, false),
            binding("smtp.example.com", 465, "ops@example.com", true, false),
            binding("smtp.example.com", 587, "other@example.com", true, false),
            binding("smtp.example.com", 587, "ops@example.com", false, false),
            binding("smtp.example.com", 587, "ops@example.com", true, true),
        ] {
            assert!(
                decrypt_or_migrate_smtp_password(&state, &changed, sealed.clone())
                    .await
                    .is_err()
            );
        }
        assert_eq!(stored(&state, KEY).await, sealed);
    }

    #[tokio::test]
    async fn legacy_secrets_migrate_once_to_v2_even_when_read_concurrently() {
        for raw in [SECRET.to_string(), format!("  {SECRET}  ")] {
            let state = state_with(KEY, &raw);
            let reads =
                (0..16).map(|_| decrypt_or_migrate_system_config_secret(&state, KEY, raw.clone()));
            for result in join_all(reads).await {
                assert_eq!(result.expect("legacy secret migrates"), SECRET);
            }
            let migrated = stored(&state, KEY).await;
            assert!(migrated.starts_with(SYSTEM_CONFIG_SECRET_V2_PREFIX));
            assert_eq!(
                decrypt_system_config_secret(&state, KEY, &migrated).as_deref(),
                Some(SECRET)
            );
        }
    }

    #[tokio::test]
    async fn stale_cached_ciphertext_does_not_bypass_strong_read() {
        let current = fernet(DEVELOPMENT_ENCRYPTION_KEY, "credential-after-rotation");
        let state = state_with(KEY, &current);
        let stale = fernet(DEVELOPMENT_ENCRYPTION_KEY, "credential-before-rotation");
        let plaintext = decrypt_or_migrate_system_config_secret(&state, KEY, stale).await;
        assert_eq!(
            plaintext.expect("uses the stored value"),
            "credential-after-rotation"
        );
        let migrated = stored(&state, KEY).await;
        assert_ne!(migrated, current);
        assert_eq!(
            decrypt_system_config_secret(&state, KEY, &migrated).as_deref(),
            Some("credential-after-rotation")
        );
    }

    #[tokio::test]
    async fn administrator_rotation_wins_race_with_plaintext_migration() {
        let state = state_with(KEY, SECRET);
        let rotated = "credential-after-administrator-rotation";
        let rotated_ciphertext = fernet(DEVELOPMENT_ENCRYPTION_KEY, rotated);
        let (reached, resume) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        let first = Arc::new(AtomicBool::new(true));
        let (reached_in, resume_in) = (Arc::clone(&reached), Arc::clone(&resume));
        let migration = decrypt_or_migrate_system_config_secret_with_before_compare(
            &state,
            KEY,
            SECRET.to_string(),
            move || {
                let (reached, resume) = (Arc::clone(&reached_in), Arc::clone(&resume_in));
                let first = Arc::clone(&first);
                async move {
                    if first.swap(false, Ordering::SeqCst) {
                        reached.wait().await;
                        resume.wait().await;
                    }
                }
            },
        );
        let rotation = async {
            reached.wait().await;
            let value = json!(rotated_ciphertext);
            let write = state.upsert_system_config_json_value(KEY, &value, None);
            write.await.expect("rotation persists");
            resume.wait().await;
        };
        let (migrated, ()) = tokio::join!(migration, rotation);
        assert_eq!(
            migrated.expect("migration retries against the rotation"),
            rotated
        );
        let stored_value = stored(&state, KEY).await;
        assert_ne!(stored_value, rotated_ciphertext);
        assert_eq!(
            decrypt_system_config_secret(&state, KEY, &stored_value).as_deref(),
            Some(rotated)
        );
    }

    #[tokio::test]
    async fn failed_compare_and_set_invalidates_cached_system_config_value() {
        let state = state_with(KEY, "value-cached-on-this-node");
        let read = state
            .read_system_config_json_value(KEY)
            .await
            .expect("reads");
        assert_eq!(read, Some(json!("value-cached-on-this-node")));
        let value = json!("rotated-elsewhere");
        let rotation = state.data.upsert_system_config_entry(KEY, &value, None);
        rotation.await.expect("rotation persists");
        let swapped = state
            .compare_and_set_system_config_string_value(KEY, "value-cached-on-this-node", "stale")
            .await
            .expect("compare-and-set completes");
        assert!(!swapped);
        let read = state
            .read_system_config_json_value(KEY)
            .await
            .expect("reads");
        assert_eq!(read, Some(json!("rotated-elsewhere")));
    }

    #[tokio::test]
    async fn undecryptable_fernet_secret_fails_without_plaintext_fallback() {
        let ciphertext = fernet("unavailable-historical-key", SECRET);
        let state = state_with(KEY, &ciphertext);
        let error = decrypt_or_migrate_system_config_secret(&state, KEY, ciphertext.clone()).await;
        let message = error
            .expect_err("unknown Fernet ciphertext fails closed")
            .into_message();
        assert!(!message.contains(SECRET) && !message.contains(&ciphertext));
        assert_eq!(stored(&state, KEY).await, ciphertext);
    }

    #[tokio::test]
    async fn system_config_secret_ciphertext_is_bound_to_its_config_key() {
        let sealed =
            encrypt_system_config_secret(&state_with(KEY, SECRET), KEY, SECRET).expect("seals");
        let state = state_with(KEY, &sealed);
        let opened = decrypt_or_migrate_system_config_secret(&state, KEY, sealed.clone()).await;
        assert_eq!(opened.expect("matching key opens"), SECRET);
        let other = state_with("other_secret_key", &sealed);
        let error =
            decrypt_or_migrate_system_config_secret(&other, "other_secret_key", sealed.clone())
                .await;
        let message = error
            .expect_err("copied secret fails closed")
            .into_message();
        assert!(message.contains("cannot be decrypted"));
        let opened = decrypt_system_config_secret(&state, "SMTP_PASSWORD", &sealed);
        assert_eq!(opened.as_deref(), Some(SECRET));
    }
}
