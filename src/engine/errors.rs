//! Rejected actions and settlement failures use explicit results.
//! The host may additionally isolate unexpected panics in unwind builds.
use super::{EngineError, RuleResult};
use std::panic::{catch_unwind, AssertUnwindSafe};
#[cold]
#[inline(never)]
pub(super) fn reject<T>(message: impl Into<String>) -> RuleResult<T> {
    Err(EngineError::illegal_box(message))
}

pub fn guard<T>(f: impl FnOnce() -> T) -> Result<T, EngineError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => Ok(v),
        Err(p) => {
            if let Some(e) = p.downcast_ref::<EngineError>() {
                Err(e.clone())
            } else if let Some(s) = p.downcast_ref::<String>() {
                Err(EngineError::Internal(s.clone()))
            } else if let Some(s) = p.downcast_ref::<&str>() {
                Err(EngineError::Internal(s.to_string()))
            } else {
                Err(EngineError::Internal("panic".into()))
            }
        }
    }
}
