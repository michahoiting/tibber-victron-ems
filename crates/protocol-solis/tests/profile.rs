//! Replay Solis register requests against the portable register bank.
//!
//! The test inputs include community-observed reads and locally built sessions.
//! Each row gives a request and its expected response. The expected
//! response describes the simulator.
//!
//! # Example
//!
//! Replay the model read for each profile. The single-phase profile returns
//! 2030 and the three-phase profile returns 2050. A stored test target does
//! not change the reported dispatch capability.

use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};
use tibber_victron_ems_protocol_modbus::{Adu, Exception, Identity, RegisterTable, respond};
use tibber_victron_ems_protocol_solis::{DispatchRegisters, Profile, SolisRegisterBank, Telemetry};

const ID: Identity = Identity {
    transaction: 123,
    unit: 1,
};

/// Create a representative telemetry observation for a profile test.
fn sample() -> Telemetry {
    Telemetry {
        observed_second: 10,
        soc: StateOfCharge::from_percent(75),
        battery_power: Some(BatteryPower::from_watts(2500)),
        grid_watts: Some(800),
        pv_watts: Some(2000),
        load_watts: Some(300),
        battery_voltage_centivolts: None,
        battery_soh_percent: None,
        lifetime_pv_kwh: None,
    }
}

/// Submit a read to the profile and return the encoded words.
fn read(bank: &mut SolisRegisterBank, function: u8, address: u16, count: u16) -> Adu {
    let [ah, al] = address.to_be_bytes();
    let [ch, cl] = count.to_be_bytes();
    respond(&Adu::new(ID, &[function, ah, al, ch, cl]).unwrap(), bank)
}

/// Replay the captured poll sequence and compare the responses with the reviewed fixtures.
#[test]
fn observed_poll_requests_replay_against_reviewed_simulation_fixtures() {
    let mut bank = SolisRegisterBank::new(
        Profile::SinglePhase,
        1,
        "lab-01",
        10,
        DispatchRegisters::ReadOnly,
    )
    .unwrap();
    bank.update_telemetry(10, Some(sample()));
    for line in include_str!("observed-reads.csv").lines().skip(1) {
        let mut fields = line.split(',');
        let function = fields.next().unwrap().parse().unwrap();
        let address = fields.next().unwrap().parse().unwrap();
        let words = fields.next().unwrap().parse().unwrap();
        let expected = fields
            .next()
            .unwrap()
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        let response = read(&mut bank, function, address, words);
        assert_eq!(response.identity(), ID);
        assert_eq!(response.pdu(), expected, "register {address}, FC{function}");
        let diagnostic = bank.last_read().unwrap();
        assert_eq!(diagnostic.address, address);
        assert_eq!(
            diagnostic.table,
            if function == 3 {
                RegisterTable::Holding
            } else {
                RegisterTable::Input
            }
        );
        assert_eq!(
            diagnostic.result,
            if expected[0] & 0x80 == 0 {
                Ok(())
            } else {
                Err(Exception::IllegalAddress)
            }
        );
    }
}

/// Check that valid zero, missing data, old data, and future timestamps remain distinct.
#[test]
fn valid_zero_missing_stale_and_future_telemetry_are_distinct() {
    let mut bank = SolisRegisterBank::new(
        Profile::ThreePhase,
        1,
        "lab-02",
        10,
        DispatchRegisters::ReadOnly,
    )
    .unwrap();
    assert_eq!(read(&mut bank, 4, 35000, 1).pdu(), [4, 2, 0x08, 0x02]);
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [0x84, 11]);
    bank.update_telemetry(10, Some(sample()));
    assert_eq!(read(&mut bank, 4, 33149, 2).pdu(), [4, 4, 0, 0, 0x09, 0xC4]);
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [4, 2, 0, 75]);
    bank.update_telemetry(21, Some(sample()));
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [0x84, 11]);
    let zero = Telemetry {
        observed_second: 22,
        soc: StateOfCharge::from_percent(0),
        ..sample()
    };
    bank.update_telemetry(21, Some(zero));
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [0x84, 11]);
    bank.update_telemetry(22, Some(zero));
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [4, 2, 0, 0]);
    bank.update_telemetry(22, Some(Telemetry { soc: None, ..zero }));
    assert_eq!(read(&mut bank, 4, 33139, 1).pdu(), [0x84, 11]);
}

