//! Deterministic simulation of a synthetic dispatch lease and a virtual grid actuator.

use crate::{
    GxFault, Plant,
    dispatch::{
        SyntheticDispatch, SyntheticError, SyntheticProfile, SyntheticTarget, SyntheticWrite,
        WordOrder,
    },
};
use core::num::NonZeroU32;
use tibber_victron_ems_application::{
    GridLimits, SiteLimits,
    control::{Controller, Feedback, PowerLimits, Release, Target, Tuning},
    dispatch::{
        DispatchLimits, DispatchStatus, Health, ReleaseRequired, Renewal, Tick, WriteError,
    },
};
use tibber_victron_ems_domain::BatteryPower;
use tibber_victron_ems_protocol_modbus::Exception;

pub const LEASE_MS: u32 = 15_000;
pub const STEP_MS: u64 = 1000;
const ACTIVE: u16 = 9;
const STANDBY: u16 = 7;

pub struct ControlledDispatch {
    dispatch: SyntheticDispatch,
    controller: Controller,
    last_step_ms: u64,
    last_suspension: Option<Release>,
}

impl ControlledDispatch {
    pub fn new(plant: &Plant) -> Self {
        let plant = plant.config;
        let max_charge_watts = u32::from(plant.max_charge_watts);
        let max_discharge_watts = u32::from(plant.max_discharge_watts);
        let site = SiteLimits {
            max_charge_watts,
            max_discharge_watts,
            grid: GridLimits::AggregatePower {
                max_import_watts: 6000,
                max_export_watts: 6000,
            },
            min_charge_percent: plant.min_soc,
            max_charge_percent: plant.max_soc,
        };
        let tuning = Tuning {
            proportional_per_mille: 350,
            integral_per_mille: 175,
            max_correction_watts: 600,
            slew_watts_per_second: 750,
            max_sample_age_ms: 10_000,
            max_step_ms: STEP_MS as u32,
            pv_reserve_watts: 50,
            min_discharge_efficiency_per_mille: plant.efficiency_per_mille,
        };
        let profile = SyntheticProfile {
            word_order: WordOrder::HighWordFirst,
            watts_per_unit: NonZeroU32::MIN,
            active_mode: ACTIVE,
            standby_mode: STANDBY,
            grid_allowed_flags: 0x11,
            pv_only_flags: 0x22,
        };
        let limits = DispatchLimits::new(
            max_charge_watts,
            max_discharge_watts,
            LEASE_MS,
            Renewal::CompleteCommandOnly,
        )
        .expect("fixed synthetic lease");
        Self {
            dispatch: SyntheticDispatch::new(profile, limits, Tick::from_wrapping_millis(0))
                .expect("distinct synthetic profile codes"),
            controller: Controller::new(site, tuning)
                .expect("validated plant limits and fixed tuning"),
            last_step_ms: 0,
            last_suspension: None,
        }
    }

    fn release(&mut self, plant: &mut Plant) {
        self.controller.reset();
        self.last_suspension = None;
        plant.set_target(BatteryPower::from_watts(0));
        plant.measured_watts = 0;
    }

    /// Drive watchdog deadlines from monotonic wall time. A delayed scheduler
    /// releases first when expired and does not replay a backlog of setpoints.
    pub fn tick(&mut self, now_ms: u64, plant: &mut Plant) -> Option<ReleaseRequired> {
        let now = Tick::from_wrapping_millis(now_ms as u32);
        let elapsed = now_ms.checked_sub(self.last_step_ms);
        let health = if elapsed.is_none() || elapsed.is_some_and(|ms| ms > 10_000) {
            Health::InternalFailure
        } else if plant.gx_fault() != GxFault::None {
            Health::GxUnavailable
        } else {
            Health::Healthy
        };
        let release = self.dispatch.watchdog_tick(now, health);
        if release.is_some() {
            self.release(plant);
        }
        if elapsed.is_none_or(|elapsed| elapsed < STEP_MS) {
            return release;
        }
        self.last_step_ms = now_ms;
        plant.advance(1);
        if let DispatchStatus::Active {
            target,
            grid_charging,
            ..
        } = self.dispatch.status(now)
        {
            let sample = plant.telemetry();
            let result = self.controller.step(
                Target {
                    battery: target,
                    grid_charging,
                },
                Some(Feedback {
                    load_watts: sample.load_watts.into(),
                    pv_watts: sample.pv_watts.into(),
                    battery_power: sample.battery_power,
                    grid_watts: sample.grid_watts,
                    soc: sample.soc,
                    age_ms: 0,
                    bms: PowerLimits {
                        charge_watts: plant.config.max_charge_watts.into(),
                        discharge_watts: plant.config.max_discharge_watts.into(),
                    },
                    inverter: PowerLimits {
                        charge_watts: 3000,
                        discharge_watts: 3000,
                    },
                }),
                STEP_MS as u32,
            );
            match result {
                Ok(command) => {
                    self.last_suspension = None;
                    plant.set_grid_target(command.grid_watts);
                }
                Err(reason) => {
                    self.release(plant);
                    self.last_suspension = Some(reason);
                    if reason == Release::BadFeedback {
                        return self.dispatch.watchdog_tick(now, Health::InternalFailure);
                    }
                }
            }
        }
        release
    }

    pub fn suspension(&self) -> Option<Release> {
        self.last_suspension
    }

    /// Only the explicitly selected closed-loop fixture calls this address map.
    pub fn write_registers(
        &mut self,
        now_ms: u64,
        plant: &mut Plant,
        unit: u8,
        address: u16,
        words: &[u16],
    ) -> Result<(), Exception> {
        if unit != 1 {
            return Err(Exception::GatewayTargetUnavailable);
        }
        let write = match (address, words) {
            (44100, [0]) => SyntheticWrite::Disable,
            (44100, [1]) => SyntheticWrite::Enable,
            (44105, [STANDBY, 0, 0, 0]) => SyntheticWrite::Standby { mode: STANDBY },
            (44105, [mode, high, low, flags]) => SyntheticWrite::Commit {
                mode: *mode,
                flags: *flags,
                target: SyntheticTarget::Complete([*high, *low]),
                lease_ms: LEASE_MS,
            },
            (44100, [_]) => return Err(Exception::IllegalValue),
            _ => return Err(Exception::IllegalAddress),
        };
        let now = Tick::from_wrapping_millis(now_ms as u32);
        match self.dispatch.write(now, write) {
            Ok(Some(_)) => self.release(plant),
            Ok(None) => {}
            Err(SyntheticError::Dispatch(WriteError::TargetOutOfRange)) => {
                return Err(Exception::IllegalValue);
            }
            Err(SyntheticError::Dispatch(_)) => return Err(Exception::ServerFailure),
            Err(_) => return Err(Exception::IllegalValue),
        }
        Ok(())
    }
}
