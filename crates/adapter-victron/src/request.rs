//! Build and validate GX function 03 requests.
//!
//! Function 03 reads holding registers. Each register contains a 16-bit word.
//! The transaction ID links one request to its response.
//!
//! # Example
//!
//! Request five words from address 840 on system unit 100. Check the
//! transaction ID, unit ID and byte count before copying the words. A short
//! reply leaves the caller's output unchanged.

use tibber_victron_ems_protocol_modbus::{Adu, FramingError, Identity, MAX_READ_WORDS};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError {
    Quantity,
    Address,
    Frame(FramingError),
    Function,
    Length,
    Exception(u8),
}

/// A single outstanding read. This adapter cannot construct a write request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadHolding {
    identity: Identity,
    address: u16,
    words: u16,
}

impl ReadHolding {
    /// Describe a bounded read for the given Modbus unit and register range.
    pub fn new(transaction: u16, unit: u8, address: u16, words: u16) -> Result<Self, ReadError> {
        if words == 0 || usize::from(words) > MAX_READ_WORDS {
            return Err(ReadError::Quantity);
        }
        address.checked_add(words - 1).ok_or(ReadError::Address)?;
        Ok(Self {
            identity: Identity { transaction, unit },
            address,
            words,
        })
    }

    /// Encode the read request for the supplied transaction identifier.
    pub fn request(self) -> Adu {
        let [ah, al] = self.address.to_be_bytes();
        let [qh, ql] = self.words.to_be_bytes();
        Adu::new(self.identity, &[3, ah, al, qh, ql]).expect("read request fits in an ADU")
    }

    /// Checks the response before replacing any sample bytes.
    pub fn decode(self, response: &Adu, output: &mut [u16]) -> Result<(), ReadError> {
        response
            .check_identity(self.identity)
            .map_err(ReadError::Frame)?;
        match response.pdu() {
            [0x83, code] if *code != 0 => Err(ReadError::Exception(*code)),
            [0x83, ..] => Err(ReadError::Length),
            [3, count, bytes @ ..]
                if usize::from(*count) == usize::from(self.words) * 2
                    && bytes.len() == usize::from(*count)
                    && output.len() == usize::from(self.words) =>
            {
                for (word, bytes) in output.iter_mut().zip(bytes.as_chunks::<2>().0) {
                    *word = u16::from_be_bytes(*bytes);
                }
                Ok(())
            }
            [3, ..] => Err(ReadError::Length),
            _ => Err(ReadError::Function),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check response identity, function, exception, and payload length before any output
    /// changes.
    #[test]
    fn read_validates_identity_function_exception_and_length_before_copying() {
        let request = ReadHolding::new(1, 100, 842, 2).unwrap();
        let id = request.request().identity();
        let mut words = [42; 2];
        for (identity, pdu, error) in [
            (
                Identity {
                    transaction: 2,
                    ..id
                },
                &[3, 4, 0, 1, 0, 2][..],
                ReadError::Frame(FramingError::Transaction),
            ),
            (
                Identity { unit: 1, ..id },
                &[3, 4, 0, 1, 0, 2],
                ReadError::Frame(FramingError::Unit),
            ),
            (id, &[4, 4, 0, 1, 0, 2], ReadError::Function),
            (id, &[3, 2, 0, 1], ReadError::Length),
            (id, &[3, 4, 0, 1, 0], ReadError::Length),
            (id, &[0x83, 11], ReadError::Exception(11)),
            (id, &[0x83, 0], ReadError::Length),
        ] {
            assert_eq!(
                request.decode(&Adu::new(identity, pdu).unwrap(), &mut words),
                Err(error)
            );
            assert_eq!(words, [42; 2]);
        }
        request
            .decode(
                &Adu::new(id, &[3, 4, 0xFA, 0x24, 0, 80]).unwrap(),
                &mut words,
            )
            .unwrap();
        assert_eq!(words, [0xFA24, 80]);
    }

    /// Check that a request cannot exceed the Modbus quantity limit or address space.
    #[test]
    fn reads_cannot_exceed_quantity_or_address_bounds() {
        assert_eq!(ReadHolding::new(0, 100, 0, 0), Err(ReadError::Quantity));
        assert_eq!(ReadHolding::new(0, 100, 0, 126), Err(ReadError::Quantity));
        assert_eq!(
            ReadHolding::new(0, 100, u16::MAX, 2),
            Err(ReadError::Address)
        );
    }
}
