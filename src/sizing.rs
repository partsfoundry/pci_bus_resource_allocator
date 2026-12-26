//! The sizing of the windows that the bridges of a Peripheral Component Interconnect (PCI) topology
//! need, and the refusals of a topology that no window can hold.
//!
//! This module owns [`Requirement`], what one register, one window or one whole bus needs in one
//! space, the routing of a request to the space that holds it, and the two passes of a plan:
//! availability from the root down and sizes from the leaves up. A request is a base address
//! register or an expansion read-only memory (ROM) register. Neither pass recurses or allocates.

use pci_configuration_space::{BaseAddressRegister, BaseAddressRegisterSpace};

use crate::plan::{BusStorage, PlanError, function_count};
use crate::request::{
    BridgeDescription, BusDescription, FunctionDescription, FunctionKind, RootBusWindows,
};
use crate::walk::{first_position, last_position, next_position, previous_position};
use crate::window::{ResourceSpace, ResourceWindow};

/// The granularity of the input and output (I/O) window of a bridge.
pub(crate) const IO_WINDOW_GRANULARITY_BYTES: u64 = 0x1000;

/// The granularity of both memory windows of a bridge.
pub(crate) const MEMORY_WINDOW_GRANULARITY_BYTES: u64 = 0x10_0000;

/// The highest address that a 16-bit window or register can take.
const HIGHEST_16_BIT_BUS_ADDRESS: u64 = 0xffff;

/// The highest address that a 32-bit window or register can take.
const HIGHEST_32_BIT_BUS_ADDRESS: u64 = 0xffff_ffff;

/// One value for each [`ResourceSpace`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PerSpace<T> {
    /// The value for [`ResourceSpace::Io`].
    pub(crate) io: T,
    /// The value for [`ResourceSpace::Memory`].
    pub(crate) memory: T,
    /// The value for [`ResourceSpace::PrefetchableMemory`].
    pub(crate) prefetchable_memory: T,
}

impl<T> PerSpace<T> {
    /// The value for `space`.
    pub(crate) const fn get(&self, space: ResourceSpace) -> &T {
        match space {
            ResourceSpace::Io => &self.io,
            ResourceSpace::Memory => &self.memory,
            ResourceSpace::PrefetchableMemory => &self.prefetchable_memory,
        }
    }

    /// The value for `space`, to change.
    pub(crate) const fn get_mut(&mut self, space: ResourceSpace) -> &mut T {
        match space {
            ResourceSpace::Io => &mut self.io,
            ResourceSpace::Memory => &mut self.memory,
            ResourceSpace::PrefetchableMemory => &mut self.prefetchable_memory,
        }
    }
}

/// What one register, one window or one whole bus needs in one space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Requirement {
    /// The number of bytes. A sum of sizes fits: there are at most 2^16 functions, seven
    /// registers each, and a register is at most 2^63 bytes.
    pub(crate) size_bytes: u128,
    /// The alignment, a power of two.
    pub(crate) alignment_bytes: u64,
    /// The highest address that any byte of it can have.
    pub(crate) highest_bus_address: u64,
}

impl PerSpace<Option<ResourceWindow>> {
    /// No window in any space.
    pub(crate) const NO_WINDOWS: Self = Self {
        io: None,
        memory: None,
        prefetchable_memory: None,
    };
}

/// The register of a function that a request comes from.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RequestSource {
    /// A base address register.
    Register {
        /// The slot of the register.
        slot: usize,
        /// Whether the register takes the next slot too.
        is_64_bit: bool,
    },
    /// The expansion read-only memory (ROM) register.
    ExpansionRom,
}

impl Requirement {
    /// The requirement of nothing.
    pub(crate) const NONE: Self = Self {
        size_bytes: 0,
        alignment_bytes: 1,
        highest_bus_address: u64::MAX,
    };

    /// The requirement of one register, which is aligned to its own size.
    fn of_register(size_bytes: u64, highest_bus_address: u64) -> Self {
        Self {
            size_bytes: u128::from(size_bytes),
            alignment_bytes: size_bytes,
            highest_bus_address,
        }
    }

    /// Adds `other`: the sizes sum, and the stricter alignment and highest address stay.
    fn add(&mut self, other: Self) {
        self.size_bytes += other.size_bytes;
        self.alignment_bytes = self.alignment_bytes.max(other.alignment_bytes);
        self.highest_bus_address = self.highest_bus_address.min(other.highest_bus_address);
    }
}

