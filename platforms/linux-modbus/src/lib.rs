//! Share the Linux Modbus TCP listener and frame logging across binaries.
//!
//! Both binaries supply their own register handlers. For example, the gateway
//! serves cached GX measurements while the simulator serves model output.

#![forbid(unsafe_code)]

pub mod modbus_log;

use log::{debug, trace};
use modbus_log::{Direction, FrameLog};
use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};
use tibber_victron_ems_protocol_modbus::{Adu, MAX_ADU_BYTES, StreamDecoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep, timeout, timeout_at};

const IO_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Endpoint {
    Solis,
    Gx,
}

/// Socket behavior selected by the caller when a connection starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionFault {
    None,
    Timeout,
    Disconnect,
}

/// Serve Modbus clients on a bound listener with a per-connection handler.
pub async fn serve_endpoint<F, R>(
    listener: TcpListener,
    endpoint: Endpoint,
    slots: Arc<Semaphore>,
    allowed_peer: Option<Ipv4Addr>,
    log_modbus_frames: bool,
    new_handler: F,
) -> io::Result<()>
where
    F: Fn() -> (ConnectionFault, R),
    R: FnMut(&Adu) -> Adu + Send + 'static,
{
    // Keep endpoint labels stable for existing frame-log readers.
    let label = match endpoint {
        Endpoint::Solis => "solis",
        Endpoint::Gx => "fake-gx",
    };
    loop {
        let (socket, peer) = listener.accept().await?;
        if allowed_peer.is_some_and(|allowed| peer.ip() != IpAddr::V4(allowed)) {
            debug!("Connection rejected by Bridge peer filter");
            continue;
        }
        let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else {
            debug!("Connection limit reached endpoint={endpoint:?}");
            continue;
        };
        let (fault, handler) = new_handler();
        let frames = FrameLog::new(log_modbus_frames, label, &socket);
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) =
                handle_client(socket, endpoint, fault, IO_TIMEOUT, &frames, handler).await
            {
                debug!("Connection closed endpoint={endpoint:?}: {error}");
            }
        });
    }
}

/// Decode and respond to frames on one client connection.
pub async fn handle_client(
    mut socket: TcpStream,
    endpoint: Endpoint,
    fault: ConnectionFault,
    time_limit: Duration,
    frames: &FrameLog,
    mut handler: impl FnMut(&Adu) -> Adu,
) -> io::Result<()> {
    if fault == ConnectionFault::Disconnect {
        debug!("Simulating a GX disconnection");
        return Ok(());
    }
    let mut buffer = [0; MAX_ADU_BYTES];
    let mut decoder = StreamDecoder::default();
    let mut deadline = Instant::now() + time_limit;
    loop {
        let count = timeout_at(deadline, socket.read(&mut buffer)).await??;
        if count == 0 {
            return if decoder.is_empty() {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete Modbus ADU",
                ))
            };
        }
        trace!("TCP chunk received endpoint={endpoint:?} bytes={count}");
        let mut pending = &buffer[..count];
        while !pending.is_empty() {
            let Some(frame) = decoder.push(&mut pending).map_err(|error| {
                io::Error::new(io::ErrorKind::InvalidData, format!("MBAP {error:?}"))
            })?
            else {
                break;
            };
            frames.record(Direction::Rx, &frame);
            if fault == ConnectionFault::Timeout {
                debug!("Simulating a GX response timeout");
                sleep(time_limit).await;
                return Ok(());
            }
            let response = handler(&frame);
            let request = frame.pdu();
            let address = request
                .get(1..3)
                .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]));
            let response_pdu = response.pdu();
            let exception = (response_pdu[0] & 0x80 != 0).then(|| response_pdu[1]);
            debug!(
                "Modbus request endpoint={endpoint:?} transaction={} function={} address={address:?} exception={exception:?}",
                frame.identity().transaction,
                request[0],
            );
            timeout(time_limit, socket.write_all(response.as_bytes())).await??;
            frames.record(Direction::Tx, &response);
            trace!(
                "TCP response sent endpoint={endpoint:?} bytes={}",
                response.as_bytes().len()
            );
            // Do not renew a deadline for partial reads. A new complete ADU earns a new budget.
            deadline = Instant::now() + time_limit;
        }
    }
}
