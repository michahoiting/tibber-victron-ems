//! Bounded Modbus TCP framing and register operations.
#![no_std]
#![forbid(unsafe_code)]

mod framing;
mod server;
pub mod words;

pub use framing::{Adu, FramingError, Identity, MAX_ADU_BYTES, StreamDecoder};
pub use server::{Exception, MAX_READ_WORDS, MAX_WRITE_WORDS, RegisterTable, Registers, respond};
