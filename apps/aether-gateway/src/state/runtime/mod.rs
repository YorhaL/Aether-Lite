use super::super::error::GatewayError;
use super::super::{scheduler, usage};
use super::AppState;

mod candidate_queries;
pub(crate) mod security;
mod usage_queries;
mod users;
pub(crate) use users::trimmed_unique;
mod wallet;

impl AppState {
    pub fn has_request_candidate_data_reader(&self) -> bool {
        self.data.has_request_candidate_reader()
    }

    pub fn has_request_candidate_data_writer(&self) -> bool {
        self.data.has_request_candidate_writer()
    }

    pub fn has_usage_data_reader(&self) -> bool {
        self.data.has_usage_reader()
    }

    pub fn has_user_data_reader(&self) -> bool {
        self.data.has_user_reader()
    }

    pub fn has_auth_user_data_reader(&self) -> bool {
        self.data.has_user_reader()
    }

    pub fn has_usage_data_writer(&self) -> bool {
        self.data.has_usage_writer()
    }

    pub fn has_usage_worker_backend(&self) -> bool {
        self.data.has_usage_worker_queue()
    }

    pub fn has_wallet_data_reader(&self) -> bool {
        self.data.has_wallet_reader()
    }

    pub fn has_wallet_data_writer(&self) -> bool {
        self.data.has_wallet_writer()
    }

    pub fn has_database_wallet_data_writer(&self) -> bool {
        self.data.has_wallet_writer() && self.data.database_driver().is_some()
    }

    pub fn has_auth_user_write_capability(&self) -> bool {
        self.data.has_user_reader()
    }

    pub fn has_auth_wallet_write_capability(&self) -> bool {
        self.data.has_wallet_writer()
    }
}
