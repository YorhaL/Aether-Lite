use http::Uri;

use super::{classify_control_route, headers};

#[test]
fn classifies_admin_provider_query_models_as_admin_proxy_route() {
    let headers = headers(&[]);
    let uri: Uri = "/api/admin/provider-query/models"
        .parse()
        .expect("uri should parse");
    let decision =
        classify_control_route(&http::Method::POST, &uri, &headers).expect("route should classify");

    assert_eq!(decision.route_class.as_deref(), Some("admin_proxy"));
    assert_eq!(
        decision.route_family.as_deref(),
        Some("provider_query_manage")
    );
    assert_eq!(decision.route_kind.as_deref(), Some("query_models"));
    assert_eq!(
        decision.auth_endpoint_signature.as_deref(),
        Some("admin:provider_query")
    );
    assert!(!decision.is_execution_runtime_candidate());
}

#[test]
fn removed_lite_provider_query_test_routes_do_not_classify() {
    let headers = headers(&[]);
    for path in [
        "/api/admin/provider-query/test-model",
        "/api/admin/provider-query/test-model-failover",
    ] {
        let uri: Uri = path.parse().expect("uri should parse");
        assert!(
            classify_control_route(&http::Method::POST, &uri, &headers).is_none(),
            "removed Lite route {path} should not classify"
        );
    }
}
