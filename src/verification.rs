//! Machine-checked proofs, run with `cargo kani`.
//!
//! The ledger decides where a Peripheral Component Interconnect (PCI) function's address range
//! goes, so the properties proved are the ones a wrong placement would break: a recorded range
//! never overlaps another, an allocation lies inside its pool, is aligned and is clear of what was
//! recorded, and a window never wraps past the top of the address space. Each harness bounds its
//! ledger to a few slots so the model checker finishes; the candidate search is bounded by the
//! number of recorded ranges plus one, which the loop bound in the source states.

use super::*;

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
        assert!(got.base_physical_address() >= pool.base_physical_address());
        let got_end = u128::from(got.base_physical_address()) + u128::from(got.size_bytes());
        let pool_end = u128::from(pool.base_physical_address()) + u128::from(pool.size_bytes());
        assert!(got_end <= pool_end);
        assert!(alignment_bytes.is_power_of_two());
        assert!(got.base_physical_address() % alignment_bytes == 0);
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
    let expected = u128::from(made.base_physical_address()) + u128::from(made.size_bytes()) - 1;
    assert!(u128::from(made.limit_physical_address()) == expected);
    assert!(expected <= u128::from(u64::MAX));
    assert!(made.overlaps(&made));
}
