//! Portable Victron GX read-only requests, telemetry and capability evidence.
#![no_std]
#![forbid(unsafe_code)]

mod request;
pub mod service;
pub mod telemetry;

pub use request::{ReadError, ReadHolding};
