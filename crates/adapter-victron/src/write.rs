//! Encode and check writes used by the mock actuator.
//!
//! A mode uses one word. A signed power target uses two words. The actuator
//! checks permission separately before it uses either request.
//!
//! # Example
//!
//! Encode a complete target as function 16, which writes multiple registers.
//! After the response, verify the unit, transaction, start address and
//! quantity. A matching response confirms only the Modbus exchange.

use tibber_victron_ems_protocol_modbus::{Adu, FramingError, Identity};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    Frame(FramingError),
    Function,
    Length,
    Echo,
    Exception(u8),
}

/// Private codec for the actuator's one-word mode and two-word setpoint.
pub(crate) struct WriteRequest {
    request: Adu,
}

impl WriteRequest {
    /// Build a write for the verified control mode register.
    pub fn mode(id: Identity, address: u16, value: [u8; 2]) -> Self {
        let [hi, lo] = address.to_be_bytes();
        Self {
            request: Adu::new(id, &[6, hi, lo, value[0], value[1]]).expect("fixed mode PDU"),
        }
    }

    /// Build a write for the signed setpoint using the verified width and encoding.
    pub fn setpoint(id: Identity, address: u16, value: [u8; 4]) -> Self {
        let [hi, lo] = address.to_be_bytes();
        Self {
            request: Adu::new(
                id,
                &[16, hi, lo, 0, 2, 4, value[0], value[1], value[2], value[3]],
            )
            .expect("fixed setpoint PDU"),
        }
    }

    /// Borrow the complete Modbus frame built for this write.
    pub fn request(&self) -> &Adu {
        &self.request
    }

    /// Check that the reply identifies the original write and echoes the expected
    /// operation.
    pub fn validate(&self, reply: &Adu) -> Result<(), WriteError> {
        reply
            .check_identity(self.request.identity())
            .map_err(WriteError::Frame)?;
        let expected = &self.request.pdu()[..5];
        let pdu = reply.pdu();
        if pdu[0] == expected[0] | 0x80 {
            return match pdu {
                [_, code] if *code != 0 => Err(WriteError::Exception(*code)),
                _ => Err(WriteError::Length),
            };
        }
        if pdu[0] != expected[0] {
            return Err(WriteError::Function);
        }
        if pdu.len() != expected.len() {
            return Err(WriteError::Length);
        }
        if pdu != expected {
            return Err(WriteError::Echo);
        }
        Ok(())
    }
}
