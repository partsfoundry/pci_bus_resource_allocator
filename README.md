# pci_bus_resource_allocator

[![check](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/ci.yml?query=branch%3Amain)
[![proofs](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml/badge.svg?branch=main)](https://github.com/partsfoundry/pci_bus_resource_allocator/actions/workflows/proofs.yml?query=branch%3Amain)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator#license)
[![minimum Rust version](https://img.shields.io/badge/rust-1.88%2B-blue.svg)](https://github.com/partsfoundry/pci_bus_resource_allocator/blob/main/Cargo.toml)

Address windows and a range ledger for planning the resources of a Peripheral Component
Interconnect (PCI) bus, in `no_std` Rust with no allocation.

The crate is `no_std`-friendly, dual licensed `MIT OR Apache-2.0`, and proven: every property it
claims is a Kani harness in the tree, and every harness carries a falsification patch that shows
what turns it red.

## What it does

The crate gives a caller the pieces for handing out address space on a PCI bus. It reads no
register, writes none and allocates nothing.

- `ResourceWindow` is a nonzero range of 64-bit physical addresses, given as a base address and a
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

```rust
use pci_bus_resource_allocator::{RangeLedger, ResourceWindow};

// A 1 MiB pool of memory addresses, and room for four assigned ranges.
let pool = ResourceWindow::new(0x8000_0000, 0x10_0000).unwrap();
let mut storage = [None; 4];
let mut ledger = RangeLedger::new(&mut storage);

// A 64 KiB request aligned to 64 KiB lands at the top of the pool.
let first = ledger.allocate_top_down(pool, 0x1_0000, 0x1_0000).unwrap();
assert_eq!(first.base_physical_address(), 0x800f_0000);
println!("first window: {:#x}..={:#x}", first.base_physical_address(), first.limit_physical_address());

// The next one steps below it.
let second = ledger.allocate_top_down(pool, 0x1000, 0x1000).unwrap();
assert_eq!(second.base_physical_address(), 0x800e_f000);
assert!(!first.overlaps(&second));
assert_eq!(ledger.len(), 2);
```

## What is proven

- A range that overlaps a recorded range never gets in: `record` refuses it and names the first
  recorded range it overlaps, so the recorded ranges never overlap each other
  (`range_ledger_record_refuses_overlap`).
- A successful allocation lies inside its pool, starts at a multiple of the alignment and does not
  overlap an earlier record (`range_ledger_allocation_is_inside_and_clear`).
- An accepted window is nonzero, its last address is its base plus its size minus one without
  overflow, and it overlaps itself (`an_accepted_window_stays_inside_the_address_space`).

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

`cargo kani` runs the three harnesses in about 45 seconds with a peak of about 0.4 gigabytes of memory,
as measured on one machine with `/usr/bin/time -v cargo kani`. To run one harness, give its full
path:

```sh
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact
```

A passing run prints lines that look alarming and mean nothing. These are the `use of an unstable
feature` warning, the `Found the following unsupported constructs` warning, the `aborting path on
assume(false)` lines, checks described as unreachable code, and the future-compatibility warnings
Kani's toolchain raises. The answer is the last line:
`Complete - 3 successfully verified harnesses, 0 failures, 3 total.`

### Running one falsification patch

```sh
patch -p1 --no-backup-if-mismatch < falsifications/verification.an_accepted_window_stays_inside_the_address_space.patch
cargo kani --harness verification::an_accepted_window_stays_inside_the_address_space --exact   # ends VERIFICATION:- FAILED
git checkout -- src
```

That patch makes `limit_physical_address` return the base plus the size, one past the last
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
- The crate holds the window types and the range ledger only; it does not yet plan a bus.

## Minimum Rust version

Rust 1.88, as the badge and `Cargo.toml` say. Check it with
`rustup toolchain install 1.88 --profile minimal`, then `cargo +1.88 test`, and the bare-metal
builds with the same `+1.88`.

## License

Licensed under either of the MIT license (`LICENSE-MIT`) or the Apache License,
Version 2.0 (`LICENSE-APACHE`), at your option.
