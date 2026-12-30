//! Looptake's HTTP API: two surfaces on one origin.
//!
//! `/api/v1` is the public, key-authenticated REST API. Its contract is
//! `apps/web/src/data/api-spec.ts`; [`routes::v1`] mirrors it endpoint for endpoint.
//! `/api/session` is the first-party surface for the site's own pages. It is not published.
//!
//! [`AppState`] holds trait objects, so tests and production run the same handler code.

pub mod billing;
pub mod boot;
pub mod config;
pub mod cookie;
pub mod crypto;
pub mod csv;
pub mod envelope;
pub mod error;
pub mod extract;
pub mod idempotency;
pub mod jobs;
pub mod mail;
pub mod oauth;
pub mod pages;
pub mod ports;
pub mod providers;
pub mod ratelimit;
pub mod review;
pub mod routes;
pub mod signup;
pub mod state;
pub mod store;
pub mod trace;
pub mod unknown;
pub mod vicevox;
pub mod web;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use config::{Config, ConfigError};
pub use error::{ApiError, Rendered};
pub use state::AppState;
