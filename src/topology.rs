//! A Peripheral Component Interconnect (PCI) topology that has been checked.
//!
//! This module owns [`BusTopology`], the proof that the buses a caller described form one tree
//! with bus 0 at its root, numbered as their bridges say, and [`TopologyError`], why a
//! description is refused. No check recurses and none allocates.

use core::fmt;

use pci_configuration_space::BusDeviceFunction;

use crate::request::{
    BridgeDescription, BusDescription, BusNumberRange, FunctionDescription, FunctionKind,
};

/// A description of buses that passed every check of [`BusTopology::new`].
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the validated tree of buses; considered BusTree, which is less common in the PCI literature.
#[derive(Debug, Clone, Copy)]
pub struct BusTopology<'a> {
    buses: &'a [BusDescription<'a>],
    bus_number_range: BusNumberRange,
}

impl<'a> BusTopology<'a> {
    /// Checks `buses`, of which bus 0 is the root bus, against `bus_number_range`.
    ///
    /// # Errors
    ///
    /// The checks run in this order, and the first refusal is returned. Slice order is buses by
    /// index, and functions by index within a bus.
    ///
    /// 1. [`TopologyError::NoRootBus`]: `buses` is empty.
    /// 2. [`TopologyError::TooManyBridges`]: the root bus and the bridges, one number each, do
    ///    not fit below the ceiling.
    /// 3. [`TopologyError::InvalidChildBus`]: a bridge names the root bus or a bus outside the slice.
    /// 4. [`TopologyError::DuplicateChildBus`] or [`TopologyError::UnreachableBus`]: a bus other than the
    ///    root bus is named by two bridges, or by none.
    /// 5. [`TopologyError::UnreachableBus`]: the bridges above a bus do not lead to the root bus.
    /// 6. [`TopologyError::MixedSegmentGroups`] or [`TopologyError::BusNumberMismatch`]: a function is
    ///    in another segment group than the first one, or not on the bus number of its bus.
    /// 7. [`TopologyError::DuplicateBusNumber`]: two buses with functions have one bus number.
    /// 8. [`TopologyError::DuplicateFunction`]: a bus describes one function twice.
    /// 9. [`TopologyError::SlotOutOfRange`], [`TopologyError::UpperHalfOutOfRange`] or
    ///    [`TopologyError::UpperHalfOccupied`]: a base address register is where the header of its
    ///    function has no room for it.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. The crate's constructor name; refuses a description that is not one tree of buses, numbered as its bridges say, with registers that fit their headers.
    pub fn new(
        buses: &'a [BusDescription<'a>],
        bus_number_range: BusNumberRange,
    ) -> Result<Self, TopologyError> {
        check_root_bus(buses)?;
        check_bus_number_count(buses, bus_number_range)?;
        check_links(buses)?;
        check_segment_groups_and_bus_numbers(buses, bus_number_range)?;
        check_distinct_bus_numbers(buses)?;
        check_distinct_functions(buses)?;
        check_register_slots(buses)?;
        Ok(Self {
            buses,
            bus_number_range,
        })
    }

    /// The buses the topology was built from.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the values the topology was built from.
    #[must_use]
    pub const fn buses(&self) -> &'a [BusDescription<'a>] {
        self.buses
    }

    /// The bus numbers the topology was checked against.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the values the topology was built from.
    #[must_use]
    pub const fn bus_number_range(&self) -> BusNumberRange {
        self.bus_number_range
    }
}

/// Why [`BusTopology::new`] refused a description.
///
/// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusals of BusTopology::new; follows the crate's error enum naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TopologyError {
    /// The slice of buses is empty.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    NoRootBus,

    /// The root bus and the bridges do not fit below the ceiling.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    TooManyBridges {
        /// The first bridge in slice order.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The ceiling of the bus numbers.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the ceiling of the BusNumberRange.
        ceiling: u16,
    },

    /// A bridge names the root bus or a bus outside the slice.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    InvalidChildBus {
        /// The bridge.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The bus index the bridge names.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the child_bus_index of the bridge.
        child_bus_index: usize,
    },

    /// A bridge names a bus that an earlier bridge already names.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    DuplicateChildBus {
        /// The later bridge.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The bus index the bridge names.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the child_bus_index of the bridge.
        child_bus_index: usize,
    },

    /// No chain of bridges leads from the root bus to this bus.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    UnreachableBus {
        /// The index of the bus.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the index of the bus.
        bus: usize,
    },

    /// A function is in another segment group than the first one.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    MixedSegmentGroups {
        /// The function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
    },

    /// A function is not on the bus number of the bus that holds it.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    BusNumberMismatch {
        /// The function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The bus number of the bus that holds the function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the bus number expected.
        expected: u8,
    },

    /// Two buses have one bus number.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    DuplicateBusNumber {
        /// The first function of the later bus.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
    },

    /// A bus describes one function twice.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    DuplicateFunction {
        /// The later of the two.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
    },

    /// A base address register is in a slot that the header does not have.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    SlotOutOfRange {
        /// The function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The slot of the register.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the base address register slot.
        slot: usize,
    },

    /// A 64-bit base address register is in the last slot of the header, with none left for its upper half.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    UpperHalfOutOfRange {
        /// The function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The slot of the 64-bit register itself, not of its upper half.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the base address register slot.
        slot: usize,
    },

    /// The slot for the upper half of a 64-bit base address register holds a register.
    ///
    /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names the refusal of the check it reports.
    UpperHalfOccupied {
        /// The function.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the function at that address.
        function: BusDeviceFunction,
        /// The slot of the 64-bit register itself, not of its upper half.
        ///
        /// Name: provisional, minted 2026-12-24 (UTC) by lane/2-bus-topology. Names what it holds, the base address register slot.
        slot: usize,
    },
}

