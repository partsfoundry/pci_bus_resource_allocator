//! Planning of Peripheral Component Interconnect (PCI) bus resources.
//!
//! This crate assigns the address ranges and the bus numbers that a PCI bus carries. It is a pure
//! planner: it reads no register, writes none and allocates nothing. The caller hands it a
//! description and storage, and gets a plan: the register writes to apply, in order. A plan turns
//! decode off, assigns bus numbers, assigns an address to every base address register, expansion
//! read-only memory (ROM) register and bridge window, writes them and turns decode on again.
//!
//! A caller describes the buses that firmware numbered, with [`BusDescription`], [`FunctionDescription`]
//! and [`BridgeDescription`], and [`BusTopology`] checks the description once. [`plan_bus_resources`]
//! takes a checked topology, the windows of the root bus in [`RootBusWindows`] and [`PlanStorage`],
//! and returns [`RegisterWrite`] values. It refuses a topology when a register has no window, when
//! a window sized by its rules does not fit its bridge, or when a root window has no room.
//!
//! Before a plan the caller stops every driver and bus master, and clears the Industry Standard
//! Architecture (ISA) Enable and Video Graphics Array (VGA) Enable bits of each bridge. After it the
//! caller reads the registers again, since a plan returns writes and not addresses, and enables an
//! expansion ROM only while it reads it.
//!
//! [`ResourceWindow`] is an inclusive range of 64-bit bus addresses, [`ResourceSpace`] names the
//! three pools a window can draw from, and [`RangeLedger`] records assigned ranges in
//! caller-provided storage, refuses overlaps and picks the highest aligned free block of a pool.
//! The crate is `no_std`, forbids `unsafe` code and depends on `pci_configuration_space` alone.
//!
//! Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Considered pci_bus_resource_allocator (chosen: it names the PCI bus resources the crate assigns, the word Linux uses for them), pci_resource_allocator (drops the bus that carries bus numbers and bridge windows) and pci_bus_planner (the ruling's word planner, but the crate assigns addresses and bus numbers, which allocator names).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod allocation;
mod ledger;
mod plan;
mod request;
mod sizing;
mod topology;
mod walk;
mod window;

pub use crate::ledger::{RangeLedger, RangeLedgerError};
pub use crate::plan::{BusStorage, PlanError, PlanStorage, RegisterWrite, plan_bus_resources};
pub use crate::request::{
    BridgeDescription, BusDescription, BusNumberRange, FunctionDescription, FunctionKind,
    RootBusWindows,
};
pub use crate::topology::{BusTopology, TopologyError};
pub use crate::window::{ResourceSpace, ResourceWindow};

/// Makes `cargo test` compile and run the README's example.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(kani)]
mod verification;

#[cfg(test)]
mod tests;
