//! The plan of a Peripheral Component Interconnect (PCI) topology: the register writes that carry
//! it out, in order, in storage the caller lends.
//!
//! This module owns [`plan_bus_resources`], the [`RegisterWrite`] it returns, the [`PlanStorage`] it
//! works in and [`PlanError`], why it has no plan. The assignment of addresses is in the
//! `allocation` module. No phase recurses and none allocates.

use core::fmt;

use pci_configuration_space::{
    BUS_NUMBERS_REGISTER, BusDeviceFunction, COMMAND_IO_SPACE_ENABLE, COMMAND_MEMORY_SPACE_ENABLE,
    COMMAND_REGISTER, Register, VENDOR_ID_REGISTER,
};

use crate::allocation::{function_requests, needed_ranges, plan_allocation};
use crate::request::{BusDescription, FunctionKind, RootBusWindows};
use crate::sizing::{PerSpace, Requirement, plan_availability, plan_window_sizes};
use crate::topology::BusTopology;
use crate::walk::{
    FunctionPosition, first_position, last_position, next_position, previous_position,
    record_holders,
};
use crate::window::{ResourceSpace, ResourceWindow};

/// The double word that holds the command register, with the status register above it.
const COMMAND_DOUBLE_WORD: Register<u32> = Register::new(COMMAND_REGISTER.offset());

/// One write of a whole double word of configuration space.
///
/// A caller applies it with
/// `pci_configuration_space::write(write.function, access, write.register, write.value)`. Where a
/// status register shares the double word, its half is zero, and a zero leaves its
/// write-one-to-clear bits as they were.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names one write to a register in configuration space; considered ConfigurationWrite, which does not say that it is one register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterWrite {
    /// The function to write, at the address it answers at when this write is applied.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what it holds.
    pub function: BusDeviceFunction,

    /// The register to write.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what it holds.
    pub register: Register<u32>,

    /// The value to write.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what it holds.
    pub value: u32,
}

impl RegisterWrite {
    /// The entry to fill a write slice with: a zero for the vendor identification of function
    /// 00:00.0. That register is read-only, so applying an unused entry by mistake changes nothing.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the entry of a slice nothing was written to; considered Placeholder, which is longer for the same thing.
    pub const PLACEHOLDER: Self = Self {
        function: match BusDeviceFunction::new(0, 0, 0) {
            Ok(function) => function,
            Err(_) => panic!("00:00.0 is not an address"),
        },
        register: VENDOR_ID_REGISTER,
        value: 0,
    };
}

/// What the planner keeps for one bus while it works.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the storage the planner keeps for one bus; considered BusState, which reads as the state of the machine.
#[derive(Debug, Clone, Copy)]
pub struct BusStorage {
    /// The bridge that names this bus. It means nothing for bus 0.
    pub(crate) holder: FunctionPosition,
    /// The number of bridges on this bus and behind it.
    pub(crate) bridges_behind: u16,
    /// The bus number the plan gives this bus.
    pub(crate) bus_number: u8,
    /// The spaces this bus has a window in.
    pub(crate) available: PerSpace<bool>,
    /// What the functions of this bus and the bridge windows on it need, in each space.
    pub(crate) requirements: PerSpace<Requirement>,
    /// The windows the functions of this bus draw from. For bus 0 they are the root windows.
    pub(crate) windows: PerSpace<Option<ResourceWindow>>,
}

impl BusStorage {
    /// The entry to fill a bus slice with.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the entry of a slice nothing was written to; considered Placeholder, which is longer for the same thing.
    pub const EMPTY: Self = Self {
        holder: FunctionPosition { bus: 0, index: 0 },
        bridges_behind: 0,
        bus_number: 0,
        available: PerSpace {
            io: false,
            memory: false,
            prefetchable_memory: false,
        },
        requirements: PerSpace {
            io: Requirement::NONE,
            memory: Requirement::NONE,
            prefetchable_memory: Requirement::NONE,
        },
        windows: PerSpace::NO_WINDOWS,
    };
}

