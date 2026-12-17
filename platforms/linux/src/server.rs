use crate::config::Config;
use log::{debug, trace};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tibber_victron_ems_domain::BatteryPower;
use tibber_victron_ems_protocol_modbus::{Adu, MAX_ADU_BYTES, StreamDecoder, respond};
use tibber_victron_ems_protocol_solis::{DispatchRegisters, SimulationRegisters, Telemetry};
use tibber_victron_ems_simulator::{FakeGx, GxFault, Plant, PlantConfig};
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

pub struct Simulation {
    plant: Plant,
    solis: SimulationRegisters,
    started: std::time::Instant,
}

impl Simulation {
    pub fn new(config: &Config) -> io::Result<Self> {
        let mut plant = Plant::new(PlantConfig::default()).expect("built-in plant configuration");
        plant.set_gx_fault(config.fault);
        plant.set_target(BatteryPower::from_watts(config.target_watts));
        // Seed the first deterministic sample before serving any requests.
        plant.advance(1);
        let mode = if config.test_registers {
            DispatchRegisters::TestOnly
        } else {
            DispatchRegisters::Hidden
        };
        let solis = SimulationRegisters::new(config.profile, 1, &config.test_id, 10, mode)
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid Solis test configuration: {error:?}"),
                )
            })?;
        Ok(Self {
            plant,
            solis,
            started: std::time::Instant::now(),
        })
    }

    pub fn telemetry(&self) -> tibber_victron_ems_simulator::Telemetry {
        self.plant.telemetry()
    }

    fn respond(&mut self, endpoint: Endpoint, request: &Adu) -> Adu {
        let now = self.started.elapsed().as_secs().saturating_add(1);
        let elapsed = now.saturating_sub(self.telemetry().sample_second);
        self.plant.advance(elapsed.min(u64::from(u32::MAX)) as u32);
        if endpoint == Endpoint::Gx {
            return respond(request, &mut FakeGx(&self.plant));
        }
        let sample = self.telemetry();
        let telemetry = (self.plant.gx_fault() == GxFault::None).then_some(Telemetry {
            observed_second: sample.sample_second,
            soc: Some(sample.soc),
            battery_power: Some(sample.battery_power),
            grid_watts: Some(sample.grid_watts),
            pv_watts: Some(u32::from(sample.pv_watts)),
            load_watts: Some(u32::from(sample.load_watts)),
        });
        self.solis.update_telemetry(now, telemetry);
        respond(request, &mut self.solis)
    }
}

pub async fn handle_connections(
    listener: TcpListener,
    endpoint: Endpoint,
    simulation: Arc<Mutex<Simulation>>,
    slots: Arc<Semaphore>,
) -> io::Result<()> {
    loop {
        let (socket, _) = listener.accept().await?;
        let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else {
            debug!("Connection limit reached endpoint={endpoint:?}");
            drop(socket);
            continue;
        };
        let simulation = Arc::clone(&simulation);
        let fault = simulation
            .lock()
            .expect("simulation mutex")
            .plant
            .gx_fault();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) =
                handle_client(socket, endpoint, &simulation, fault, IO_TIMEOUT).await
            {
                debug!("Connection closed endpoint={endpoint:?}: {error}");
            }
        });
    }
}

