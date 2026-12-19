//! Convert numbers to and from Modbus register words.
//!
//! A Modbus register stores 16 bits. A 32-bit value needs two words. These
//! conversions put the more significant word first. Signed numbers use
//! two's complement, the bit representation used for negative integers.
//!
//! # Example
//!
//! Encode a negative 32-bit value and pass its words to the decoder.
//! The leading word carries the sign bits.
//!
//! ```
//! use tibber_victron_ems_protocol_modbus::words::{decode_i32, encode_i32};
//!
//! let words = encode_i32(-250);
//! assert_eq!(words, [0xffff, 0xff06]);
//! assert_eq!(decode_i32(words), -250);
//! ```

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScaleError;

/// Combine two words into an unsigned 32-bit value with the most significant word first.
pub const fn decode_u32(words: [u16; 2]) -> u32 {
    ((words[0] as u32) << 16) | words[1] as u32
}

/// Split an unsigned 32-bit value into two words with the most significant word first.
pub const fn encode_u32(value: u32) -> [u16; 2] {
    [(value >> 16) as u16, value as u16]
}

/// Combine two words and interpret the bits as a signed 32-bit value.
pub const fn decode_i32(words: [u16; 2]) -> i32 {
    decode_u32(words) as i32
}

/// Split the bits of a signed 32-bit value into two words.
pub const fn encode_i32(value: i32) -> [u16; 2] {
    encode_u32(value as u32)
}

/// Interpret one register word as a signed 16-bit value.
pub const fn decode_i16(word: u16) -> i16 {
    word as i16
}

/// Return the register word for a signed 16-bit value without changing its bits.
pub const fn encode_i16(value: i16) -> u16 {
    value as u16
}

/// Convert a signed register pair to watts with the specified multiplier.
///
/// # Errors
///
/// Return an error if the multiplier is zero or the result does not fit in an `i32`.
///
/// # Example
///
/// Convert a measurement that uses 10 W per wire unit. The two words encode
/// −250 units, so the resulting power is −2500 W.
///
/// ```
/// use tibber_victron_ems_protocol_modbus::words::{ScaleError, decode_scaled_i32};
///
/// assert_eq!(decode_scaled_i32([0xffff, 0xff06], 10), Ok(-2500));
/// assert_eq!(decode_scaled_i32([0xffff, 0xff06], 0), Err(ScaleError));
/// ```
pub fn decode_scaled_i32(words: [u16; 2], watts_per_unit: u32) -> Result<i32, ScaleError> {
    if watts_per_unit == 0 {
        return Err(ScaleError);
    }
    let watts = i64::from(decode_i32(words)) * i64::from(watts_per_unit);
    i32::try_from(watts).map_err(|_| ScaleError)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check negative values, high-word order, and the conversion to watts.
    #[test]
    fn sign_extension_word_order_and_watt_scaling() {
        assert_eq!(encode_i32(-800), [0xFFFF, 0xFCE0]);
        assert_eq!(decode_scaled_i32([0xFFFF, 0xFF06], 10), Ok(-2500));
        assert_eq!(decode_scaled_i32([0, 300], 10), Ok(3000));
        assert_eq!(decode_scaled_i32(encode_i32(i32::MAX), 10), Err(ScaleError));
        assert_eq!(decode_scaled_i32([0, 1], 0), Err(ScaleError));
        for value in [i16::MIN, -1, 0, i16::MAX] {
            assert_eq!(decode_i16(encode_i16(value)), value);
        }
        for value in [i32::MIN, -1, 0, i32::MAX] {
            assert_eq!(decode_i32(encode_i32(value)), value);
        }
        assert_eq!(decode_u32([0x1234, 0x5678]), 0x12345678);
        assert_eq!(encode_u32(u32::MAX), [u16::MAX; 2]);
    }
}
