//! Test the Linux gateway with local TCP clients and a GX register fixture.
//!
//! These tests use loopback sockets to exercise the network paths. A
//! separate dispatch fixture supplies measured power and an explicit clock to
//! test dispatch and release.
//!
//! # Example
//!
//! Replay the two recorded Bridge connection sequences. Verify the response
//! length for each requested block. Then send a write to the read-only
//! gateway and check that the GX fixture received only read requests.

use super::*;
use crate::gx_client::exchange_frame;
use std::num::NonZeroU32;
use tibber_victron_ems_adapter_victron::{
    actuator_test_support::{
        ActuatorTestEvidence, ActuatorTestTransport, ControlContract, NativeMode, SetpointSign,
        refresh::{
            AcTopology, ActuatorTestController, ControlPlan, Cycle, CycleResult, RefreshPolicy,
            ReleaseStatus, ResponseFeedback, StopReason,
        },
    },
    service::{Capability, GxFirmware, InverterEvidence, Kind, Operation, Service},
};
use tibber_victron_ems_application::{
    ArmEvidence, GridLimits, InverterProfile, SiteLimits,
    control::{Controller, Feedback, PowerLimits, Target, Tuning},
    dispatch::{DispatchLimits, DispatchStatus, Health, ReleaseRequired, Renewal, Tick},
};
use tibber_victron_ems_domain::StateOfCharge;
use tibber_victron_ems_linux_modbus::modbus_log::FrameLog;
use tibber_victron_ems_plant_simulator::dispatch::{TestDispatch, TestDispatchProfile, WordOrder};
use tibber_victron_ems_protocol_modbus::{
    Exception, Identity, RegisterTable, Registers,
    words::{encode_i32, encode_u32},
};
use tokio::net::TcpStream;

/// Build a gateway configuration that uses test endpoints and the selected profile.
fn config(gx: SocketAddr) -> GatewayConfig {
    GatewayConfig {
        gx,
        bind: Ipv4Addr::LOCALHOST,
        port: 0,
        peer: None,
        system: 100,
        pv_inverter: Some(20),
        battery: None,
        ac_pv_only: false,
        readback: Eh1pReadback::default(),
        log_modbus_frames: false,
    }
}

/// Build a Modbus TCP request frame for the supplied test payload.
fn adu(unit: u8, transaction: u16, pdu: &[u8]) -> Adu {
    Adu::new(Identity { unit, transaction }, pdu).unwrap()
}

/// Build a register read request used by the gateway tests.
fn read(address: u16, count: u8) -> Adu {
    let [hi, lo] = address.to_be_bytes();
    adu(1, address, &[4, hi, lo, 0, count])
}

/// Send one request to the gateway and decode the reply.
async fn bridge_exchange(socket: &mut TcpStream, request: Adu) -> Adu {
    let frames = FrameLog::new(false, "bridge-fixture", socket);
    timeout(
        Duration::from_secs(2),
        exchange_frame(socket, &request, &frames),
    )
    .await
    .unwrap()
    .unwrap()
}

/// Create a local socket address for a test listener.
async fn loopback() -> TcpListener {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap()
}

struct GxRegisterFixture {
    mode: u16,
    target_watts: i32,
    battery_watts: i16,
    fail_reads: bool,
    transactions: Vec<u8>,
}

impl GxRegisterFixture {
    /// Initialize the mock GX register state with deterministic values.
    fn new() -> Self {
        Self {
            mode: 1,
            target_watts: 0,
            battery_watts: -100,
            fail_reads: false,
            transactions: Vec::new(),
        }
    }

    /// Change the simulated measured response without changing the commanded value.
    fn set_measured_response(&mut self, battery_watts: i16) {
        self.battery_watts = battery_watts;
    }
}

