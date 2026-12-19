//! Serve Solis and fake GX requests over bounded TCP connections.
//!
//! Each accepted connection has a stream decoder. The request handler uses
//! the selected endpoint to expose registers from the shared simulator.
//! The optional simulator watchdog advances dispatch independently of client
//! requests.
//!
//! # Example
//!
//! Two client requests can arrive in one TCP read. The decoder returns one
//! complete request at a time. The server sends a separate reply for each
//! transaction and retains the connection.

use crate::config::Config;
use crate::modbus_log::{Direction, FrameLog};
use log::{debug, trace, warn};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{
    io,
    net::{IpAddr, Ipv4Addr},
};
use tibber_victron_ems_domain::BatteryPower;
use tibber_victron_ems_protocol_modbus::{
    Adu, Exception, MAX_ADU_BYTES, RegisterTable, Registers, StreamDecoder, respond,
};
use tibber_victron_ems_protocol_solis::{DispatchRegisters, SimulationRegisters, Telemetry};
use tibber_victron_ems_simulator::{
    FakeGx, GxFault, Plant, PlantConfig, controlled::ControlledDispatch,
};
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
    dispatch: Option<ControlledDispatch>,
    started: std::time::Instant,
}

impl Simulation {
    /// Create the simulator server state with its virtual register bank and plant clock.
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
        let dispatch = config
            .simulate_dispatch
            .then(|| ControlledDispatch::new(&plant));
        Ok(Self {
            plant,
            dispatch,
            solis,
            started: std::time::Instant::now(),
        })
    }

    /// Read the current simulated plant telemetry.
    pub fn telemetry(&self) -> tibber_victron_ems_simulator::Telemetry {
        self.plant.telemetry()
    }

    /// Process a request against the simulator bank and return a Modbus reply.
    fn respond(&mut self, endpoint: Endpoint, request: &Adu) -> Adu {
        let now_ms = self.elapsed_ms();
        self.respond_at(endpoint, request, now_ms)
    }

    /// Return the elapsed simulator time in milliseconds.
    fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    /// Advance the simulated plant and dispatch watchdog to the supplied time.
    fn tick_at(&mut self, now_ms: u64) {
        if let Some(dispatch) = self.dispatch.as_mut() {
            let previous = dispatch.suspension();
            if let Some(reason) = dispatch.tick(now_ms, &mut self.plant) {
                warn!("Simulated dispatch released reason={reason:?}");
            }
            if let Some(reason) = dispatch
                .suspension()
                .filter(|reason| Some(*reason) != previous)
            {
                warn!("Simulated dispatch suspended reason={reason:?}");
            }
        } else {
            let elapsed = (now_ms / 1000 + 1).saturating_sub(self.telemetry().sample_second);
            self.plant.advance(elapsed.min(u64::from(u32::MAX)) as u32);
        }
    }

    /// Apply a request at a known simulator time for repeatable scenarios.
    fn respond_at(&mut self, endpoint: Endpoint, request: &Adu, now_ms: u64) -> Adu {
        self.tick_at(now_ms);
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
            battery_voltage_centivolts: None,
            battery_soh_percent: None,
            lifetime_pv_kwh: None,
        });
        self.solis.update_telemetry(sample.sample_second, telemetry);
        if let Some(dispatch) = self.dispatch.as_mut() {
            respond(
                request,
                &mut SimulatedRegisters {
                    telemetry: &mut self.solis,
                    dispatch,
                    plant: &mut self.plant,
                    now_ms,
                },
            )
        } else {
            respond(request, &mut self.solis)
        }
    }
}

struct SimulatedRegisters<'a> {
    telemetry: &'a mut SimulationRegisters,
    dispatch: &'a mut ControlledDispatch,
    plant: &'a mut Plant,
    now_ms: u64,
}

impl Registers for SimulatedRegisters<'_> {
    /// Read a virtual register span from the selected simulation endpoint.
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        self.telemetry.read_registers(unit, table, address, words)
    }

    /// Handle a write according to the rules of the selected simulation endpoint.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        self.dispatch
            .write_registers(self.now_ms, self.plant, unit, address, words)
    }
}

