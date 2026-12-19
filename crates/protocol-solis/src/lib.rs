//! Expose a candidate Solis register profile to a Modbus client.
//!
//! The register bank supplies inverter identity, measurements and selected
//! readbacks. Input and holding registers are separate tables. A sample has
//! an age limit. The bank distinguishes a missing sample from a valid zero.
//!
//! # Example
//!
//! A bridge can read address 35000 before a battery measurement is ready.
//! The single-phase profile returns model code 2030. A read of state of charge
//! at address 33139 returns an unavailable-data exception until the bank has
//! a fresh value.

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
    /// Return the model identification associated with this Solis profile.
    pub const fn model(self) -> &'static str {
        match self {
            Self::SinglePhase => "Solis S6-EH1P",
            Self::ThreePhase => "Solis S6-EH3P",
        }
    }

    /// Return the profile's numeric identification code.
    pub const fn code(self) -> u16 {
        match self {
            Self::SinglePhase => 2030,
            Self::ThreePhase => 2050,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchRegisters {
    ReadOnly,
    /// Allows explicitly experimental register storage with no actuation.
    TestRegisterStorage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Telemetry {
    pub observed_second: u64,
    pub soc: Option<StateOfCharge>,
    pub battery_power: Option<BatteryPower>,
    pub grid_watts: Option<i32>,
    pub pv_watts: Option<u32>,
    pub load_watts: Option<u32>,
    pub battery_voltage_centivolts: Option<u16>,
    pub battery_soh_percent: Option<u16>,
    pub lifetime_pv_kwh: Option<u32>,
}

/// Read-only settings exposed by the EH1P onboarding profile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Eh1pReadback {
    pub max_soc_percent: Option<StateOfCharge>,
    pub min_soc_percent: Option<StateOfCharge>,
    pub battery_capacity_ah: Option<u16>,
    pub rated_apparent_power_10va: Option<u16>,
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
    IdentitySuffix,
    FreshnessLimit,
}

pub struct SolisRegisterBank {
    profile: Profile,
    unit: u8,
    identity: [u8; IDENTITY_WORDS * 2],
    max_age_seconds: u64,
    now_seconds: u64,
    sample: Option<Telemetry>,
    dispatch: DispatchRegisters,
    eh1p_readback: Option<Eh1pReadback>,
    stored_enable: bool,
    stored_target: Option<[u16; 2]>,
    last_read: Option<ReadDiagnostic>,
}

impl SolisRegisterBank {
    /// Build the Solis register bank for either telemetry source. The identity suffix
    /// follows the model name and accepts only letters, digits, and hyphens.
    pub fn new(
        profile: Profile,
        unit: u8,
        identity_suffix: &str,
        max_age_seconds: u64,
        dispatch: DispatchRegisters,
    ) -> Result<Self, ConfigError> {
        if !(1..=247).contains(&unit) {
            return Err(ConfigError::Unit);
        }
        let model = profile.model().as_bytes();
        let identifier = identity_suffix.as_bytes();
        let mut identity = [0; IDENTITY_WORDS * 2];
        if identifier.is_empty()
            || model.len() + 1 + identifier.len() > identity.len()
            || !identifier
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            return Err(ConfigError::IdentitySuffix);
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
            eh1p_readback: None,
            stored_enable: false,
            stored_target: None,
            last_read: None,
        })
    }

    /// Enable onboarding responses for the single-phase candidate only.
    pub fn with_eh1p_readback(mut self, readback: Eh1pReadback) -> Self {
        if self.profile == Profile::SinglePhase {
            self.identity[self.profile.model().len()] = b' ';
            self.eh1p_readback = Some(readback);
        }
        self
    }

    /// Store a timestamped observation that the bridge can read through the selected
    /// profile.
    pub fn update_telemetry(&mut self, now_seconds: u64, sample: Option<Telemetry>) {
        self.now_seconds = now_seconds.max(self.now_seconds);
        self.sample = sample;
    }

    /// Report the last register read recorded for diagnostics.
    pub fn last_read(&self) -> Option<ReadDiagnostic> {
        self.last_read
    }

    /// Return the stored target in watts when a complete virtual write has provided one.
    pub fn stored_target_watts(&self) -> Option<i32> {
        self.stored_target
            .and_then(|words| decode_scaled_i32(words, 10).ok())
    }

    /// Return the latest telemetry only when its timestamp is within the allowed age.
    fn fresh_telemetry(&self) -> Result<Telemetry, Exception> {
        self.sample
            .filter(|sample| {
                self.now_seconds
                    .checked_sub(sample.observed_second)
                    .is_some_and(|age| age <= self.max_age_seconds)
            })
            .ok_or(Exception::GatewayTargetUnavailable)
    }

    /// Resolve a read-only register for the selected profile at the current time.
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
            // TestRegisterStorage changes only the local holding bank. It never advertises live dispatch.
            34502..=34504 => Ok(0),
            35000 => Ok(self.profile.code()),
            _ => self.eh1p_input_word(address),
        }
    }

    /// Resolve an EH1P input word from the profile metadata and available plant telemetry.
    fn eh1p_input_word(&self, address: u16) -> Result<u16, Exception> {
        let config = self.eh1p_readback.ok_or(Exception::IllegalAddress)?;
        let unavailable = Exception::GatewayTargetUnavailable;
        match address {
            // Synthetic firmware values initialized by the pinned Node-RED flow.
            33001 => Ok(0x0F), // DSP major
            33002 => Ok(0x4F), // HMI major
            33021 => Ok(0xA2), // DSP subversion
            33069 => Ok(0x03), // HMI subversion
            33000 | 33003 | 33019 | 33068 => Ok(0),
            33029..=33030 => {
                let kwh = self.fresh_telemetry()?.lifetime_pv_kwh.ok_or(unavailable)?;
                Ok(encode_u32(kwh)[usize::from(address - 33029)])
            }
            // Reference placeholders for absent daily energy and operating flags.
            33035 | 33121 => Ok(0),
            33067 => Ok(config.rated_apparent_power_10va.unwrap_or(0)),
            33135 => self
                .fresh_telemetry()?
                .battery_power
                .map(|power| u16::from(power.is_discharging()))
                .ok_or(unavailable),
            33140 => self
                .fresh_telemetry()?
                .battery_soh_percent
                .ok_or(unavailable),
            33141 => self
                .fresh_telemetry()?
                .battery_voltage_centivolts
                .ok_or(unavailable),
            _ => Err(Exception::IllegalAddress),
        }
    }

    /// Resolve a holding word using the selected readback policy.
    fn holding_word(&self, address: u16) -> Result<u16, Exception> {
        if let Some(config) = self.eh1p_readback {
            match address {
                43010 => {
                    return Ok(config
                        .max_soc_percent
                        .map_or(0, |soc| u16::from(soc.percent())));
                }
                43011 => {
                    return Ok(config
                        .min_soc_percent
                        .map_or(0, |soc| u16::from(soc.percent())));
                }
                43019 => return Ok(config.battery_capacity_ah.unwrap_or(0)),
                43384 => return Ok(1), // Single-phase Solis-compatible profile.
                // Match the reference fallback only inside the observed spans.
                // These words expose no settings or actuator capabilities.
                43012..=43018
                | 43020..=43024
                | 43052..=43074
                | 43110..=43118
                | 43140
                | 43483..=43488 => return Ok(0),
                _ => {}
            }
        }
        if self.dispatch != DispatchRegisters::TestRegisterStorage {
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

impl Registers for SolisRegisterBank {
    /// Read a complete span from the selected Solis register table. Apply the profile
    /// rules for unavailable data.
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

    /// Accept complete writes to explicitly enabled test-register storage. A stored target by itself
    /// has no physical effect.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
        if unit != self.unit {
            return Err(Exception::GatewayTargetUnavailable);
        }
        if self.dispatch != DispatchRegisters::TestRegisterStorage {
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