/// The space that holds a request for `wanted`, on a bus that has the spaces of `available`.
/// Prefetchable memory falls back to memory.
pub(crate) fn route(available: PerSpace<bool>, wanted: ResourceSpace) -> Option<ResourceSpace> {
    if *available.get(wanted) {
        Some(wanted)
    } else if wanted == ResourceSpace::PrefetchableMemory && available.memory {
        Some(ResourceSpace::Memory)
    } else {
        None
    }
}

/// The space a base address register wants, and what it needs there.
fn register_request(register: &BaseAddressRegister) -> (ResourceSpace, Requirement) {
    let (wanted, highest_bus_address) = match register.space() {
        BaseAddressRegisterSpace::Io => (ResourceSpace::Io, HIGHEST_32_BIT_BUS_ADDRESS),
        BaseAddressRegisterSpace::Memory => {
            let wanted = if register.is_prefetchable() {
                ResourceSpace::PrefetchableMemory
            } else {
                ResourceSpace::Memory
            };
            let highest_bus_address = if register.is_64_bit() {
                u64::MAX
            } else {
                HIGHEST_32_BIT_BUS_ADDRESS
            };
            (wanted, highest_bus_address)
        }
    };
    let requirement = Requirement::of_register(register.size_bytes(), highest_bus_address);
    (wanted, requirement)
}

/// The requests of the registers of a function: its base address registers in slot order, then its
/// expansion ROM.
pub(crate) fn requests(
    function: &FunctionDescription,
) -> impl Iterator<Item = (RequestSource, ResourceSpace, Requirement)> {
    let slots = function.base_address_registers.iter().enumerate();
    let registers = slots.filter_map(|(slot, register)| {
        let register = register.as_ref()?;
        let source = RequestSource::Register {
            slot,
            is_64_bit: register.is_64_bit(),
        };
        let (wanted, requirement) = register_request(register);
        Some((source, wanted, requirement))
    });
    let expansion_rom = function.expansion_rom.iter().map(|expansion_rom| {
        let size_bytes = expansion_rom.size_bytes();
        let requirement = Requirement::of_register(size_bytes, HIGHEST_32_BIT_BUS_ADDRESS);
        (
            RequestSource::ExpansionRom,
            ResourceSpace::Memory,
            requirement,
        )
    });
    registers.chain(expansion_rom)
}

/// Records in `storage` the spaces each bus has, and refuses the first request in pre-order that
/// none of them holds.
pub(crate) fn plan_availability(
    buses: &[BusDescription<'_>],
    storage: &mut [BusStorage],
    root_bus_windows: RootBusWindows,
) -> Result<(), PlanError> {
    storage[0].available = PerSpace {
        io: root_bus_windows.io.is_some(),
        memory: root_bus_windows.memory.is_some(),
        prefetchable_memory: root_bus_windows.prefetchable_memory.is_some(),
    };
    let mut cursor = first_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        let available = storage[position.bus].available;
        for (_, wanted, _) in requests(function) {
            if route(available, wanted).is_none() {
                return Err(PlanError::WindowUnavailable {
                    function: function.bus_device_function,
                    space: wanted,
                });
            }
        }
        if let FunctionKind::Bridge(bridge) = function.kind
            && let Some(child_bus_index) = bridge.child_bus_index
        {
            storage[child_bus_index].available = PerSpace {
                io: available.io && bridge.has_io_window,
                memory: available.memory,
                prefetchable_memory: available.prefetchable_memory
                    && bridge.has_prefetchable_memory_window,
            };
        }
        cursor = next_position(buses, storage, position);
    }
    Ok(())
}

