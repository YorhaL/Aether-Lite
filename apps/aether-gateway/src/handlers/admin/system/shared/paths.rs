pub(crate) fn is_admin_management_tokens_root(request_path: &str) -> bool {
    crate::admin_core::system::is_admin_management_tokens_root(request_path)
}

pub(crate) fn admin_management_token_id_from_path(request_path: &str) -> Option<String> {
    crate::admin_core::system::admin_management_token_id_from_path(request_path)
}

pub(crate) fn admin_management_token_status_id_from_path(request_path: &str) -> Option<String> {
    crate::admin_core::system::admin_management_token_status_id_from_path(request_path)
}

pub(crate) fn admin_management_token_regenerate_id_from_path(request_path: &str) -> Option<String> {
    crate::admin_core::system::admin_management_token_regenerate_id_from_path(request_path)
}
