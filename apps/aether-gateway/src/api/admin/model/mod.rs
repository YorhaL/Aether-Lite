pub(crate) mod shared;
mod state_ext;

pub(crate) mod catalog_routes;
mod external_cache;
mod global;
pub(crate) mod global_models;
mod payloads;
mod routing;
mod write;

#[cfg(test)]
pub(crate) use self::external_cache::set_admin_external_models_source_url_for_tests;
pub(super) use self::external_cache::{
    clear_admin_external_models_cache, read_admin_external_models_cache,
};
pub(super) use self::global::{
    build_admin_global_model_payload, build_admin_global_model_providers_payload,
    build_admin_global_model_response, build_admin_global_models_payload,
    build_admin_model_catalog_payload, resolve_admin_global_model_by_id_or_err,
};
pub(super) use self::routing::{
    build_admin_assign_global_model_to_providers_payload, build_admin_global_model_routing_payload,
};
pub(super) use self::write::{
    build_admin_global_model_create_record, build_admin_global_model_update_record,
};