/// The storage a caller lends to one plan.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the storage a caller lends to one plan; considered PlanBuffers, which says less about who owns it.
#[derive(Debug)]
pub struct PlanStorage<'a> {
    /// Where the writes of the plan go. 9 entries for each endpoint and 13 for each bridge always
    /// suffice.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what each entry holds.
    pub writes: &'a mut [RegisterWrite],

    /// One entry per bus of the topology. A longer slice is fine.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what each entry holds.
    pub buses: &'a mut [BusStorage],

    /// The planner keeps the ranges of one bus at a time here. 7 entries for each endpoint and 5
    /// for each bridge of the fullest bus always suffice. What the slice holds afterward is
    /// unspecified.
    ///
    /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names what each entry holds.
    pub ranges: &'a mut [Option<ResourceWindow>],
}

/// Why [`plan_bus_resources`] has no plan.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the refusals of plan_bus_resources; follows the crate's error enum naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlanError {
    /// [`PlanStorage::buses`] is shorter than the topology.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the field of PlanStorage that is too short.
    TooManyBuses {
        /// The length that suffices.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the length that suffices.
        needed: usize,
    },

    /// [`PlanStorage::writes`] is shorter than the plan.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the field of PlanStorage that is too short.
    TooManyWrites {
        /// The length that suffices.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the length that suffices.
        needed: usize,
    },

    /// A base address register or expansion read-only memory (ROM) register has no window to go
    /// in.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the refusal of a request that no window of its bus can hold; considered NoWindow, which reads as a missing register.
    WindowUnavailable {
        /// The function, at the address the caller gave.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the function at fault and the space it needed.
        function: BusDeviceFunction,
        /// The space the register wanted.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the function at fault and the space it needed.
        space: ResourceSpace,
    },

    /// The window is larger than the addresses that the bridge's own registers, or the registers
    /// behind it, can take.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the refusal of a window that the registers of a bridge cannot describe; considered WindowTooLarge, which hides that the limit is the width of the registers.
    WindowTooLarge {
        /// The bridge, at the address the caller gave.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the function at fault and the space it needed.
        function: BusDeviceFunction,
        /// The space of the window.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/3-window-sizes. Names the function at fault and the space it needed.
        space: ResourceSpace,
    },

    /// [`PlanStorage::ranges`] is shorter than the requests of the fullest bus.
    ///
    /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names the field of PlanStorage that is too short.
    TooManyRanges {
        /// The length that suffices.
        ///
        /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names the length that suffices.
        needed: usize,
    },

    /// A window of the root bus has no room for a register or a bridge window.
    ///
    /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names the refusal of a request that its window has no room for; follows RangeLedgerError.
    NoRoom {
        /// The function, at the address the caller gave. It is an endpoint or bridge on the root
        /// bus. A bridge is named for its window as well as for its own registers. The planner
        /// places requests from the largest alignment down and does not search for another
        /// arrangement, so this refusal does not prove that none exists.
        ///
        /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names the function that found no room and the space it needed.
        function: BusDeviceFunction,
        /// The space of the window that has no room.
        ///
        /// Name: provisional, minted 2026-12-25 (UTC) by lane/3-addresses. Names the function that found no room and the space it needed.
        space: ResourceSpace,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooManyBuses { needed } => write!(
                f,
                "the topology has {needed} buses, more than the bus storage holds"
            ),
            Self::TooManyWrites { needed } => write!(
                f,
                "the plan has {needed} writes, more than the write storage holds"
            ),
            Self::WindowUnavailable { function, space } => write!(
                f,
                "function {function} needs {space} space, and no window of its bus provides it"
            ),
            Self::WindowTooLarge { function, space } => write!(
                f,
                "the window of bridge {function} in {space} space cannot hold what is behind it"
            ),
            Self::TooManyRanges { needed } => write!(
                f,
                "the plan needs {needed} range entries, more than the range storage holds"
            ),
            Self::NoRoom { function, space } => write!(
                f,
                "the {space} window of the bus of function {function} has no room for it"
            ),
        }
    }
}

impl core::error::Error for PlanError {}

