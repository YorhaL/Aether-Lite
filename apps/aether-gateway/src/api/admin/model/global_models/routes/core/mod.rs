//! Native routes for the global model catalog.

mod reads;
mod shared;
mod writes;

use self::reads::{
    build_get_global_model_response, build_global_model_providers_response,
    build_list_global_models_response, build_routing_preview_response,
};
use self::writes::{
    build_assign_to_providers_response, build_batch_delete_global_models_response,
    build_create_global_model_response, build_delete_global_model_response,
    build_update_global_model_response,
};
use crate::api::admin::{admin_handler, AdminRouteSpec, AdminRoutes};

const fn spec(kind: &'static str) -> AdminRouteSpec {
    AdminRouteSpec::new("global_models_manage", kind, "admin:models")
}

pub(crate) fn routes(routes: AdminRoutes) -> AdminRoutes {
    const MODELS: &str = "/api/admin/models/global";
    const MODEL: &str = "/api/admin/models/global/{global_model_id}";
    routes
        .get(
            MODELS,
            spec("list_global_models"),
            admin_handler!(|state, admin, body| build_list_global_models_response(state, admin)),
        )
        .post(
            MODELS,
            spec("create_global_model"),
            admin_handler!(|state, admin, body| build_create_global_model_response(state, body)),
        )
        .post(
            "/api/admin/models/global/batch-delete",
            spec("batch_delete_global_models"),
            admin_handler!(
                |state, admin, body| build_batch_delete_global_models_response(state, body)
            ),
        )
        .get(
            MODEL,
            spec("get_global_model"),
            admin_handler!(|state, admin, body| build_get_global_model_response(state, admin)),
        )
        .patch(
            MODEL,
            spec("update_global_model"),
            admin_handler!(|state, admin, body| build_update_global_model_response(
                state, admin, body
            )),
        )
        .delete(
            MODEL,
            spec("delete_global_model"),
            admin_handler!(|state, admin, body| build_delete_global_model_response(state, admin)),
        )
        .post(
            "/api/admin/models/global/{global_model_id}/assign-to-providers",
            spec("assign_to_providers"),
            admin_handler!(|state, admin, body| build_assign_to_providers_response(
                state, admin, body
            )),
        )
        .get(
            "/api/admin/models/global/{global_model_id}/providers",
            spec("global_model_providers"),
            admin_handler!(|state, admin, body| build_global_model_providers_response(
                state, admin
            )),
        )
        .get(
            "/api/admin/models/global/{global_model_id}/routing",
            spec("routing_preview"),
            admin_handler!(|state, admin, body| build_routing_preview_response(state, admin)),
        )
}
