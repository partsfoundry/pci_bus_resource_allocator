//! Peripheral Component Interconnect (PCI) resource windows.
//!
//! This module owns the two value types the rest of the crate speaks in: [`ResourceSpace`], the
//! pool a window is drawn from, and [`ResourceWindow`], a nonzero inclusive range of 64-bit
//! bus addresses. A window that exists never wraps past the top of the address space, and its
//! arithmetic never forms an address one past its last, so a window ending at `u64::MAX` is safe.

use core::fmt;

/// The pool of address space a PCI function's window is drawn from.
///
/// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Names the three pools a PCI function's window can draw from; considered AddressSpace (the standard term, but the enum is about PCI resources) and BarSpace (pci_configuration_space's alias, which has two values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceSpace {
    /// Input and output port space.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Follows BaseAddressRegisterSpace::Io in pci_configuration_space and the rule that io stays whole.
    Io,
    /// Memory-mapped space that a read may not skip or merge.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Follows BaseAddressRegisterSpace::Memory in pci_configuration_space.
    Memory,
    /// Memory-mapped space that a read may merge, prefetch or reorder.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Names the prefetchable memory window in the words PCI-to-PCI Bridge Architecture Specification 1.2 uses; considered Pmem, which is an abbreviation.
    PrefetchableMemory,
}

impl fmt::Display for ResourceSpace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Io => "I/O",
            Self::Memory => "memory",
            Self::PrefetchableMemory => "prefetchable memory",
        })
    }
}

/// A nonzero inclusive range of 64-bit bus addresses that a bridge forwards or a function
/// decodes.
///
/// A window lies in the bus's own address space, which a bridge may translate to a different
/// physical address.
///
/// A window is one base address and a size in bytes; its last address is
/// [`limit_bus_address`](Self::limit_bus_address). Every window the constructor accepts
/// ends at or below `u64::MAX`.
///
/// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Follows the PCI specification's word window for a range a bridge forwards or a function decodes; considered AddressRange, which drops that a bridge window and a base address register window are the same kind of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResourceWindow {
    base_bus_address: u64,
    size_bytes: u64,
}

impl ResourceWindow {
    /// Builds the window that starts at `base_bus_address` and spans `size_bytes`.
    ///
    /// Returns `None` when `size_bytes` is zero or when the last address,
    /// `base_bus_address + (size_bytes - 1)`, does not fit in a `u64`. A window that ends at
    /// `u64::MAX` is accepted.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. The crate's constructor name; returns None for a zero size or an end past the 64-bit address space.
    #[must_use]
    pub const fn new(base_bus_address: u64, size_bytes: u64) -> Option<Self> {
        if size_bytes == 0 {
            return None;
        }
        if base_bus_address.checked_add(size_bytes - 1).is_none() {
            return None;
        }
        Some(Self {
            base_bus_address,
            size_bytes,
        })
    }

    /// The first address of the window.
    ///
    /// Name: ratified 2026-12-24 (UTC).
    #[must_use]
    pub const fn base_bus_address(&self) -> u64 {
        self.base_bus_address
    }

    /// The number of bytes the window spans; never zero.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Follows BaseAddressRegister::size_bytes and the unit rule that a size in bytes ends _bytes.
    #[must_use]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// The last address inside the window, `base + size - 1`.
    ///
    /// Name: ratified 2026-12-24 (UTC).
    #[must_use]
    pub const fn limit_bus_address(&self) -> u64 {
        self.base_bus_address + (self.size_bytes - 1)
    }

    /// Whether the two windows share at least one address.
    ///
    /// Adjacent windows do not overlap, and a window overlaps itself. The comparison never adds
    /// one to a limit, so a window that ends at `u64::MAX` is safe.
    ///
    /// Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. A finite verb for a yes-or-no question; considered intersects, which is not the crate's word for two ranges sharing an address.
    #[must_use]
    pub const fn overlaps(&self, other: &ResourceWindow) -> bool {
        self.base_bus_address() <= other.limit_bus_address()
            && other.base_bus_address() <= self.limit_bus_address()
    }
}
