//! Log complete Modbus messages for protocol diagnosis.
//!
//! Frame logging needs both the command option and the trace log filter.
//! Each entry records the endpoint, direction, time and original message
//! bytes. Normal diagnostic logs can omit the frame payload.
//!
//! # Example
//!
//! Match a transmit record to a receive record with the same connection,
//! unit and transaction. Inspect the response bytes to see the raw
//! register words before the gateway scales them.

use log::{Level, log_enabled, trace};
use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};
use tibber_victron_ems_protocol_modbus::Adu;
use tokio::net::TcpStream;

const TARGET: &str = "modbus_frames";

#[derive(Clone, Copy, Debug)]
pub enum Direction {
    Rx,
    Tx,
}

pub struct FrameLog {
    endpoint: &'static str,
    connection: Option<(Option<SocketAddr>, Option<SocketAddr>)>,
}

impl FrameLog {
    /// Create a frame logger for one socket. Capture the local and peer addresses only
    /// when both the explicit logging option and the trace filter are enabled.
    pub fn new(enabled: bool, endpoint: &'static str, socket: &TcpStream) -> Self {
        let connection = (enabled && log_enabled!(target: TARGET, Level::Trace))
            .then(|| (socket.local_addr().ok(), socket.peer_addr().ok()));
        Self {
            endpoint,
            connection,
        }
    }

    /// Write one trace record with the direction, addresses, identifier, and full frame.
    /// The timestamp gives microseconds since the Unix epoch.
    pub fn record(&self, direction: Direction, frame: &Adu) {
        let Some((local, peer)) = self.connection else {
            return;
        };
        let unix_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros();
        let identity = frame.identity();
        trace!(
            target: TARGET,
            "Modbus ADU unix_us={unix_us} endpoint={} direction={direction:?} local={local:?} peer={peer:?} transaction={} unit={} function=0x{:02x} adu={:02x?}",
            self.endpoint,
            identity.transaction,
            identity.unit,
            frame.pdu()[0],
            frame.as_bytes(),
        );
    }
}
