//! Sized registers, read from a simulated function by the readers of `pci_configuration_space`.

use core::cell::Cell;

use pci_configuration_space::{
    BASE_ADDRESS_REGISTER_0, BaseAddressRegister, BaseAddressRegisterSlot, BusDeviceFunction,
    ConfigurationAccess, ENDPOINT_EXPANSION_ROM_BASE_ADDRESS_REGISTER,
    ExpansionRomBaseAddressRegister, Register, read_base_address_register,
    read_expansion_rom_base_address_register,
};

use super::topology::function_at;
use crate::FunctionDescription;

/// The type bits of an input and output (I/O) base address register.
pub(super) const IO_TYPE_BITS: u32 = 0b0001;
/// The type bits of a 32-bit memory register.
pub(super) const MEMORY_32_BIT_TYPE_BITS: u32 = 0b0000;
/// The type bits of a 64-bit memory register.
pub(super) const MEMORY_64_BIT_TYPE_BITS: u32 = 0b0100;
/// The type bits of a 32-bit prefetchable memory register.
pub(super) const PREFETCHABLE_32_BIT_TYPE_BITS: u32 = 0b1000;
/// The type bits of a 64-bit prefetchable memory register.
pub(super) const PREFETCHABLE_64_BIT_TYPE_BITS: u32 = 0b1100;

/// One register of a function with an endpoint header, at `first`, with firmware's address zero.
struct OneRegister {
    first: Register<u32>,
    type_bits: u32,
    size_bytes: u64,
    probing: [Cell<bool>; 2],
}

impl OneRegister {
    /// Which half of the register is at `register`: 0, or 1 for the upper half of a 64-bit one.
    fn half(&self, register: Register<u32>) -> Option<usize> {
        let is_64_bit = self.type_bits == MEMORY_64_BIT_TYPE_BITS
            || self.type_bits == PREFETCHABLE_64_BIT_TYPE_BITS;
        if register == self.first {
            Some(0)
        } else {
            (is_64_bit && register.offset() == self.first.offset() + 4).then_some(1)
        }
    }
}

impl ConfigurationAccess for OneRegister {
    fn read_u32(&self, _: BusDeviceFunction, register: Register<u32>) -> u32 {
        let Some(half) = self.half(register) else {
            return 0;
        };
        let mask = !(self.size_bytes - 1);
        let mask = if self.probing[half].get() { mask } else { 0 };
        if half == 0 {
            mask as u32 | self.type_bits
        } else {
            (mask >> 32) as u32
        }
    }

    fn write_u32(&self, _: BusDeviceFunction, register: Register<u32>, value: u32) {
        if let Some(half) = self.half(register) {
            // The expansion read-only memory (ROM) probe leaves the enable bit clear.
            self.probing[half].set(value | 1 == u32::MAX);
        }
    }
}

/// The base address register with these type bits and this size.
pub(super) fn sized_register(type_bits: u32, size_bytes: u64) -> BaseAddressRegister {
    let access = OneRegister {
        first: BASE_ADDRESS_REGISTER_0,
        type_bits,
        size_bytes,
        probing: Default::default(),
    };
    match read_base_address_register(function_at(0, 0, 0), &access, 0) {
        Ok(BaseAddressRegisterSlot::Sized(register)) => {
            assert_eq!(register.size_bytes(), size_bytes);
            register
        }
        other => panic!("the register was not sized: {other:?}"),
    }
}

/// The expansion read-only memory (ROM) register of this size.
pub(super) fn sized_expansion_rom(size_bytes: u64) -> ExpansionRomBaseAddressRegister {
    let access = OneRegister {
        first: ENDPOINT_EXPANSION_ROM_BASE_ADDRESS_REGISTER,
        type_bits: 0,
        size_bytes,
        probing: Default::default(),
    };
    let register = read_expansion_rom_base_address_register(function_at(0, 0, 0), &access)
        .unwrap()
        .unwrap();
    assert_eq!(register.size_bytes(), size_bytes);
    register
}

/// `function` with these registers, in successive slots from slot 0.
pub(super) fn holding(
    mut function: FunctionDescription,
    registers: &[BaseAddressRegister],
) -> FunctionDescription {
    let mut slot = 0;
    for register in registers {
        function.base_address_registers[slot] = Some(*register);
        slot += if register.is_64_bit() { 2 } else { 1 };
    }
    function
}