/// Advance the watchdog independently of incoming TCP requests.
pub async fn run_watchdog(simulation: Arc<Mutex<Simulation>>) -> io::Result<()> {
    loop {
        sleep(Duration::from_millis(100)).await;
        let mut simulation = simulation.lock().expect("simulation mutex");
        let now = simulation.elapsed_ms();
        simulation.tick_at(now);
    }
}

/// Accept clients that meet the peer and connection limits.
pub async fn handle_connections(
    listener: TcpListener,
    endpoint: Endpoint,
    simulation: Arc<Mutex<Simulation>>,
    slots: Arc<Semaphore>,
    allowed_peer: Option<Ipv4Addr>,
    log_modbus_frames: bool,
) -> io::Result<()> {
    serve_endpoint(
        listener,
        endpoint,
        slots,
        allowed_peer,
        log_modbus_frames,
        move || {
            let simulation = Arc::clone(&simulation);
            let fault = if endpoint == Endpoint::Gx {
                simulation
                    .lock()
                    .expect("simulation mutex")
                    .plant
                    .gx_fault()
            } else {
                GxFault::None
            };
            (fault, move |request: &Adu| {
                simulation
                    .lock()
                    .expect("simulation mutex")
                    .respond(endpoint, request)
            })
        },
    )
    .await
}