/// Plans the buses of `topology` and returns the register writes that carry the plan out.
///
/// The writes come back in the order the caller must apply them, all of them, with nothing else
/// touching these functions in between.
///
/// The topology must describe every function on the root bus and behind it. A bridge left out keeps
/// the bus numbers firmware gave it, and the plan can give the same numbers to another bridge. Any
/// function left out keeps its decode on.
///
/// Applying it makes a device unreachable at the addresses it had, and the caller must stop every
/// driver and every bus master first. The functions answer on new bus numbers afterward.
///
/// `root_bus_windows` are the windows the root bus may use.
///
/// After the last write every function decodes the spaces it has registers in, at its new
/// addresses. The bus master bit is as the caller gave it, and a bridge needs that bit on for the
/// devices behind it to start transactions.
///
/// The contents of the three slices of `storage` are unspecified after an error.
///
/// # Errors
///
/// The refusals are checked in this order.
///
/// - [`PlanError::TooManyBuses`]: [`PlanStorage::buses`] is shorter than the topology.
/// - [`PlanError::WindowUnavailable`]: a register has no window to go in. It names the first one
///   from the root down, the registers of a function in slot order and then its expansion
///   read-only memory (ROM) register.
/// - [`PlanError::WindowTooLarge`]: a bridge window, sized from the leaves up, cannot be described.
///   It names a bridge that has no such bridge behind it.
/// - [`PlanError::TooManyRanges`]: [`PlanStorage::ranges`] is shorter than the requests of the
///   fullest bus in one address space.
/// - [`PlanError::NoRoom`]: a window of the root bus has no room for a register or a bridge
///   window.
/// - [`PlanError::TooManyWrites`]: [`PlanStorage::writes`] is shorter than the plan. It carries the
///   length of the whole plan, so an empty slice works as a question.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what the function plans, in the words of the crate name.
pub fn plan_bus_resources<'a>(
    topology: &BusTopology<'_>,
    root_bus_windows: RootBusWindows,
    storage: PlanStorage<'a>,
) -> Result<&'a [RegisterWrite], PlanError> {
    let buses = topology.buses();
    let PlanStorage {
        writes,
        buses: bus_storage,
        ranges,
    } = storage;
    let Some(bus_storage) = bus_storage.get_mut(..buses.len()) else {
        return Err(PlanError::TooManyBuses {
            needed: buses.len(),
        });
    };
    bus_storage.fill(BusStorage::EMPTY);
    record_holders(buses, bus_storage);
    plan_availability(buses, bus_storage, root_bus_windows)?;
    plan_window_sizes(buses, bus_storage)?;
    let needed = needed_ranges(buses, bus_storage);
    if ranges.len() < needed {
        return Err(PlanError::TooManyRanges { needed });
    }
    bus_storage[0].windows = PerSpace {
        io: root_bus_windows.io,
        memory: root_bus_windows.memory,
        prefetchable_memory: root_bus_windows.prefetchable_memory,
    };

    let mut list = WriteList { writes, count: 0 };
    plan_decode_off(buses, bus_storage, &mut list);
    plan_cleared_bus_numbers(buses, bus_storage, &mut list);
    plan_assigned_bus_numbers(topology, bus_storage, &mut list);
    plan_allocation(buses, bus_storage, ranges, &mut list)?;
    plan_decode_on(buses, bus_storage, &mut list);
    list.finish()
}

/// The writes of a plan: those that fit the caller's slice, and the count of all of them.
pub(crate) struct WriteList<'a> {
    writes: &'a mut [RegisterWrite],
    count: usize,
}

impl<'a> WriteList<'a> {
    /// Stores the write when there is room, and counts it in every case.
    pub(crate) fn push(
        &mut self,
        function: BusDeviceFunction,
        register: Register<u32>,
        value: u32,
    ) {
        if let Some(entry) = self.writes.get_mut(self.count) {
            *entry = RegisterWrite {
                function,
                register,
                value,
            };
        }
        self.count += 1;
    }

    /// The written prefix of the slice, when every write fitted.
    fn finish(self) -> Result<&'a [RegisterWrite], PlanError> {
        let writes: &'a [RegisterWrite] = self.writes;
        writes
            .get(..self.count)
            .ok_or(PlanError::TooManyWrites { needed: self.count })
    }
}

