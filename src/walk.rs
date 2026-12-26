//! The walk over the buses of a checked topology, without recursion and without allocation.
//!
//! A position names a function by the index of its bus and its index on that bus. Pre-order visits
//! the functions of a bus in slice order, and visits all of the bus behind a bridge before the next
//! function after that bridge. Reverse pre-order visits the same positions backward. The way back
//! up from a bus is the bridge that names it, which [`record_holders`] writes down first.
//!
//! The buses of a [`BusTopology`](crate::BusTopology) form one tree, so every step up ends at bus 0
//! and every step down ends at a leaf. The harness `an_accepted_topology_is_one_tree` proves the
//! link checks that make it so. Each loop here still has a bound, which a checked topology never
//! reaches.

use crate::plan::BusStorage;
use crate::request::{BusDescription, FunctionKind};

/// A function, named by the index of its bus and its index on that bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FunctionPosition {
    /// The index of the bus in the slice of buses.
    pub(crate) bus: usize,
    /// The index of the function on that bus.
    pub(crate) index: usize,
}

/// Records in `storage`, for each bus behind a bridge, the position of that bridge.
pub(crate) fn record_holders(buses: &[BusDescription<'_>], storage: &mut [BusStorage]) {
    for (bus, description) in buses.iter().enumerate() {
        for (index, function) in description.functions.iter().enumerate() {
            if let FunctionKind::Bridge(bridge) = function.kind
                && let Some(child_bus_index) = bridge.child_bus_index
            {
                storage[child_bus_index].holder = FunctionPosition { bus, index };
            }
        }
    }
}

/// The first position of pre-order, or `None` when bus 0 has no function.
pub(crate) fn first_position(buses: &[BusDescription<'_>]) -> Option<FunctionPosition> {
    (!buses[0].functions.is_empty()).then_some(FunctionPosition { bus: 0, index: 0 })
}

/// The position after `position` in pre-order, or `None` after the last one.
pub(crate) fn next_position(
    buses: &[BusDescription<'_>],
    storage: &[BusStorage],
    position: FunctionPosition,
) -> Option<FunctionPosition> {
    if let Some(behind) = last_position_behind(buses, position) {
        return Some(FunctionPosition { index: 0, ..behind });
    }
    let mut position = position;
    // One step up for each level of the tree, so a checked topology never reaches the bound.
    for _ in 0..buses.len() {
        let functions = buses[position.bus].functions;
        if let Some(index) = (position.index..functions.len()).nth(1) {
            return Some(FunctionPosition { index, ..position });
        }
        if position.bus == 0 {
            break;
        }
        position = storage[position.bus].holder;
    }
    None
}

/// The last position of pre-order, or `None` when bus 0 has no function.
pub(crate) fn last_position(buses: &[BusDescription<'_>]) -> Option<FunctionPosition> {
    let index = buses[0].functions.len().checked_sub(1)?;
    Some(last_position_below(
        buses,
        FunctionPosition { bus: 0, index },
    ))
}

/// The position before `position` in pre-order, or `None` before the first one.
pub(crate) fn previous_position(
    buses: &[BusDescription<'_>],
    storage: &[BusStorage],
    position: FunctionPosition,
) -> Option<FunctionPosition> {
    match position.index.checked_sub(1) {
        Some(index) => Some(last_position_below(
            buses,
            FunctionPosition { index, ..position },
        )),
        None => (position.bus != 0).then(|| storage[position.bus].holder),
    }
}

/// The last function of the bus behind `position`, when it is a bridge to a bus with functions.
fn last_position_behind(
    buses: &[BusDescription<'_>],
    position: FunctionPosition,
) -> Option<FunctionPosition> {
    let FunctionKind::Bridge(bridge) = buses[position.bus].functions[position.index].kind else {
        return None;
    };
    let bus = bridge.child_bus_index?;
    let index = buses[bus].functions.len().checked_sub(1)?;
    Some(FunctionPosition { bus, index })
}

/// The position that pre-order visits last among `position` and everything behind it.
fn last_position_below(
    buses: &[BusDescription<'_>],
    mut position: FunctionPosition,
) -> FunctionPosition {
    // One step down for each level of the tree, so a checked topology never reaches the bound.
    for _ in 0..buses.len() {
        let Some(behind) = last_position_behind(buses, position) else {
            break;
        };
        position = behind;
    }
    position
}