/// Check that protected fields and incomplete transactions cannot change a stored target.
#[test]
fn protected_fields_and_partial_transactions_never_replace_a_complete_target() {
    let complete = Adu::new(ID, &[16, 0xAC, 0x4A, 0, 2, 4, 0xFF, 0xFF, 0xFF, 0x06]).unwrap();
    let half = Adu::new(ID, &[6, 0xAC, 0x4A, 0, 1]).unwrap();
    let protected = Adu::new(ID, &[16, 0xAC, 0x4A, 0, 3, 6, 0, 0, 0, 2, 0, 0]).unwrap();
    let mut monitoring = SolisRegisterBank::new(
        Profile::SinglePhase,
        1,
        "lab-01",
        10,
        DispatchRegisters::ReadOnly,
    )
    .unwrap();
    assert_eq!(respond(&complete, &mut monitoring).pdu(), [0x90, 2]);
    let mut test = SolisRegisterBank::new(
        Profile::SinglePhase,
        1,
        "lab-01",
        10,
        DispatchRegisters::TestRegisterStorage,
    )
    .unwrap();
    let enable = Adu::new(ID, &[6, 0xAC, 0x44, 0, 1]).unwrap();
    assert_eq!(respond(&enable, &mut test).pdu(), enable.pdu());
    assert_eq!(read(&mut test, 3, 44100, 1).pdu(), [3, 2, 0, 1]);
    assert_eq!(respond(&complete, &mut test).pdu(), [16, 0xAC, 0x4A, 0, 2]);
    assert_eq!(test.stored_target_watts(), Some(-2500));
    assert_eq!(respond(&half, &mut test).pdu(), [0x86, 3]);
    assert_eq!(respond(&protected, &mut test).pdu(), [0x90, 2]);
    assert_eq!(test.stored_target_watts(), Some(-2500));
    assert_eq!(read(&mut test, 4, 34502, 3).pdu(), [4, 6, 0, 0, 0, 0, 0, 0]);
}

/// Exercise both profiles with synthetic bridge sessions and check their reported status.
#[test]
fn synthetic_bridge_sessions_preserve_truthful_status_in_both_profiles() {
    /// Convert the hexadecimal test fixture into request bytes.
    fn hex_bytes(hex: &str) -> Vec<u8> {
        let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
        assert!(remainder.is_empty(), "odd fixture byte count");
        pairs
            .iter()
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    /// Construct a test register bank for the selected profile.
    fn bank(profile: Profile, dispatch: DispatchRegisters) -> SolisRegisterBank {
        SolisRegisterBank::new(profile, ID.unit, "replay-01", 10, dispatch).unwrap()
    }

    let mut cases = [
        bank(Profile::SinglePhase, DispatchRegisters::ReadOnly),
        bank(Profile::ThreePhase, DispatchRegisters::ReadOnly),
        bank(Profile::SinglePhase, DispatchRegisters::TestRegisterStorage),
        bank(Profile::ThreePhase, DispatchRegisters::TestRegisterStorage),
    ];
    let mut previous_time = 0;
    for (index, line) in include_str!("synthetic-bridge-session.csv")
        .lines()
        .skip(1)
        .enumerate()
    {
        let mut fields = line.split(',');
        let elapsed: u64 = fields.next().unwrap().parse().unwrap();
        assert!(elapsed >= previous_time);
        previous_time = elapsed;
        let label = fields.next().unwrap();
        let identity = Identity {
            transaction: u16::try_from(index + 1).unwrap(),
            ..ID
        };
        let request = Adu::new(identity, &hex_bytes(fields.next().unwrap())).unwrap();
        for bank in &mut cases {
            bank.update_telemetry(sample().observed_second + elapsed, Some(sample()));
            let response = respond(&request, bank);
            assert_eq!(response.identity(), identity, "{label}");
            assert_eq!(response.pdu(), hex_bytes(fields.next().unwrap()), "{label}");
        }
        assert!(fields.next().is_none(), "{label}");
    }
    assert_eq!(
        cases.map(|bank| bank.stored_target_watts()),
        [None, None, Some(-2500), Some(-2500)]
    );
}
