use http::Uri;

use super::{classify_control_route, headers};

#[test]
fn removed_lite_provider_strategy_routes_do_not_classify() {
    let headers = headers(&[]);
    for (method, path) in [
        (http::Method::GET, "/api/admin/provider-strategy/strategies"),
        (
            http::Method::DELETE,
            "/api/admin/provider-strategy/providers/provider-openai/quota",
        ),
        (
            http::Method::PUT,
            "/api/admin/provider-strategy/providers/provider-openai/billing",
        ),
        (
            http::Method::GET,
            "/api/admin/provider-strategy/providers/provider-openai/stats?hours=48",
        ),
    ] {
        let uri: Uri = path.parse().expect("uri should parse");
        assert!(
            classify_control_route(&method, &uri, &headers).is_none(),
            "removed Lite route {method} {path} should not classify"
        );
    }
}
