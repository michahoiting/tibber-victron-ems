//! Identify GX services and record their readable features.
//!
//! A service names one type of device or data source. A device instance
//! identifies one service of that type. A Modbus unit ID is the address the
//! client sends on the wire.
//!
//! # Example
//!
//! Resolve a battery unit against the discovered inventory. First check a
//! direct instance match. Use a published alias only if it resolves to an
//! unambiguous service of the requested type.

use tibber_victron_ems_victron_registers::{Mapping, UNIT_IDS, fallback_device_instance, lookup};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    System,
    Multi,
    AcSystem,
    Battery,
    PvInverter,
}

impl Kind {
    /// Return the service name used by the Victron register metadata.
    pub const fn name(self) -> &'static str {
        match self {
            Self::System => "com.victronenergy.system",
            Self::Multi => "com.victronenergy.multi",
            Self::AcSystem => "com.victronenergy.acsystem",
            Self::Battery => "com.victronenergy.battery",
            Self::PvInverter => "com.victronenergy.pvinverter",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Service {
    pub kind: Kind,
    pub device_instance: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Selection {
    Configured(u8),
    Discovered(Service),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveError {
    Missing,
    WrongService,
    Ambiguous,
}

/// Resolve a Unit ID the same way as the pinned GX backend, against the
/// connected service inventory supplied by the operator.
pub fn resolve_unit(unit: u8, kind: Kind, inventory: &[Service]) -> Result<Service, ResolveError> {
    let find = |instance| {
        let mut matches = inventory
            .iter()
            .copied()
            .filter(|s| s.kind == kind && s.device_instance == instance);
        let service = matches.next();
        if matches.next().is_some() {
            Err(ResolveError::Ambiguous)
        } else {
            Ok(service)
        }
    };
    let direct = u32::from(unit);
    if let Some(service) = find(direct)? {
        return Ok(service);
    }
    let fallback = fallback_device_instance(unit);
    if let Some(instance) = fallback
        && let Some(service) = find(instance)?
    {
        return Ok(service);
    }
    if inventory
        .iter()
        .any(|s| s.device_instance == direct || Some(s.device_instance) == fallback)
    {
        Err(ResolveError::WrongService)
    } else {
        Err(ResolveError::Missing)
    }
}

/// Pick a Unit ID from explicit configuration or matching discovered identity.
/// A configured unit still needs a read-only probe. An inventory, if provided
/// for that kind, must agree with the selection.
pub fn select_unit(
    kind: Kind,
    selection: Selection,
    inventory: &[Service],
) -> Result<u8, ResolveError> {
    match selection {
        Selection::Configured(unit) => {
            if inventory.iter().any(|s| s.kind == kind) {
                resolve_unit(unit, kind, inventory)?;
            } else if inventory.iter().any(|s| {
                s.device_instance == u32::from(unit)
                    || Some(s.device_instance) == fallback_device_instance(unit)
            }) {
                return Err(ResolveError::WrongService);
            }
            Ok(unit)
        }
        Selection::Discovered(service) => {
            if service.kind != kind {
                return Err(ResolveError::WrongService);
            }
            if inventory.iter().filter(|entry| **entry == service).count() > 1 {
                return Err(ResolveError::Ambiguous);
            }
            if let Ok(unit) = u8::try_from(service.device_instance)
                && resolve_unit(unit, kind, inventory) == Ok(service)
            {
                return Ok(unit);
            }
            let mut candidates = UNIT_IDS.iter().filter(|entry| {
                entry.device_instance == service.device_instance
                    && resolve_unit(entry.unit_id, kind, inventory) == Ok(service)
            });
            let alias = candidates.next().ok_or(ResolveError::Missing)?;
            if candidates.next().is_some() {
                return Err(ResolveError::Ambiguous);
            }
            Ok(alias.unit_id)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Mode,
    AcSetpoint,
    FeedIn,
    DisableCharge,
    SocLimit,
    InverterPower,
    BatteryDischargeSetpoint,
    PowerGuard,
}

impl Operation {
    /// Returns only an explicitly pinned Modbus mapping. Other transports and
    /// control authorization are outside a read-only capability result.
    pub fn mapping(self, kind: Kind) -> Option<&'static Mapping> {
        use Kind::{AcSystem, Multi};
        use Operation::*;
        let (address, path) = match (kind, self) {
            (Multi, Mode) => (4609, "/Settings/Ess/Mode"),
            (AcSystem, Mode) => (4921, "/Settings/Ess/Mode"),
            (Multi, AcSetpoint) => (4610, "/Ess/AcPowerSetpoint"),
            (AcSystem, AcSetpoint) => (4922, "/Ess/AcPowerSetpoint"),
            (Multi, FeedIn) => (4612, "/Ess/DisableFeedIn"),
            (AcSystem, FeedIn) => (4924, "/Ess/DisableFeedIn"),
            (Multi, DisableCharge) => (4613, "/Ess/DisableCharge"),
            (Multi, SocLimit) => (4614, "/Settings/Ess/MinimumSocLimit"),
            (AcSystem, SocLimit) => (4925, "/Ess/ActiveSocLimit"),
            _ => return None,
        };
        lookup(kind.name(), address).filter(|mapping| mapping.path == path)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    Unmapped,
    MappedOnly,
    Readable,
    Unavailable,
}

/// Firmware format of the reviewed GX firmware special mapping (834–835).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GxFirmware {
    pub major: u8,
    pub minor_encoded: u8,
    pub beta: u8,
}

impl GxFirmware {
    /// Decode a snapshot value according to the reviewed unit, scale, and register
    /// representation.
    pub fn decode(words: [u16; 2]) -> Option<Self> {
        let [major, minor_encoded] = words[0].to_be_bytes();
        let [reserved, beta] = words[1].to_be_bytes();
        if major == 0 || major == 255 || reserved != 0 {
            return None;
        }
        Some(Self {
            major,
            minor_encoded,
            beta,
        })
    }
}

pub const OPERATIONS: [Operation; 8] = [
    Operation::Mode,
    Operation::AcSetpoint,
    Operation::FeedIn,
    Operation::DisableCharge,
    Operation::SocLimit,
    Operation::InverterPower,
    Operation::BatteryDischargeSetpoint,
    Operation::PowerGuard,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OperationEvidence {
    pub operation: Operation,
    pub status: Capability,
}

#[derive(Clone, Debug)]
pub struct InverterEvidence<'a> {
    pub kind: Kind,
    pub unit: Option<u8>,
    pub service: Option<Service>,
    pub reported_firmware: Option<&'a str>,
    pub phases: crate::telemetry::Sample<u8>,
    pub operations: [OperationEvidence; OPERATIONS.len()],
}

impl<'a> InverterEvidence<'a> {
    /// Derive the known control capability from a topology snapshot.
    pub fn from_snapshot(
        kind: Kind,
        unit: Option<u8>,
        inventory: &[Service],
        reported_firmware: Option<&'a str>,
        phases: crate::telemetry::Sample<u8>,
    ) -> Self {
        Self {
            kind,
            unit,
            service: unit.and_then(|unit| resolve_unit(unit, kind, inventory).ok()),
            reported_firmware,
            phases,
            operations: OPERATIONS.map(|operation| OperationEvidence {
                operation,
                status: if operation.mapping(kind).is_some() {
                    Capability::MappedOnly
                } else {
                    Capability::Unmapped
                },
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check that a direct instance match takes precedence over a documented alias.
    #[test]
    fn aliases_are_typed_and_direct_match_takes_precedence() {
        let system = Service {
            kind: Kind::System,
            device_instance: 0,
        };
        let bms = Service {
            kind: Kind::Battery,
            device_instance: 512,
        };
        let direct = Service {
            kind: Kind::Battery,
            device_instance: 225,
        };
        let inventory = [system, bms, direct];
        assert_eq!(resolve_unit(100, Kind::System, &inventory), Ok(system));
        assert_eq!(resolve_unit(225, Kind::Battery, &[bms]), Ok(bms));
        assert_eq!(resolve_unit(225, Kind::Battery, &inventory), Ok(direct));
        assert_eq!(
            select_unit(Kind::Battery, Selection::Discovered(bms), &[bms]),
            Ok(225)
        );
        assert_eq!(
            select_unit(Kind::Battery, Selection::Discovered(bms), &inventory),
            Err(ResolveError::Missing)
        );
        assert_eq!(
            resolve_unit(225, Kind::Battery, &[bms, bms]),
            Err(ResolveError::Ambiguous)
        );
        assert_eq!(
            resolve_unit(225, Kind::Multi, &[bms]),
            Err(ResolveError::WrongService)
        );
        assert_eq!(
            resolve_unit(42, Kind::Battery, &[bms]),
            Err(ResolveError::Missing)
        );
        assert_eq!(
            select_unit(Kind::Battery, Selection::Configured(42), &[]),
            Ok(42)
        );
    }

    /// Check that operations available only through D-Bus never acquire a Modbus mapping.
    #[test]
    fn capability_metadata_never_maps_dbus_only_operations() {
        assert_eq!(
            Operation::AcSetpoint.mapping(Kind::Multi).unwrap().address,
            4610
        );
        assert_eq!(
            Operation::AcSetpoint.mapping(Kind::AcSystem).unwrap().words,
            2
        );
        assert_eq!(
            Operation::SocLimit.mapping(Kind::AcSystem).unwrap().access,
            tibber_victron_ems_victron_registers::Access::ReadOnly
        );
        assert!(Operation::DisableCharge.mapping(Kind::AcSystem).is_none());
        for operation in [
            Operation::InverterPower,
            Operation::BatteryDischargeSetpoint,
            Operation::PowerGuard,
        ] {
            assert!(operation.mapping(Kind::AcSystem).is_none());
            assert!(operation.mapping(Kind::Multi).is_none());
        }
        assert_eq!(
            GxFirmware::decode([0x0642, 3]),
            Some(GxFirmware {
                major: 6,
                minor_encoded: 0x42,
                beta: 3
            })
        );
        assert_eq!(GxFirmware::decode([0, 0]), None);
    }
}
