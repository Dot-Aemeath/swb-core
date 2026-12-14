//! Deserializing a rule always produces owned, droppable data. Only the
//! successfully validated, single process-wide bundle may pin shared
//! operation lists. Runtime copies and stand-alone audits use Arc.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};

use super::Op;

// ---------------------------------------------------------------- strings

#[derive(Clone)]
pub enum Str {
    S(&'static str),
    A(Arc<str>),
}

impl serde::Serialize for Str {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl Str {
    #[inline]
    pub fn as_str(&self) -> &str {
        match self {
            Str::S(s) => s,
            Str::A(a) => a,
        }
    }
    /// Copy a borrowed string into an owned (refcounted) value.
    pub fn owned(s: &str) -> Str {
        Str::A(Arc::from(s))
    }
    /// Leak once (bundle data only).
    pub fn leak(s: &str) -> Str {
        Str::S(Box::leak(s.to_string().into_boxed_str()))
    }
}

impl Deref for Str {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}
impl Borrow<str> for Str {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}
impl AsRef<str> for Str {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}
impl PartialEq for Str {
    #[inline]
    fn eq(&self, o: &Self) -> bool {
        self.as_str() == o.as_str()
    }
}
impl Eq for Str {}
impl PartialOrd for Str {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Str {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(o.as_str())
    }
}
impl Hash for Str {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.as_str().hash(h)
    }
}
impl fmt::Debug for Str {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}
impl fmt::Display for Str {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}
impl From<&'static str> for Str {
    #[inline]
    fn from(s: &'static str) -> Self {
        Str::S(s)
    }
}
impl From<String> for Str {
    fn from(s: String) -> Self {
        Str::A(Arc::from(s))
    }
}
impl Default for Str {
    fn default() -> Self {
        Str::S("")
    }
}
impl<'de> Deserialize<'de> for Str {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s: std::borrow::Cow<'de, str> = Deserialize::deserialize(d)?;
        Ok(if s.is_empty() { Str::default() } else { Str::owned(&s) })
    }
}

// ---------------------------------------------------------------- operations

#[derive(Clone)]
pub enum OpRef {
    S(&'static Op),
    A(Arc<Op>),
}

impl OpRef {
    /// A runtime-created operation.
    pub fn new(op: Op) -> OpRef {
        OpRef::A(Arc::new(op))
    }
}

impl Deref for OpRef {
    type Target = Op;
    #[inline]
    fn deref(&self) -> &Op {
        match self {
            OpRef::S(o) => o,
            OpRef::A(a) => a,
        }
    }
}
impl PartialEq for OpRef {
    fn eq(&self, o: &Self) -> bool {
        **self == **o
    }
}
impl fmt::Debug for OpRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}
impl<'de> Deserialize<'de> for OpRef {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let op = Op::deserialize(d)?;
        Ok(OpRef::new(op))
    }
}

#[derive(Clone)]
pub enum Ops {
    S(&'static [OpRef]),
    A(Arc<[OpRef]>),
}

impl Ops {
    pub fn leak(v: Vec<OpRef>) -> Ops {
        Ops::S(Box::leak(v.into_boxed_slice()))
    }
}

impl Deref for Ops {
    type Target = [OpRef];
    #[inline]
    fn deref(&self) -> &[OpRef] {
        match self {
            Ops::S(s) => s,
            Ops::A(a) => a,
        }
    }
}
impl Default for Ops {
    fn default() -> Self {
        Ops::S(&[])
    }
}
impl From<Vec<OpRef>> for Ops {
    fn from(v: Vec<OpRef>) -> Self {
        if v.is_empty() {
            Ops::S(&[])
        } else {
            Ops::A(Arc::from(v))
        }
    }
}
impl PartialEq for Ops {
    fn eq(&self, o: &Self) -> bool {
        **self == **o
    }
}
impl fmt::Debug for Ops {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}
impl<'de> Deserialize<'de> for Ops {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v: Vec<OpRef> = Deserialize::deserialize(d)?;
        Ok(v.into())
    }
}