/// Sums in `storage` what each bus needs, in reverse pre-order, and refuses the first bridge whose
/// registers cannot describe a window for what is behind it.
///
/// A window of the size found here always holds what is behind it. Every request has a size that
/// is a multiple of its alignment, and every alignment is a power of two, so requests placed in
/// descending order of alignment leave no gap.
pub(crate) fn plan_window_sizes(
    buses: &[BusDescription<'_>],
    storage: &mut [BusStorage],
) -> Result<(), PlanError> {
    let mut cursor = last_position(buses);
    // One step for each function, which is every position of a checked topology.
    for _ in 0..function_count(buses) {
        let Some(position) = cursor else {
            break;
        };
        let function = &buses[position.bus].functions[position.index];
        let bus = &mut storage[position.bus];
        for (_, wanted, requirement) in requests(function) {
            // The availability pass refused every request that has no space.
            if let Some(space) = route(bus.available, wanted) {
                bus.requirements.get_mut(space).add(requirement);
            }
        }
        if let FunctionKind::Bridge(bridge) = function.kind
            && let Some(child_bus_index) = bridge.child_bus_index
        {
            // Reverse pre-order has visited all of the child bus, so its sums are complete.
            let behind = storage[child_bus_index].requirements;
            add_windows(&mut storage[position.bus], &behind, &bridge).map_err(|space| {
                PlanError::WindowTooLarge {
                    function: function.bus_device_function,
                    space,
                }
            })?;
        }
        cursor = previous_position(buses, storage, position);
    }
    Ok(())
}

/// Adds to `bus` the windows that `bridge` needs for what is `behind` it, or returns the first
/// space whose window the bridge cannot describe.
fn add_windows(
    bus: &mut BusStorage,
    behind: &PerSpace<Requirement>,
    bridge: &BridgeDescription,
) -> Result<(), ResourceSpace> {
    for space in [
        ResourceSpace::Io,
        ResourceSpace::Memory,
        ResourceSpace::PrefetchableMemory,
    ] {
        let behind = *behind.get(space);
        if behind.size_bytes == 0 {
            continue;
        }
        let window = bridge_window_requirement(behind, bridge, space);
        bus.requirements.get_mut(space).add(window.ok_or(space)?);
    }
    Ok(())
}

/// What the window of `bridge` in `space` needs for what is `behind` it, or `None` when the bridge
/// cannot describe it. Call it only for a size above zero.
pub(crate) fn bridge_window_requirement(
    behind: Requirement,
    bridge: &BridgeDescription,
    space: ResourceSpace,
) -> Option<Requirement> {
    let (granularity_bytes, highest_bus_address) = window_limits(bridge, space);
    window_requirement(behind, granularity_bytes, highest_bus_address)
}

/// The granularity of the window of `bridge` in `space`, and the highest address its registers
/// can describe.
fn window_limits(bridge: &BridgeDescription, space: ResourceSpace) -> (u64, u64) {
    match space {
        ResourceSpace::Io => {
            let highest_bus_address = if bridge.io_is_32_bit {
                HIGHEST_32_BIT_BUS_ADDRESS
            } else {
                HIGHEST_16_BIT_BUS_ADDRESS
            };
            (IO_WINDOW_GRANULARITY_BYTES, highest_bus_address)
        }
        ResourceSpace::Memory => (MEMORY_WINDOW_GRANULARITY_BYTES, HIGHEST_32_BIT_BUS_ADDRESS),
        ResourceSpace::PrefetchableMemory => {
            let highest_bus_address = if bridge.prefetchable_memory_is_64_bit {
                u64::MAX
            } else {
                HIGHEST_32_BIT_BUS_ADDRESS
            };
            (MEMORY_WINDOW_GRANULARITY_BYTES, highest_bus_address)
        }
    }
}

/// What the window over `behind` needs, for a bridge window of this granularity whose registers
/// reach `highest_bus_address`. Call it only for a size above zero.
///
/// `None` when the rounded size does not fit a `u64`, or when the window would end above the
/// highest address even if it started at zero.
pub(crate) fn window_requirement(
    behind: Requirement,
    granularity_bytes: u64,
    highest_bus_address: u64,
) -> Option<Requirement> {
    let alignment_bytes = behind.alignment_bytes.max(granularity_bytes);
    // The alignment is a power of two, so a mask rounds up to a multiple of it.
    let mask = u128::from(alignment_bytes) - 1;
    let size_bytes = (behind.size_bytes + mask) & !mask;
    let highest_bus_address = behind.highest_bus_address.min(highest_bus_address);
    let limit_offset = u64::try_from(size_bytes).ok()? - 1;
    (limit_offset <= highest_bus_address).then_some(Requirement {
        size_bytes,
        alignment_bytes,
        highest_bus_address,
    })
}
