#![forbid(unsafe_code)]

//! cloudfile-cli: standalone official automation client and sync engine for
//! the cloudfile REST API. It never accesses PostgreSQL or object storage
//! directly; all operations go through token-authenticated public endpoints.

pub mod args;
pub mod client;
pub mod commands;
pub mod config;
pub mod error;
pub mod output;
pub mod sync;
pub mod target;
pub mod transfer;

use args::Cli;
use error::CliResult;

pub async fn run(cli: Cli) -> CliResult<()> {
    commands::dispatch(cli).await
}
