//! The assignment of addresses in a Peripheral Component Interconnect (PCI) topology: the
//! requests of a bus, their placement, and the writes of registers and windows.
//!
//! A request is a base address register, an expansion read-only memory (ROM) register or a window
//! of a bridge on the bus. Input and output (I/O) addresses and memory addresses are two separate
//! address spaces, and memory and prefetchable memory are one. So each bus is placed twice, each
//! time in the whole of the range storage, which holds the ranges of one bus at a time. No
//! function here recurses or allocates.

use pci_configuration_space::{
    BASE_ADDRESS_REGISTER_0, BRIDGE_EXPANSION_ROM_BASE_ADDRESS_REGISTER, BRIDGE_IO_BASE_REGISTER,
    BRIDGE_IO_BASE_UPPER_16_BITS_REGISTER, BRIDGE_MEMORY_BASE_REGISTER,
    BRIDGE_PREFETCHABLE_MEMORY_BASE_REGISTER,
    BRIDGE_PREFETCHABLE_MEMORY_BASE_UPPER_32_BITS_REGISTER,
    BRIDGE_PREFETCHABLE_MEMORY_LIMIT_UPPER_32_BITS_REGISTER, BusDeviceFunction,
    ENDPOINT_EXPANSION_ROM_BASE_ADDRESS_REGISTER, Register,
};

use crate::ledger::RangeLedger;
use crate::plan::{BusStorage, PlanError, WriteList, at_bus, function_count};
use crate::request::{BusDescription, FunctionDescription, FunctionKind};
use crate::sizing::{
    IO_WINDOW_GRANULARITY_BYTES, MEMORY_WINDOW_GRANULARITY_BYTES, PerSpace, RequestSource,
    Requirement, bridge_window_requirement, requests, route,
};
use crate::walk::{first_position, next_position};
use crate::window::{ResourceSpace, ResourceWindow};

/// The double word that holds the I/O base and limit, with the secondary status above them.
const IO_WINDOW_DOUBLE_WORD: Register<u32> = Register::new(BRIDGE_IO_BASE_REGISTER.offset());

/// The double word that holds the upper halves of the I/O base and limit.
const IO_WINDOW_UPPER_DOUBLE_WORD: Register<u32> =
    Register::new(BRIDGE_IO_BASE_UPPER_16_BITS_REGISTER.offset());

/// The double word that holds the memory base and limit.
const MEMORY_WINDOW_DOUBLE_WORD: Register<u32> =
    Register::new(BRIDGE_MEMORY_BASE_REGISTER.offset());

/// The double word that holds the prefetchable memory base and limit.
const PREFETCHABLE_MEMORY_WINDOW_DOUBLE_WORD: Register<u32> =
    Register::new(BRIDGE_PREFETCHABLE_MEMORY_BASE_REGISTER.offset());

/// What a request places.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// A base address register or the expansion ROM register.
    Register(RequestSource),
    /// The window of a bridge over the bus at this index.
    Window { child_bus_index: usize },
}

/// One thing a bus places in one of its windows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Request {
    target: Target,
    /// The window of the bus the request draws from.
    pub(crate) space: ResourceSpace,
    requirement: Requirement,
}

/// The requests of one function on a bus: its base address registers in slot order, its expansion
/// ROM, and then, for a bridge with a child bus, its windows in the order I/O, memory,
/// prefetchable memory. The requests of a bus are these, for each function in slice order.
///
/// The iterator copies what it reads from `storage`, so a caller may change `storage` while it
/// runs.
pub(crate) fn function_requests<'a>(
    function: &'a FunctionDescription,
    bus: &BusStorage,
    storage: &[BusStorage],
) -> impl Iterator<Item = Request> + use<'a> {
    let available = bus.available;
    let behind = match function.kind {
        FunctionKind::Bridge(bridge) => bridge.child_bus_index.map(|child_bus_index| {
            (
                bridge,
                child_bus_index,
                storage[child_bus_index].requirements,
            )
        }),
        FunctionKind::Endpoint => None,
    };
    // The availability pass refused every register that has no space.
    let registers = requests(function).filter_map(move |(source, wanted, requirement)| {
        route(available, wanted).map(|space| Request {
            target: Target::Register(source),
            space,
            requirement,
        })
    });
    let windows = behind
        .into_iter()
        .flat_map(|(bridge, child_bus_index, behind)| {
            [
                ResourceSpace::Io,
                ResourceSpace::Memory,
                ResourceSpace::PrefetchableMemory,
            ]
            .into_iter()
            .filter_map(move |space| {
                let behind = *behind.get(space);
                if behind.size_bytes == 0 {
                    return None;
                }
                // The size pass refused every window that cannot be described.
                let requirement = bridge_window_requirement(behind, &bridge, space)?;
                Some(Request {
                    target: Target::Window { child_bus_index },
                    space,
                    requirement,
                })
            })
        });
    registers.chain(windows)
}

