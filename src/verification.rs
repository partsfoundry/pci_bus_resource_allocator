//! Machine-checked proofs, run with `cargo kani`.
//!
//! The ledger decides where a Peripheral Component Interconnect (PCI) function's address range
//! goes, so the properties proved are the ones a wrong placement would break: a recorded range
//! never overlaps another, an allocation lies inside its pool, is aligned and is clear of what was
//! recorded, and a window never wraps past the top of the address space. Each ledger harness bounds its
//! ledger to a few slots so the model checker finishes; the candidate search is bounded by the
//! number of recorded ranges plus one, which the loop bound in the source states. The topology
//! harness proves the property a walk of the buses depends on: what the link checks accept is one
//! tree, so following parent links ends at the root bus. The sizing harness proves the property a
//! placement behind a bridge depends on: a window that the sizing returns holds what is behind it.
//! The window harness proves that the registers a plan writes for a window describe that window.

use pci_configuration_space::BusDeviceFunction;

use super::*;
use crate::allocation::{io_window_values, memory_window_value, prefetchable_memory_window_values};
use crate::sizing::{Requirement, window_requirement};
use crate::topology::check_links;

/// Any window the constructor accepts.
fn any_window() -> ResourceWindow {
    let made = ResourceWindow::new(kani::any(), kani::any());
    kani::assume(made.is_some());
    made.unwrap()
}

/// Falsification: replayable `falsifications/verification.range_ledger_record_refuses_overlap.patch`
/// **A range that overlaps a recorded range is refused and names the first one recorded.** With a
/// three-slot ledger and up to three accepted windows, every `record` that overlaps an earlier
/// accepted window returns `Overlaps` naming that window and the request, every other `record`
/// succeeds, and the recorded windows stay pairwise non-overlapping.
#[kani::proof]
#[kani::unwind(5)]
fn range_ledger_record_refuses_overlap() {
    let mut storage = [None; 3];
    let mut ledger = RangeLedger::new(&mut storage);
    let mut recorded = [None; 3];
    let mut recorded_count = 0;
    for _ in 0..3 {
        let requested = any_window();
        let mut first = None;
        for earlier in recorded.iter().take(recorded_count) {
            let earlier: ResourceWindow = earlier.unwrap();
            if first.is_none() && earlier.overlaps(&requested) {
                first = Some(earlier);
            }
        }
        let result = ledger.record(requested);
        match first {
            Some(existing) => {
                assert!(
                    result
                        == Err(RangeLedgerError::Overlaps {
                            existing,
                            requested
                        })
                );
            }
            None => {
                assert!(result.is_ok());
                recorded[recorded_count] = Some(requested);
                recorded_count += 1;
            }
        }
        assert!(ledger.len() == recorded_count);
    }
    for left in 0..recorded_count {
        for right in 0..recorded_count {
            if left != right {
                let (a, b): (ResourceWindow, ResourceWindow) =
                    (recorded[left].unwrap(), recorded[right].unwrap());
                assert!(!a.overlaps(&b));
            }
        }
    }
}

/// Falsification: replayable `falsifications/verification.range_ledger_allocation_is_inside_and_clear.patch`
/// **A successful allocation lies inside its pool, is aligned and is clear of what was recorded.**
/// For any accepted pool, one recorded window, and any size and alignment, a successful
/// `allocate_top_down` returns a window inside the pool, at a multiple of the alignment, not
/// overlapping the earlier record, and the ledger grows by one.
#[kani::proof]
#[kani::unwind(6)]
fn range_ledger_allocation_is_inside_and_clear() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = any_window();
    let earlier = any_window();
    assert!(ledger.record(earlier).is_ok());
    let size_bytes: u64 = kani::any();
    let alignment_bytes: u64 = kani::any();
    if let Ok(got) = ledger.allocate_top_down(pool, size_bytes, alignment_bytes) {
        assert!(got.size_bytes() == size_bytes);
        assert!(got.base_bus_address() >= pool.base_bus_address());
        let got_end_bus_address = u128::from(got.base_bus_address()) + u128::from(got.size_bytes());
        let pool_end_bus_address =
            u128::from(pool.base_bus_address()) + u128::from(pool.size_bytes());
        assert!(got_end_bus_address <= pool_end_bus_address);
        assert!(alignment_bytes.is_power_of_two());
        assert!(got.base_bus_address() % alignment_bytes == 0);
        assert!(!got.overlaps(&earlier));
        assert!(ledger.len() == 2);
    }
}

