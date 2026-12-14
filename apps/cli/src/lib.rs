//! `looptake`: the Rust CLI behind the `looptake` npm package.
//!
//! It must agree with the Node CLI in `packages/cli` on command words and flags (`parity.rs`),
//! exit codes ([`exit`]), the `Idempotency-Key` ([`idempotency`]) and the `--json` contract
//! (stdout carries one JSON value; all human text goes to stderr). The clock, socket, sleep,
//! environment and streams arrive through [`app::Context`], so tests need no real I/O.

pub mod app;
pub mod commands;
pub mod config;
pub mod exit;
pub mod http;
pub mod idempotency;
pub mod output;
pub mod plans;
pub mod spec;
pub mod values;
pub mod wait;

#[cfg(test)]
mod parity;
#[cfg(test)]
mod tests;
