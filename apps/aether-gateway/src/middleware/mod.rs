mod frontdoor_cors;

pub use crate::frontdoor::strip_cf_headers_middleware;
pub(crate) use frontdoor_cors::frontdoor_cors_middleware;

pub(crate) use crate::frontdoor::{apply_cf_header_stripping, sanitize_access_log_path};
