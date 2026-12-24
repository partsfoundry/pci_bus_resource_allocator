//! Window and range types for planning Peripheral Component Interconnect (PCI) bus resources.
//!
//! This crate assigns the address ranges, and later the bus numbers, that a PCI bus carries. It is
//! a pure planner: it reads no register, writes none and allocates nothing. The caller hands it
//! sized windows and storage, and the crate keeps its own record of which ranges are taken.
//!
//! This part of the crate describes a topology and allocates ranges. A caller describes the buses
//! that firmware numbered, with [`BusRequest`], [`FunctionRequest`] and [`BridgeRequest`], and
//! [`BusTopology`] checks the description once. [`ResourceWindow`] is an inclusive range of
//! 64-bit physical addresses, [`ResourceSpace`] names the three pools a window can draw from, and
//! [`RangeLedger`] records assigned ranges in caller-provided storage, refuses overlaps and picks
//! the highest aligned free block of a pool. The crate does not yet plan a bus. It is `no_std`,
//! forbids `unsafe` code and depends on `pci_configuration_space` alone.
//!
//! Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Considered pci_bus_resource_allocator (chosen: it names the PCI bus resources the crate assigns, the word Linux uses for them), pci_resource_allocator (drops the bus that carries bus numbers and bridge windows) and pci_bus_planner (the ruling's word planner, but the crate assigns addresses and bus numbers, which allocator names).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod ledger;
mod request;
mod topology;
mod window;

pub use crate::ledger::{RangeLedger, RangeLedgerError};
pub use crate::request::{BridgeRequest, BusNumbers, BusRequest, FunctionKind, FunctionRequest};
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