/// Falsification: replayable `falsifications/verification.an_accepted_window_stays_inside_the_address_space.patch`
/// **An accepted window is nonzero, ends inside the address space and overlaps itself.** For any
/// window the constructor accepts, the size is nonzero, the last address equals base plus size
/// minus one without overflow, and the window overlaps itself.
#[kani::proof]
#[kani::unwind(6)]
fn an_accepted_window_stays_inside_the_address_space() {
    let made = any_window();
    assert!(made.size_bytes() != 0);
    let expected_limit_bus_address =
        u128::from(made.base_bus_address()) + u128::from(made.size_bytes()) - 1;
    assert!(u128::from(made.limit_bus_address()) == expected_limit_bus_address);
    assert!(expected_limit_bus_address <= u128::from(u64::MAX));
    assert!(made.overlaps(&made));
}

/// A bridge at device `device` of bus 0 with no register, naming `child_bus_index`. The link checks read
/// neither the address nor the bus numbers, so both stay fixed.
fn linking_bridge(device: u8, child_bus_index: Option<usize>) -> FunctionDescription {
    FunctionDescription {
        bus_device_function: BusDeviceFunction::new(0, device, 0).unwrap(),
        kind: FunctionKind::Bridge(BridgeDescription {
            child_bus_index,
            secondary_bus_number: 0,
            has_io_window: false,
            io_is_32_bit: false,
            has_prefetchable_memory_window: false,
            prefetchable_memory_is_64_bit: false,
        }),
        command: 0,
        base_address_registers: [None; 6],
        expansion_rom: None,
    }
}

/// Falsification: replayable `falsifications/verification.an_accepted_topology_is_one_tree.patch`
/// **Child bus links that the link checks accept make one tree.** For three buses, the root bus
/// with two bridges and the others with one each, and any child bus on every bridge: when
/// `check_links` accepts, every link names bus 1 or bus 2, no two links are equal, and each of
/// those buses reaches bus 0 in at most two steps up.
#[kani::proof]
#[kani::unwind(7)]
fn an_accepted_topology_is_one_tree() {
    let links: [Option<usize>; 4] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let holders = [0, 0, 1, 2];
    let root = [linking_bridge(1, links[0]), linking_bridge(2, links[1])];
    let left = [linking_bridge(3, links[2])];
    let right = [linking_bridge(4, links[3])];
    let buses = [
        BusDescription { functions: &root },
        BusDescription { functions: &left },
        BusDescription { functions: &right },
    ];
    if check_links(&buses).is_err() {
        return;
    }
    for (index, link) in links.iter().enumerate() {
        if let Some(child_bus_index) = *link {
            assert!(child_bus_index == 1 || child_bus_index == 2);
            for other in links.iter().skip(index + 1) {
                assert!(*other != Some(child_bus_index));
            }
        }
    }
    for start in 1..3 {
        let mut current = start;
        for _ in 0..2 {
            let mut above = current;
            for (link, holder) in links.iter().zip(holders) {
                if current != 0 && *link == Some(current) {
                    above = holder;
                }
            }
            current = above;
        }
        assert!(current == 0);
    }
}

