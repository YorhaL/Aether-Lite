pub mod chat_spec;
pub mod cli_spec;
pub mod spec;

use crate::formats::formats::shared::family::LocalStandardSpec;

pub fn resolve_sync_spec(plan_kind: &str) -> Option<LocalStandardSpec> {
    chat_spec::resolve_sync_spec(plan_kind).or_else(|| cli_spec::resolve_sync_spec(plan_kind))
}

pub fn resolve_stream_spec(plan_kind: &str) -> Option<LocalStandardSpec> {
    chat_spec::resolve_stream_spec(plan_kind).or_else(|| cli_spec::resolve_stream_spec(plan_kind))
}
