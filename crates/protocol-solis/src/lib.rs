//! Versioned experimental Solis profile for isolated simulation.
#![no_std]
#![forbid(unsafe_code)]

use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};
use tibber_victron_ems_protocol_modbus::{
    Exception, RegisterTable, Registers,
    words::{decode_scaled_i32, encode_i32, encode_u32},
};

pub const PROFILE_VERSION: u8 = 1;
const IDENTITY_WORDS: usize = 15;
const DISPATCH_ENABLE: u16 = 44100;
const TARGET_FIRST: u16 = 44106;
const TARGET_LAST: u16 = 44107;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Profile {
    #[default]
    SinglePhase,
    ThreePhase,
}

impl Profile {
    pub const fn model(self) -> &'static str {
        match self {
            Self::SinglePhase => "Solis S6-EH1P",
            Self::ThreePhase => "Solis S6-EH3P",
        }
    }

    pub const fn code(self) -> u16 {
        match self {
            Self::SinglePhase => 2030,
            Self::ThreePhase => 2050,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchRegisters {
    Hidden,
    /// Allows explicitly experimental register storage with no actuation.
    TestOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Telemetry {
    pub observed_second: u64,
    pub soc: Option<StateOfCharge>,
    pub battery_power: Option<BatteryPower>,
    pub grid_watts: Option<i32>,
    pub pv_watts: Option<u32>,
    pub load_watts: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadDiagnostic {
    pub table: RegisterTable,
    pub address: u16,
    pub words: usize,
    pub result: Result<(), Exception>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    Unit,
    TestIdentifier,
    FreshnessLimit,
}

pub struct SimulationRegisters {
    profile: Profile,
    unit: u8,
    identity: [u8; IDENTITY_WORDS * 2],
    max_age_seconds: u64,
    now_seconds: u64,
    sample: Option<Telemetry>,
    dispatch: DispatchRegisters,
    stored_enable: bool,
    stored_target: Option<[u16; 2]>,
    last_read: Option<ReadDiagnostic>,
}

impl SimulationRegisters {
    /// Identifiers are local to the test and limited to letters, digits and hyphens.
    pub fn new(
        profile: Profile,
        unit: u8,
        test_identifier: &str,
        max_age_seconds: u64,
        dispatch: DispatchRegisters,
    ) -> Result<Self, ConfigError> {
        if !(1..=247).contains(&unit) {
            return Err(ConfigError::Unit);
        }
        let model = profile.model().as_bytes();
        let identifier = test_identifier.as_bytes();
        let mut identity = [0; IDENTITY_WORDS * 2];
        if identifier.is_empty()
            || model.len() + 1 + identifier.len() > identity.len()
            || !identifier
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            return Err(ConfigError::TestIdentifier);
        }
        if max_age_seconds == 0 {
            return Err(ConfigError::FreshnessLimit);
        }
        identity[..model.len()].copy_from_slice(model);
        let start = model.len() + 1;
        identity[start..start + identifier.len()].copy_from_slice(identifier);
        Ok(Self {
            profile,
            unit,
            identity,
            max_age_seconds,
            now_seconds: 0,
            sample: None,
            dispatch,
            stored_enable: false,
            stored_target: None,
            last_read: None,
        })
    }

    pub fn update_telemetry(&mut self, now_seconds: u64, sample: Option<Telemetry>) {
        self.now_seconds = now_seconds.max(self.now_seconds);
        self.sample = sample;
    }

    pub fn last_read(&self) -> Option<ReadDiagnostic> {
        self.last_read
    }

    pub fn stored_target_watts(&self) -> Option<i32> {
        self.stored_target
            .and_then(|words| decode_scaled_i32(words, 10).ok())
    }

    fn fresh_telemetry(&self) -> Result<Telemetry, Exception> {
        self.sample
            .filter(|sample| {
                self.now_seconds
                    .checked_sub(sample.observed_second)
                    .is_some_and(|age| age <= self.max_age_seconds)
            })
            .ok_or(Exception::GatewayTargetUnavailable)
    }

    fn input_word(&self, address: u16) -> Result<u16, Exception> {
        match address {
            33004..=33018 => {
                let offset = usize::from(address - 33004) * 2;
                Ok(u16::from_be_bytes([
                    self.identity[offset],
                    self.identity[offset + 1],
                ]))
            }
            33057..=33058 => {
                let watts = self
                    .fresh_telemetry()?
                    .pv_watts
                    .ok_or(Exception::GatewayTargetUnavailable)?;
                Ok(encode_u32(watts)[usize::from(address - 33057)])
            }
            33139 => self
                .fresh_telemetry()?
                .soc
                .map(|soc| u16::from(soc.percent()))
                .ok_or(Exception::GatewayTargetUnavailable),
            33146..=33147 => {
                let watts = self
                    .fresh_telemetry()?
                    .load_watts
                    .ok_or(Exception::GatewayTargetUnavailable)?;
                Ok(encode_u32(watts)[usize::from(address - 33146)])
            }
            33149..=33150 => {
                let power = self
                    .fresh_telemetry()?
                    .battery_power
                    .ok_or(Exception::GatewayTargetUnavailable)?;
                Ok(encode_i32(power.watts())[usize::from(address - 33149)])
            }
            33263..=33264 => {
                let watts = self
                    .fresh_telemetry()?
                    .grid_watts
                    .ok_or(Exception::GatewayTargetUnavailable)?;
                let solis_watts = watts.checked_neg().ok_or(Exception::ServerFailure)?;
                Ok(encode_i32(solis_watts)[usize::from(address - 33263)])
            }
            // Zero here explicitly means "no declared capability", not missing telemetry.
            // TestOnly changes only the local holding bank. It never advertises live dispatch.
            34502..=34504 => Ok(0),
            35000 => Ok(self.profile.code()),
            _ => Err(Exception::IllegalAddress),
        }
    }

    fn holding_word(&self, address: u16) -> Result<u16, Exception> {
        if self.dispatch != DispatchRegisters::TestOnly {
            return Err(Exception::IllegalAddress);
        }
        match address {
            DISPATCH_ENABLE => Ok(u16::from(self.stored_enable)),
            TARGET_FIRST..=TARGET_LAST => self
                .stored_target
                .map(|words| words[usize::from(address - TARGET_FIRST)])
                .ok_or(Exception::GatewayTargetUnavailable),
            _ => Err(Exception::IllegalAddress),
        }
    }
}

impl Registers for SimulationRegisters {
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        let mut read = |this: &Self| {
            if unit != this.unit {
                return Err(Exception::GatewayTargetUnavailable);
            }
            for (offset, word) in words.iter_mut().enumerate() {
                let register = address
                    .checked_add(offset as u16)
                    .ok_or(Exception::IllegalAddress)?;
                *word = match table {
                    RegisterTable::Input => this.input_word(register)?,
                    RegisterTable::Holding => this.holding_word(register)?,
                };
            }
            Ok(())
        };
        let result = read(self);
        self.last_read = Some(ReadDiagnostic {
            table,
            address,
            words: words.len(),
            result,
        });
        result
    }

    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        if unit != self.unit {
            return Err(Exception::GatewayTargetUnavailable);
        }
        if self.dispatch != DispatchRegisters::TestOnly {
            return Err(Exception::IllegalAddress);
        }
        match (address, words) {
            (DISPATCH_ENABLE, [0 | 1]) => self.stored_enable = words[0] == 1,
            (DISPATCH_ENABLE, [_]) => return Err(Exception::IllegalValue),
            (TARGET_FIRST, [high, low]) => {
                let pair = [*high, *low];
                decode_scaled_i32(pair, 10).map_err(|_| Exception::IllegalValue)?;
                self.stored_target = Some(pair);
            }
            (TARGET_FIRST, [_]) => return Err(Exception::IllegalValue),
            _ => return Err(Exception::IllegalAddress),
        }
        Ok(())
    }
}