/// Falsification: replayable `falsifications/verification.a_bridge_window_holds_what_is_behind_it.patch`
/// **A bridge window holds what is behind it, and a refusal is right.** For any size from 1 to
/// 2^80, any power of two alignment, either granularity and any highest addresses: a returned
/// window is at least as large as the requirement, is a multiple of its alignment, is aligned at
/// least as strictly as the requirement and the granularity, and its size minus one is at most both
/// highest addresses. A refusal means that the size rounded up to the larger alignment does not fit
/// a `u64` or ends above the lower highest address.
#[kani::proof]
fn a_bridge_window_holds_what_is_behind_it() {
    let shift: u32 = kani::any();
    kani::assume(shift < u64::BITS);
    let behind = Requirement {
        size_bytes: kani::any(),
        alignment_bytes: 1 << shift,
        highest_bus_address: kani::any(),
    };
    kani::assume(behind.size_bytes >= 1 && behind.size_bytes <= 1 << 80);
    let granularity_bytes: u64 = if kani::any() { 0x1000 } else { 0x10_0000 };
    let highest_bus_address: u64 = kani::any();
    let lower_highest_bus_address = behind.highest_bus_address.min(highest_bus_address);
    match window_requirement(behind, granularity_bytes, highest_bus_address) {
        Some(window) => {
            kani::cover!(true, "a window is returned");
            assert!(window.size_bytes >= behind.size_bytes);
            assert!(window.alignment_bytes.is_power_of_two());
            assert!(window.size_bytes & u128::from(window.alignment_bytes - 1) == 0);
            assert!(window.alignment_bytes >= behind.alignment_bytes);
            assert!(window.alignment_bytes >= granularity_bytes);
            assert!(window.size_bytes - 1 <= u128::from(lower_highest_bus_address));
        }
        None => {
            let mask = u128::from(behind.alignment_bytes.max(granularity_bytes)) - 1;
            let rounded_size_bytes = (behind.size_bytes + mask) & !mask;
            assert!(
                rounded_size_bytes > u128::from(u64::MAX)
                    || rounded_size_bytes - 1 > u128::from(lower_highest_bus_address)
            );
        }
    }
}

/// Any window aligned to `granularity_bytes`, of a multiple of it, that ends at or below
/// `highest_bus_address`, or no window.
fn any_bridge_window(granularity_bytes: u64, highest_bus_address: u64) -> Option<ResourceWindow> {
    if kani::any() {
        return None;
    }
    let window = any_window();
    kani::assume(window.base_bus_address() & (granularity_bytes - 1) == 0);
    kani::assume(window.size_bytes() & (granularity_bytes - 1) == 0);
    kani::assume(window.limit_bus_address() <= highest_bus_address);
    Some(window)
}

/// The decoded ends of a window are its own, and a closed one has its base above its limit.
fn assert_reads_back(
    window: Option<ResourceWindow>,
    base_bus_address: u64,
    limit_bus_address: u64,
) {
    match window {
        Some(window) => {
            assert!(base_bus_address == window.base_bus_address());
            assert!(limit_bus_address == window.limit_bus_address());
        }
        None => assert!(base_bus_address > limit_bus_address),
    }
}

/// The first and last address of a memory base and limit double word, by the rule of the PCI-to-PCI
/// bridge specification.
fn decoded_memory_window(value: u32) -> (u64, u64) {
    let base = u64::from(value & 0xfff0) << 16;
    let limit = (u64::from((value >> 16) & 0xfff0) << 16) | 0xf_ffff;
    (base, limit)
}

/// Falsification: replayable `falsifications/verification.a_written_window_reads_back_as_its_range.patch`
/// **A written window reads back as its range.** For any window aligned to its granularity, of a
/// multiple of it, within the addresses the registers can hold, the base and limit decoded by the
/// rule of the PCI-to-PCI bridge specification are the first and last address of the window. For
/// no window, the decoded base is above the decoded limit.
#[kani::proof]
fn a_written_window_reads_back_as_its_range() {
    let io = any_bridge_window(0x1000, 0xffff_ffff);
    let (value, upper) = io_window_values(io);
    let base = (u64::from(value & 0xf0) << 8) | (u64::from(upper & 0xffff) << 16);
    let limit = (u64::from(value & 0xf000)) | (u64::from(upper >> 16) << 16) | 0xfff;
    kani::cover!(io.is_some(), "an open I/O window");
    assert_reads_back(io, base, limit);

    let memory = any_bridge_window(0x10_0000, 0xffff_ffff);
    let (base, limit) = decoded_memory_window(memory_window_value(memory));
    assert_reads_back(memory, base, limit);

    let prefetchable = any_bridge_window(0x10_0000, u64::MAX);
    let (value, base_upper, limit_upper) = prefetchable_memory_window_values(prefetchable);
    let (base, limit) = decoded_memory_window(value);
    let base = base | (u64::from(base_upper) << 32);
    let limit = limit | (u64::from(limit_upper) << 32);
    assert_reads_back(prefetchable, base, limit);
}
