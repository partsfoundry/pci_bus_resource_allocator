//! The description of a Peripheral Component Interconnect (PCI) topology that a caller hands in.
//!
//! This module owns the description types: the bus numbers a plan may use, the windows of the root bus,
//! and each bus, function and bridge as firmware numbered and sized them. The types hold what the
//! caller read and check nothing about each other; [`BusTopology`](crate::BusTopology) does that.

use pci_configuration_space::{
    BaseAddressRegister, BusDeviceFunction, ExpansionRomBaseAddressRegister,
};

use crate::window::ResourceWindow;

/// The bus numbers a plan may use: from the root bus number up to, but not including, the ceiling.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BusNumberRange {
    root_bus_number: u8,
    ceiling: u16,
}

impl BusNumberRange {
    /// Builds the range that starts at `root_bus_number` and ends below `ceiling`.
    ///
    /// Returns `None` when `ceiling` is above 256, or when `root_bus_number` is not below `ceiling`,
    /// which covers a ceiling of zero.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub const fn new(root_bus_number: u8, ceiling: u16) -> Option<Self> {
        if ceiling > 256 || root_bus_number as u16 >= ceiling {
            return None;
        }
        Some(Self {
            root_bus_number,
            ceiling,
        })
    }

    /// The number of the root bus, the first number of the range.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub const fn root_bus_number(&self) -> u8 {
        self.root_bus_number
    }

    /// One past the last bus number of the range, at most 256.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub const fn ceiling(&self) -> u16 {
        self.ceiling
    }
}

/// The windows the root bus may use, as addresses on the bus. A host bridge may translate them, so
/// they can differ from the addresses of the processor.
///
/// `None` means that the host bridge has no such window. A machine without a separate prefetchable
/// window gives `None` there, and prefetchable registers then use the memory window. `memory` and
/// `prefetchable_memory` may overlap or be equal, and no address is given out twice. A window that
/// starts at address 0 lets a register be placed at 0, which some software reads as unassigned.
///
/// A plan takes one window for each space. When a host bridge has several ranges in one space, the
/// caller picks one.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootBusWindows {
    /// The window in input and output (I/O) space.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub io: Option<ResourceWindow>,

    /// The window in memory space.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub memory: Option<ResourceWindow>,

    /// The window in prefetchable memory space.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub prefetchable_memory: Option<ResourceWindow>,
}

/// One bus, as firmware numbered it. Bus 0 of the slice a caller hands in is the root bus.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy)]
pub struct BusDescription<'a> {
    /// The functions on this bus.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub functions: &'a [FunctionDescription],
}

/// One function on a bus.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy)]
pub struct FunctionDescription {
    /// The address the function answers at now.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub bus_device_function: BusDeviceFunction,

    /// The header layout of the function, with what a bridge carries beyond an endpoint.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub kind: FunctionKind,

    /// The command register, as `pci_configuration_space::command` read it.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub command: u16,

    /// The sized base address registers: index `i` is slot `i`. The upper half of a 64-bit
    /// register is `None`, as `BaseAddressRegisterSlot::UpperHalf` is. A bridge has slots 0 and 1
    /// only.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub base_address_registers: [Option<BaseAddressRegister>; 6],

    /// The sized expansion read-only memory (ROM) base address register, when the function has one.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub expansion_rom: Option<ExpansionRomBaseAddressRegister>,
}

/// The header layout of a function.
///
/// The crate describes header types 0 and 1 only. It has no form for header type 2.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy)]
pub enum FunctionKind {
    /// A function with a header of type 0.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    Endpoint,

    /// A function with a header of type 1, a bridge to another bus.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    Bridge(BridgeDescription),
}

/// What a bridge carries beyond the fields every function has.
///
/// The four booleans say what a register read alone does not tell, because a missing window and
/// an open window at zero read alike.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy)]
pub struct BridgeDescription {
    /// The bus behind the bridge, as an index into the slice of buses, or `None` when nothing is
    /// described behind it. A bridge with no described bus still takes one bus number.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub child_bus_index: Option<usize>,

    /// The secondary bus number firmware wrote in the bridge: what `BridgeBuses::secondary` in
    /// `pci_configuration_space` returned, the number the functions of the child bus answer on now.
    /// It is not read when `child_bus_index` is `None`.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub secondary_bus_number: u8,

    /// Whether the bridge has an input and output (I/O) window.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub has_io_window: bool,

    /// Whether the I/O window takes 32-bit addresses. It means nothing when the bridge has no I/O
    /// window.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub io_is_32_bit: bool,

    /// Whether the bridge has a prefetchable memory window.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub has_prefetchable_memory_window: bool,

    /// Whether the prefetchable memory window takes 64-bit addresses. It means nothing when the
    /// bridge has no prefetchable memory window.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub prefetchable_memory_is_64_bit: bool,
}