/// The largest number of requests that any bus has in either of the two address spaces, which is
/// the length of range storage that suffices.
pub(crate) fn needed_ranges(buses: &[BusDescription<'_>], storage: &[BusStorage]) -> usize {
    let mut needed = 0;
    for (bus, description) in buses.iter().enumerate() {
        let mut io = 0;
        let mut memory = 0;
        for function in description.functions {
            for request in function_requests(function, &storage[bus], storage) {
                match request.space {
                    ResourceSpace::Io => io += 1,
                    ResourceSpace::Memory | ResourceSpace::PrefetchableMemory => memory += 1,
                }
            }
        }
        needed = needed.max(io).max(memory);
    }
    needed
}

/// Places bus 0, and then, for each bridge in pre-order, writes its windows and places its child
/// bus. The bus of a bridge is always placed before the walk reaches the bridge.
pub(crate) fn plan_allocation(
    buses: &[BusDescription<'_>],
    storage: &mut [BusStorage],
    ranges: &mut [Option<ResourceWindow>],
    list: &mut WriteList<'_>,
) -> Result<(), PlanError> {
    place_bus(buses, storage, ranges, 0, list)?;
    let mut cursor = first_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        if let FunctionKind::Bridge(bridge) = function.kind {
            let windows = bridge
                .child_bus_index
                .map_or(PerSpace::NO_WINDOWS, |child_bus_index| {
                    storage[child_bus_index].windows
                });
            let bus_number = storage[position.bus].bus_number;
            let bus_device_function = at_bus(function.bus_device_function, bus_number);
            push_window_writes(list, bus_device_function, windows);
            if let Some(child_bus_index) = bridge.child_bus_index {
                place_bus(buses, storage, ranges, child_bus_index, list)?;
            }
        }
        cursor = next_position(buses, storage, position);
    }
    Ok(())
}

/// Places the requests of the bus at `bus` in its windows, the I/O requests first, each address
/// space from the largest alignment down. Writes the registers, and records in `storage` the
/// windows of the child buses.
///
/// Only the root bus can run out of room. The window of any other bus has room for all that is
/// behind it, is aligned to the largest alignment in it, and lies wholly below the lowest highest
/// address in it.
fn place_bus(
    buses: &[BusDescription<'_>],
    storage: &mut [BusStorage],
    ranges: &mut [Option<ResourceWindow>],
    bus: usize,
    list: &mut WriteList<'_>,
) -> Result<(), PlanError> {
    let windows = storage[bus].windows;
    let bus_number = storage[bus].bus_number;
    for io in [true, false] {
        let mut ledger = RangeLedger::new(ranges);
        for shift in (0..u64::BITS).rev() {
            let alignment_bytes = 1_u64 << shift;
            for function in buses[bus].functions {
                for request in function_requests(function, &storage[bus], storage) {
                    if (request.space == ResourceSpace::Io) != io
                        || request.requirement.alignment_bytes != alignment_bytes
                    {
                        continue;
                    }
                    // The one refusal that can occur is that there is no room: the slice is long
                    // enough, every size is nonzero and every alignment is a power of two.
                    let range = windows
                        .get(request.space)
                        .and_then(|window| pool(window, request.requirement.highest_bus_address))
                        .and_then(|pool| {
                            // The size of a register or a window fits a `u64`.
                            let size_bytes = request.requirement.size_bytes as u64;
                            ledger
                                .allocate_top_down(pool, size_bytes, alignment_bytes)
                                .ok()
                        })
                        .ok_or(PlanError::NoRoom {
                            function: function.bus_device_function,
                            space: request.space,
                        })?;
                    match request.target {
                        Target::Register(source) => {
                            let target = at_bus(function.bus_device_function, bus_number);
                            push_register_writes(list, target, function, source, range);
                        }
                        Target::Window { child_bus_index } => {
                            *storage[child_bus_index].windows.get_mut(request.space) = Some(range);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// The part of `window` at or below `highest_bus_address`, or `None` when there is none.
fn pool(window: ResourceWindow, highest_bus_address: u64) -> Option<ResourceWindow> {
    let limit_bus_address = window.limit_bus_address().min(highest_bus_address);
    let offset = limit_bus_address.checked_sub(window.base_bus_address())?;
    // The offset is below the size of `window`, so one more fits a `u64`.
    ResourceWindow::new(window.base_bus_address(), offset + 1)
}

/// Writes the address of a base address register or the expansion ROM register of `function`.
fn push_register_writes(
    list: &mut WriteList<'_>,
    bus_device_function: BusDeviceFunction,
    function: &FunctionDescription,
    source: RequestSource,
    range: ResourceWindow,
) {
    let base_bus_address = range.base_bus_address();
    match source {
        RequestSource::Register { slot, is_64_bit } => {
            // A slot is at most 5.
            let offset = BASE_ADDRESS_REGISTER_0.offset() + 4 * slot as u32;
            list.push(
                bus_device_function,
                Register::new(offset),
                base_bus_address as u32,
            );
            if is_64_bit {
                let upper = (base_bus_address >> 32) as u32;
                list.push(bus_device_function, Register::new(offset + 4), upper);
            }
        }
        RequestSource::ExpansionRom => {
            let register = match function.kind {
                FunctionKind::Endpoint => ENDPOINT_EXPANSION_ROM_BASE_ADDRESS_REGISTER,
                FunctionKind::Bridge(_) => BRIDGE_EXPANSION_ROM_BASE_ADDRESS_REGISTER,
            };
            // The address is a multiple of the size, so the enable bit stays clear.
            list.push(bus_device_function, register, base_bus_address as u32);
        }
    }
}

/// Writes all six window registers of a bridge, closing each window that is `None`.
fn push_window_writes(
    list: &mut WriteList<'_>,
    bus_device_function: BusDeviceFunction,
    windows: PerSpace<Option<ResourceWindow>>,
) {
    let (io, io_upper) = io_window_values(windows.io);
    let memory = memory_window_value(windows.memory);
    let (prefetchable, base_upper, limit_upper) =
        prefetchable_memory_window_values(windows.prefetchable_memory);
    list.push(bus_device_function, IO_WINDOW_DOUBLE_WORD, io);
    list.push(bus_device_function, IO_WINDOW_UPPER_DOUBLE_WORD, io_upper);
    list.push(bus_device_function, MEMORY_WINDOW_DOUBLE_WORD, memory);
    list.push(
        bus_device_function,
        PREFETCHABLE_MEMORY_WINDOW_DOUBLE_WORD,
        prefetchable,
    );
    list.push(
        bus_device_function,
        BRIDGE_PREFETCHABLE_MEMORY_BASE_UPPER_32_BITS_REGISTER,
        base_upper,
    );
    list.push(
        bus_device_function,
        BRIDGE_PREFETCHABLE_MEMORY_LIMIT_UPPER_32_BITS_REGISTER,
        limit_upper,
    );
}

/// The first and last address a window register describes. A closed window has the base of one
/// granule and a limit in granule 0.
fn ends(window: Option<ResourceWindow>, granularity_bytes: u64) -> (u64, u64) {
    window.map_or((granularity_bytes, 0), |window| {
        (window.base_bus_address(), window.limit_bus_address())
    })
}

/// The values of the I/O base and limit double word, and of the double word of their upper halves.
pub(crate) fn io_window_values(window: Option<ResourceWindow>) -> (u32, u32) {
    let (base_bus_address, limit_bus_address) = ends(window, IO_WINDOW_GRANULARITY_BYTES);
    let base = (base_bus_address >> 8) as u32 & 0xf0;
    let limit = (limit_bus_address >> 8) as u32 & 0xf0;
    let base_upper = (base_bus_address >> 16) as u32 & 0xffff;
    let limit_upper = (limit_bus_address >> 16) as u32 & 0xffff;
    // The parts share no bit, so each sum neither carries nor overflows.
    (base + (limit << 8), base_upper + (limit_upper << 16))
}

/// The value of a memory base and limit double word.
pub(crate) fn memory_window_value(window: Option<ResourceWindow>) -> u32 {
    let (base_bus_address, limit_bus_address) = ends(window, MEMORY_WINDOW_GRANULARITY_BYTES);
    let base = (base_bus_address >> 16) as u32 & 0xfff0;
    let limit = (limit_bus_address >> 16) as u32 & 0xfff0;
    // The parts share no bit, so the sum neither carries nor overflows.
    base + (limit << 16)
}

/// The values of the prefetchable memory base and limit double word, of the upper 32 bits of the
/// base and of the upper 32 bits of the limit.
pub(crate) fn prefetchable_memory_window_values(window: Option<ResourceWindow>) -> (u32, u32, u32) {
    let (base_bus_address, limit_bus_address) = ends(window, MEMORY_WINDOW_GRANULARITY_BYTES);
    (
        memory_window_value(window),
        (base_bus_address >> 32) as u32,
        (limit_bus_address >> 32) as u32,
    )
}
