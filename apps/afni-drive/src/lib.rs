//! Shared frontends for driving AFNI-family viewers.
//!
//! The `suma` target drives SUMA or Sumaru through `SUMA_DRIVESUMA_NIML`.
//! The `afni` target drives AFNI or afniru through legacy plugout TCP.

pub mod cli;
pub mod entry;
pub mod prompt;

use std::io;

pub use afni_io::drivesuma::DurationArg;

/// Errors reported by the command parser, encoder, prompt, or transport.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    AfniIo(#[from] afni_io::Error),
    #[error(transparent)]
    Plugout(#[from] afni_io::plugout::Error),
    #[error("receiver rejected DRIVE_AFNI command {index}: {command}")]
    AfniCommandRejected { index: usize, command: String },
}

pub type Result<T> = std::result::Result<T, Error>;
