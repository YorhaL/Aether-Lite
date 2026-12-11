//! Gateway command line: arguments, automatic sizing, the HTTP server and the
//! data/database subcommands. `main.rs` only wires startup together.

mod args;
mod data;
mod server;
mod sizing;

pub(crate) use args::*;
pub(crate) use data::*;
pub(crate) use server::*;
pub(crate) use sizing::*;

#[cfg(test)]
mod tests;
