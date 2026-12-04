use super::catalog::decrypt_catalog_secret_with_fallbacks;
use super::runtime_secret::{open_runtime_secret_payload, seal_runtime_secret_payload};
use crate::{AppState, GatewayError};
use aether_crypto::looks_like_fernet_ciphertext;
use std::future::Future;

const SYSTEM_CONFIG_SECRET_MIGRATION_RETRIES: usize = 8;

const SYSTEM_CONFIG_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-system-config-secret-";
const SYSTEM_CONFIG_SECRET_V2_PREFIX: &str = "aether-system-config-secret-v2:";
const SYSTEM_CONFIG_SECRET_BOUND_PURPOSE_VERSION: &str = "system-config-secret-bound-v2";
const SMTP_PASSWORD_V3_PREFIX: &str = "aether-smtp-password-v3:";
const SMTP_PASSWORD_BOUND_PURPOSE_V3: &str = "smtp-password-bound-v3";

const RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-runtime-secret-";

fn system_config_secret_purpose(key: &str) -> String {
    let key =
        aether_admin::system::normalize_admin_system_config_key(&key.trim().to_ascii_lowercase());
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

pub(crate) fn module_available_from_env(env_key: &str, default_available: bool) -> bool {
    match std::env::var(env_key) {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        ),
        Err(_) => default_available,
    }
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
    use super::{
        decrypt_or_migrate_smtp_password, decrypt_or_migrate_system_config_secret,
        decrypt_or_migrate_system_config_secret_with_before_compare, decrypt_system_config_secret,
        encrypt_smtp_password, encrypt_system_config_secret, smtp_password_binding,
        SMTP_PASSWORD_V3_PREFIX, SYSTEM_CONFIG_SECRET_V2_PREFIX,
    };
    use crate::data::GatewayDataState;
    use crate::AppState;
    use aether_crypto::{encrypt_fernet_plaintext, DEVELOPMENT_ENCRYPTION_KEY};
    use futures_util::future::join_all;
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use tokio::sync::Barrier;

    const TEST_KEY: &str = "smtp_password";
    const TEST_SECRET: &str = "legacy-plaintext-password";

    fn state_with_stored_secret(value: &str) -> AppState {
        state_with_named_stored_secret(TEST_KEY, value)
    }

    fn state_with_named_stored_secret(key: &str, value: &str) -> AppState {
        let data = GatewayDataState::disabled()
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
            .with_system_config_values_for_tests([(key.to_string(), json!(value))]);
        let mut state = AppState::new().expect("gateway state should build");
        state.replace_data_state(Arc::new(data));
        state
    }

    #[tokio::test]
    async fn smtp_password_migrates_legacy_formats_to_bound_v3() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let fixture_state = state_with_stored_secret(TEST_SECRET);
        let legacy_values = [
            TEST_SECRET.to_string(),
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, TEST_SECRET)
                .expect("legacy SMTP password should encrypt"),
            encrypt_system_config_secret(&fixture_state, TEST_KEY, TEST_SECRET)
                .expect("v2 SMTP password should encrypt"),
        ];

        for legacy in legacy_values {
            let state = state_with_stored_secret(&legacy);
            let plaintext = decrypt_or_migrate_smtp_password(&state, &binding, legacy.clone())
                .await
                .expect("legacy SMTP password should migrate");
            assert_eq!(plaintext, TEST_SECRET);
            let migrated = state
                .read_system_config_json_value_strong(TEST_KEY)
                .await
                .expect("SMTP password should read")
                .and_then(|value| value.as_str().map(ToOwned::to_owned))
                .expect("SMTP password should be a string");
            assert!(migrated.starts_with(SMTP_PASSWORD_V3_PREFIX));
            assert_ne!(migrated, legacy);
            assert_eq!(
                decrypt_or_migrate_smtp_password(&state, &binding, migrated.clone())
                    .await
                    .expect("migrated SMTP password should decrypt"),
                TEST_SECRET
            );
            assert_eq!(
                state
                    .read_system_config_json_value_strong(TEST_KEY)
                    .await
                    .unwrap(),
                Some(json!(migrated))
            );
        }
    }

    #[tokio::test]
    async fn smtp_password_rejects_invalid_ciphertext_without_rewriting() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let fixture_state = state_with_stored_secret(TEST_SECRET);
        let mut tampered = encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, TEST_SECRET)
            .expect("legacy SMTP password should encrypt");
        tampered.replace_range(tampered.len() - 2.., "AA");
        let invalid_values = [
            tampered,
            encrypt_fernet_plaintext("unavailable-historical-key", TEST_SECRET)
                .expect("wrong-key SMTP password should encrypt"),
            encrypt_system_config_secret(&fixture_state, "other_secret", TEST_SECRET)
                .expect("wrong-purpose secret should encrypt"),
            "aether-system-config-secret-v2:invalid".to_string(),
            "aether-smtp-password-v3:invalid".to_string(),
            "aether-runtime-secret-v1:invalid".to_string(),
            "aether-unknown-secret-v4:invalid".to_string(),
        ];

        for stored in invalid_values {
            let state = state_with_stored_secret(&stored);
            let error = decrypt_or_migrate_smtp_password(&state, &binding, stored.clone())
                .await
                .expect_err("invalid ciphertext must not become an SMTP password");
            assert_eq!(
                error.into_message(),
                "stored SMTP password cannot be decrypted"
            );
            assert_eq!(
                state
                    .read_system_config_json_value_strong(TEST_KEY)
                    .await
                    .unwrap(),
                Some(json!(stored))
            );
        }
    }

    #[tokio::test]
    async fn smtp_password_v3_rejects_changed_transport_binding() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let stored = encrypt_smtp_password(
            &state_with_stored_secret(TEST_SECRET),
            &binding,
            TEST_SECRET,
        )
        .expect("SMTP password should encrypt");
        let state = state_with_stored_secret(&stored);
        for changed_binding in [
            smtp_password_binding(
                "other.example.com",
                587,
                Some("ops@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                465,
                Some("ops@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                587,
                Some("other@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                587,
                Some("ops@example.com"),
                false,
                false,
            ),
            smtp_password_binding("smtp.example.com", 587, Some("ops@example.com"), true, true),
        ] {
            assert!(decrypt_or_migrate_smtp_password(
                &state,
                &changed_binding.expect("changed binding should build"),
                stored.clone(),
            )
            .await
            .is_err());
        }
        assert_eq!(
            state
                .read_system_config_json_value_strong(TEST_KEY)
                .await
                .unwrap(),
            Some(json!(stored))
        );
    }

    #[tokio::test]
    async fn legacy_plaintext_secret_is_lazily_migrated() {
        let state = state_with_stored_secret(TEST_SECRET);

        let plaintext =
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
                .await
                .expect("legacy secret should migrate");
        assert_eq!(plaintext, TEST_SECRET);

        let stored = state
            .read_system_config_json_value_strong(TEST_KEY)
            .await
            .expect("stored secret should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("stored secret should be a string");
        assert_ne!(stored, TEST_SECRET);
        assert!(stored.starts_with(SYSTEM_CONFIG_SECRET_V2_PREFIX));
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored)
                .expect("migrated secret should decrypt"),
            TEST_SECRET
        );
    }

    #[tokio::test]
    async fn legacy_secret_migration_compares_the_untrimmed_stored_value() {
        let stored_raw = format!("  {TEST_SECRET}  ");
        let state = state_with_stored_secret(&stored_raw);

        let plaintext =
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
                .await
                .expect("whitespace-wrapped legacy secret should migrate");
        assert_eq!(plaintext, TEST_SECRET);

        let stored = state
            .read_system_config_json_value_strong(TEST_KEY)
            .await
            .expect("stored secret should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("stored secret should be a string");
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some(TEST_SECRET)
        );
    }

    #[tokio::test]
    async fn concurrent_legacy_reads_do_not_double_encrypt() {
        let state = state_with_stored_secret(TEST_SECRET);
        let reads = (0..16).map(|_| {
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
        });
        for result in join_all(reads).await {
            assert_eq!(
                result.expect("concurrent migration should succeed"),
                TEST_SECRET
            );
        }

        let stored = state
            .read_system_config_json_value_strong(TEST_KEY)
            .await
            .expect("stored secret should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("stored secret should be a string");
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored)
                .expect("migrated secret should decrypt exactly once"),
            TEST_SECRET
        );
    }

    #[tokio::test]
    async fn stale_cached_ciphertext_does_not_bypass_strong_read() {
        let stale =
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, "credential-before-rotation")
                .expect("stale fixture should encrypt");
        let current =
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, "credential-after-rotation")
                .expect("current fixture should encrypt");
        let state = state_with_stored_secret(&current);

        let plaintext = decrypt_or_migrate_system_config_secret(&state, TEST_KEY, stale)
            .await
            .expect("strong read should use the rotated credential");

        assert_eq!(plaintext, "credential-after-rotation");
        let stored = state
            .read_system_config_json_value_strong(TEST_KEY)
            .await
            .expect("stored secret should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("stored secret should be a string");
        assert_ne!(stored, current);
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some("credential-after-rotation")
        );
    }

    #[tokio::test]
    async fn administrator_rotation_wins_race_with_plaintext_migration() {
        let state = state_with_stored_secret(TEST_SECRET);
        let rotated_plaintext = "credential-after-administrator-rotation";
        let rotated_ciphertext =
            encrypt_fernet_plaintext(DEVELOPMENT_ENCRYPTION_KEY, rotated_plaintext)
                .expect("rotated fixture should encrypt");
        let reached_compare = Arc::new(Barrier::new(2));
        let resume_compare = Arc::new(Barrier::new(2));
        let first_compare = Arc::new(AtomicBool::new(true));
        let migration_reached_compare = Arc::clone(&reached_compare);
        let migration_resume_compare = Arc::clone(&resume_compare);
        let migration_first_compare = Arc::clone(&first_compare);

        let migration = decrypt_or_migrate_system_config_secret_with_before_compare(
            &state,
            TEST_KEY,
            TEST_SECRET.to_string(),
            move || {
                let reached_compare = Arc::clone(&migration_reached_compare);
                let resume_compare = Arc::clone(&migration_resume_compare);
                let first_compare = Arc::clone(&migration_first_compare);
                async move {
                    if first_compare.swap(false, Ordering::SeqCst) {
                        reached_compare.wait().await;
                        resume_compare.wait().await;
                    }
                }
            },
        );
        let rotation = async {
            reached_compare.wait().await;
            state
                .upsert_system_config_json_value(TEST_KEY, &json!(rotated_ciphertext.clone()), None)
                .await
                .expect("administrator rotation should persist");
            resume_compare.wait().await;
        };

        let (migration_result, ()) = tokio::join!(migration, rotation);
        assert_eq!(
            migration_result.expect("migration should retry against the rotated value"),
            rotated_plaintext
        );
        let stored = state
            .read_system_config_json_value_strong(TEST_KEY)
            .await
            .expect("stored secret should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("stored secret should be a string");
        assert_ne!(stored, rotated_ciphertext);
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some(rotated_plaintext)
        );
    }

    #[tokio::test]
    async fn failed_compare_and_set_invalidates_cached_system_config_value() {
        let data = Arc::new(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
                .with_system_config_values_for_tests([(
                    TEST_KEY.to_string(),
                    json!("value-cached-on-this-node"),
                )]),
        );
        let mut state = AppState::new().expect("gateway state should build");
        state.replace_data_state(Arc::clone(&data));
        assert_eq!(
            state
                .read_system_config_json_value(TEST_KEY)
                .await
                .expect("initial config should cache"),
            Some(json!("value-cached-on-this-node"))
        );

        data.upsert_system_config_value(TEST_KEY, &json!("value-rotated-by-another-node"), None)
            .await
            .expect("simulated remote rotation should persist");
        assert!(!state
            .compare_and_set_system_config_string_value(
                TEST_KEY,
                "value-cached-on-this-node",
                "stale-migration-replacement",
            )
            .await
            .expect("stale compare-and-set should complete"));

        assert_eq!(
            state
                .read_system_config_json_value(TEST_KEY)
                .await
                .expect("config should reload after failed compare-and-set"),
            Some(json!("value-rotated-by-another-node"))
        );
    }

    #[tokio::test]
    async fn undecryptable_fernet_secret_fails_without_plaintext_fallback() {
        let ciphertext = encrypt_fernet_plaintext("unavailable-historical-key", TEST_SECRET)
            .expect("fixture should encrypt");
        let state = state_with_stored_secret(&ciphertext);

        let error = decrypt_or_migrate_system_config_secret(&state, TEST_KEY, ciphertext.clone())
            .await
            .expect_err("unknown Fernet ciphertext must fail closed");
        let error_text = error.into_message();
        assert!(!error_text.contains(TEST_SECRET));
        assert!(!error_text.contains(&ciphertext));
        assert_eq!(
            state
                .read_system_config_json_value_strong(TEST_KEY)
                .await
                .expect("stored secret should read"),
            Some(json!(ciphertext))
        );
    }

    #[tokio::test]
    async fn system_config_secret_ciphertext_is_bound_to_its_config_key() {
        let sealed = encrypt_system_config_secret(
            &state_with_stored_secret(TEST_SECRET),
            TEST_KEY,
            TEST_SECRET,
        )
        .expect("system config secret should seal");
        let state = state_with_stored_secret(&sealed);

        assert_eq!(
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, sealed.clone(),)
                .await
                .expect("matching system config secret should open"),
            TEST_SECRET
        );
        let wrong_key = "other_secret_key";
        let wrong_state = state_with_named_stored_secret(wrong_key, &sealed);
        let wrong_key_error =
            decrypt_or_migrate_system_config_secret(&wrong_state, wrong_key, sealed.clone())
                .await
                .expect_err("copied system config secret must fail closed");
        assert!(wrong_key_error
            .into_message()
            .contains("cannot be decrypted"));
        assert_eq!(
            decrypt_system_config_secret(&state, "SMTP_PASSWORD", &sealed).as_deref(),
            Some(TEST_SECRET)
        );
    }
}