impl Registers for GxRegisterFixture {
    /// Serve the GX observation or settings for a test read.
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        if self.fail_reads {
            return Err(Exception::GatewayTargetUnavailable);
        }
        assert_eq!(table, RegisterTable::Holding);
        let grid = encode_i32(200 + i32::from(self.battery_watts));
        let load = encode_u32(350);
        let direction = match self.battery_watts.cmp(&0) {
            std::cmp::Ordering::Less => 2,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        };
        let target = encode_i32(self.target_watts);
        match (unit, address, words.len()) {
            (100, 840, 5) => {
                words.copy_from_slice(&[520, 0, self.battery_watts as u16, 63, direction])
            }
            (100, 902, 12) => {
                words.copy_from_slice(&[load[0], load[1], 0, 0, 0, 0, grid[0], grid[1], 0, 0, 0, 0])
            }
            (100, 850, 1) => words[0] = 50,
            (225, 304, 1) => words[0] = 965,
            (20, 1046, 6) => words.copy_from_slice(&[0x12, 0x3456, 0, 100, 0, 0]),
            (20, 1058, 6) => words.copy_from_slice(&[0, 100, 0, 0, 0, 0]),
            (40, 4609, 3) => words.copy_from_slice(&[self.mode, target[0], target[1]]),
            _ => return Err(Exception::IllegalAddress),
        }
        Ok(())
    }

    /// Apply a mock GX write so the test can check settings readback.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        match (unit, address, words) {
            (40, 4609, [mode]) => self.mode = *mode,
            (40, 4610, [hi, lo]) => {
                self.target_watts =
                    tibber_victron_ems_protocol_modbus::words::decode_i32([*hi, *lo]);
            }
            _ => return Err(Exception::IllegalAddress),
        }
        Ok(())
    }
}

/// Run the mock GX service for a gateway integration test.
async fn start_gx_fixture() -> (
    SocketAddr,
    Arc<Mutex<GxRegisterFixture>>,
    tokio::task::JoinHandle<io::Result<()>>,
) {
    let listener = loopback().await;
    let address = listener.local_addr().unwrap();
    let fixture = Arc::new(Mutex::new(GxRegisterFixture::new()));
    let shared = Arc::clone(&fixture);
    let server = tokio::spawn(serve_endpoint(
        listener,
        Endpoint::Gx,
        Arc::new(Semaphore::new(4)),
        None,
        false,
        move || {
            let shared = Arc::clone(&shared);
            (ConnectionFault::None, move |request: &Adu| {
                let mut gx = shared.lock().unwrap();
                gx.transactions.push(request.pdu()[0]);
                respond(request, &mut *gx)
            })
        },
    ));
    (address, fixture, server)
}

/// Check that binding to the LAN requires a specific permitted peer.
#[test]
fn gateway_configuration_requires_an_explicit_peer_for_lan_listening() {
    let parse = |arguments: &[&str]| {
        GatewayConfig::parse(
            ["--gx-address", "192.168.10.11:502"]
                .into_iter()
                .chain(arguments.iter().copied())
                .map(str::to_string),
        )
    };
    let local = parse(&[]).unwrap().unwrap();
    assert!(local.bind.is_loopback());
    assert!(local.peer.is_none());
    assert!(parse(&["--solis-bind", "192.168.10.12"]).is_err());
    assert!(parse(&["--solis-bind", "0.0.0.0", "--bridge-peer", "192.168.10.13"]).is_err());
    assert!(
        parse(&[
            "--solis-bind",
            "192.168.10.12",
            "--bridge-peer",
            "192.168.10.13"
        ])
        .is_ok()
    );
    assert!(parse(&["--simulate-dispatch"]).is_err());
}

