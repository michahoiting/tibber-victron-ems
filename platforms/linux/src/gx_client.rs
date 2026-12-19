//! Run bounded Modbus TCP reads against the Victron GX.
//!
//! The observation client sends function 03. A timeout ends the exchange.
//! For a transport failure the client can reconnect and retry one read with
//! a new transaction ID.
//!
//! # Example
//!
//! The GX sends no reply to the first read. The client closes that socket
//! and starts a new exchange after backoff. It accepts a reply only if its
//! transaction and unit match the new request.

use log::{debug, trace};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tibber_victron_ems_adapter_victron::{ReadError, ReadHolding};
use tibber_victron_ems_linux_modbus::modbus_log::{Direction, FrameLog};
use tibber_victron_ems_protocol_modbus::{Adu, FramingError, MAX_ADU_BYTES, StreamDecoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep_until, timeout_at};

#[derive(Debug)]
pub enum GxError {
    Timeout,
    Io(io::Error),
    Protocol(ReadError),
}

impl std::fmt::Display for GxError {
    /// Format a GX client error with its operation or protocol detail.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("GX read timed out"),
            Self::Io(error) => write!(formatter, "GX transport: {error}"),
            Self::Protocol(error) => write!(formatter, "GX response: {error:?}"),
        }
    }
}

impl std::error::Error for GxError {}

pub struct GxClient {
    endpoint: SocketAddr,
    stream: Option<TcpStream>,
    next_transaction: u16,
    request_timeout: Duration,
    log_modbus_frames: bool,
    next_connect_at: Instant,
    backoff: Duration,
}

impl GxClient {
    const INITIAL_BACKOFF: Duration = Duration::from_millis(100);
    const MAX_BACKOFF: Duration = Duration::from_secs(2);

    /// Create a GX client with the configured endpoint and timeout policy.
    pub fn new(endpoint: SocketAddr, request_timeout: Duration, log_modbus_frames: bool) -> Self {
        Self {
            endpoint,
            stream: None,
            next_transaction: 0,
            request_timeout,
            log_modbus_frames,
            next_connect_at: Instant::now(),
            backoff: Self::INITIAL_BACKOFF,
        }
    }

    /// Sends FC03 only. One transport retry is allowed. Malformed or mismatched
    /// replies are rejected and never reused as observations.
    pub async fn read<const N: usize>(
        &mut self,
        unit: u8,
        address: u16,
    ) -> Result<[u16; N], GxError> {
        let count = u16::try_from(N).map_err(|_| GxError::Protocol(ReadError::Quantity))?;
        let mut output = [0; N];
        for attempt in 0..2 {
            let transaction = self.next_transaction;
            let request =
                ReadHolding::new(transaction, unit, address, count).map_err(GxError::Protocol)?;
            if self.stream.is_none() {
                trace!("Waiting for GX connection backoff");
                sleep_until(self.next_connect_at).await;
            }
            self.next_transaction = transaction.wrapping_add(1);

            // Ownership stays local until a complete response is validated.
            // Cancelling an exchange therefore closes an incomplete TCP stream.
            let mut connection = self.stream.take();
            let deadline = Instant::now() + self.request_timeout;
            let result = timeout_at(deadline, async {
                if connection.is_none() {
                    trace!("Opening GX connection");
                    connection = Some(
                        TcpStream::connect(self.endpoint)
                            .await
                            .map_err(GxError::Io)?,
                    );
                }
                exchange(
                    connection.as_mut().expect("connected GX socket"),
                    request,
                    &mut output,
                    self.log_modbus_frames,
                )
                .await
            })
            .await
            .unwrap_or(Err(GxError::Timeout));

            match result {
                Ok(()) | Err(GxError::Protocol(ReadError::Exception(_))) => {
                    self.stream = connection;
                    self.backoff = Self::INITIAL_BACKOFF;
                    let exception = match &result {
                        Err(GxError::Protocol(ReadError::Exception(code))) => Some(*code),
                        _ => None,
                    };
                    debug!(
                        "GX read complete transaction={transaction} address={address} words={N} exception={exception:?}"
                    );
                    return result.map(|()| output);
                }
                Err(error) => {
                    self.next_connect_at = Instant::now() + self.backoff;
                    self.backoff = (self.backoff * 2).min(Self::MAX_BACKOFF);
                    if attempt > 0 || !matches!(error, GxError::Timeout | GxError::Io(_)) {
                        debug!(
                            "GX read failed transaction={transaction} address={address}: {error}"
                        );
                        return Err(error);
                    }
                    debug!("Retrying GX read on a new connection address={address}: {error}");
                    trace!(
                        "GX reconnect delay scheduled delay_ms={}",
                        self.next_connect_at
                            .saturating_duration_since(Instant::now())
                            .as_millis()
                    );
                }
            }
        }
        unreachable!("each exchange returns or consumes its bounded retry")
    }
}

/// Exchange an actuator request using the GX client transport.
async fn exchange(
    socket: &mut TcpStream,
    request: ReadHolding,
    words: &mut [u16],
    log_modbus_frames: bool,
) -> Result<(), GxError> {
    let frames = FrameLog::new(log_modbus_frames, "gx-client", socket);
    let response = exchange_frame(socket, &request.request(), &frames).await?;
    request.decode(&response, words).map_err(GxError::Protocol)
}

