#![recursion_limit = "512"]
#![deny(unsafe_code)]
//! Unofficial Shadowverse: Worlds Beyond match engine derived from SWB-RL.
pub mod bundle;
pub mod deck;
mod digest;
pub mod engine;
pub mod error;
pub mod eval;
pub mod fingerprint;
pub mod forms;
pub mod kw;
pub mod mt;
mod projection;
pub mod refs;
pub mod state;
pub mod strenum;
pub mod targeting;
pub mod types;
pub mod val;

// Default builds contain all Rust APIs. Smaller builds check the
// dependency direction and support rule-only consumers.
#[cfg(feature = "environment")]
pub mod batch;
#[cfg(feature = "environment")]
pub mod env;
#[cfg(feature = "environment")]
pub mod obs;
#[cfg(feature = "environment")]
pub mod obs_v4;

#[cfg(feature = "search")]
pub mod search;
// The process allocator is the only module allowed to use unsafe Rust.
#[cfg(feature = "thread-cache")]
#[allow(unsafe_code)]
pub mod talloc;

#[cfg(feature = "thread-cache")]
#[global_allocator]
static GLOBAL: talloc::ThreadCache = talloc::ThreadCache;

#[cfg(feature = "python")]
mod py;

#[cfg(test)]
mod turn_boundary_tests;
