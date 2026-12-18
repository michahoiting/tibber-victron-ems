//! Build and decode complete Modbus TCP messages.
//!
//! A message has a header and a protocol data unit (PDU). The PDU contains
//! a function code and its data. TCP can split one message across several
//! reads or return several messages together.
//!
//! # Example
//!
//! Feed a partial header to the stream decoder. It keeps the bytes until
//! more arrive. When the complete message arrives, the decoder returns
//! one message and leaves any later bytes for the next call.

pub const MAX_ADU_BYTES: usize = 260;
const HEADER_PREFIX: usize = 6;
const HEADER_BYTES: usize = 7;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub transaction: u16,
    pub unit: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FramingError {
    Length,
    Protocol,
    Transaction,
    Unit,
}

#[derive(Clone, Debug)]
pub struct Adu {
    bytes: [u8; MAX_ADU_BYTES],
    length: usize,
}

impl Adu {
    /// Build a Modbus TCP frame from its identity and payload. Validate the payload length
    /// before encoding the header.
    pub fn new(identity: Identity, pdu: &[u8]) -> Result<Self, FramingError> {
        if pdu.is_empty() || pdu.len() > MAX_ADU_BYTES - HEADER_BYTES {
            return Err(FramingError::Length);
        }
        let length = HEADER_BYTES + pdu.len();
        let mut bytes = [0; MAX_ADU_BYTES];
        bytes[..2].copy_from_slice(&identity.transaction.to_be_bytes());
        bytes[4..6].copy_from_slice(&((pdu.len() + 1) as u16).to_be_bytes());
        bytes[6] = identity.unit;
        bytes[HEADER_BYTES..length].copy_from_slice(pdu);
        Ok(Self { bytes, length })
    }

    /// Borrow the complete frame, including the Modbus TCP header.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }

    /// Borrow the Modbus protocol payload, which starts with the function code.
    pub fn pdu(&self) -> &[u8] {
        &self.bytes[HEADER_BYTES..self.length]
    }

    /// Return the transaction and unit identity from the header.
    pub fn identity(&self) -> Identity {
        Identity {
            transaction: u16::from_be_bytes([self.bytes[0], self.bytes[1]]),
            unit: self.bytes[6],
        }
    }

    /// Check that a reply belongs to the expected transaction and unit.
    pub fn check_identity(&self, expected: Identity) -> Result<(), FramingError> {
        let identity = self.identity();
        if identity.transaction != expected.transaction {
            return Err(FramingError::Transaction);
        }
        if identity.unit != expected.unit {
            return Err(FramingError::Unit);
        }
        Ok(())
    }
}

/// Holds at most one ADU. After a framing error the stream must be closed.
pub struct StreamDecoder {
    bytes: [u8; MAX_ADU_BYTES],
    buffered: usize,
}

impl Default for StreamDecoder {
    /// Create an empty stream decoder.
    fn default() -> Self {
        Self {
            bytes: [0; MAX_ADU_BYTES],
            buffered: 0,
        }
    }
}

impl StreamDecoder {
    /// Report whether the decoder contains an incomplete frame.
    pub fn is_empty(&self) -> bool {
        self.buffered == 0
    }

    /// Consumes at most one ADU, retaining fragments for the next call.
    pub fn push(&mut self, input: &mut &[u8]) -> Result<Option<Adu>, FramingError> {
        self.fill_until(HEADER_PREFIX, input);
        if self.buffered < HEADER_PREFIX {
            return Ok(None);
        }
        if self.bytes[2..4] != [0, 0] {
            return Err(FramingError::Protocol);
        }
        let payload = usize::from(u16::from_be_bytes([self.bytes[4], self.bytes[5]]));
        if !(2..=MAX_ADU_BYTES - HEADER_PREFIX).contains(&payload) {
            return Err(FramingError::Length);
        }
        let length = HEADER_PREFIX + payload;
        self.fill_until(length, input);
        if self.buffered < length {
            return Ok(None);
        }
        self.buffered = 0;
        Ok(Some(Adu {
            bytes: self.bytes,
            length,
        }))
    }

    /// Copy only enough bytes to reach the next expected frame boundary.
    fn fill_until(&mut self, target: usize, input: &mut &[u8]) {
        let count = target.saturating_sub(self.buffered).min(input.len());
        self.bytes[self.buffered..self.buffered + count].copy_from_slice(&input[..count]);
        self.buffered += count;
        *input = &input[count..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: Identity = Identity {
        transaction: 42,
        unit: 100,
    };

    /// Check that splitting a maximum-size frame at any byte preserves data and identity.
    #[test]
    fn every_split_of_maximum_adu_preserves_identity_and_bytes() {
        let expected = Adu::new(ID, &[0xAB; 253]).unwrap();
        for split in 0..expected.as_bytes().len() {
            let (mut first, mut rest) = expected.as_bytes().split_at(split);
            let mut decoder = StreamDecoder::default();
            assert!(decoder.push(&mut first).unwrap().is_none());
            let frame = decoder.push(&mut rest).unwrap().unwrap();
            assert!(rest.is_empty());
            assert!(decoder.is_empty());
            assert_eq!(frame.as_bytes(), expected.as_bytes());
            assert_eq!(frame.check_identity(ID), Ok(()));
        }
    }

    /// Check that the decoder separates coalesced frames and rejects the wrong response
    /// identity.
    #[test]
    fn coalesced_frames_and_mismatched_response_identity() {
        let other_id = Identity {
            transaction: 43,
            unit: 99,
        };
        let request = Adu::new(ID, &[3, 0, 0, 0, 1]).unwrap();
        let other = Adu::new(other_id, &[4, 0, 0, 0, 2]).unwrap();
        let mut input = [0; 24];
        input[..12].copy_from_slice(request.as_bytes());
        input[12..].copy_from_slice(other.as_bytes());
        let mut pending = &input[..];
        let mut decoder = StreamDecoder::default();
        assert_eq!(decoder.push(&mut pending).unwrap().unwrap().identity(), ID);
        let frame = decoder.push(&mut pending).unwrap().unwrap();
        assert_eq!(frame.identity(), other_id);
        assert!(pending.is_empty());
        assert_eq!(frame.check_identity(ID), Err(FramingError::Transaction));
        assert_eq!(
            frame.check_identity(Identity {
                unit: ID.unit,
                ..other_id
            }),
            Err(FramingError::Unit)
        );
    }

    /// Check that invalid protocol and length fields fail at the header boundary.
    #[test]
    fn rejects_invalid_protocol_and_lengths_at_the_header() {
        for (prefix, error) in [
            ([0, 1, 0, 1, 0, 2], FramingError::Protocol),
            ([0, 1, 0, 0, 0, 0], FramingError::Length),
            ([0, 1, 0, 0, 0, 1], FramingError::Length),
            ([0, 1, 0, 0, 0, 255], FramingError::Length),
        ] {
            assert_eq!(
                StreamDecoder::default().push(&mut &prefix[..]).unwrap_err(),
                error
            );
        }
    }
}
