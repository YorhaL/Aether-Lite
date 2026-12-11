//! Serde helpers that render timestamps as second-precision RFC 3339 UTC strings
//! (`2026-01-02T03:04:05Z`), the format every Aether API response uses.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serializer;

/// Rounds to the nearest second, like the `EXTRACT(EPOCH ...)::bigint` reads it replaces.
fn round(value: &DateTime<Utc>) -> Option<String> {
    let secs = (value.timestamp_micros() + 500_000).div_euclid(1_000_000);
    unix(secs)
}

fn unix(secs: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(secs, 0).map(|t| t.to_rfc3339_opts(SecondsFormat::Secs, true))
}

pub fn rfc3339<S: Serializer>(value: &DateTime<Utc>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&round(value))
}

pub fn rfc3339_opt<S: Serializer>(
    value: &Option<DateTime<Utc>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&value.as_ref().and_then(round))
}

/// Unix seconds stored as `BIGINT`.
pub fn unix_rfc3339<S: Serializer>(secs: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&unix(*secs))
}

pub fn unix_rfc3339_opt<S: Serializer>(
    secs: &Option<i64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&secs.and_then(unix))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rounds_to_the_nearest_second() {
        let at = |micros| chrono::DateTime::from_timestamp_micros(micros).unwrap();
        assert_eq!(
            super::round(&at(1_700_000_000_499_999)).as_deref(),
            Some("2023-11-14T22:13:20Z")
        );
        assert_eq!(
            super::round(&at(1_700_000_000_500_000)).as_deref(),
            Some("2023-11-14T22:13:21Z")
        );
    }
}
