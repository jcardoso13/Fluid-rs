//! Error types for the Liquid engine.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Template source could not be parsed.
    Parse,
    /// A runtime error occurred while rendering (bad filter arguments, type
    /// errors in comparisons, division by zero, ...).
    Runtime,
    /// An execution limit was exceeded (steps, recursion, output size, collection size).
    Limit,
}

#[derive(Debug, Clone)]
pub struct LiquidError {
    pub kind: ErrorKind,
    pub message: String,
}

impl LiquidError {
    pub fn parse<S: Into<String>>(message: S) -> Self {
        LiquidError { kind: ErrorKind::Parse, message: message.into() }
    }

    pub fn runtime<S: Into<String>>(message: S) -> Self {
        LiquidError { kind: ErrorKind::Runtime, message: message.into() }
    }

    pub fn limit<S: Into<String>>(message: S) -> Self {
        LiquidError { kind: ErrorKind::Limit, message: message.into() }
    }

    /// Mirrors `LiquidException.ThrowFilterArgumentsCount(filter, expected, arguments)`.
    pub fn wrong_filter_args(filter: &str, expected: usize, given: usize) -> Self {
        LiquidError::runtime(format!(
            "Wrong number of arguments for '{filter}' (given {given}, expected {expected})"
        ))
    }

    /// Mirrors `LiquidException.ThrowFilterArgumentsCount(filter, min, max, arguments)`.
    pub fn wrong_filter_args_range(filter: &str, min: usize, max: usize, given: usize) -> Self {
        LiquidError::runtime(format!(
            "Wrong number of arguments for '{filter}' (given {given}, expected {min}..{max})"
        ))
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for LiquidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ErrorKind::Parse => write!(f, "parse error: {}", self.message),
            ErrorKind::Runtime => write!(f, "runtime error: {}", self.message),
            ErrorKind::Limit => write!(f, "execution limit: {}", self.message),
        }
    }
}

impl std::error::Error for LiquidError {}

pub type Result<T> = std::result::Result<T, LiquidError>;

/// Message used for every execution limit breach, matching Fluid's shared text.
pub const MAX_RECURSION_MESSAGE: &str = "The maximum level of recursion has been reached. Your script must have a cyclic include statement.";
