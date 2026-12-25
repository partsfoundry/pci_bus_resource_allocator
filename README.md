# pci_bus_resource_allocator

[![check](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml?query=branch%3Amain)
[![proofs](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml?query=branch%3Amain)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator#license)
[![minimum Rust version](https://img.shields.io/badge/rust-1.88%2B-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator/blob/main/Cargo.toml)

A planner of Peripheral Component Interconnect (PCI) bus resources, in `no_std` Rust with no
allocation. In this version a plan turns decode off and assigns bus numbers only.

The crate is `no_std`-friendly and dual licensed `MIT OR Apache-2.0`. The properties under
"What is proven" are Kani harnesses in the tree, and each harness carries a falsification patch
that shows what turns it red.

## What it does

A caller describes the buses that firmware numbered, `BusTopology` checks the description, and
`plan_bus_resources` takes the windows of the root bus and returns the register writes to apply, in
order. It refuses a topology when a register has no window or when a window sized by the rules here
does not fit its bridge. The crate reads no register, writes none and allocates nothing. Its one
dependency is `pci_configuration_space`, whose types describe a function.

- `BusRequest`, `FunctionRequest` and `BridgeRequest` describe each bus, function and bridge, and
  `BusNumbers` gives the root bus number and the ceiling of the numbers.
- `BusTopology::new` accepts buses that form one tree from the root bus, numbered as their bridges
  say, with base address registers that fit their headers. It returns the first refusal as a
  `TopologyError`.
- A base address register or expansion read-only memory (ROM) register uses the window of its own
  space, which `RootResources` and every bridge above it must have. A prefetchable register uses the
  memory window where the prefetchable one is absent. The plan refuses a register that has neither.
- A plan sizes each bridge window from the leaves up: the sum of what is behind it, rounded up to a
  multiple of the larger of two values. These are the largest alignment there and the granularity of
  the window, 4 KiB for I/O and 1 MiB for memory. It refuses a window that the registers of the
  bridge, or the registers behind it, cannot describe.
- A plan first turns memory and I/O decode off, so that no function claims a memory or I/O access.
  Configuration accesses still reach every function.
- It then clears the numbers of the deepest bridge first and assigns the new ones from the root
  down, so each write still reaches its bridge.
- `ResourceWindow` is a nonzero range of 64-bit bus addresses, given as a base address and a
  size in bytes. The constructor refuses a zero size and a range that runs past the top of the
  address space, and accepts one that ends exactly at `u64::MAX`. Two windows overlap when they
  share an address, so adjacent windows do not overlap.
- `ResourceSpace` names the three pools a function's window can draw from: `Io`, `Memory` and
  `PrefetchableMemory`.
- `RangeLedger` records the ranges that are already assigned, in a slice the caller provides.
  `record` refuses a range that overlaps one already recorded, and `allocate_top_down` finds the
  highest aligned block of a pool that fits a size and overlaps nothing recorded, records it and
  returns it. A pool that is too small, an alignment that is not a power of two, a zero size and a
  full slice each have their own refusal in `RangeLedgerError`.

A caller supplies the pool as a `ResourceWindow`, the size and alignment of each request, and the
storage slice. The ledger checks overlap only against the ranges in its own storage.

## EXAMPLES

The plan of a bridge on the root bus with one endpoint behind it, then the refusal of the same
buses with the bridge pointing back at the root bus:

```rust
use pci_bus_resource_allocator::{
    BridgeRequest, BusNumbers, BusRequest, BusStorage, BusTopology, FunctionKind,
    FunctionRequest, PlanStorage, RegisterWrite, ResourceWindow, RootResources, TopologyError,
    plan_bus_resources,
};
use pci_configuration_space::BusDeviceFunction;

let endpoint = FunctionRequest {
    bus_device_function: BusDeviceFunction::new(1, 0, 0).unwrap(),
    kind: FunctionKind::Endpoint,
    command: 0,
    base_address_registers: [None; 6],
    expansion_rom: None,
};
let mut link = BridgeRequest {
    child_bus: Some(1),
    secondary_bus_number: 1,
    has_io_window: true,
    io_is_32_bit: false,
    has_prefetchable_memory_window: true,
    prefetchable_memory_is_64_bit: true,
};
let mut bridge = FunctionRequest {
    bus_device_function: BusDeviceFunction::new(0, 1, 0).unwrap(),
    kind: FunctionKind::Bridge(link),
    ..endpoint
};
let bus_numbers = BusNumbers::new(0, 256).unwrap();

let (root, behind) = ([bridge], [endpoint]);
let buses = [BusRequest { functions: &root }, BusRequest { functions: &behind }];
let topology = BusTopology::new(&buses, bus_numbers).unwrap();
let mut writes = [RegisterWrite::EMPTY; 8];
let mut bus_storage = [BusStorage::EMPTY; 2];
let storage = PlanStorage { writes: &mut writes, buses: &mut bus_storage };
// The windows of the root bus. This host bridge has no I/O window and no prefetchable one.
let root_resources = RootResources {
    io: None,
    memory: ResourceWindow::new(0x8000_0000, 0x1000_0000),
    prefetchable_memory: None,
};
let plan = plan_bus_resources(&topology, root_resources, storage).unwrap();
// The last write gives the bridge primary 0, secondary 1 and subordinate 1.
assert_eq!(plan.last().unwrap().value, 0x0001_0100);

link.child_bus = Some(0);
bridge.kind = FunctionKind::Bridge(link);
let root = [bridge];
let buses = [BusRequest { functions: &root }, BusRequest { functions: &behind }];
assert_eq!(
    BusTopology::new(&buses, bus_numbers).unwrap_err(),
    TopologyError::InvalidChildBus { function: bridge.bus_device_function, child_bus: 0 },
);
```

The ledger hands out a pool from the top:

```rust
use pci_bus_resource_allocator::{RangeLedger, ResourceWindow};

// A 1 MiB pool of memory addresses, and room for four assigned ranges.
let pool = ResourceWindow::new(0x8000_0000, 0x10_0000).unwrap();
let mut storage = [None; 4];
let mut ledger = RangeLedger::new(&mut storage);

// A 64 KiB request lands at the top of the pool, and the next one steps below it.
let first = ledger.allocate_top_down(pool, 0x1_0000, 0x1_0000).unwrap();
assert_eq!(first.base_bus_address(), 0x800f_0000);
let second = ledger.allocate_top_down(pool, 0x1000, 0x1000).unwrap();
assert_eq!(second.base_bus_address(), 0x800e_f000);
```

## What is proven

- A range that overlaps a recorded range never gets in: `record` refuses it and names the first
  recorded range it overlaps, so the recorded ranges never overlap each other
  (`range_ledger_record_refuses_overlap`).
- A successful allocation lies inside its pool, starts at a multiple of the alignment and does not
  overlap an earlier record (`range_ledger_allocation_is_inside_and_clear`).
- An accepted window is nonzero, its last address is its base plus its size minus one without
  overflow, and it overlaps itself (`an_accepted_window_stays_inside_the_address_space`).
- For three buses and four bridges, child bus links that the link checks of `BusTopology::new`
  accept make one tree from the root bus (`an_accepted_topology_is_one_tree`). This covers the
  link checks only.
- A bridge window that the sizing returns is large enough and aligned for what is behind it, and its
  size stays within both highest addresses. A refusal is right. This holds for any size up to 2^80
  (`a_bridge_window_holds_what_is_behind_it`).

## Building and testing

```sh
cargo build
cargo test
rustup target add aarch64-unknown-none-softfloat riscv64imac-unknown-none-elf x86_64-unknown-none
cargo build --lib --target aarch64-unknown-none-softfloat
cargo build --lib --target riscv64imac-unknown-none-elf
cargo build --lib --target x86_64-unknown-none
```

### Running the proofs

Install Kani first: `cargo install --locked kani-verifier --version 0.68.0`, then
`cargo kani setup`. The setup step downloads a model checker, so it needs network access.

`cargo kani` runs the five harnesses in about 160 seconds with a peak of about 0.6 gigabytes of
memory, as measured on one machine with `/usr/bin/time -v cargo kani`. To run one harness, give its full
path:

```sh
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact
```

A passing run prints lines that look alarming and mean nothing. These are the `use of an unstable
feature` warning, the `Found the following unsupported constructs` warning, the `aborting path on
assume(false)` lines, checks described as unreachable code, and the future-compatibility warnings
Kani's toolchain raises. The answer is the last line:
`Complete - 5 successfully verified harnesses, 0 failures, 5 total.`

### Running one falsification patch

```sh
patch -p1 --no-backup-if-mismatch < falsifications/verification.an_accepted_window_stays_inside_the_address_space.patch
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact   # ends VERIFICATION:- FAILED
git checkout -- src
```

That patch makes `limit_bus_address` return the base plus the size, one past the last
address, and the harness's last-address assertion fails. You make a patch by recording it, not by typing
it. Apply the weakening by hand, write the patch's prose head and `git diff -U3 -- src` into
`falsifications/verification.<harness>.patch`, and restore the source with `git checkout -- src`.
Then run `falsify.py --record verification::<harness>` from a checkout of the shared workflows.
The recorder writes each hunk's `Region:` line and replays the harness.

## BUGS

- `RangeLedger` checks overlap only against the ranges recorded in its own storage, so two ledgers
  over the same address space do not see each other.
- A caller cannot read back the ranges a ledger holds, so a caller that needs them keeps its own
  copy.
- The crate describes only what firmware has numbered. A machine whose firmware leaves the buses
  behind a bridge without numbers needs a numbering pass before discovery, which the crate does
  not do.
- A plan turns decode off and assigns bus numbers only; it assigns no address and does not turn
  decode on again.
- The bus numbers write sets the secondary latency timer, which PCI Express does not use, to zero.
- A plan does not clear the bus master bit, so the caller stops devices from starting transactions
  first.
- The crate describes header types 0 and 1 only. It has no form for a CardBus bridge, which has
  header type 2.
- The crate cannot see a function that the caller leaves out. A bridge left out keeps the bus
  numbers firmware gave it, and a plan can give the same numbers to another bridge. Do not apply a
  plan when a bridge on the root bus or behind it is missing from the topology.
- The root I/O window has no width check, so an I/O register that decodes 16 bits is not noticed
  when the window lies above `0xffff`.
- A plan takes one window for each space of the root bus. When a host bridge has several ranges in
  one space, the caller picks one, and the plan does not use the others.
- A register that no window can reach refuses the whole plan; the planner does not leave one
  function out.
- The planner can refuse a topology that has a valid assignment. It rounds a window up to its
  largest alignment, and it keeps a whole window below the lowest limit of what is behind it. A
  prefetchable register uses the memory window only where the prefetchable one is absent, not where
  it is too small.

## Minimum Rust version

Rust 1.88, as the badge and `Cargo.toml` say. Check it with
`rustup toolchain install 1.88 --profile minimal`, then `cargo +1.88 test`, and the bare-metal
builds with the same `+1.88`.

## License

Licensed under either of the MIT license (`LICENSE-MIT`) or the Apache License,
Version 2.0 (`LICENSE-APACHE`), at your option.