/// Check response completeness for every reviewed EH1P onboarding read.
#[tokio::test]
async fn gateway_replays_all_eh1p_onboarding_reads_with_complete_responses() {
    let (gx, fixture, gx_server) = start_gx_fixture().await;
    let listener = loopback().await;
    let solis = listener.local_addr().unwrap();
    let mut config = config(gx);
    config.battery = Some(225);
    config.ac_pv_only = true;
    config.readback = Eh1pReadback {
        min_soc_percent: StateOfCharge::from_percent(10),
        max_soc_percent: StateOfCharge::from_percent(100),
        rated_apparent_power_10va: Some(600),
        battery_capacity_ah: Some(314),
    };
    let server = tokio::spawn(run_bound(config, listener));
    let mut identification = TcpStream::connect(solis).await.unwrap();
    let model = bridge_exchange(&mut identification, adu(1, 1, &[4, 0x88, 0xb8, 0, 1])).await;
    assert_eq!(model.pdu(), [4, 2, 7, 238]);
    let identity = bridge_exchange(&mut identification, adu(1, 2, &[4, 0x80, 0xec, 0, 15])).await;
    assert_eq!(&identity.pdu()[..2], &[4, 30]);
    let text = b"Solis S6-EH1P linux-gateway";
    let mut padded = [0; 32];
    padded[..text.len()].copy_from_slice(text);
    assert_eq!(&identity.pdu()[2..], &padded[..30]);
    drop(identification);

    let mut bridge = TcpStream::connect(solis).await.unwrap();
    let requests = [
        (4, 33000_u16, 20_u8),
        (4, 33067, 3),
        (4, 34502, 2),
        (4, 35000, 1),
        (3, 43010, 15),
        (3, 43052, 23),
        (3, 43110, 9),
        (3, 43140, 1),
        (3, 43384, 1),
        (3, 43483, 6),
    ];
    for (index, (function, address, count)) in requests.into_iter().enumerate() {
        let [hi, lo] = address.to_be_bytes();
        let request = adu(1, index as u16 + 1, &[function, hi, lo, 0, count]);
        let id = request.identity();
        let response = bridge_exchange(&mut bridge, request).await;
        assert_eq!(response.identity(), id);
        let pdu = response.pdu();
        assert_eq!(&pdu[..2], &[function, count * 2], "address {address}");
        assert_eq!(pdu.len(), 2 + usize::from(count) * 2);
        let words = pdu[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .collect::<Vec<_>>();
        match address {
            33000 => {
                assert_eq!(&words[..4], &[0, 0x0F, 0x4F, 0]);
                assert_eq!(&pdu[10..42], &padded);
            }
            33067 => assert_eq!(words, [600, 0, 0x03]),
            35000 => assert_eq!(words, [2030]),
            43010 => {
                assert_eq!(&words[..2], &[100, 10]);
                assert_eq!(words[9], 314);
                assert!(
                    words[2..9]
                        .iter()
                        .chain(&words[10..])
                        .all(|word| *word == 0)
                );
            }
            43384 => assert_eq!(words, [1]),
            _ => assert!(words.iter().all(|word| *word == 0)),
        }
    }

    wait_for_soc(&mut bridge, &[4, 2, 0, 63]).await;
    for (address, count, expected) in [
        (33021, 1, vec![4, 2, 0, 0xA2]),
        (33029, 2, vec![4, 4, 0, 0, 46, 155]),
        (33035, 1, vec![4, 2, 0, 0]),
        (33121, 1, vec![4, 2, 0, 0]),
        (33135, 1, vec![4, 2, 0, 1]),
        (33140, 2, vec![4, 4, 0, 97, 0x14, 0x50]),
        (33020, 1, vec![0x84, 2]),
    ] {
        assert_eq!(
            bridge_exchange(&mut bridge, read(address, count))
                .await
                .pdu(),
            expected,
            "address {address}"
        );
    }
    assert_eq!(
        bridge_exchange(&mut bridge, adu(1, 90, &[6, 0xa8, 0x02, 0, 1]))
            .await
            .pdu(),
        [0x86, 2]
    );
    assert!(
        fixture
            .lock()
            .unwrap()
            .transactions
            .iter()
            .all(|function| *function == 3)
    );
    server.abort();
    gx_server.abort();
}

/// Check that startup serves GX telemetry and rejects active dispatch before authorization.
#[tokio::test]
async fn gateway_serves_gx_telemetry_and_rejects_writes_at_startup() {
    let (gx, fixture, gx_server) = start_gx_fixture().await;
    let listener = loopback().await;
    let solis = listener.local_addr().unwrap();
    let server = tokio::spawn(run_bound(config(gx), listener));
    let mut bridge = TcpStream::connect(solis).await.unwrap();
    let enable = adu(1, 10, &[6, 0xac, 0x44, 0, 1]);
    let target = adu(
        1,
        11,
        &[16, 0xac, 0x49, 0, 4, 8, 0, 9, 0, 0, 2, 188, 0, 0x11],
    );
    assert_eq!(
        bridge_exchange(&mut bridge, read(35000, 1)).await.pdu(),
        [4, 2, 7, 238]
    );
    assert_eq!(bridge_exchange(&mut bridge, enable).await.pdu(), [0x86, 2]);
    assert_eq!(bridge_exchange(&mut bridge, target).await.pdu(), [0x90, 2]);
    assert_eq!(
        bridge_exchange(&mut bridge, read(34502, 3)).await.pdu(),
        [4, 6, 0, 0, 0, 0, 0, 0]
    );
    wait_for_soc(&mut bridge, &[4, 2, 0, 63]).await;
    assert_eq!(
        bridge_exchange(&mut bridge, read(33149, 2)).await.pdu(),
        [4, 4, 255, 255, 255, 156]
    );
    assert_eq!(
        bridge_exchange(&mut bridge, read(33263, 2)).await.pdu(),
        [4, 4, 255, 255, 255, 156]
    );
    assert_eq!(
        bridge_exchange(&mut bridge, read(33057, 2)).await.pdu(),
        [4, 4, 0, 0, 0, 150]
    );
    for address in [33029, 33140] {
        assert_eq!(
            bridge_exchange(&mut bridge, read(address, 1)).await.pdu(),
            [0x84, 0x0b]
        );
    }
    fixture.lock().unwrap().fail_reads = true;
    wait_for_soc(&mut bridge, &[0x84, 0x0b]).await;
    {
        let gx = fixture.lock().unwrap();
        assert!(!gx.transactions.is_empty());
        assert!(gx.transactions.iter().all(|function| *function == 3));
        assert_eq!(gx.mode, 1);
    }
    server.abort();
    gx_server.abort();
}

/// Wait for a state-of-charge read to show that polling reached the mock GX.
async fn wait_for_soc(bridge: &mut TcpStream, expected: &[u8]) {
    timeout(Duration::from_secs(5), async {
        loop {
            if bridge_exchange(bridge, read(33139, 1)).await.pdu() == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

/// Check that the gateway reports both missing initial data and aged data as unavailable.
#[test]
fn stale_and_uninitialized_data_are_unavailable() {
    let mut gateway = GatewayRegisters::new(Eh1pReadback::default());
    assert_eq!(gateway.respond(&read(33139, 1), 0).pdu(), [0x84, 0x0b]);
    gateway.latest = Some(Telemetry {
        observed_second: 2,
        soc: StateOfCharge::from_percent(63),
        battery_power: None,
        grid_watts: None,
        pv_watts: None,
        load_watts: None,
        battery_voltage_centivolts: None,
        battery_soh_percent: None,
        lifetime_pv_kwh: None,
    });
    assert_eq!(gateway.respond(&read(33139, 1), 12).pdu(), [4, 2, 0, 63]);
    assert_eq!(gateway.respond(&read(33139, 1), 13).pdu(), [0x84, 0x0b]);
    assert_eq!(gateway.respond(&read(35000, 1), 13).pdu(), [4, 2, 7, 238]);
}

struct DispatchTestRegisters {
    gateway: GatewayRegisters,
    dispatch: TestDispatch,
    now_ms: u64,
}

impl Registers for DispatchTestRegisters {
    /// Provide register data for the dispatch integration fixture.
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        self.gateway.refresh(self.now_ms / 1000);
        self.gateway
            .solis
            .read_registers(unit, table, address, words)
    }

    /// Accept mock register writes for the dispatch integration fixture.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        self.dispatch
            .write_registers(tick(self.now_ms), unit, address, words, 6000)
            .map(|_| ())
    }
}

/// Build the test dispatch clock value.
fn tick(ms: u64) -> Tick {
    Tick::from_wrapping_millis(ms as u32)
}

/// The write exchange links only the loopback GX fixture to the existing mock actuator.
struct LoopbackActuatorTestTransport<'a> {
    runtime: &'a tokio::runtime::Runtime,
    socket: TcpStream,
}

impl ActuatorTestTransport for LoopbackActuatorTestTransport<'_> {
    type Error = GxError;

    /// Exchange actuator frames against the test server.
    fn exchange(&mut self, request: &Adu) -> Result<Adu, Self::Error> {
        let frames = FrameLog::new(false, "lab-gx", &self.socket);
        self.runtime.block_on(async {
            timeout(
                Duration::from_secs(2),
                exchange_frame(&mut self.socket, request, &frames),
            )
            .await
            .map_err(|_| GxError::Timeout)?
        })
    }
}

const TOPOLOGY: AcTopology = AcTopology {
    connected_units: 1,
    connected_phases: 1,
    membership_revision: 1,
};

/// Provide the verified contract used by the mock actuator.
fn test_control_contract() -> ControlContract<'static> {
    let multi = Service {
        kind: Kind::Multi,
        device_instance: 40,
    };
    let mut device = InverterEvidence::from_snapshot(
        Kind::Multi,
        Some(40),
        &[multi],
        Some("lab"),
        measured(1, 0),
    );
    for operation in &mut device.operations {
        if matches!(operation.operation, Operation::Mode | Operation::AcSetpoint) {
            operation.status = Capability::Readable;
        }
    }
    ControlContract::for_test(
        &device,
        &[multi],
        ActuatorTestEvidence {
            gx_firmware: GxFirmware {
                major: 3,
                minor_encoded: 0x60,
                beta: 0,
            },
            ac_connected_units: 1,
            max_import_watts: 1500,
            max_export_watts: 800,
            setpoint_sign: SetpointSign::PositiveImport,
            native_mode: NativeMode::Optimized,
        },
    )
    .unwrap()
}

