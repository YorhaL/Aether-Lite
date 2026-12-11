//! Runtime repository facade and in-memory implementations.
//!
//! Repository contracts and shared DTOs are re-exported from
//! `aether-data-contracts`. Selected database implementations are re-exported
//! from the adapter crates to preserve existing import paths; concrete SQL does
//! not belong in this facade.

pub mod admission;
pub mod audit;
pub mod auth;
pub mod billing;
pub mod candidate_selection;
pub mod candidates;
pub mod global_models;
pub mod oauth_providers;
pub mod provider_catalog;
pub mod settlement;
pub mod usage;
pub mod users;
pub mod wallet;
