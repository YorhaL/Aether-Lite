use super::native_admin_routes;
use crate::control::is_known_management_token_permission_scope;
use crate::AppState;

#[test]
fn every_native_admin_route_declares_a_known_permission_scope() {
    let routes = native_admin_routes(
        AppState::new().expect("app state should build"),
        crate::api::native::NativeRoutes::default(),
    );
    assert!(
        !routes.registered.is_empty(),
        "no native admin routes registered"
    );
    for (method, path, spec) in &routes.registered {
        let scope = spec
            .scope
            .strip_prefix("admin:")
            .unwrap_or_else(|| panic!("{method:?} {path}: scope must start with admin:"));
        assert!(
            is_known_management_token_permission_scope(scope),
            "{method:?} {path}: unknown management token permission scope {scope}"
        );
        assert!(
            !spec.family.is_empty() && !spec.kind.is_empty(),
            "{method:?} {path}: route family/kind must be declared for auditing"
        );
    }
}
