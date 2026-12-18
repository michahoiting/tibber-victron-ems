//! Validate requests and build replies for a Modbus register server.
//!
//! A register table groups words by purpose. Function 03 reads holding
//! registers. Function 04 reads input registers. Functions 06 and 16
//! write holding registers when the supplied bank permits the write.
//!
//! # Example
//!
//! A client asks to write two words with function 16. The server checks the
//! byte count and address span first. If one byte is missing, it returns an
//! exception before it calls the register bank.

use crate::Adu;

pub const MAX_READ_WORDS: usize = 125;
pub const MAX_WRITE_WORDS: usize = 123;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Exception {
    IllegalFunction = 1,
    IllegalAddress = 2,
    IllegalValue = 3,
    ServerFailure = 4,
    GatewayTargetUnavailable = 11,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegisterTable {
    Holding,
    Input,
}

/// Address spans are validated by the codec before reaching this interface.
/// Implementations must reject invalid or protected writes without partial mutation.
pub trait Registers {
    /// Read the requested words in the selected register space into the response buffer.
    fn read_registers(
        &mut self,
        unit: u8,
        table: RegisterTable,
        address: u16,
        words: &mut [u16],
    ) -> Result<(), Exception>;

    /// Handle a complete holding-register write and return an exception when the bank
    /// rejects it.
    fn write_registers(&mut self, unit: u8, address: u16, words: &[u16]) -> Result<(), Exception>;
}

/// Build a Modbus reply with the request identity and the operation result.
pub fn respond(request: &Adu, registers: &mut impl Registers) -> Adu {
    let identity = request.identity();
    let mut reply = [0; 2 + 2 * MAX_READ_WORDS];
    let length = match process(request.pdu(), identity.unit, registers, &mut reply) {
        Ok(length) => length,
        Err(error) => {
            reply[..2].copy_from_slice(&[request.pdu()[0] | 0x80, error as u8]);
            2
        }
    };
    Adu::new(identity, &reply[..length]).expect("function replies fit in an ADU")
}

/// Validate the function and payload, then apply the supported read or write to the
/// register bank.
fn process(
    pdu: &[u8],
    unit: u8,
    registers: &mut impl Registers,
    reply: &mut [u8],
) -> Result<usize, Exception> {
    let function = pdu[0];
    match function {
        3 | 4 => {
            let [_, start_hi, start_lo, count_hi, count_lo] = pdu else {
                return Err(Exception::IllegalValue);
            };
            let address = u16::from_be_bytes([*start_hi, *start_lo]);
            let count = validate_span(
                address,
                u16::from_be_bytes([*count_hi, *count_lo]),
                MAX_READ_WORDS,
            )?;
            let table = if function == 3 {
                RegisterTable::Holding
            } else {
                RegisterTable::Input
            };
            let mut words = [0; MAX_READ_WORDS];
            registers.read_registers(unit, table, address, &mut words[..count])?;
            reply[..2].copy_from_slice(&[function, (count * 2) as u8]);
            for (output, word) in reply[2..]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(&words[..count])
            {
                *output = word.to_be_bytes();
            }
            Ok(2 + count * 2)
        }
        6 => {
            let [_, start_hi, start_lo, value_hi, value_lo] = pdu else {
                return Err(Exception::IllegalValue);
            };
            let address = u16::from_be_bytes([*start_hi, *start_lo]);
            let value = u16::from_be_bytes([*value_hi, *value_lo]);
            registers.write_registers(unit, address, &[value])?;
            reply[..5].copy_from_slice(pdu);
            Ok(5)
        }
        16 => {
            let [
                _,
                start_hi,
                start_lo,
                count_hi,
                count_lo,
                byte_count,
                values @ ..,
            ] = pdu
            else {
                return Err(Exception::IllegalValue);
            };
            let address = u16::from_be_bytes([*start_hi, *start_lo]);
            let count = validate_span(
                address,
                u16::from_be_bytes([*count_hi, *count_lo]),
                MAX_WRITE_WORDS,
            )?;
            if values.len() != count * 2 || values.len() != usize::from(*byte_count) {
                return Err(Exception::IllegalValue);
            }
            let mut words = [0; MAX_WRITE_WORDS];
            for (word, bytes) in words.iter_mut().zip(values.as_chunks::<2>().0) {
                *word = u16::from_be_bytes(*bytes);
            }
            registers.write_registers(unit, address, &words[..count])?;
            reply[..5].copy_from_slice(&pdu[..5]);
            Ok(5)
        }
        _ => Err(Exception::IllegalFunction),
    }
}

/// Check that the quantity meets the protocol limit and the register span fits the address
/// space.
fn validate_span(start: u16, count: u16, limit: usize) -> Result<usize, Exception> {
    if count == 0 || usize::from(count) > limit {
        return Err(Exception::IllegalValue);
    }
    start
        .checked_add(count - 1)
        .ok_or(Exception::IllegalAddress)?;
    Ok(usize::from(count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;

    #[derive(Default)]
    struct Bank(u16, usize);
    impl Registers for Bank {
        /// Read test values from the fixture bank.
        fn read_registers(
            &mut self,
            _: u8,
            table: RegisterTable,
            _: u16,
            words: &mut [u16],
        ) -> Result<(), Exception> {
            words.fill(if table == RegisterTable::Holding {
                self.0
            } else {
                42
            });
            Ok(())
        }

        /// Record a test write in the fixture bank.
        fn write_registers(&mut self, _: u8, address: u16, words: &[u16]) -> Result<(), Exception> {
            if usize::from(address) + words.len() > 123 {
                return Err(Exception::IllegalAddress);
            }
            self.0 = words[0];
            self.1 += 1;
            Ok(())
        }
    }

    /// Build a request for the test transaction and payload.
    fn request(bank: &mut Bank, pdu: &[u8]) -> Adu {
        let identity = Identity {
            transaction: 0xCAFE,
            unit: 100,
        };
        let response = respond(&Adu::new(identity, pdu).unwrap(), bank);
        assert_eq!(response.identity(), identity);
        response
    }

    /// Check the supported functions at their maximum permitted register quantities.
    #[test]
    fn supported_functions_and_largest_quantities() {
        let mut bank = Bank::default();
        assert_eq!(
            request(&mut bank, &[6, 0, 0, 0x12, 0x34]).pdu(),
            [6, 0, 0, 0x12, 0x34]
        );
        let holding = request(&mut bank, &[3, 0, 0, 0, 125]);
        assert_eq!(&holding.pdu()[..4], &[3, 250, 0x12, 0x34]);
        assert_eq!(holding.pdu().len(), 252);
        assert_eq!(request(&mut bank, &[4, 0, 0, 0, 1]).pdu(), [4, 2, 0, 42]);
        let mut multiple = [0; 252];
        multiple[..6].copy_from_slice(&[16, 0, 0, 0, 123, 246]);
        multiple[7] = 9;
        assert_eq!(request(&mut bank, &multiple).pdu(), [16, 0, 0, 0, 123]);
        assert_eq!((bank.0, bank.1), (9, 2));
    }

    /// Check that rejected requests never reach the mutation path.
    #[test]
    fn invalid_requests_never_mutate_registers() {
        let mut bank = Bank(42, 0);
        for (pdu, exception) in [
            (&[43][..], [0xAB, 1]),
            (&[3, 0, 0, 0, 126], [0x83, 3]),
            (&[4, 0xFF, 0xFF, 0, 2], [0x84, 2]),
            (&[6, 0, 123, 0, 2], [0x86, 2]),
            (&[16, 0, 0, 0, 124, 0], [0x90, 3]),
            (&[16, 0, 0, 0, 2, 2, 0, 1], [0x90, 3]),
            (&[16, 0, 122, 0, 2, 4, 0, 1, 0, 2], [0x90, 2]),
        ] {
            assert_eq!(request(&mut bank, pdu).pdu(), exception);
        }
        assert_eq!((bank.0, bank.1), (42, 0));
    }
}
