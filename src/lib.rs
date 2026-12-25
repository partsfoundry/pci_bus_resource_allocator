//! Planning of Peripheral Component Interconnect (PCI) bus resources.
//!
//! This crate assigns the address ranges and the bus numbers that a PCI bus carries. It is a pure
//! planner: it reads no register, writes none and allocates nothing. The caller hands it a
//! description and storage, and gets a plan: the register writes to apply, in order. In this
//! version a plan turns decode off and assigns bus numbers only. It assigns no address, and it does
//! not turn decode on again.
//!
//! A caller describes the buses that firmware numbered, with [`BusRequest`], [`FunctionRequest`]
//! and [`BridgeRequest`], and [`BusTopology`] checks the description once. [`plan_bus_resources`]
//! takes a checked topology, the windows of the root bus in [`RootResources`] and [`PlanStorage`],
//! and returns [`RegisterWrite`] values. It refuses a topology when a register has no window or
//! when a window sized by its rules does not fit its bridge. [`ResourceWindow`] is an inclusive
//! range of 64-bit bus addresses, [`ResourceSpace`] names the three pools a window can draw from,
//! and [`RangeLedger`] records assigned ranges in caller-provided storage, refuses overlaps and
//! picks the highest aligned free block of a pool. The crate is `no_std`, forbids `unsafe` code and
//! depends on `pci_configuration_space` alone.
//!
//! Name: provisional, minted 2026-12-21 (UTC) by lane/61-bus-resource-allocator. Considered pci_bus_resource_allocator (chosen: it names the PCI bus resources the crate assigns, the word Linux uses for them), pci_resource_allocator (drops the bus that carries bus numbers and bridge windows) and pci_bus_planner (the ruling's word planner, but the crate assigns addresses and bus numbers, which allocator names).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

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
    BridgeRequest, BusNumbers, BusRequest, FunctionKind, FunctionRequest, RootResources,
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
