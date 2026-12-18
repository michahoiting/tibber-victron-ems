//! Provide bounded Modbus TCP framing and register operations.
//!
//! Modbus TCP carries requests and replies over a network connection.
//! This crate builds the messages and operates on register words. The
//! caller owns the socket and supplies the register storage.
//!
//! # Example
//!
//! Build a function 03 request. The transaction ID lets you match its reply
//! even when several requests use the same unit.
//!
//! ```
//! use tibber_victron_ems_protocol_modbus::{Adu, Identity};
//!
//! let request = Adu::new(Identity { transaction: 7, unit: 1 }, &[3, 0, 10, 0, 1]).unwrap();
//! assert_eq!(request.identity().transaction, 7);
//! assert_eq!(request.pdu()[0], 3);
//! ```

#![no_std]
#![forbid(unsafe_code)]

mod framing;
mod server;
pub mod words;

pub use framing::{Adu, FramingError, Identity, MAX_ADU_BYTES, StreamDecoder};
pub use server::{Exception, MAX_READ_WORDS, MAX_WRITE_WORDS, RegisterTable, Registers, respond};
