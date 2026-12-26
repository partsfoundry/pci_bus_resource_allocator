# pci_bus_resource_allocator

[![check](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml?query=branch%3Amain)
[![proofs](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml?query=branch%3Amain)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator#license)
[![minimum Rust version](https://img.shields.io/badge/rust-1.88%2B-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator/blob/main/Cargo.toml)

A planner of Peripheral Component Interconnect (PCI) bus resources, in `no_std` Rust with no
allocation. A plan assigns bus numbers and an address to every register, expansion read-only
memory (ROM) and bridge window, writes them and turns decode on again.

The crate is `no_std`-friendly and dual licensed `MIT OR Apache-2.0`. The properties under
"What is proven" are Kani harnesses in the tree, and each harness carries a falsification patch
that shows what turns it red.

## What it does

A caller describes the buses that firmware numbered, `BusTopology` checks the description, and
`plan_bus_resources` takes the windows of the root bus and returns the register writes to apply, in
order. It refuses a topology when a register has no window, when a window sized by the rules here
does not fit its bridge, or when a root window has no room. The crate reads no register, writes none
and allocates nothing. Its one dependency is `pci_configuration_space`, whose types describe a
function.

- `BusDescription`, `FunctionDescription` and `BridgeDescription` describe each bus, function and bridge, and
  `BusNumberRange` gives the root bus number and the ceiling of the numbers.
- `BusTopology::new` accepts buses that form one tree from the root bus, numbered as their bridges
  say, with base address registers that fit their headers. It returns the first refusal as a
  `TopologyError`.
- A base address register or expansion ROM register uses the window of its own space, which
  `RootBusWindows` and every bridge above it must have. A prefetchable register uses the memory
  window where the prefetchable one is absent. The plan refuses a register that has neither.
- A plan sizes each bridge window from the leaves up: the sum of what is behind it, rounded up to a
  multiple of the larger of two values. These are the largest alignment there and the granularity of
  the window, 4 KiB for I/O and 1 MiB for memory. It refuses a window that the registers of the
  bridge, or the registers behind it, cannot describe.
- A plan first turns memory and I/O decode off, so that no function claims a memory or I/O access.
  Configuration accesses still reach every function.
- It then clears the numbers of the deepest bridge first and assigns the new ones from the root
  down, so each write still reaches its bridge.
- It places the requests of each bus from the root down, from the largest alignment down and from
  the top of each window. A bridge window holds everything behind it, and a bridge with nothing
  behind it in a space has that window closed. The expansion ROM stays disabled.
- The last writes turn decode on for the spaces each function has registers in, the deepest
  bridges first. The bus master bit stays as the caller gave it, and a bridge needs that bit on for
  the devices behind it to start transactions.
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

Before a plan, stop every driver and every bus master, and clear the Industry Standard Architecture
(ISA) Enable and Video Graphics Array (VGA) Enable bits of each bridge (see BUGS). After it, read
the registers again, since a plan returns writes and not addresses. Enable an expansion ROM only
while you read it.

## EXAMPLES

The plan of a bridge on the root bus with one endpoint behind it, which has one memory register,
then the refusal of the same buses with the bridge pointing back at the root bus:

```rust
use pci_bus_resource_allocator::{
    BridgeDescription, BusNumberRange, BusDescription, BusStorage, BusTopology, FunctionKind,
    FunctionDescription, PlanStorage, RegisterWrite, ResourceWindow, RootBusWindows, TopologyError,
    plan_bus_resources,
};
use pci_configuration_space::{
    BaseAddressRegisterSlot, BusDeviceFunction, ConfigurationAccess, Register,
    read_base_address_register,
};
use core::cell::Cell;

// A stand-in for the hardware: a register that decodes 4 KiB of memory.
struct OneRegister {
    probing: Cell<bool>,
}

impl ConfigurationAccess for OneRegister {
    fn read_u32(&self, _: BusDeviceFunction, register: Register<u32>) -> u32 {
        if register.offset() == 0x10 && self.probing.get() { 0xffff_f000 } else { 0 }
    }

    fn write_u32(&self, _: BusDeviceFunction, register: Register<u32>, value: u32) {
        if register.offset() == 0x10 {
            self.probing.set(value == u32::MAX);
        }
    }
}

let address = BusDeviceFunction::new(1, 0, 0).unwrap();
let access = OneRegister { probing: Cell::new(false) };
let Ok(BaseAddressRegisterSlot::Sized(register)) =
    read_base_address_register(address, &access, 0)
else {
    panic!("the register was not sized");
};

let mut endpoint = FunctionDescription {
    bus_device_function: address,
    kind: FunctionKind::Endpoint,
    command: 0,
    base_address_registers: [None; 6],
    expansion_rom: None,
};
endpoint.base_address_registers[0] = Some(register);
let mut link = BridgeDescription {
    child_bus_index: Some(1),
    secondary_bus_number: 1,
    has_io_window: true,
    io_is_32_bit: false,
    has_prefetchable_memory_window: true,
    prefetchable_memory_is_64_bit: true,
};
let mut bridge = FunctionDescription {
    bus_device_function: BusDeviceFunction::new(0, 1, 0).unwrap(),
    kind: FunctionKind::Bridge(link),
    base_address_registers: [None; 6],
    ..endpoint
};
let bus_number_range = BusNumberRange::new(0, 256).unwrap();

let (root, behind) = ([bridge], [endpoint]);
let buses = [BusDescription { functions: &root }, BusDescription { functions: &behind }];
let topology = BusTopology::new(&buses, bus_number_range).unwrap();
let mut writes = [RegisterWrite::PLACEHOLDER; 22];
let mut bus_storage = [BusStorage::EMPTY; 2];
let mut ranges = [None; 7];
let storage = PlanStorage {
    writes: &mut writes,
    buses: &mut bus_storage,
    ranges: &mut ranges,
};
// The windows of the root bus. This host bridge has no I/O window and no prefetchable one.
let root_bus_windows = RootBusWindows {
    io: None,
    memory: ResourceWindow::new(0x8000_0000, 0x1000_0000),
    prefetchable_memory: None,
};
let plan = plan_bus_resources(&topology, root_bus_windows, storage).unwrap();
// The register of the endpoint, at its new bus number, gets the top 4 KiB of the window that
// the bridge forwards, which is the top 1 MiB of the root window.
let placed = plan.iter().find(|write| write.register.offset() == 0x10).unwrap();
assert_eq!((placed.function.bus(), placed.value), (1, 0x8fff_f000));

link.child_bus_index = Some(0);
bridge.kind = FunctionKind::Bridge(link);
let root = [bridge];
let buses = [BusDescription { functions: &root }, BusDescription { functions: &behind }];
assert_eq!(
    BusTopology::new(&buses, bus_number_range).unwrap_err(),
    TopologyError::InvalidChildBus { function: bridge.bus_device_function, child_bus_index: 0 },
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
- The registers a plan writes for a bridge window, open or closed, read back as that window by the
  rule of the PCI-to-PCI bridge specification (`a_written_window_reads_back_as_its_range`).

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

`cargo kani` runs the six harnesses in about 110 seconds with a peak of about 0.6 gigabytes of
memory, as measured on one machine with `/usr/bin/time -v cargo kani`. To run one harness, give its full
path:

```sh
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact
```

A passing run prints lines that look alarming and mean nothing. These are the `use of an unstable
feature` warning, the `Found the following unsupported constructs` warning, the `aborting path on
assume(false)` lines, checks described as unreachable code, and the future-compatibility warnings
Kani's toolchain raises. The answer is the last line:
`Complete - 6 successfully verified harnesses, 0 failures, 6 total.`

### Running one falsification patch

```sh
patch -p1 --no-backup-if-mismatch < falsifications/verification.an_accepted_window_stays_inside_the_address_space.patch
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact   # ends VERIFICATION:- FAILED
patch -R -p1 --no-backup-if-mismatch < falsifications/verification.an_accepted_window_stays_inside_the_address_space.patch
```

That patch makes `limit_bus_address` return the base plus the size, one past the last
address, and the harness's last-address assertion fails. You make a patch by recording it, not by typing
it. Apply the weakening by hand, write the patch's prose head and `git diff -U3 -- src` into
`falsifications/verification.<harness>.patch`, and restore the source with
`patch -R -p1 --no-backup-if-mismatch < falsifications/verification.<harness>.patch`.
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
- The caller says which optional windows a bridge has. A register read cannot tell a missing
  window from an open one at zero, so a wrong answer gives a plan that does not work.
- Bus numbers go depth first, and every bridge takes one, even with nothing described behind it.
- A plan preserves no address and no bus number that firmware chose.
- A plan neither reads nor writes the bridge control register. With its Industry Standard
  Architecture (ISA) Enable bit on, a bridge does not forward the upper 768 bytes of each 1 KiB
  block of the first 64 KiB of I/O space. With its Video Graphics Array (VGA) Enable bit on, it
  forwards legacy ranges outside its windows. The caller clears both bits before it applies a plan,
  or keeps those ranges out of the root windows.
- A plan reserves no spare bus numbers and no spare addresses. A bridge with a hot-plug slot gets
  no number for a bridge that arrives later behind it, and no window for a device that does.
- The crate does not read the Enhanced Allocation capability, which fixes the addresses or the bus
  numbers of a function.
- The crate reserves no bus numbers and no addresses for the virtual functions of Single Root I/O
  Virtualization, and it does not resize registers.
- A plan places an expansion ROM and leaves it disabled, because a device may share one address
  decoder between the ROM and a register.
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
  it is too small or full. `NoRoom` does not prove that no arrangement fits.

## Minimum Rust version

Rust 1.88, as the badge and `Cargo.toml` say. Check it with
`rustup toolchain install 1.88 --profile minimal`, then `cargo +1.88 test`, and the bare-metal
builds with the same `+1.88`.

## License

Licensed under either of the MIT license (`LICENSE-MIT`) or the Apache License,
Version 2.0 (`LICENSE-APACHE`), at your option.