async fn handle_client(
    mut socket: TcpStream,
    endpoint: Endpoint,
    simulation: &Mutex<Simulation>,
    fault: GxFault,
    time_limit: Duration,
) -> io::Result<()> {
    if endpoint == Endpoint::Gx && fault == GxFault::Disconnect {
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
            if endpoint == Endpoint::Gx && fault == GxFault::Timeout {
                debug!("Simulating a GX response timeout");
                sleep(time_limit).await;
                return Ok(());
            }
            let response = simulation
                .lock()
                .expect("simulation mutex")
                .respond(endpoint, &frame);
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
            trace!(
                "TCP response sent endpoint={endpoint:?} bytes={}",
                response.as_bytes().len()
            );
            // Do not renew a deadline for partial reads. A new complete ADU earns a new budget.
            deadline = Instant::now() + time_limit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::net::Ipv4Addr;
    use tibber_victron_ems_protocol_modbus::Identity;

    fn read_request(transaction: u16, unit: u8, function: u8, address: u16) -> Adu {
        let [hi, lo] = address.to_be_bytes();
        Adu::new(Identity { transaction, unit }, &[function, hi, lo, 0, 1]).unwrap()
    }

    async fn read_bytes<const N: usize>(socket: &mut TcpStream) -> [u8; N] {
        let mut bytes = [0; N];
        timeout(Duration::from_secs(2), socket.read_exact(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        bytes
    }

    #[test]
    fn simulated_dispatch_storage_does_not_change_the_fake_gx_battery() {
        let mut simulation = Simulation::new(&Config {
            test_registers: true,
            target_watts: 1200,
            ..Config::default()
        })
        .unwrap();
        let battery = read_request(1, 100, 3, 842);
        let before = simulation.respond(Endpoint::Gx, &battery);
        assert_eq!(before.pdu(), [3, 2, 0x04, 0xB0]);

        let identity = Identity {
            transaction: 2,
            unit: 1,
        };
        let write = Adu::new(identity, &[16, 0xAC, 0x4A, 0, 2, 4, 0xFF, 0xFF, 0xFF, 0x06]).unwrap();
        assert_eq!(
            simulation.respond(Endpoint::Solis, &write).pdu(),
            [16, 0xAC, 0x4A, 0, 2]
        );
        let target = Adu::new(identity, &[3, 0xAC, 0x4A, 0, 2]).unwrap();
        assert_eq!(
            simulation.respond(Endpoint::Solis, &target).pdu(),
            [3, 4, 0xFF, 0xFF, 0xFF, 0x06]
        );
        let status = read_request(3, 1, 4, 34504);
        assert_eq!(
            simulation.respond(Endpoint::Solis, &status).pdu(),
            [4, 2, 0, 0]
        );
        assert_eq!(
            simulation.respond(Endpoint::Gx, &battery).pdu(),
            before.pdu()
        );
    }

    #[tokio::test]
    async fn loopback_server_handles_parallel_clients_and_refuses_excess() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let simulation = Arc::new(Mutex::new(Simulation::new(&Config::default()).unwrap()));
        let server = tokio::spawn(handle_connections(
            listener,
            Endpoint::Solis,
            simulation,
            Arc::new(Semaphore::new(2)),
        ));
        let mut first = TcpStream::connect(address).await.unwrap();
        let mut second = TcpStream::connect(address).await.unwrap();

        let a = read_request(1, 1, 4, 35000);
        let b = read_request(2, 1, 4, 35000);
        let a_bytes = a.as_bytes();
        first.write_all(&a_bytes[..5]).await.unwrap();
        second.write_all(b.as_bytes()).await.unwrap();
        assert_eq!(
            read_bytes::<11>(&mut second).await,
            [0, 2, 0, 0, 0, 5, 1, 4, 2, 7, 238]
        );
        let mut excess = TcpStream::connect(address).await.unwrap();
        let result = timeout(Duration::from_secs(2), excess.read(&mut [0]))
            .await
            .unwrap();
        assert!(
            matches!(result, Ok(0))
                || result.is_err_and(|e| e.kind() == io::ErrorKind::ConnectionReset)
        );

        let mut combined = a_bytes[5..].to_vec();
        combined.extend_from_slice(b.as_bytes());
        first.write_all(&combined).await.unwrap();
        let replies = read_bytes::<22>(&mut first).await;
        assert_eq!(&replies[..2], &[0, 1]);
        assert_eq!(&replies[11..13], &[0, 2]);
        server.abort();
    }

    #[tokio::test]
    async fn fake_gx_transport_faults_are_injected_only_on_the_gx_socket() {
        for fault in [
            GxFault::Timeout,
            GxFault::Disconnect,
            GxFault::UnavailableTelemetry,
        ] {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let address = listener.local_addr().unwrap();
            let simulation = Mutex::new(
                Simulation::new(&Config {
                    fault,
                    ..Config::default()
                })
                .unwrap(),
            );
            let mut client = TcpStream::connect(address).await.unwrap();
            let (socket, _) = listener.accept().await.unwrap();
            if fault != GxFault::Disconnect {
                client
                    .write_all(read_request(42, 100, 3, 843).as_bytes())
                    .await
                    .unwrap();
            }
            let handler = handle_client(
                socket,
                Endpoint::Gx,
                &simulation,
                fault,
                Duration::from_millis(20),
            );
            let receive = async {
                if fault == GxFault::UnavailableTelemetry {
                    let bytes = read_bytes::<9>(&mut client).await;
                    assert_eq!(&bytes[7..], &[0x83, 11]);
                    drop(client);
                } else {
                    assert_eq!(
                        timeout(Duration::from_secs(2), client.read(&mut [0]))
                            .await
                            .unwrap()
                            .unwrap(),
                        0
                    );
                }
            };
            let (served, ()) = tokio::join!(handler, receive);
            served.unwrap();
        }
    }
}
