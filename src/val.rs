//! Public aliases and construction of ordered dynamic metadata.
pub use crate::state::value::{Dict, ObjRef, Val};

#[macro_export]
macro_rules! dict {
    () => { $crate::val::Dict::new() };
    ($($k:literal => $v:expr),+ $(,)?) => {{
        // Keys of a literal are known at compile time. Reject duplicates
        // here and construct in insertion order without searching each prefix.
        #[deny(unreachable_patterns)]
        match "" { $($k => (),)* _ => () }
        $crate::val::Dict(vec![$(($k, $crate::val::Val::from($v))),*])
    }};
}