/// Build a plant observation that can confirm the commanded response.
fn measured<T>(value: T, ms: u64) -> Sample<T> {
    Sample {
        value: Some(value),
        sampled_ms: ms,
        quality: Quality::Observed,
    }
}

/// Evaluate one controlled cycle with the supplied inputs.
fn cycle<'a>(
    lab: &'a DispatchTestRegisters,
    controller: &mut Controller,
    sample: Telemetry,
) -> Cycle<'a> {
    let now = lab.now_ms;
    let battery = sample.battery_power.unwrap();
    let grid = sample.grid_watts.unwrap();
    let plan = match lab.dispatch.status(tick(now)) {
        DispatchStatus::Active {
            target,
            grid_charging,
            ..
        } => {
            let intent = Target {
                battery: target,
                grid_charging,
            };
            let limits = PowerLimits {
                charge_watts: 1200,
                discharge_watts: 1200,
            };
            let feedback = Feedback {
                load_watts: sample.load_watts.unwrap(),
                pv_watts: sample.pv_watts.unwrap(),
                battery_power: battery,
                grid_watts: grid,
                soc: sample.soc.unwrap(),
                age_ms: 0,
                bms: limits,
                inverter: limits,
            };
            let setpoint = controller.step(intent, Some(feedback), 1000).unwrap();
            measured(ControlPlan { intent, setpoint }, now)
        }
        _ => Sample::missing(now),
    };
    Cycle {
        now_ms: now,
        dispatch: lab.dispatch.dispatch(),
        plan,
        response: ResponseFeedback {
            topology: measured(TOPOLOGY, now),
            grid_import_watts: measured(grid, now),
            battery_power: measured(battery, now),
        },
    }
}