impl fmt::Display for TopologyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NoRootBus => f.write_str("the topology has no root bus"),
            Self::TooManyBridges { function, ceiling } => write!(
                f,
                "bridge {function} is one of more bridges than fit below the bus number ceiling {ceiling}"
            ),
            Self::InvalidChildBus {
                function,
                child_bus_index,
            } => write!(
                f,
                "bridge {function} names child bus index {child_bus_index}, which no bus behind a bridge has"
            ),
            Self::DuplicateChildBus {
                function,
                child_bus_index,
            } => write!(
                f,
                "bridge {function} names child bus index {child_bus_index}, which another bridge already names"
            ),
            Self::UnreachableBus { bus } => write!(
                f,
                "no chain of bridges leads from the root bus to bus index {bus}"
            ),
            Self::MixedSegmentGroups { function } => write!(
                f,
                "function {function} is in another segment group than the first function"
            ),
            Self::BusNumberMismatch { function, expected } => write!(
                f,
                "function {function} is on a bus that has bus number {expected:02x}"
            ),
            Self::DuplicateBusNumber { function } => write!(
                f,
                "function {function} is on a bus number that an earlier bus has"
            ),
            Self::DuplicateFunction { function } => {
                write!(f, "function {function} is described twice")
            }
            Self::SlotOutOfRange { function, slot } => write!(
                f,
                "function {function} has a base address register in slot {slot}, which its header lacks"
            ),
            Self::UpperHalfOutOfRange { function, slot } => write!(
                f,
                "function {function} has a 64-bit base address register in slot {slot}, the last one"
            ),
            Self::UpperHalfOccupied { function, slot } => write!(
                f,
                "function {function} has a 64-bit base address register in slot {slot} and another register in the slot after it"
            ),
        }
    }
}

impl core::error::Error for TopologyError {}

/// The child bus a function names, when it is a bridge that names one.
fn linked_child_bus(function: &FunctionDescription) -> Option<usize> {
    match function.kind {
        FunctionKind::Endpoint => None,
        FunctionKind::Bridge(bridge) => bridge.child_bus_index,
    }
}

