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
    pub fn new(enabled: bool, endpoint: &'static str, socket: &TcpStream) -> Self {
        let connection = (enabled && log_enabled!(target: TARGET, Level::Trace))
            .then(|| (socket.local_addr().ok(), socket.peer_addr().ok()));
        Self {
            endpoint,
            connection,
        }
    }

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
