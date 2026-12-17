//! Portable Victron GX telemetry, capability evidence and an opt-in mock actuator.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "mock-actuator")]
pub mod actuator;
mod request;
pub mod service;
pub mod telemetry;
#[cfg(feature = "mock-actuator")]
mod write;

pub use request::{ReadError, ReadHolding};
