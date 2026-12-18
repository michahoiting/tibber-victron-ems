//! Convert GX register words to measurements and assign data quality.
//!
//! A sample contains a value, a capture time and a quality. The caller can
//! distinguish a missing reading from a zero. This distinction matters for
//! power control and for battery management system (BMS) limits.
//!
//! # Example
//!
//! Read battery power and direction in the same block. When the GX reports
//! negative watts and charging direction, mark the power as inconsistent.
//! The caller can report it as unavailable instead of using it for control.

use crate::service::Kind;
use tibber_victron_ems_domain::{BatteryPower, StateOfCharge};
use tibber_victron_ems_victron_registers::{Numeric, lookup};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quality {
    Observed,
    Missing,
    Invalid,
    AmbiguousZero,
    Inconsistent,
    Stale,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sample<T> {
    pub value: Option<T>,
    pub sampled_ms: u64,
    pub quality: Quality,
}

impl<T: Copy> Sample<T> {
    /// Create a sample that carries its measured value and observation time.
    fn new(value: Option<T>, sampled_ms: u64, quality: Quality) -> Self {
        Self {
            value,
            sampled_ms,
            quality,
        }
    }

    /// Create a sample with no measured value. Keep the supplied capture time.
    pub fn missing(sampled_ms: u64) -> Self {
        Self::new(None, sampled_ms, Quality::Missing)
    }

    /// Recheck the sample against the current time and the maximum age in milliseconds.
    /// A future timestamp is invalid. An old sample with a value becomes stale.
    pub fn at(self, now_ms: u64, max_age_ms: u64) -> Self {
        let quality = match now_ms.checked_sub(self.sampled_ms) {
            None => Quality::Invalid,
            Some(age) if self.value.is_some() && age > max_age_ms => Quality::Stale,
            _ => self.quality,
        };
        Self { quality, ..self }
    }

    /// Return the value only when the sample still has observed quality after the age check.
    pub(crate) fn observed(self, now_ms: u64, max_age_ms: u64) -> Option<T> {
        (self.at(now_ms, max_age_ms).quality == Quality::Observed)
            .then_some(self.value)
            .flatten()
    }
}

pub struct Block<const N: usize> {
    start: u16,
    words: Option<[u16; N]>,
    pub sampled_ms: u64,
}

impl<const N: usize> Block<N> {
    /// Wrap a Modbus register block and its capture time. Use absent words for a failed read.
    pub const fn new(start: u16, words: Option<[u16; N]>, sampled_ms: u64) -> Self {
        Self {
            start,
            words,
            sampled_ms,
        }
    }

    /// Decode a value with the reviewed register type and scale. Return no value if the
    /// requested address is out of the block, the read failed, or the type does not match.
    fn decode<T: Numeric>(&self, kind: Kind, address: u16) -> Option<f64> {
        let mapping = lookup(kind.name(), address)?;
        let offset = usize::from(address.checked_sub(self.start)?);
        let words = self
            .words
            .as_ref()?
            .get(offset..offset + usize::from(mapping.words))?;
        let mut bytes = [0; 4];
        if words.len() > 2 {
            return None;
        }
        for (output, word) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(words) {
            *output = word.to_be_bytes();
        }
        mapping
            .numeric::<T>()
            .ok()?
            .decode(&bytes[..words.len() * 2])
            .ok()
    }

    /// Build a timestamped sample from the available reading.
    fn sample<T: Numeric, U: Copy>(
        &self,
        kind: Kind,
        address: u16,
        convert: impl FnOnce(f64) -> Option<U>,
    ) -> Sample<U> {
        if self.words.is_none() {
            return Sample::missing(self.sampled_ms);
        }
        let Some(raw) = self.decode::<T>(kind, address) else {
            return Sample::new(None, self.sampled_ms, Quality::Invalid);
        };
        match convert(raw) {
            None => Sample::new(None, self.sampled_ms, Quality::Invalid),
            Some(value) => Sample::new(
                Some(value),
                self.sampled_ms,
                if raw == 0.0 {
                    Quality::AmbiguousZero
                } else {
                    Quality::Observed
                },
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatteryDirection {
    Idle,
    Charging,
    Discharging,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemBattery {
    pub power: Sample<BatteryPower>,
    pub soc: Sample<StateOfCharge>,
    pub voltage_mv: Sample<u32>,
    pub direction: Sample<BatteryDirection>,
}

/// Decode voltage, power, state of charge, and direction from system registers 840–844.
/// If signed power and direction disagree, mark the power as inconsistent.
///
/// # Example
///
/// Decode the full block so the direction and power come from the same read.
/// A negative value paired with a charging direction gives inconsistent power.
/// The state of charge can still be valid because it comes from a separate word.
pub fn system_battery(block: &Block<5>) -> SystemBattery {
    let mut power = block.sample::<i16, _>(Kind::System, 842, |v| {
        Some(BatteryPower::from_watts(v as i32))
    });
    let direction = block.sample::<u16, _>(Kind::System, 844, |v| match v as u16 {
        0 => Some(BatteryDirection::Idle),
        1 => Some(BatteryDirection::Charging),
        2 => Some(BatteryDirection::Discharging),
        _ => None,
    });
    if let (Some(watts), Some(direction)) = (power.value, direction.value)
        && ((watts.is_charging() && direction != BatteryDirection::Charging)
            || (watts.is_discharging() && direction != BatteryDirection::Discharging))
    {
        power.quality = Quality::Inconsistent;
    } else if power.value.is_some() && direction.value.is_none() {
        power.quality = direction.quality;
    }
    SystemBattery {
        power,
        soc: block.sample::<u16, _>(Kind::System, 843, |v| {
            StateOfCharge::from_percent(u8::try_from(v as u16).ok()?)
        }),
        voltage_mv: block.sample::<u16, _>(Kind::System, 840, |v| {
            (v > 0.0).then_some((v * 1000.0 + 0.5) as u32)
        }),
        direction,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcTelemetry {
    pub load_watts: [Sample<u32>; 3],
    pub grid_import_watts: [Sample<i32>; 3],
}

impl AcTelemetry {
    /// Add the load readings across the measured phases.
    pub fn total_load_watts(&self) -> Sample<i64> {
        sum_phases(self.load_watts)
    }

    /// Add signed grid readings across the measured phases. Positive values mean import.
    pub fn total_grid_import_watts(&self) -> Sample<i64> {
        sum_phases(self.grid_import_watts)
    }
}

/// Add all three phase values. Preserve ambiguous-zero quality if any phase has it.
/// Return an unavailable total as soon as a phase lacks a usable reading.
fn sum_phases<T: Copy + Into<i64>>(phases: [Sample<T>; 3]) -> Sample<i64> {
    let sampled_ms = phases[0].sampled_ms;
    let mut total = 0;
    let mut quality = Quality::Observed;
    for phase in phases {
        match (phase.quality, phase.value) {
            (Quality::Observed | Quality::AmbiguousZero, Some(value)) => {
                total += value.into();
                if phase.quality == Quality::AmbiguousZero {
                    quality = Quality::AmbiguousZero;
                }
            }
            _ => return Sample::new(None, sampled_ms, phase.quality),
        }
    }
    Sample::new(Some(total), sampled_ms, quality)
}

/// Read the phase values from the system service.
pub fn system_ac(block: &Block<6>) -> AcTelemetry {
    AcTelemetry {
        load_watts: [817, 818, 819]
            .map(|address| block.sample::<u16, _>(Kind::System, address, |v| Some(v as u32))),
        grid_import_watts: [820, 821, 822]
            .map(|address| block.sample::<i16, _>(Kind::System, address, |v| Some(v as i32))),
    }
}

/// Read the wide phase values without truncating them to a single register.
pub fn system_ac_wide(block: &Block<12>) -> AcTelemetry {
    AcTelemetry {
        load_watts: [902, 904, 906]
            .map(|address| block.sample::<u32, _>(Kind::System, address, |v| Some(v as u32))),
        grid_import_watts: [908, 910, 912]
            .map(|address| block.sample::<i32, _>(Kind::System, address, |v| Some(v as i32))),
    }
}

/// Lifetime AC production from the three phase counters, in hundredths of a kWh.
pub fn ac_pv_lifetime_centi_kwh(words: [u16; 6]) -> Option<u64> {
    use tibber_victron_ems_protocol_modbus::words::decode_u32;
    words
        .as_chunks::<2>()
        .0
        .iter()
        .try_fold(0_u64, |sum, pair| {
            let count = decode_u32(*pair);
            (count != u32::MAX).then_some(sum + u64::from(count))
        })
}

/// State of health in whole percent, limited to the reported physical range.
pub fn battery_soh(block: &Block<1>) -> Sample<u16> {
    block.sample::<u16, _>(Kind::Battery, 304, |percent| {
        (0.0..=100.0)
            .contains(&percent)
            .then_some((percent + 0.5) as u16)
    })
}

/// Per-phase AC power from the selected PV inverter service, in L1–L3 order.
pub fn ac_pv_inverter_watts(block: &Block<6>) -> [Sample<u32>; 3] {
    [1058, 1060, 1062].map(|address| {
        block.sample::<u32, _>(Kind::PvInverter, address, |watts| Some(watts as u32))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PvTelemetry {
    /// GX system-wide DC PV total, including the integrated Multi RS.
    pub system_dc_watts: Sample<u16>,
    pub multi_watts: Sample<u16>,
    pub tracker_watts: [Sample<u16>; 4],
    /// Today's device-local yield, in whole watt-hours. This is not a lifetime counter.
    pub today_wh: Sample<u32>,
}

/// Read DC PV power from the GX system service.
pub fn system_dc_pv_watts(block: &Block<1>) -> Sample<u16> {
    block.sample::<u16, _>(Kind::System, 850, |watts| Some(watts as u16))
}

/// Decode the system DC PV value and separate Multi RS PV measurements.
pub fn pv(
    system: &Block<1>,
    multi: &Block<1>,
    trackers: &Block<4>,
    modes: &Block<4>,
    daily: &Block<1>,
) -> PvTelemetry {
    let mut tracker_watts = [4598, 4599, 4600, 4601]
        .map(|address| trackers.sample::<u16, _>(Kind::Multi, address, |v| Some(v as u16)));
    for (sample, address) in tracker_watts.iter_mut().zip(4605..=4608) {
        let mode = modes.sample::<u16, _>(Kind::Multi, address, |v| Some(v as u16));
        *sample = match mode.value {
            Some(255) | None => Sample::missing(sample.sampled_ms),
            Some(0) if sample.value.is_some_and(|watts| watts > 0) => {
                Sample::new(sample.value, sample.sampled_ms, Quality::Inconsistent)
            }
            Some(0..=2) => *sample,
            _ => Sample::new(None, sample.sampled_ms, Quality::Invalid),
        };
    }
    PvTelemetry {
        system_dc_watts: system_dc_pv_watts(system),
        multi_watts: multi.sample::<u16, _>(Kind::Multi, 4540, |v| Some(v as u16)),
        tracker_watts,
        today_wh: daily
            .sample::<u16, _>(Kind::Multi, 4574, |kwh| Some((kwh * 1000.0 + 0.5) as u32)),
    }
}

impl PvTelemetry {
    /// Select the authoritative DC PV measurement for the available topology.
    pub fn authoritative_dc_watts(
        &self,
        multi_covers_system: bool,
        now_ms: u64,
        max_age_ms: u64,
    ) -> Sample<u16> {
        let system = self.system_dc_watts.at(now_ms, max_age_ms);
        if multi_covers_system
            && matches!(
                system.quality,
                Quality::Missing | Quality::Invalid | Quality::Stale
            )
            && self.multi_watts.observed(now_ms, max_age_ms).is_some()
        {
            return self.multi_watts;
        }
        system
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DailyChange {
    Increase(u32),
    ResetOrNewDay,
    Unavailable,
}

/// Compute the change between two energy counter observations when both can support the
/// calculation.
pub fn daily_change(previous: Sample<u32>, current: Sample<u32>) -> DailyChange {
    match (
        previous.quality,
        previous.value,
        current.quality,
        current.value,
    ) {
        (
            Quality::Observed,
            Some(before),
            Quality::Observed | Quality::AmbiguousZero,
            Some(after),
        ) if current.sampled_ms >= previous.sampled_ms => {
            if after < before {
                // A zero can indicate rollover or an unavailable underlying reading.
                DailyChange::ResetOrNewDay
            } else {
                DailyChange::Increase(after - before)
            }
        }
        _ => DailyChange::Unavailable,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryMeasurements {
    pub voltage_v: Sample<f64>,
    pub current_a: Sample<f64>,
    pub temperature_c: Sample<f64>,
    pub soc_percent: Sample<f64>,
}

/// Read battery voltage, signed current, and the other available battery measurements.
pub fn battery_measurements(
    voltage: &Block<1>,
    current: &Block<1>,
    temperature: &Block<1>,
    soc: &Block<1>,
) -> BatteryMeasurements {
    BatteryMeasurements {
        voltage_v: voltage.sample::<u16, _>(Kind::Battery, 259, positive_voltage),
        current_a: current.sample::<i16, _>(Kind::Battery, 261, Some),
        temperature_c: temperature.sample::<i16, _>(Kind::Battery, 262, Some),
        soc_percent: soc.sample::<u16, _>(Kind::Battery, 266, |v| {
            (0.0..=100.0).contains(&v).then_some(v)
        }),
    }
}

/// Return a battery voltage only if it is positive and suitable for converting current to
/// power.
fn positive_voltage(volts: f64) -> Option<f64> {
    (volts > 0.0).then_some(volts)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MultiAcL1 {
    pub input_watts: Sample<i32>,
    pub output_watts: Sample<i32>,
}

/// Read the Multi RS input and output measurements for L1.
pub fn multi_ac_l1(input: &Block<1>, output: &Block<1>) -> MultiAcL1 {
    MultiAcL1 {
        input_watts: input.sample::<i16, _>(Kind::Multi, 4506, |v| Some(v as i32)),
        output_watts: output.sample::<i16, _>(Kind::Multi, 4516, |v| Some(v as i32)),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BmsTelemetry {
    pub voltage_mv: Sample<u32>,
    pub charge_ma: Sample<u32>,
    pub discharge_ma: Sample<u32>,
    pub charge_allowed: Sample<bool>,
    pub discharge_allowed: Sample<bool>,
    pub alarms: [Sample<u8>; 6],
}

/// Read the battery management system data and preserve missing fields.
pub fn bms(
    voltage: &Block<1>,
    limits: &Block<2>,
    permissions: &Block<2>,
    alarms: &Block<6>,
) -> BmsTelemetry {
    let allowed = |address| {
        permissions.sample::<u16, _>(Kind::Battery, address, |v| match v as u16 {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    };
    BmsTelemetry {
        voltage_mv: voltage.sample::<u16, _>(Kind::Battery, 259, |v| {
            positive_voltage(v).map(|v| (v * 1000.0 + 0.5) as u32)
        }),
        charge_ma: limits.sample::<u16, _>(Kind::Battery, 307, |v| Some((v * 1000.0 + 0.5) as u32)),
        discharge_ma: limits
            .sample::<u16, _>(Kind::Battery, 308, |v| Some((v * 1000.0 + 0.5) as u32)),
        charge_allowed: allowed(1297),
        discharge_allowed: allowed(1298),
        alarms: [320, 321, 322, 323, 324, 325].map(|address| {
            alarms.sample::<u16, _>(Kind::Battery, address, |v| match v as u16 {
                0 | 2 => Some(v as u8),
                _ => None,
            })
        }),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectionalLimits {
    pub charge_watts: u32,
    pub discharge_watts: u32,
}

impl BmsTelemetry {
    /// Reports a conservative BMS ceiling only when a later commissioning
    /// step has independently corroborated the ambiguous zero alarm flags.
    /// This is measurement evidence, never authority to actuate.
    pub fn conservative_ceiling(
        &self,
        system_voltage_mv: Sample<u32>,
        max_difference_mv: u32,
        alarms_corroborated_clear: bool,
        now_ms: u64,
        max_age_ms: u64,
    ) -> Option<DirectionalLimits> {
        let system = system_voltage_mv.observed(now_ms, max_age_ms)?;
        let battery = self.voltage_mv.observed(now_ms, max_age_ms)?;
        if system.abs_diff(battery) > max_difference_mv
            || !alarms_corroborated_clear
            || !self.alarms.iter().all(|alarm| {
                let alarm = alarm.at(now_ms, max_age_ms);
                alarm.value == Some(0) && alarm.quality == Quality::AmbiguousZero
            })
        {
            return None;
        }
        let safe_watts = |current: Sample<u32>, permission: Sample<bool>| {
            if permission.observed(now_ms, max_age_ms) != Some(true) {
                return 0;
            }
            let current = current.observed(now_ms, max_age_ms).unwrap_or(0);
            let watts = u64::from(system.min(battery)) * u64::from(current) / 1_000_000;
            watts.min(u64::from(u32::MAX)) as u32
        };
        Some(DirectionalLimits {
            charge_watts: safe_watts(self.charge_ma, self.charge_allowed),
            discharge_watts: safe_watts(self.discharge_ma, self.discharge_allowed),
        })
    }
}

/// Decode the phase count reported by the Multi service. Accept one to three phases.
/// Other services return missing quality.
pub fn phase_count(kind: Kind, block: &Block<1>) -> Sample<u8> {
    let address = match kind {
        Kind::Multi => 4524,
        _ => return Sample::missing(block.sampled_ms),
    };
    block.sample::<u16, _>(kind, address, |v| {
        (1.0..=3.0).contains(&v).then_some(v as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check that AC PV power keeps its full width and retains missing data quality.
    #[test]
    fn ac_pv_phase_power_preserves_wide_words_and_missing_quality() {
        let block = Block::new(1058, Some([0, 147, 1, 2, 0, 0]), 8);
        assert_eq!(
            ac_pv_inverter_watts(&block),
            [
                Sample::new(Some(147), 8, Quality::Observed),
                Sample::new(Some(65_538), 8, Quality::Observed),
                Sample::new(Some(0), 8, Quality::AmbiguousZero),
            ]
        );
        assert_eq!(
            ac_pv_inverter_watts(&Block::new(1058, None, 9)),
            [Sample::missing(9); 3]
        );
    }

    /// Check that failed reads remain unavailable and system power keeps its documented
    /// signs.
    #[test]
    fn system_signs_and_quality_do_not_turn_failed_reads_into_zero() {
        let battery = system_battery(&Block::new(840, Some([525, 10, 1900, 77, 1]), 20));
        assert_eq!(battery.power.value.unwrap().watts(), 1900);
        assert_eq!(battery.soc.value.unwrap().percent(), 77);
        assert_eq!(battery.voltage_mv.value, Some(52_500));
        assert_eq!(battery.power.at(24, 5).quality, Quality::Observed);
        assert_eq!(battery.power.at(26, 5).quality, Quality::Stale);
        assert_eq!(battery.power.at(19, 5).quality, Quality::Invalid);

        let lost = system_battery(&Block::new(840, None, 25));
        assert_eq!(lost.power.value, None);
        assert_eq!(lost.power.quality, Quality::Missing);
        let zero = system_battery(&Block::new(840, Some([0; 5]), 26));
        assert_eq!(zero.soc.quality, Quality::AmbiguousZero);
        assert_eq!(zero.power.quality, Quality::AmbiguousZero);
        assert_eq!(zero.voltage_mv.quality, Quality::Invalid);
        let conflict = system_battery(&Block::new(840, Some([525, 0, 1900, 101, 2]), 28));
        assert_eq!(conflict.power.quality, Quality::Inconsistent);
        assert_eq!(conflict.soc.quality, Quality::Invalid);

        let ac = system_ac(&Block::new(817, Some([800, 0, 200, 1500, 0xFFFF, 0]), 30));
        assert_eq!(ac.load_watts[0].value, Some(800));
        assert_eq!(ac.grid_import_watts[0].value, Some(1500));
        assert_eq!(ac.grid_import_watts[1].value, Some(-1));
        assert_eq!(ac.grid_import_watts[2].quality, Quality::AmbiguousZero);
        assert_eq!(ac.total_load_watts().value, Some(1000));
        assert_eq!(ac.total_grid_import_watts().value, Some(1499));
        assert_eq!(ac.total_grid_import_watts().quality, Quality::AmbiguousZero);
        assert_eq!(
            system_ac(&Block::new(817, None, 32))
                .total_grid_import_watts()
                .value,
            None
        );
        let wide = system_ac_wide(&Block::new(
            902,
            Some([1, 0, 0, 0, 0, 200, 0xFFFF, 0, 0, 100, 0, 0]),
            31,
        ));
        assert_eq!(wide.load_watts[0].value, Some(65_536));
        assert_eq!(wide.grid_import_watts[0].value, Some(-65_536));
    }

    /// Check that device measurements preserve scale, sign, and separate missing values.
    #[test]
    fn device_measurements_keep_signed_scaled_and_independently_missing_values() {
        let battery = battery_measurements(
            &Block::new(259, Some([5190]), 1),
            &Block::new(261, Some([(-338_i16) as u16]), 2),
            &Block::new(262, Some([(-15_i16) as u16]), 3),
            &Block::new(266, Some([513]), 4),
        );
        assert_eq!(battery.voltage_v.value, Some(51.9));
        assert_eq!(battery.current_a.value, Some(-33.8));
        assert_eq!(battery.temperature_c.value, Some(-1.5));
        assert_eq!(battery.soc_percent.value, Some(51.3));
        assert_eq!(battery.current_a.sampled_ms, 2);
        let invalid = battery_measurements(
            &Block::new(259, Some([0]), 1),
            &Block::new(261, Some([0]), 2),
            &Block::new(262, None, 3),
            &Block::new(266, Some([1001]), 4),
        );
        assert_eq!(invalid.voltage_v.quality, Quality::Invalid);
        assert_eq!(invalid.current_a.quality, Quality::AmbiguousZero);
        assert_eq!(invalid.temperature_c.quality, Quality::Missing);
        assert_eq!(invalid.soc_percent.quality, Quality::Invalid);

        let multi = multi_ac_l1(
            &Block::new(4506, Some([(-172_i16) as u16]), 5),
            &Block::new(4516, Some([8]), 6),
        );
        assert_eq!(multi.input_watts.value, Some(-1720));
        assert_eq!(multi.output_watts.value, Some(80));
        assert_eq!(
            multi_ac_l1(&Block::new(4506, None, 7), &Block::new(4516, Some([0]), 8)),
            MultiAcL1 {
                input_watts: Sample::missing(7),
                output_watts: Sample::new(Some(0), 8, Quality::AmbiguousZero),
            }
        );
    }

    /// Check that tracker mode and daily yield remain separate from total system PV power.
    #[test]
    fn daily_yield_and_tracker_mode_stay_separate_from_system_total() {
        let data = pv(
            &Block::new(850, Some([3400]), 1),
            &Block::new(4540, Some([2000]), 1),
            &Block::new(4598, Some([1000, 1000, 0, 50]), 1),
            &Block::new(4605, Some([2, 1, 255, 0]), 1),
            &Block::new(4574, Some([123]), 1),
        );
        assert_eq!(data.authoritative_dc_watts(true, 1, 20).value, Some(3400));
        assert_eq!(data.tracker_watts[1].value, Some(1000));
        assert_eq!(data.tracker_watts[2].quality, Quality::Missing);
        assert_eq!(data.tracker_watts[3].quality, Quality::Inconsistent);
        assert_eq!(data.today_wh.value, Some(12_300));
        let missing = PvTelemetry {
            system_dc_watts: Sample::missing(1),
            ..data
        };
        assert_eq!(missing.authoritative_dc_watts(false, 1, 20).value, None);
        assert_eq!(
            missing.authoritative_dc_watts(true, 1, 20).value,
            Some(2000)
        );
        let decreased = Sample::new(Some(0), 2, Quality::AmbiguousZero);
        assert_eq!(
            daily_change(data.today_wh, decreased),
            DailyChange::ResetOrNewDay
        );
        assert_eq!(
            daily_change(data.today_wh, Sample::missing(2)),
            DailyChange::Unavailable
        );
    }

    /// Check the conservative ceiling for zero, unavailable, and disagreeing inputs.
    #[test]
    fn bms_ceiling_requires_corroboration_and_handles_zero_missing_or_disagreeing_sources() {
        let readings = |limits, permissions, alarms| {
            bms(
                &Block::new(259, Some([5198]), 1),
                &Block::new(307, limits, 1),
                &Block::new(1297, permissions, 1),
                &Block::new(320, alarms, 1),
            )
        };
        let sys = Sample::new(Some(52_000), 1, Quality::Observed);
        let bms = readings(Some([100, 333]), Some([1, 1]), Some([0; 6]));
        assert_eq!(bms.conservative_ceiling(sys, 100, false, 1, 20), None);
        assert_eq!(bms.conservative_ceiling(sys, 10, true, 1, 20), None);
        assert_eq!(bms.conservative_ceiling(sys, 100, true, 50, 20), None);
        assert_eq!(
            bms.conservative_ceiling(sys, 100, true, 1, 20),
            Some(DirectionalLimits {
                charge_watts: 519,
                discharge_watts: 1730
            })
        );
        let zero = readings(Some([0, 333]), Some([1, 0]), Some([0; 6]));
        assert_eq!(
            zero.conservative_ceiling(sys, 100, true, 1, 20),
            Some(DirectionalLimits {
                charge_watts: 0,
                discharge_watts: 0
            })
        );
        let missing = readings(None, Some([1, 1]), Some([0; 6]));
        assert_eq!(
            missing.conservative_ceiling(sys, 100, true, 1, 20),
            Some(DirectionalLimits {
                charge_watts: 0,
                discharge_watts: 0
            })
        );
        let alarm = readings(Some([100, 333]), Some([1, 1]), Some([0, 0, 0, 2, 0, 0]));
        assert_eq!(alarm.conservative_ceiling(sys, 100, true, 1, 20), None);
    }
}
