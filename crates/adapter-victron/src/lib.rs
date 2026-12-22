//! Read telemetry from a Victron GX and check what its services expose.
//!
//! A GX groups a battery, inverter and system data into separate Modbus services.
//! A unit ID selects one of these services. This crate builds requests and decodes
//! the replies. The Linux client runs the network connection.
//!
//! # Example
//!
//! Start with system unit 100. Request one holding register at 843 to read
//! state of charge (SoC). A valid word of 63 means 63 percent. A reply
//! from a different unit cannot supply that measurement.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "actuator-test-support")]
pub mod actuator_test_support;
mod request;
pub mod service;
pub mod telemetry;
#[cfg(feature = "actuator-test-support")]
mod write;

pub use request::{ReadError, ReadHolding};