/// Send one frame and receive the corresponding response. Handle connection and response
/// failures through the client.
pub(crate) async fn exchange_frame(
    socket: &mut TcpStream,
    request: &Adu,
    frames: &FrameLog,
) -> Result<Adu, GxError> {
    socket
        .write_all(request.as_bytes())
        .await
        .map_err(GxError::Io)?;
    frames.record(Direction::Tx, request);
    let mut buffer = [0; MAX_ADU_BYTES];
    socket
        .read_exact(&mut buffer[..6])
        .await
        .map_err(GxError::Io)?;
    let mut decoder = StreamDecoder::default();
    let frame_error = |error| GxError::Protocol(ReadError::Frame(error));
    decoder.push(&mut &buffer[..6]).map_err(frame_error)?;
    let payload_len = usize::from(u16::from_be_bytes([buffer[4], buffer[5]]));
    trace!("GX MBAP header validated payload_bytes={payload_len}");
    socket
        .read_exact(&mut buffer[..payload_len])
        .await
        .map_err(GxError::Io)?;
    let response = decoder
        .push(&mut &buffer[..payload_len])
        .map_err(frame_error)?
        .ok_or_else(|| frame_error(FramingError::Length))?;
    frames.record(Direction::Rx, &response);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    use tibber_victron_ems_plant_simulator::{Plant, PlantConfig, SimulatedGxRegisters};
    use tibber_victron_ems_protocol_modbus::{Adu, Identity, respond};
    use tokio::net::TcpListener;

    /// Read a complete test request from the socket for a scripted GX reply.
    async fn receive_request(socket: &mut TcpStream) -> Adu {
        let mut bytes = [0; 12];
        socket.read_exact(&mut bytes).await.unwrap();
        let request = StreamDecoder::default()
            .push(&mut &bytes[..])
            .unwrap()
            .unwrap();
        assert_eq!(request.pdu()[0], 3);
        request
    }

    /// Check that a regular reply and a Modbus exception can use the same connection.
    #[tokio::test]
    async fn fake_gx_normal_read_and_exception_reuse_the_connection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut client = GxClient::new(
            listener.local_addr().unwrap(),
            Duration::from_secs(1),
            false,
        );
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let plant = Plant::new(PlantConfig::default()).unwrap();
            for _ in 0..3 {
                let request = receive_request(&mut socket).await;
                let reply = respond(&request, &mut SimulatedGxRegisters(&plant));
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        assert_eq!(
            client.read::<5>(100, 840).await.unwrap(),
            [520, 0, 0, 50, 0]
        );
        assert!(matches!(
            client.read::<1>(1, 842).await,
            Err(GxError::Protocol(ReadError::Exception(11)))
        ));
        assert_eq!(client.read::<1>(100, 843).await.unwrap(), [50]);
        peer.await.unwrap();
    }

    /// Check that a lost response causes reconnection with a new transaction and that a
    /// split reply still decodes.
    #[tokio::test]
    async fn lost_reply_reconnects_with_new_transaction_and_split_reply() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut client = GxClient::new(
            listener.local_addr().unwrap(),
            Duration::from_millis(120),
            false,
        );
        let peer = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            let original = receive_request(&mut first).await;
            // Keep the first socket open without replying until the read times out.
            let (mut next, _) = listener.accept().await.unwrap();
            let retry = receive_request(&mut next).await;
            assert_eq!(
                retry.identity().transaction,
                original.identity().transaction + 1
            );
            let response = Adu::new(retry.identity(), &[3, 2, 0, 70]).unwrap();
            let (header, payload) = response.as_bytes().split_at(4);
            next.write_all(header).await.unwrap();
            next.write_all(payload).await.unwrap();
        });
        assert_eq!(client.read::<1>(100, 843).await.unwrap(), [70]);
        peer.await.unwrap();
    }

    /// Check that a reply for the wrong transaction invalidates its connection.
    #[tokio::test]
    async fn wrong_transaction_is_rejected_without_reusing_its_stream() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut client = GxClient::new(
            listener.local_addr().unwrap(),
            Duration::from_secs(1),
            false,
        );
        let peer = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            let original = receive_request(&mut first).await;
            let bad = Adu::new(
                Identity {
                    transaction: 99,
                    ..original.identity()
                },
                &[3, 2, 0, 99],
            )
            .unwrap();
            first.write_all(bad.as_bytes()).await.unwrap();
            let mut buffer = [0];
            assert_eq!(first.read(&mut buffer).await.unwrap(), 0);
            let (mut next, _) = listener.accept().await.unwrap();
            let request = receive_request(&mut next).await;
            let response = Adu::new(request.identity(), &[3, 2, 0, 71]).unwrap();
            next.write_all(response.as_bytes()).await.unwrap();
        });
        assert!(matches!(
            client.read::<1>(100, 843).await,
            Err(GxError::Protocol(ReadError::Frame(
                FramingError::Transaction
            )))
        ));
        assert_eq!(client.read::<1>(100, 843).await.unwrap(), [71]);
        peer.await.unwrap();
    }
}
