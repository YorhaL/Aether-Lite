//! System administration: adaptive RPM learning, IP access control, settings
//! and configuration, email templates, data transfer and maintenance.

mod adaptive;
mod email_templates;
mod maintenance;
mod security;
pub(crate) mod settings;
pub(crate) mod transfer;

use super::AdminRoutes;

pub(super) fn routes(routes: AdminRoutes) -> AdminRoutes {
    let routes = adaptive::routes(routes);
    let routes = security::routes(routes);
    let routes = settings::routes(routes);
    let routes = email_templates::routes(routes);
    let routes = maintenance::routes(routes);
    transfer::routes(routes)
}