/// The first bridge in slice order that names `child_bus_index`, with the index of the bus it is on.
fn naming_bridge(
    buses: &[BusDescription<'_>],
    child_bus_index: usize,
) -> Option<(usize, BridgeDescription)> {
    for (index, bus) in buses.iter().enumerate() {
        for function in bus.functions {
            if let FunctionKind::Bridge(bridge) = function.kind
                && bridge.child_bus_index == Some(child_bus_index)
            {
                return Some((index, bridge));
            }
        }
    }
    None
}

/// Check 1: there is a root bus.
fn check_root_bus(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    if buses.is_empty() {
        return Err(TopologyError::NoRootBus);
    }
    Ok(())
}

/// Check 2: the root bus and every bridge have one bus number each below the ceiling.
fn check_bus_number_count(
    buses: &[BusDescription<'_>],
    bus_number_range: BusNumberRange,
) -> Result<(), TopologyError> {
    let available =
        usize::from(bus_number_range.ceiling() - u16::from(bus_number_range.root_bus_number()));
    let mut bridges = 0;
    let mut first_bridge = None;
    for bus in buses {
        for function in bus.functions {
            if matches!(function.kind, FunctionKind::Bridge(_)) {
                bridges += 1;
                first_bridge.get_or_insert(function.bus_device_function);
            }
        }
    }
    match first_bridge {
        Some(function) if bridges >= available => Err(TopologyError::TooManyBridges {
            function,
            ceiling: bus_number_range.ceiling(),
        }),
        _ => Ok(()),
    }
}

/// Checks 3 to 5: the child bus links make one tree with bus 0 at its root.
///
/// The harness `an_accepted_topology_is_one_tree` proves these link checks, which every accepted
/// topology has passed.
pub(crate) fn check_links(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    check_child_bus_indexes(buses)?;
    check_one_bridge_per_bus(buses)?;
    check_reachable_buses(buses)
}

/// Check 3: every child bus is a bus of the slice other than the root bus.
fn check_child_bus_indexes(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for bus in buses {
        for function in bus.functions {
            if let Some(child_bus_index) = linked_child_bus(function)
                && (child_bus_index == 0 || child_bus_index >= buses.len())
            {
                return Err(TopologyError::InvalidChildBus {
                    function: function.bus_device_function,
                    child_bus_index,
                });
            }
        }
    }
    Ok(())
}

/// Check 4: exactly one bridge names each bus other than the root bus.
fn check_one_bridge_per_bus(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for child_bus_index in 1..buses.len() {
        let mut named = false;
        for bus in buses {
            for function in bus.functions {
                if linked_child_bus(function) == Some(child_bus_index) {
                    if named {
                        return Err(TopologyError::DuplicateChildBus {
                            function: function.bus_device_function,
                            child_bus_index,
                        });
                    }
                    named = true;
                }
            }
        }
        if !named {
            return Err(TopologyError::UnreachableBus {
                bus: child_bus_index,
            });
        }
    }
    Ok(())
}

/// Check 5: following the bridges upward from each bus arrives at bus 0.
fn check_reachable_buses(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for start in 1..buses.len() {
        let mut current = start;
        for _ in 0..buses.len() {
            // Links that form a loop never arrive at bus 0, so the walk has a bound.
            if current == 0 {
                break;
            }
            if let Some((holder, _)) = naming_bridge(buses, current) {
                current = holder;
            }
        }
        if current != 0 {
            return Err(TopologyError::UnreachableBus { bus: start });
        }
    }
    Ok(())
}

/// Check 6: one segment group, and every function on the bus number of its bus.
fn check_segment_groups_and_bus_numbers(
    buses: &[BusDescription<'_>],
    bus_number_range: BusNumberRange,
) -> Result<(), TopologyError> {
    let mut first_segment_group = None;
    for (index, bus) in buses.iter().enumerate() {
        // No bridge names bus 0, which has the root bus number.
        let expected = naming_bridge(buses, index)
            .map_or(bus_number_range.root_bus_number(), |(_, bridge)| {
                bridge.secondary_bus_number
            });
        for function in bus.functions {
            let function = function.bus_device_function;
            let segment_group = *first_segment_group.get_or_insert(function.segment_group());
            if function.segment_group() != segment_group {
                return Err(TopologyError::MixedSegmentGroups { function });
            }
            if function.bus() != expected {
                return Err(TopologyError::BusNumberMismatch { function, expected });
            }
        }
    }
    Ok(())
}

/// Check 7: no two buses with functions have one bus number.
fn check_distinct_bus_numbers(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for (index, bus) in buses.iter().enumerate() {
        let Some(function) = bus.functions.first() else {
            continue;
        };
        let function = function.bus_device_function;
        for earlier in &buses[..index] {
            if let Some(other) = earlier.functions.first()
                && other.bus_device_function.bus() == function.bus()
            {
                return Err(TopologyError::DuplicateBusNumber { function });
            }
        }
    }
    Ok(())
}

/// Check 8: no bus describes one function twice.
fn check_distinct_functions(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for bus in buses {
        for (index, function) in bus.functions.iter().enumerate() {
            let function = function.bus_device_function;
            for earlier in &bus.functions[..index] {
                if earlier.bus_device_function == function {
                    return Err(TopologyError::DuplicateFunction { function });
                }
            }
        }
    }
    Ok(())
}

/// Check 9: every base address register fits the header of its function.
fn check_register_slots(buses: &[BusDescription<'_>]) -> Result<(), TopologyError> {
    for bus in buses {
        for function in bus.functions {
            check_function_register_slots(function)?;
        }
    }
    Ok(())
}

/// Check 9 for one function: a header has six slots for an endpoint and two for a bridge.
fn check_function_register_slots(description: &FunctionDescription) -> Result<(), TopologyError> {
    let function = description.bus_device_function;
    let slots = match description.kind {
        FunctionKind::Endpoint => 6,
        FunctionKind::Bridge(_) => 2,
    };
    let registers = &description.base_address_registers;
    for (slot, register) in registers.iter().enumerate() {
        if register.is_some() && slot >= slots {
            return Err(TopologyError::SlotOutOfRange { function, slot });
        }
    }
    for (slot, register) in registers.iter().take(slots).enumerate() {
        if register.is_some_and(|register| register.is_64_bit()) {
            if slot + 1 >= slots {
                return Err(TopologyError::UpperHalfOutOfRange { function, slot });
            }
            if registers[slot + 1].is_some() {
                return Err(TopologyError::UpperHalfOccupied { function, slot });
            }
        }
    }
    Ok(())
}
