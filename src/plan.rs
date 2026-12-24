//! The plan of a Peripheral Component Interconnect (PCI) topology: the register writes that carry
//! it out, in order, in storage the caller lends.
//!
//! This module owns [`plan_bus_resources`], the [`RegisterWrite`] it returns, the [`PlanStorage`] it
//! works in and [`PlanError`], why it has no plan. No phase recurses and none allocates.

use core::fmt;

use pci_configuration_space::{
    BUS_NUMBERS_REGISTER, BusDeviceFunction, COMMAND_IO_SPACE_ENABLE, COMMAND_MEMORY_SPACE_ENABLE,
    COMMAND_REGISTER, Register, VENDOR_ID_REGISTER,
};

use crate::request::{BusRequest, FunctionKind};
use crate::topology::BusTopology;
use crate::walk::{
    FunctionPosition, first_position, last_position, next_position, previous_position,
    record_holders,
};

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
    pub const EMPTY: Self = Self {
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
}

impl BusStorage {
    /// The entry to fill a bus slice with.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the entry of a slice nothing was written to; considered Placeholder, which is longer for the same thing.
    pub const EMPTY: Self = Self {
        holder: FunctionPosition { bus: 0, index: 0 },
        bridges_behind: 0,
        bus_number: 0,
    };
}

/// The storage a caller lends to one plan.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the storage a caller lends to one plan; considered PlanBuffers, which says less about who owns it.
#[derive(Debug)]
pub struct PlanStorage<'a> {
    /// Where the writes of the plan go. In this version a plan has at most one entry per function,
    /// and two more per bridge.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what each entry holds.
    pub writes: &'a mut [RegisterWrite],

    /// One entry per bus of the topology. A longer slice is fine.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what each entry holds.
    pub buses: &'a mut [BusStorage],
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
    TooFewBuses {
        /// The length that suffices.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the length that suffices.
        needed: usize,
    },

    /// [`PlanStorage::writes`] is shorter than the plan.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the field of PlanStorage that is too short.
    TooFewWrites {
        /// The length that suffices.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names the length that suffices.
        needed: usize,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooFewBuses { needed } => write!(
                f,
                "the topology has {needed} buses, more than the bus storage holds"
            ),
            Self::TooFewWrites { needed } => write!(
                f,
                "the plan has {needed} writes, more than the write storage holds"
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
/// In this version a plan turns decode off and assigns bus numbers only, so a machine is left with
/// its functions' decode off. Applying it makes a device unreachable at the addresses it had, and
/// the caller must stop every driver and every bus master first. The functions answer on new bus
/// numbers afterward.
///
/// The contents of both slices of `storage` are unspecified after an error.
///
/// # Errors
///
/// - [`PlanError::TooFewBuses`]: [`PlanStorage::buses`] is shorter than the topology.
/// - [`PlanError::TooFewWrites`]: [`PlanStorage::writes`] is shorter than the plan. It carries the
///   length of the whole plan, so an empty slice works as a question.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-numbers. Names what the function plans, in the words of the crate name.
pub fn plan_bus_resources<'a>(
    topology: &BusTopology<'_>,
    storage: PlanStorage<'a>,
) -> Result<&'a [RegisterWrite], PlanError> {
    let buses = topology.buses();
    let PlanStorage {
        writes,
        buses: bus_storage,
    } = storage;
    let Some(bus_storage) = bus_storage.get_mut(..buses.len()) else {
        return Err(PlanError::TooFewBuses {
            needed: buses.len(),
        });
    };
    bus_storage.fill(BusStorage::EMPTY);
    record_holders(buses, bus_storage);

    let mut list = WriteList { writes, count: 0 };
    plan_decode_off(buses, bus_storage, &mut list);
    plan_cleared_bus_numbers(buses, bus_storage, &mut list);
    plan_assigned_bus_numbers(topology, bus_storage, &mut list);
    list.finish()
}

/// The writes of a plan: those that fit the caller's slice, and the count of all of them.
struct WriteList<'a> {
    writes: &'a mut [RegisterWrite],
    count: usize,
}

impl<'a> WriteList<'a> {
    /// Stores the write when there is room, and counts it in every case.
    fn push(&mut self, function: BusDeviceFunction, register: Register<u32>, value: u32) {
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
            .ok_or(PlanError::TooFewWrites { needed: self.count })
    }
}

/// The number of functions in the topology, which bounds the positions a phase visits.
fn function_count(buses: &[BusRequest<'_>]) -> usize {
    buses.iter().map(|bus| bus.functions.len()).sum()
}

/// Turns memory and input and output (I/O) decode off in each function that has one on, in
/// pre-order, at the address the caller gave.
fn plan_decode_off(buses: &[BusRequest<'_>], storage: &[BusStorage], list: &mut WriteList<'_>) {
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
    buses: &[BusRequest<'_>],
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
                .child_bus
                .map_or(0, |child_bus| storage[child_bus].bridges_behind);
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
    let root_bus_number = topology.bus_numbers().root_bus_number();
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
                .child_bus
                .map_or(0, |child_bus| storage[child_bus].bridges_behind);
            let subordinate = (next_bus_number + behind) as u8;
            next_bus_number += 1;
            if let Some(child_bus) = bridge.child_bus {
                storage[child_bus].bus_number = secondary;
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

/// `bus_device_function` with its bus replaced by `bus`.
fn at_bus(bus_device_function: BusDeviceFunction, bus: u8) -> BusDeviceFunction {
    BusDeviceFunction::with_segment_group(
        bus_device_function.segment_group(),
        bus,
        bus_device_function.device(),
        bus_device_function.function(),
    )
    .expect("the device and function come from a valid address")
}