/// Check GX readback and controlled release when the Bridge stops sending commands.
#[tokio::test]
async fn lab_dispatch_tracks_native_gx_readback_and_releases_when_bridge_is_silent() {
    let (gx, fixture, gx_server) = start_gx_fixture().await;
    let solis_listener = loopback().await;
    let solis = solis_listener.local_addr().unwrap();
    let lab = Arc::new(Mutex::new(DispatchTestRegisters {
        gateway: GatewayRegisters::new(Eh1pReadback::default()),
        dispatch: TestDispatch::new(
            TestDispatchProfile {
                word_order: WordOrder::HighWordFirst,
                watts_per_unit: NonZeroU32::MIN,
                active_mode: 9,
                standby_mode: 7,
                grid_allowed_flags: 0x11,
                pv_only_flags: 0x22,
            },
            DispatchLimits::new(1200, 1200, 6000, Renewal::CompleteCommandOnly).unwrap(),
            tick(0),
        )
        .unwrap(),
        now_ms: 0,
    }));
    let server = {
        let lab = Arc::clone(&lab);
        tokio::spawn(serve_endpoint(
            solis_listener,
            Endpoint::Solis,
            Arc::new(Semaphore::new(1)),
            None,
            false,
            move || {
                let lab = Arc::clone(&lab);
                (ConnectionFault::None, move |request: &Adu| {
                    respond(request, &mut *lab.lock().unwrap())
                })
            },
        ))
    };
    let lab_fixture = Arc::clone(&fixture);
    tokio::task::spawn_blocking(move || exercise_lab(gx, solis, &lab, &lab_fixture))
        .await
        .unwrap();
    server.abort();
    gx_server.abort();
}