/// Serve the chosen simulation endpoint on the bound listener.
pub async fn serve_endpoint<F, R>(
    listener: TcpListener,
    endpoint: Endpoint,
    slots: Arc<Semaphore>,
    allowed_peer: Option<Ipv4Addr>,
    log_modbus_frames: bool,
    new_handler: F,
) -> io::Result<()>
where
    F: Fn() -> (GxFault, R),
    R: FnMut(&Adu) -> Adu + Send + 'static,
{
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
async fn handle_client(
    mut socket: TcpStream,
    endpoint: Endpoint,
    fault: GxFault,
    time_limit: Duration,
    frames: &FrameLog,
    mut handler: impl FnMut(&Adu) -> Adu,
) -> io::Result<()> {
    if fault == GxFault::Disconnect {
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
            if fault == GxFault::Timeout {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use tibber_victron_ems_protocol_modbus::Identity;

    /// Read a complete frame in the integration test harness.
    fn read_request(transaction: u16, unit: u8, function: u8, address: u16) -> Adu {
        let [hi, lo] = address.to_be_bytes();
        Adu::new(Identity { transaction, unit }, &[function, hi, lo, 0, 1]).unwrap()
    }

    /// Build a single-register Modbus write for a test scenario.
    fn single_write(unit: u8, address: u16, value: u16) -> Adu {
        let [hi, lo] = address.to_be_bytes();
        let [vhi, vlo] = value.to_be_bytes();
        Adu::new(
            Identity {
                unit,
                transaction: 2,
            },
            &[6, hi, lo, vhi, vlo],
        )
        .unwrap()
    }

    /// Commit a simulated target using the Bridge write path.
    fn set_target(watts: i32, flags: u8) -> Adu {
        let [hi, lo] = 44105_u16.to_be_bytes();
        let [a, b, c, d] = watts.to_be_bytes();
        Adu::new(
            Identity {
                unit: 1,
                transaction: 3,
            },
            &[16, hi, lo, 0, 4, 8, 0, 9, a, b, c, d, 0, flags],
        )
        .unwrap()
    }

    /// Read simulated battery power for the chosen test time.
    fn battery_at(sim: &mut Simulation, ms: u64) -> i16 {
        let request = read_request(4, 100, 3, 842);
        let reply = sim.respond_at(Endpoint::Gx, &request, ms);
        assert_eq!(&reply.pdu()[..2], &[3, 2]);
        i16::from_be_bytes(reply.pdu()[2..4].try_into().unwrap())
    }

    /// Build a controlled simulation fixture for the Linux server tests.
    fn controlled_simulation() -> Simulation {
        Simulation::new(&Config {
            simulate_dispatch: true,
            ..Config::default()
        })
        .unwrap()
    }

    /// Check that simulated dispatch changes battery power and expires without incoming
    /// requests.
    #[test]
    fn modbus_dispatch_changes_fake_gx_battery_and_expires_without_requests() {
        let mut sim = controlled_simulation();
        let enable = single_write(1, 44100, 1);
        let target = set_target(1400, 0x11);
        assert_eq!(sim.respond_at(Endpoint::Solis, &target, 0).pdu(), [0x90, 4]);
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &enable, 0).as_bytes(),
            enable.as_bytes()
        );
        assert_eq!(sim.respond_at(Endpoint::Solis, &target, 0).pdu()[0], 16);
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &single_write(1, 44106, 3), 5)
                .pdu(),
            [0x86, 2]
        );
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &set_target(3100, 0x11), 10)
                .pdu(),
            [0x90, 3]
        );
        assert_eq!(
            sim.respond_at(Endpoint::Gx, &single_write(100, 842, 0), 10)
                .pdu(),
            [0x86, 2]
        );
        assert_eq!(battery_at(&mut sim, 1000), 0);
        let first = battery_at(&mut sim, 2000);
        assert!((1..=750).contains(&first));
        for ms in (3000..15_000).step_by(1000) {
            assert!(battery_at(&mut sim, ms) > 0);
        }
        // No request arrives at the exact deadline.
        sim.tick_at(15_000);
        assert_eq!(sim.telemetry().battery_power.watts(), 0);
        assert_eq!(battery_at(&mut sim, 16_000), 0);
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &set_target(-1400, 0x11), 16_000)
                .pdu()[0],
            16
        );
        for ms in [17_000, 18_000, 19_000] {
            sim.tick_at(ms);
        }
        assert!(battery_at(&mut sim, 19_000) < 0);
        let disable = single_write(1, 44100, 0);
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &disable, 19_100).as_bytes(),
            disable.as_bytes()
        );
        assert_eq!(battery_at(&mut sim, 19_100), 0);
    }

    /// Check that the closed-loop controller compensates for conversion loss and changes in
    /// load.
    #[test]
    fn closed_loop_compensates_losses_and_load_disturbances() {
        let mut sim = controlled_simulation();
        sim.respond_at(Endpoint::Solis, &single_write(1, 44100, 1), 0);
        let command = set_target(1200, 0x11);
        for second in 0..180 {
            let time = second * 1000;
            sim.tick_at(time);
            if second % 10 == 0 {
                assert_eq!(sim.respond_at(Endpoint::Solis, &command, time).pdu()[0], 16);
            }
            if second == 60 {
                assert!((sim.telemetry().battery_power.watts() - 1200).abs() <= 5);
                sim.plant.set_environment(1800, 500);
            }
            if second == 120 {
                assert!((sim.telemetry().battery_power.watts() - 1200).abs() <= 5);
                sim.plant.set_battery_limits(550, 1200);
            }
        }
        assert!((500..=550).contains(&battery_at(&mut sim, 179_000)));
    }

    /// Check that PV-only charging stops when the surplus disappears.
    #[test]
    fn pv_only_stops_charging_when_surplus_disappears() {
        let mut sim = controlled_simulation();
        sim.respond_at(Endpoint::Solis, &single_write(1, 44100, 1), 0);
        let command = set_target(1400, 0x22);
        assert_eq!(sim.respond_at(Endpoint::Solis, &command, 0).pdu()[0], 16);
        sim.tick_at(1000);
        assert!(battery_at(&mut sim, 2000) > 0);
        assert!(sim.telemetry().grid_watts <= -50);
        sim.plant.set_environment(800, 600);
        sim.tick_at(3000);
        assert_eq!(sim.telemetry().battery_power.watts(), 0);
        assert_eq!(sim.telemetry().grid_watts, 200);
        assert_eq!(battery_at(&mut sim, 4000), 0);
    }

    /// Check that dispatch stays released after a fault even when feedback recovers later
    /// in the day.
    #[test]
    fn day_long_run_stays_released_after_feedback_recovers() {
        for fault in [
            GxFault::Timeout,
            GxFault::Disconnect,
            GxFault::UnavailableTelemetry,
        ] {
            let mut sim = controlled_simulation();
            let enable = single_write(1, 44100, 1);
            let dispatch = set_target(1200, 0x11);
            sim.respond_at(Endpoint::Solis, &enable, 0);
            for second in 0..3600 {
                let ms = second * 1000;
                sim.tick_at(ms);
                if second % 10 == 0 {
                    assert_eq!(sim.respond_at(Endpoint::Solis, &dispatch, ms).pdu()[0], 16);
                }
            }
            assert!(sim.telemetry().soc.percent() > 50);
            assert!(sim.telemetry().battery_power.watts() > 0);
            sim.plant.set_gx_fault(fault);
            sim.tick_at(3_600_001);
            assert_eq!(sim.telemetry().battery_power.watts(), 0);
            let soc = sim.telemetry().soc;
            sim.plant.set_gx_fault(GxFault::None);
            for second in 3601..86_400 {
                let ms = second * 1000;
                sim.tick_at(ms);
                if second % 3600 == 0 {
                    assert_eq!(
                        sim.respond_at(Endpoint::Solis, &enable, ms).pdu(),
                        [0x86, 4]
                    );
                    assert_eq!(
                        sim.respond_at(Endpoint::Solis, &dispatch, ms).pdu(),
                        [0x90, 4]
                    );
                }
            }
            assert_eq!(battery_at(&mut sim, 86_400_000), 0);
            assert_eq!(sim.telemetry().soc, soc);
        }
    }

    /// Check that a missed scheduler window causes failure without replaying old commands.
    #[test]
    fn missed_scheduler_window_latches_failure_instead_of_replaying_commands() {
        let mut sim = controlled_simulation();
        sim.respond_at(Endpoint::Solis, &single_write(1, 44100, 1), 0);
        let command = set_target(1200, 0x11);
        sim.respond_at(Endpoint::Solis, &command, 0);
        sim.tick_at(1000);
        sim.tick_at(2000);
        assert!(sim.telemetry().battery_power.watts() > 0);
        sim.tick_at(13_000);
        assert_eq!(sim.telemetry().battery_power.watts(), 0);
        assert_eq!(
            sim.respond_at(Endpoint::Solis, &command, 13_001).pdu(),
            [0x90, 4]
        );
    }

    /// Read the bytes needed for the expected test response.
    async fn read_bytes<const N: usize>(socket: &mut TcpStream) -> [u8; N] {
        let mut bytes = [0; N];
        timeout(Duration::from_secs(2), socket.read_exact(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        bytes
    }

    /// Check that storing a virtual dispatch command alone cannot change battery power.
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

    /// Check simultaneous loopback clients and rejection when the connection limit is
    /// reached.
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
            None,
            false,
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

    /// Check that only the permitted Bridge peer can read the EH1P profile on the test
    /// listener.
    #[tokio::test]
    async fn bridge_test_rejects_other_peers_and_serves_eh1p_to_the_allowed_peer() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let allowed_ip = Ipv4Addr::new(127, 0, 0, 2);
        let simulation = Arc::new(Mutex::new(Simulation::new(&Config::default()).unwrap()));
        let server = tokio::spawn(handle_connections(
            listener,
            Endpoint::Solis,
            simulation,
            Arc::new(Semaphore::new(1)),
            Some(allowed_ip),
            false,
        ));

        let mut rejected = TcpStream::connect(address).await.unwrap();
        let result = timeout(Duration::from_secs(2), rejected.read(&mut [0]))
            .await
            .unwrap();
        assert!(
            matches!(result, Ok(0))
                || result.is_err_and(|e| e.kind() == io::ErrorKind::ConnectionReset)
        );

        let source = tokio::net::TcpSocket::new_v4().unwrap();
        source.bind((allowed_ip, 0).into()).unwrap();
        let mut allowed = source.connect(address).await.unwrap();
        let identity = read_request(1, 1, 4, 35000);
        allowed.write_all(identity.as_bytes()).await.unwrap();
        assert_eq!(
            read_bytes::<11>(&mut allowed).await,
            [0, 1, 0, 0, 0, 5, 1, 4, 2, 7, 238]
        );

        let enable = single_write(1, 44100, 1);
        allowed.write_all(enable.as_bytes()).await.unwrap();
        assert_eq!(
            read_bytes::<9>(&mut allowed).await,
            [0, 2, 0, 0, 0, 3, 1, 0x86, 2]
        );
        server.abort();
    }

    /// Check that injected GX transport faults affect only the GX endpoint.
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
            let frames = FrameLog::new(false, "fake-gx", &socket);
            let handler = handle_client(
                socket,
                Endpoint::Gx,
                fault,
                Duration::from_millis(20),
                &frames,
                |request| simulation.lock().unwrap().respond(Endpoint::Gx, request),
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
