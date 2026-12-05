//! Why a command could not run at all. A rule that fails is a [`crate::report::Violation`],
//! not an error.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// The command line names no known command.
    Usage(String),
    /// A file or directory could not be read or written.
    Io {
        path: String,
        source: std::io::Error,
    },
    /// `cargo metadata` could not start or exited with a failure.
    Cargo(String),
    /// The output of `cargo metadata` lacks a field the checks read.
    Metadata(&'static str),
    /// `size --init` found an allowances file already in place.
    AllowancesExist,
    /// A program the command runs could not start.
    Spawn {
        program: &'static str,
        source: std::io::Error,
    },
}

impl Error {
    pub fn io(path: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(detail) => write!(formatter, "{detail}"),
            Self::Io { path, source } => write!(formatter, "{path}: {source}"),
            Self::Cargo(detail) => write!(formatter, "cargo metadata failed: {detail}"),
            Self::Metadata(field) => {
                write!(formatter, "cargo metadata output has no readable `{field}`")
            }
            Self::AllowancesExist => write!(
                formatter,
                "the size allowances file already exists; use `size --update`"
            ),
            Self::Spawn { program, source } => {
                write!(formatter, "{program} could not start: {source}")
            }
        }
    }
}

impl std::error::Error for Error {}
