//! Model a battery, solar generation, house load and grid exchange.
//!
//! The plant advances only when a caller supplies elapsed whole seconds.
//! It applies power limits, state-of-charge limits and conversion losses.
//! The simulated GX exposes selected plant values through read-only registers.
//!
//! # Example
//!
//! Set a charging target and advance the plant by one second. A positive
//! battery power increases stored energy. The grid power also includes the
//! house load, solar production and any conversion losses.

#![no_std]
#![forbid(unsafe_code)]
pub mod controlled;
pub mod dispatch;

use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};
use tibber_victron_ems_protocol_modbus::{Exception, RegisterTable, Registers, words::encode_i16};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GxFault {
    #[default]
    None,
    Timeout,
    Disconnect,
    UnavailableTelemetry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlantConfig {
    pub capacity_wh: u32,
    pub initial_soc: StateOfCharge,
    pub load_watts: u16,
    pub pv_watts: u16,
    pub max_charge_watts: u16,
    pub max_discharge_watts: u16,
    pub min_soc: StateOfCharge,
    pub max_soc: StateOfCharge,
    /// One-way conversion efficiency. 1000 is lossless.
    pub efficiency_per_mille: u16,
}

impl Default for PlantConfig {
    /// Create the standard deterministic plant configuration.
    fn default() -> Self {
        Self {
            capacity_wh: 10_000,
            initial_soc: StateOfCharge::from_percent(50).unwrap(),
            load_watts: 800,
            pv_watts: 1_600,
            max_charge_watts: 3_000,
            max_discharge_watts: 3_000,
            min_soc: StateOfCharge::from_percent(10).unwrap(),
            max_soc: StateOfCharge::from_percent(95).unwrap(),
            efficiency_per_mille: 950,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    Capacity,
    Soc,
    Efficiency,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Telemetry {
    pub battery_power: BatteryPower,
    pub soc: StateOfCharge,
    pub grid_watts: i32,
    pub load_watts: u16,
    pub pv_watts: u16,
    pub loss_watts: u32,
    pub sample_second: u64,
}

pub struct Plant {
    config: PlantConfig,
    capacity_mws: u64,
    energy_mws: u64,
    target_watts: i32,
    measured_watts: i32,
    gx_fault: GxFault,
    second: u64,
}

impl Plant {
    /// Initialize a simulated plant from configuration and an initial battery state.
    pub fn new(config: PlantConfig) -> Result<Self, ConfigError> {
        if config.capacity_wh == 0 {
            return Err(ConfigError::Capacity);
        }
        let min = config.min_soc.percent();
        let max = config.max_soc.percent();
        if min >= max || !(min..=max).contains(&config.initial_soc.percent()) {
            return Err(ConfigError::Soc);
        }
        if !(1..=1000).contains(&config.efficiency_per_mille) {
            return Err(ConfigError::Efficiency);
        }
        let capacity_mws = u64::from(config.capacity_wh) * 3_600_000;
        Ok(Self {
            config,
            capacity_mws,
            energy_mws: capacity_mws * u64::from(config.initial_soc.percent()) / 100,
            target_watts: 0,
            measured_watts: 0,
            gx_fault: GxFault::None,
            second: 0,
        })
    }

    /// Set the requested battery power in watts with the simulator's charge and discharge
    /// sign convention.
    pub fn set_target(&mut self, target: BatteryPower) {
        self.target_watts = target.watts();
    }

    /// Set the net grid power target used by the simulated controller.
    pub fn set_grid_target(&mut self, grid_watts: i32) {
        let base = i64::from(self.config.load_watts) - i64::from(self.config.pv_watts);
        let ac = i64::from(grid_watts) - base;
        let efficiency = i64::from(self.config.efficiency_per_mille);
        let battery = if ac >= 0 {
            ac * efficiency / 1000
        } else {
            ac * 1000 / efficiency
        };
        self.target_watts = battery.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    }

    /// Update the site load and PV production for the next simulation step.
    pub fn set_environment(&mut self, load_watts: u16, pv_watts: u16) {
        self.config.load_watts = load_watts;
        self.config.pv_watts = pv_watts;
    }

    /// Update the simulated battery's dynamic charge and discharge limits.
    pub fn set_battery_limits(&mut self, charge_watts: u16, discharge_watts: u16) {
        self.config.max_charge_watts = charge_watts;
        self.config.max_discharge_watts = discharge_watts;
    }

    /// Inject a GX fault for tests of the telemetry and control paths.
    pub fn set_gx_fault(&mut self, fault: GxFault) {
        self.gx_fault = fault;
    }

    /// Return the configured GX fault.
    pub fn gx_fault(&self) -> GxFault {
        self.gx_fault
    }

    /// Advances a fixed, explicit number of seconds with the current inputs.
    pub fn advance(&mut self, seconds: u32) {
        if seconds == 0 {
            return;
        }
        let min = self.capacity_mws * u64::from(self.config.min_soc.percent()) / 100;
        let max = self.capacity_mws * u64::from(self.config.max_soc.percent()) / 100;
        let duration = u64::from(seconds) * 1_000;
        let remaining_in = (max - self.energy_mws) / duration;
        let remaining_out = (self.energy_mws - min) / duration;
        let charge = remaining_in.min(u64::from(self.config.max_charge_watts)) as i32;
        let discharge = remaining_out.min(u64::from(self.config.max_discharge_watts)) as i32;
        self.measured_watts = self.target_watts.clamp(-discharge, charge);
        let energy_delta = i64::from(self.measured_watts) * duration as i64;
        self.energy_mws = self.energy_mws.saturating_add_signed(energy_delta);
        self.second = self.second.saturating_add(u64::from(seconds));
    }

    /// Return the current plant telemetry for the simulated GX or Solis server.
    pub fn telemetry(&self) -> Telemetry {
        let efficiency = i32::from(self.config.efficiency_per_mille);
        let ac_watts = if self.measured_watts >= 0 {
            (self.measured_watts * 1000 + efficiency - 1) / efficiency
        } else {
            self.measured_watts * efficiency / 1000
        };
        let soc = (self.energy_mws * 100 / self.capacity_mws) as u8;
        Telemetry {
            battery_power: BatteryPower::from_watts(self.measured_watts),
            soc: StateOfCharge::from_percent(soc).expect("stored energy bounded by capacity"),
            grid_watts: i32::from(self.config.load_watts) - i32::from(self.config.pv_watts)
                + ac_watts,
            load_watts: self.config.load_watts,
            pv_watts: self.config.pv_watts,
            loss_watts: (ac_watts - self.measured_watts) as u32,
            sample_second: self.second,
        }
    }
}

/// Read-only simulation of a subset of GX system registers. The plant model is
/// controlled explicitly by the test harness and has no physical actuator.
pub struct SimulatedGxRegisters<'a>(pub &'a Plant);

impl Registers for SimulatedGxRegisters<'_> {
    /// Serve the simulated GX values in the requested register space.
    fn read_registers(
        &mut self,
        unit: u8,
        _: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception> {
        if unit != 100 || self.0.gx_fault() != GxFault::None {
            return Err(Exception::GatewayTargetUnavailable);
        }
        let sample = self.0.telemetry();
        for (offset, word) in words.iter_mut().enumerate() {
            let register = address
                .checked_add(offset as u16)
                .ok_or(Exception::IllegalAddress)?;
            let signed = |value| {
                i16::try_from(value)
                    .map(encode_i16)
                    .map_err(|_| Exception::ServerFailure)
            };
            *word = match register {
                817 => sample.load_watts,
                818 | 819 | 821 | 822 => 0, // Other phases absent in this synthetic GX.
                820 => signed(sample.grid_watts)?,
                840 => 520, // Fixed 52 V for the synthetic battery.
                841 => signed(sample.battery_power.watts() * 10 / 52)?,
                842 => signed(sample.battery_power.watts())?,
                843 => u16::from(sample.soc.percent()),
                844 => {
                    u16::from(sample.battery_power.is_charging())
                        + 2 * u16::from(sample.battery_power.is_discharging())
                }
                850 => sample.pv_watts,
                _ => return Err(Exception::IllegalAddress),
            };
        }
        Ok(())
    }

    /// Reject GX writes sent to the read-only simulation interface.
    fn write_registers(&mut self, _: u8, _: u16, _: &[u16]) -> Result<(), Exception> {
        Err(Exception::IllegalAddress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tibber_victron_ems_protocol_modbus::{Adu, Identity, respond};

    /// Check that the plant counts PV once and accounts for losses in each conversion
    /// direction.
    #[test]
    fn plant_counts_pv_once_and_accounts_for_conversion_losses() {
        let config = PlantConfig {
            load_watts: 800,
            pv_watts: 2000,
            efficiency_per_mille: 900,
            ..PlantConfig::default()
        };
        let mut plant = Plant::new(config).unwrap();
        plant.set_target(BatteryPower::from_watts(1800));
        plant.advance(3600);
        let sample = plant.telemetry();
        assert_eq!(
            (sample.soc.percent(), sample.grid_watts, sample.loss_watts),
            (68, 800, 200)
        );
        plant.set_target(BatteryPower::from_watts(-2000));
        plant.advance(3600);
        let sample = plant.telemetry();
        assert_eq!(
            (sample.soc.percent(), sample.grid_watts, sample.loss_watts),
            (48, -3000, 200)
        );
    }

    /// Check that simulated battery power respects state-of-charge and dynamic limits.
    #[test]
    fn clipping_respects_soc_and_dynamic_battery_limits() {
        let config = PlantConfig {
            capacity_wh: 1000,
            efficiency_per_mille: 1000,
            ..PlantConfig::default()
        };
        let mut plant = Plant::new(config).unwrap();
        plant.set_target(BatteryPower::from_watts(i32::MAX));
        plant.advance(3600);
        assert_eq!(plant.telemetry().soc.percent(), 95);
        assert_eq!(plant.telemetry().battery_power.watts(), 450);
        plant.advance(1);
        assert_eq!(plant.telemetry().battery_power.watts(), 0);

        plant.set_battery_limits(0, 150);
        plant.set_target(BatteryPower::from_watts(i32::MIN));
        plant.advance(3600);
        assert_eq!(plant.telemetry().soc.percent(), 80);
        assert_eq!(plant.telemetry().battery_power.watts(), -150);
        plant.set_battery_limits(0, 0);
        plant.advance(1);
        assert_eq!(plant.telemetry().battery_power.watts(), 0);
    }

    /// Check that the mock GX can report unavailable data and rejects writes.
    #[test]
    fn simulated_gx_reports_unavailable_samples_and_rejects_writes() {
        let mut plant = Plant::new(PlantConfig::default()).unwrap();
        plant.set_target(BatteryPower::from_watts(-800));
        plant.advance(1);
        let id = Identity {
            transaction: 7,
            unit: 100,
        };
        let read = Adu::new(id, &[3, 0x03, 0x4A, 0, 2]).unwrap();
        assert_eq!(
            &respond(&read, &mut SimulatedGxRegisters(&plant)).pdu()[..4],
            &[3, 4, 0xFC, 0xE0]
        );
        let write = Adu::new(id, &[6, 0x03, 0x4A, 0, 0]).unwrap();
        assert_eq!(
            respond(&write, &mut SimulatedGxRegisters(&plant)).pdu(),
            [0x86, 2]
        );
        plant.set_gx_fault(GxFault::UnavailableTelemetry);
        assert_eq!(
            respond(&read, &mut SimulatedGxRegisters(&plant)).pdu(),
            [0x83, 11]
        );
        assert_eq!(plant.telemetry().battery_power.watts(), -800);
    }
}
