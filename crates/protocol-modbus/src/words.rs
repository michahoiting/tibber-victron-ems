//! High-word-first register conversions used by the simulation adapters.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScaleError;

pub const fn decode_u32(words: [u16; 2]) -> u32 {
    ((words[0] as u32) << 16) | words[1] as u32
}

pub const fn encode_u32(value: u32) -> [u16; 2] {
    [(value >> 16) as u16, value as u16]
}

pub const fn decode_i32(words: [u16; 2]) -> i32 {
    decode_u32(words) as i32
}

pub const fn encode_i32(value: i32) -> [u16; 2] {
    encode_u32(value as u32)
}

pub const fn decode_i16(word: u16) -> i16 {
    word as i16
}

pub const fn encode_i16(value: i16) -> u16 {
    value as u16
}

/// Converts a signed register pair whose wire units are a nonzero number of watts.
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
