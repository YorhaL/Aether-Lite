use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::fmt;
use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use aether_db::DataLayerError;
use aether_runtime_state::RuntimeState;
use chrono::NaiveDate;
use hmac::Mac;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest as _;

use crate::GatewayError;

type HmacSha256 = hmac::Hmac<sha2::Sha256>;

mod cache;
mod config;
mod detect;
mod request;
mod restore;
mod rules;
mod session;

pub(crate) use cache::*;
pub(crate) use config::*;
pub(crate) use detect::*;
pub(crate) use request::*;
pub(crate) use restore::*;
pub(crate) use rules::*;
pub(crate) use session::*;

#[cfg(test)]
mod tests;

const DEFAULT_REDACTION_TTL_SECONDS: u64 = 300;
const HMAC96_BYTES: usize = 12;
const DEFAULT_SENTINEL_NAMESPACE: &str = "AETHER";
const MAX_SENTINEL_NAMESPACE_LEN: usize = 32;
const DIRECT_RESTORE_SENTINEL_LIMIT: usize = 32;
const MAX_CACHE_SENTINEL_BYTES: usize = 128;
const MAX_CACHE_RECORD_BYTES: usize = 512;
// A configured response buffer may be explicitly disabled, so restoration
// needs an independent ceiling for bytes introduced by sentinel replacement.
// This is not a response-body limit: an ordinary large response remains valid.
pub(crate) const MAX_SYNC_RESTORE_EXPANSION_BYTES: usize = 64 * 1024 * 1024;
const CHAT_PII_REDACTION_RUNTIME_CONFIG_CACHE_TTL: Duration = Duration::from_secs(5);