/// Run the simulated hardware and Bridge scenario used by the dispatch integration test.
fn exercise_lab(
    gx: SocketAddr,
    solis: SocketAddr,
    lab: &Mutex<DispatchTestRegisters>,
    fixture: &Mutex<GxRegisterFixture>,
) {
    assert!(gx.ip().is_loopback() && solis.ip().is_loopback());
    let runtime = crate::runtime().unwrap();
    let mut bridge = runtime.block_on(TcpStream::connect(solis)).unwrap();
    let exchange = LoopbackActuatorTestTransport {
        runtime: &runtime,
        socket: runtime.block_on(TcpStream::connect(gx)).unwrap(),
    };
    let config = config(gx);
    let mut client = runtime.block_on(async { GxClient::new(gx, Duration::from_secs(1), false) });
    let site = SiteLimits {
        max_charge_watts: 1200,
        max_discharge_watts: 1200,
        grid: GridLimits::AggregatePower {
            max_import_watts: 1500,
            max_export_watts: 800,
        },
        min_charge_percent: StateOfCharge::from_percent(10).unwrap(),
        max_charge_percent: StateOfCharge::from_percent(90).unwrap(),
    };
    let mut gate = SiteConfig {
        bridge_listen: Some(solis),
        gx_endpoint: Some(gx),
        site_limits: Some(site),
        inverter_profile: Some(InverterProfile::MultiRsSolar486000),
        physical_control_enabled: true,
        ..SiteConfig::default()
    }
    .start()
    .unwrap();
    assert!(!gate.permits_physical_write());
    assert!(fixture.lock().unwrap().transactions.is_empty());
    gate.arm(ArmEvidence {
        exclusive_owner: true,
        site_and_device_verified: true,
        healthy_verified_feedback: true,
        fallback_verified: true,
    })
    .unwrap();
    let mut controller = Controller::new(
        site,
        Tuning {
            proportional_per_mille: 0,
            integral_per_mille: 0,
            max_correction_watts: 0,
            slew_watts_per_second: 1500,
            max_sample_age_ms: 1000,
            max_step_ms: 1000,
            pv_reserve_watts: 50,
            min_discharge_efficiency_per_mille: 1000,
        },
    )
    .unwrap();
    let policy = RefreshPolicy::new(5000, 500, 300, 2000, 1000, 20, 20).unwrap();
    let mut control = ActuatorTestController::new(
        test_control_contract(),
        &mut gate,
        exchange,
        TOPOLOGY,
        policy,
    );
    runtime.block_on(async {
        let enable = adu(1, 1, &[6, 0xac, 0x44, 0, 1]);
        assert_eq!(
            bridge_exchange(&mut bridge, enable.clone()).await.pdu(),
            enable.pdu()
        );
        let target = adu(
            1,
            2,
            &[16, 0xac, 0x49, 0, 4, 8, 0, 9, 0, 0, 2, 188, 0, 0x11],
        );
        assert_eq!(
            bridge_exchange(&mut bridge, target).await.pdu(),
            [16, 0xac, 0x49, 0, 4]
        );
    });

    // These clock ticks proceed independently of the Bridge socket. There is no
    // real-time wait for the lease. The fixture injects measured power separately
    // from the write acknowledgment and settings readback.
    for now in [100, 1000, 5100, 6000, 6100] {
        if now == 1000 {
            fixture.lock().unwrap().set_measured_response(700);
        }
        let sample = runtime
            .block_on(read_telemetry(
                &mut client,
                &config,
                Duration::from_millis(now),
            ))
            .unwrap();
        let mut registers = lab.lock().unwrap();
        registers.now_ms = now;
        registers.gateway.latest = Some(sample);
        let release = registers.dispatch.watchdog_tick(tick(now), Health::Healthy);
        assert_eq!(
            release,
            (now == 6000).then_some(ReleaseRequired::LeaseExpired)
        );
        let cycle = cycle(&registers, &mut controller, sample);
        let result = if now == 100 {
            control.start(cycle)
        } else {
            control.tick(cycle)
        };
        assert!(
            matches!(
                (now, &result),
                (100, CycleResult::AwaitingResponse)
                    | (1000, CycleResult::Tracking)
                    | (5100, CycleResult::Refreshed)
                    | (
                        6000,
                        CycleResult::Stopped {
                            reason: StopReason::LeaseInactive,
                            release: ReleaseStatus::Confirmed,
                        }
                    )
                    | (6100, CycleResult::Inactive)
            ),
            "tick {now}: {result:?}",
        );
        drop(registers);
        if now == 1000 {
            let power = runtime.block_on(bridge_exchange(&mut bridge, read(33149, 2)));
            assert_eq!(power.pdu(), [4, 4, 0, 0, 2, 188]);
        }
    }
    drop(control);
    assert!(!gate.permits_physical_write());
    let gx = fixture.lock().unwrap();
    assert_eq!(gx.mode, 1);
    assert_eq!(gx.target_watts, 900);
    let writes: Vec<_> = gx
        .transactions
        .iter()
        .copied()
        .filter(|fc| *fc != 3)
        .collect();
    assert_eq!(writes, [16, 6, 16, 6]);
}