/// The number of functions in the topology, which bounds the positions a phase visits.
pub(crate) fn function_count(buses: &[BusDescription<'_>]) -> usize {
    buses.iter().map(|bus| bus.functions.len()).sum()
}

/// Turns memory and input and output (I/O) decode off in each function that has one on, in
/// pre-order, at the address the caller gave.
fn plan_decode_off(buses: &[BusDescription<'_>], storage: &[BusStorage], list: &mut WriteList<'_>) {
    let mut cursor = first_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        let command = function.command;
        let disabled = command & !COMMAND_MEMORY_SPACE_ENABLE & !COMMAND_IO_SPACE_ENABLE;
        if disabled != command {
            list.push(
                function.bus_device_function,
                COMMAND_DOUBLE_WORD,
                u32::from(disabled),
            );
        }
        cursor = next_position(buses, storage, position);
    }
}

/// Clears the bus numbers of each bridge in reverse pre-order, at the address the caller gave, and
/// counts the bridges behind each bus. The deepest bridge goes first, so each write still reaches
/// its bridge through the numbers firmware assigned.
fn plan_cleared_bus_numbers(
    buses: &[BusDescription<'_>],
    storage: &mut [BusStorage],
    list: &mut WriteList<'_>,
) {
    let mut cursor = last_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        if let FunctionKind::Bridge(bridge) = function.kind {
            list.push(function.bus_device_function, BUS_NUMBERS_REGISTER, 0);
            // Reverse pre-order has visited all of the child bus, so its count is complete.
            let behind = bridge
                .child_bus_index
                .map_or(0, |child_bus_index| storage[child_bus_index].bridges_behind);
            storage[position.bus].bridges_behind += 1 + behind;
        }
        cursor = previous_position(buses, storage, position);
    }
}

/// Assigns bus numbers in pre-order, so each write reaches its bridge through the numbers already
/// assigned above it.
fn plan_assigned_bus_numbers(
    topology: &BusTopology<'_>,
    storage: &mut [BusStorage],
    list: &mut WriteList<'_>,
) {
    let buses = topology.buses();
    let root_bus_number = topology.bus_number_range().root_bus_number();
    storage[0].bus_number = root_bus_number;
    // A `u16`, because the counter can reach a ceiling of 256 after the last bridge.
    let mut next_bus_number = u16::from(root_bus_number) + 1;
    let mut cursor = first_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        if let FunctionKind::Bridge(bridge) = function.kind {
            let primary = storage[position.bus].bus_number;
            // The topology has at most as many bridges as bus numbers above the root and below
            // the ceiling, so `secondary` and `subordinate` are below the ceiling, at most 255.
            let secondary = next_bus_number as u8;
            let behind = bridge
                .child_bus_index
                .map_or(0, |child_bus_index| storage[child_bus_index].bridges_behind);
            let subordinate = (next_bus_number + behind) as u8;
            next_bus_number += 1;
            if let Some(child_bus_index) = bridge.child_bus_index {
                storage[child_bus_index].bus_number = secondary;
            }
            list.push(
                at_bus(function.bus_device_function, primary),
                BUS_NUMBERS_REGISTER,
                u32::from_le_bytes([primary, secondary, subordinate, 0]),
            );
        }
        cursor = next_position(buses, storage, position);
    }
}

/// Turns decode on in reverse pre-order, so a bridge opens after everything behind it, at the
/// assigned bus number. A function gets the decode bits its requests need and no others, and is
/// written only when that differs from the command with both bits off.
fn plan_decode_on(buses: &[BusDescription<'_>], storage: &[BusStorage], list: &mut WriteList<'_>) {
    let mut cursor = last_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        let bus = &storage[position.bus];
        let disabled = function.command & !COMMAND_MEMORY_SPACE_ENABLE & !COMMAND_IO_SPACE_ENABLE;
        let mut command = disabled;
        for request in function_requests(function, bus, storage) {
            command |= match request.space {
                ResourceSpace::Io => COMMAND_IO_SPACE_ENABLE,
                ResourceSpace::Memory | ResourceSpace::PrefetchableMemory => {
                    COMMAND_MEMORY_SPACE_ENABLE
                }
            };
        }
        if command != disabled {
            list.push(
                at_bus(function.bus_device_function, bus.bus_number),
                COMMAND_DOUBLE_WORD,
                u32::from(command),
            );
        }
        cursor = previous_position(buses, storage, position);
    }
}

/// `bus_device_function` with its bus replaced by `bus`.
pub(crate) fn at_bus(bus_device_function: BusDeviceFunction, bus: u8) -> BusDeviceFunction {
    BusDeviceFunction::with_segment_group(
        bus_device_function.segment_group(),
        bus,
        bus_device_function.device(),
        bus_device_function.function(),
    )
    .expect("the device and function come from a valid address")
}
