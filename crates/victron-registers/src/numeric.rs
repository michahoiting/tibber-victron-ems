//! Convert between register bytes and scaled physical values.
//!
//! A typed codec checks the integer type against the mapping. A scale divisor
//! converts a wire value to a physical value. A writable codec additionally
//! checks the access field in the mapping.
//!
//! # Example
//!
//! Read a voltage word of 515 with a scale divisor of 10. The decoded value
//! is 51.5 V. A codec that receives four bytes for this two-byte word reports
//! a width error.

use super::{Access, Mapping, WireType};
use core::marker::PhantomData;

mod sealed {
    use super::WireType;

    pub trait Sealed {
        const WIRE_TYPE: WireType;
        const MIN: i64;
        const MAX: i64;
        /// Read register words into the primitive representation.
        fn read(bytes: &[u8]) -> i64;
        /// Write the primitive representation into the supplied register words.
        fn write(value: i64, bytes: &mut [u8]);
    }
}

/// The numeric types represented by the upstream wire format.
pub trait Numeric: sealed::Sealed {}

macro_rules! numeric_types {
    ($($type:ty => $wire:ident),+ $(,)?) => {$(
        impl Numeric for $type {}
        impl sealed::Sealed for $type {
            const WIRE_TYPE: WireType = WireType::$wire;
            const MIN: i64 = <$type>::MIN as i64;
            const MAX: i64 = <$type>::MAX as i64;

            /// Decode the primitive from words in the register map's byte order.
            fn read(bytes: &[u8]) -> i64 {
                // Register::decode verifies the exact width first.
                let bytes = bytes.try_into().expect("checked register width");
                i64::from(<$type>::from_be_bytes(bytes))
            }

            /// Encode the primitive into words in the register map's byte order.
            fn write(value: i64, bytes: &mut [u8]) {
                // WritableRegister::encode checks the range and width first.
                bytes.copy_from_slice(&(value as $type).to_be_bytes());
            }
        }
    )+};
}

numeric_types!(i16 => I16, u16 => U16, i32 => I32, u32 => U32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodecError {
    WireType,
    Width,
    ReadOnly,
    NonFinite,
    InvalidScale,
    OutOfRange,
}

#[derive(Debug)]
pub struct Register<'a, T> {
    mapping: &'a Mapping,
    numeric_type: PhantomData<T>,
}

#[derive(Debug)]
pub struct WritableRegister<'a, T>(Register<'a, T>);

impl Mapping {
    /// Return the numeric format when the register uses a supported scalar representation.
    pub fn numeric<T: Numeric>(&self) -> Result<Register<'_, T>, CodecError> {
        if T::WIRE_TYPE != self.wire_type
            || usize::from(self.words) * 2 != core::mem::size_of::<T>()
        {
            return Err(CodecError::WireType);
        }
        if !self.scale.is_finite() || self.scale == 0.0 {
            return Err(CodecError::InvalidScale);
        }
        Ok(Register {
            mapping: self,
            numeric_type: PhantomData,
        })
    }
}

impl<'a, T: Numeric> Register<'a, T> {
    /// Decode register words and apply the reviewed scale factor to obtain an engineering
    /// value.
    pub fn decode(&self, bytes: &[u8]) -> Result<f64, CodecError> {
        if bytes.len() != core::mem::size_of::<T>() {
            return Err(CodecError::Width);
        }
        Ok(T::read(bytes) as f64 / self.mapping.scale)
    }

    /// Report whether the register permits writes under the reviewed mapping.
    pub fn writable(self) -> Result<WritableRegister<'a, T>, CodecError> {
        if self.mapping.access != Access::ReadWrite {
            return Err(CodecError::ReadOnly);
        }
        Ok(WritableRegister(self))
    }
}

impl<T: Numeric> WritableRegister<'_, T> {
    /// Encodes one complete numeric value. Halfway values round away from zero.
    /// This operation packs bytes only. Actuation authorization is a separate step.
    pub fn encode(&self, physical: f64, bytes: &mut [u8]) -> Result<(), CodecError> {
        if bytes.len() != core::mem::size_of::<T>() {
            return Err(CodecError::Width);
        }
        if !physical.is_finite() {
            return Err(CodecError::NonFinite);
        }
        let scaled = physical * self.0.mapping.scale;
        if scaled <= T::MIN as f64 - 0.5 || scaled >= T::MAX as f64 + 0.5 {
            return Err(CodecError::OutOfRange);
        }
        let truncated = scaled as i64;
        let fraction = scaled - truncated as f64;
        let rounded = if fraction >= 0.5 {
            truncated + 1
        } else if fraction <= -0.5 {
            truncated - 1
        } else {
            truncated
        };
        T::write(rounded, bytes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lookup;

    /// Check that fractional and negative scale factors survive a round trip.
    #[test]
    fn fractional_and_negative_divisors_round_trip() {
        let base = *lookup("com.victronenergy.acsystem", 4922).unwrap();
        for scale in [0.1, -10.0] {
            let mapping = Mapping { scale, ..base };
            let mut bytes = [0; 4];
            mapping
                .numeric::<i32>()
                .unwrap()
                .writable()
                .unwrap()
                .encode(-20.0, &mut bytes)
                .unwrap();
            assert_eq!(mapping.numeric::<i32>().unwrap().decode(&bytes), Ok(-20.0));
        }
    }

    /// Check that invalid values and buffer widths leave output unchanged.
    #[test]
    fn range_and_width_errors_leave_output_untouched() {
        let mapping = lookup("com.victronenergy.acsystem", 4922).unwrap();
        let writable = mapping.numeric::<i32>().unwrap().writable().unwrap();
        let mut bytes = [123; 4];
        for (physical, error) in [
            (i32::MAX as f64 + 0.5, CodecError::OutOfRange),
            (i32::MIN as f64 - 0.5, CodecError::OutOfRange),
            (f64::MAX, CodecError::OutOfRange),
            (f64::NAN, CodecError::NonFinite),
        ] {
            assert_eq!(writable.encode(physical, &mut bytes), Err(error));
            assert_eq!(bytes, [123; 4]);
        }
        assert_eq!(
            writable.encode(1.0, &mut bytes[..2]),
            Err(CodecError::Width)
        );
        for (physical, expected) in [
            (i32::MIN as f64, i32::MIN),
            (i32::MAX as f64, i32::MAX),
            (-1.5, -2),
            (1.5, 2),
        ] {
            writable.encode(physical, &mut bytes).unwrap();
            assert_eq!(bytes, expected.to_be_bytes());
        }
    }
}
