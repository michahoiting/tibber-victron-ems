//! Look up Victron register metadata and convert numeric values.
//!
//! A mapping identifies a service, address, wire format, scale and access.
//! The tables come from pinned upstream files. The codec uses this
//! metadata to interpret register bytes.
//!
//! # Example
//!
//! Look up battery power by service and address. The mapping declares a
//! signed 16-bit format, so use an `i16` codec.
//!
//! ```
//! use tibber_victron_ems_victron_registers::lookup;
//!
//! let mapping = lookup("com.victronenergy.system", 842).unwrap();
//! assert_eq!(mapping.numeric::<i16>().unwrap().decode(&(-20_i16).to_be_bytes()), Ok(-20.0));
//! ```

#![no_std]
#![forbid(unsafe_code)]

mod numeric;
pub use numeric::{CodecError, Numeric, Register, WritableRegister};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireType {
    I16,
    U16,
    I32,
    U32,
    String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

/// A regular mapping from `attributes.csv`. A writable definition describes the
/// upstream interface. Physical writes also require a commissioned allowlist and arming.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub address: u16,
    pub service: &'static str,
    pub path: &'static str,
    pub dbus_type: &'static str,
    pub description: &'static str,
    pub words: u16,
    pub wire_type: WireType,
    pub scale: f64,
    pub scale_from_upstream_default: bool,
    pub access: Access,
    pub source_line: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitIdMapping {
    pub unit_id: u8,
    pub device_instance: u32,
    pub remark: &'static str,
    pub source_line: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpecialBehavior {
    SolarCurrentFromPowerAndVoltage,
    SystemDateTime,
    SystemFirmwareVersion,
    GensetErrorSummary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Exclusion {
    Reserved,
    Special(SpecialBehavior),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExcludedSpan {
    pub address: u16,
    pub words: u16,
    pub reason: Exclusion,
    pub source_line: u32,
}

// Generation is explicit and host-side. Ordinary builds consume the checked-in snapshot.
include!("generated.rs");

/// Looks up a mapping by its start address and verifies the caller's service selector.
pub fn lookup(service: &str, address: u16) -> Option<&'static Mapping> {
    let index = MAPPINGS
        .binary_search_by_key(&address, |mapping| mapping.address)
        .ok()?;
    let mapping = &MAPPINGS[index];
    (mapping.service == service).then_some(mapping)
}

/// Returns the fallback translation from the snapshot. The adapter must first
/// check for a direct, available service match on the GX.
pub fn fallback_device_instance(unit_id: u8) -> Option<u32> {
    let index = UNIT_IDS
        .binary_search_by_key(&unit_id, |mapping| mapping.unit_id)
        .ok()?;
    Some(UNIT_IDS[index].device_instance)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check that observed battery power and the writable setpoint have distinct typed
    /// mappings.
    #[test]
    fn reviewed_battery_power_and_setpoint_are_distinct_typed_mappings() {
        let battery = lookup("com.victronenergy.system", 842).unwrap();
        assert_eq!(battery.path, "/Dc/Battery/Power");
        assert_eq!(battery.scale, 1.0);
        let power = battery.numeric::<i16>().unwrap();
        assert_eq!(power.decode(&[0xFA, 0x24]), Ok(-1500.0));
        assert_eq!(power.writable().unwrap_err(), CodecError::ReadOnly);
        assert!(lookup("com.victronenergy.battery", 842).is_none());
        let target = lookup("com.victronenergy.acsystem", 4922).unwrap();
        assert_eq!(target.numeric::<i16>().unwrap_err(), CodecError::WireType);
        assert_eq!(
            target.numeric::<i32>().unwrap().decode(&[0xFF, 0xFF]),
            Err(CodecError::Width)
        );
        let mut bytes = [0; 4];
        target
            .numeric::<i32>()
            .unwrap()
            .writable()
            .unwrap()
            .encode(-1500.0, &mut bytes)
            .unwrap();
        assert_eq!(bytes, [0xFF, 0xFF, 0xFA, 0x24]);
    }

    /// Check that register metadata preserves the documented widths and scale factors.
    #[test]
    fn source_widths_and_scales_are_preserved() {
        let voltage = lookup("com.victronenergy.system", 840)
            .unwrap()
            .numeric::<u16>()
            .unwrap();
        assert_eq!(voltage.decode(&[0x02, 0x10]), Ok(52.8));
        let ac_input = lookup("com.victronenergy.acsystem", 4907)
            .unwrap()
            .numeric::<i16>()
            .unwrap();
        assert_eq!(ac_input.decode(&[0xFF, 0xFE]), Ok(-20.0));
        let consumed = lookup("com.victronenergy.system", 845)
            .unwrap()
            .numeric::<u16>()
            .unwrap();
        assert_eq!(consumed.decode(&[0, 15]), Ok(-1.5));
        assert_eq!(lookup("com.victronenergy.multi", 4622).unwrap().words, 8);
    }

    /// Check that special and reserved registers stay outside the normal mapping.
    #[test]
    fn special_and_reserved_mappings_are_excluded() {
        assert_eq!(
            EXCLUDED_SPANS
                .iter()
                .filter(|row| matches!(row.reason, Exclusion::Special(_)))
                .count(),
            5
        );
        assert!(EXCLUDED_SPANS.iter().any(|row| row.address == 777
            && row.reason == Exclusion::Special(SpecialBehavior::SolarCurrentFromPowerAndVoltage)));
        assert!(lookup("com.victronenergy.solarcharger", 777).is_none());
        assert_eq!(fallback_device_instance(100), Some(0));
        assert_eq!(fallback_device_instance(225), Some(512));
        assert_eq!(fallback_device_instance(1), None);
    }
}
