//! Search and teacher policies for simulated matches.
//!
//! Turn-macro planning, lethal solving, information-set determinization and
//! PIMC over determinized worlds, plus a batched leaf-evaluation interface for
//! GPU value/policy networks. Search-internal; never on the differential path.

pub mod arena;
mod continuations;
pub mod datagen;
pub mod determinize;
pub mod eval;
pub mod hash;
pub mod live;
pub mod plan;
pub mod rng;
pub mod scenario;
pub mod teacher;

pub mod rollout;
#[cfg(feature = "python")]
pub mod serve;
