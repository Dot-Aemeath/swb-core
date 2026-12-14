//! Immutable rule schema. These re-exports preserve the public vocabulary.
//! The loader validates a candidate before any definition enters play.
mod branches;
mod definitions;
mod operations;
mod queries;
mod timing;
pub use definitions::*;
pub use operations::*;
pub use queries::*;
pub use timing::*;

use serde::Deserialize;

use crate::str_enum;

mod handles;
pub use handles::{OpRef, Ops, Str};

pub fn empty_ops() -> Ops {
    Ops::S(&[])
}

fn de_ops<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Ops, D::Error> {
    Ops::deserialize(d)
}

fn de_ops_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Ops>, D::Error> {
    Vec::<Ops>::deserialize(d)
}

fn default_true() -> bool {
    true
}
fn default_one() -> i64 {
    1
}
