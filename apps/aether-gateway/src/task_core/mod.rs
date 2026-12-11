//! Runtime-independent task contracts.

mod definition;
mod retry;

pub use definition::{TaskDefinition, TaskKind};
pub use retry::RetryPolicy;
