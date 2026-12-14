//! Errors shared by state, rule resolution and host adapters.
//! Keep the recursive resolution path small. Only failure allocates.
pub type RuleResult<T = ()> = Result<T, Box<EngineError>>;

#[derive(Clone, Debug, PartialEq)]
pub enum EngineError {
    Illegal(String),
    Unsupported(String),
    Loop(String),
    Internal(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Illegal(s) => write!(f, "IllegalCommand: {s}"),
            EngineError::Unsupported(s) => write!(f, "Unsupported: {s}"),
            EngineError::Loop(s) => write!(f, "ResolutionLoopError: {s}"),
            EngineError::Internal(s) => write!(f, "Internal: {s}"),
        }
    }
}

impl std::error::Error for EngineError {}

impl EngineError {
    #[cold]
    #[inline(never)]
    pub(crate) fn invariant(message: impl Into<String>) -> Box<Self> {
        Box::new(Self::Internal(message.into()))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn internal_box(message: impl Into<String>) -> Box<Self> {
        Box::new(Self::Internal(message.into()))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn illegal_box(message: impl Into<String>) -> Box<Self> {
        Box::new(Self::Illegal(message.into()))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn unsupported_box(message: impl Into<String>) -> Box<Self> {
        Box::new(Self::Unsupported(message.into()))
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn loop_limit_box(message: impl Into<String>) -> Box<Self> {
        Box::new(Self::Loop(message.into()))
    }

    #[cold]
    #[inline(never)]
    #[allow(clippy::boxed_local)]
    pub(crate) fn settlement_error(error: Box<Self>) -> Box<Self> {
        match *error {
            Self::Illegal(msg) => Box::new(Self::Internal(format!("settlement failed: {msg}"))),
            other => Box::new(other),
        }
    }
}

impl From<Box<EngineError>> for EngineError {
    fn from(error: Box<EngineError>) -> Self {
        *error
    }
}
