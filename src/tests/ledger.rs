use crate::{RangeLedger, RangeLedgerError, ResourceWindow};

fn window(base_bus_address: u64, size: u64) -> ResourceWindow {
    ResourceWindow::new(base_bus_address, size).unwrap()
}

#[test]
fn an_empty_ledger_is_empty_until_a_record_is_stored() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    assert!(ledger.is_empty());
    assert_eq!(ledger.len(), 0);
    ledger.record(window(0x1000, 0x100)).unwrap();
    assert!(!ledger.is_empty());
    assert_eq!(ledger.len(), 1);
}

#[test]
fn new_ignores_what_the_storage_held() {
    let mut storage = [Some(window(0, 0x10)); 2];
    let mut ledger = RangeLedger::new(&mut storage);
    assert!(ledger.is_empty());
    ledger.record(window(0, 0x10)).unwrap();
    assert_eq!(ledger.len(), 1);
}

#[test]
fn an_overlapping_record_names_both_windows_and_changes_nothing() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x1000, 0x100)).unwrap();
    let requested = window(0x1080, 0x100);
    assert_eq!(
        ledger.record(requested),
        Err(RangeLedgerError::Overlaps {
            existing: window(0x1000, 0x100),
            requested,
        })
    );
    assert_eq!(ledger.len(), 1);
}

#[test]
fn recording_an_equal_window_again_is_refused() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x1000, 0x100)).unwrap();
    assert!(matches!(
        ledger.record(window(0x1000, 0x100)),
        Err(RangeLedgerError::Overlaps { .. })
    ));
    assert_eq!(ledger.len(), 1);
}

#[test]
fn a_record_that_overlaps_two_ranges_names_the_one_recorded_first() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x2000, 0x100)).unwrap();
    ledger.record(window(0x1000, 0x100)).unwrap();
    let requested = window(0x1000, 0x1100);
    assert_eq!(
        ledger.record(requested),
        Err(RangeLedgerError::Overlaps {
            existing: window(0x2000, 0x100),
            requested,
        })
    );
}

#[test]
fn adjacent_ranges_record() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x1000, 0x100)).unwrap();
    ledger.record(window(0x1100, 0x100)).unwrap();
    ledger.record(window(0xf00, 0x100)).unwrap();
    assert_eq!(ledger.len(), 3);
}

#[test]
fn a_full_buffer_refuses_a_record() {
    let mut storage = [None; 1];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x1000, 0x100)).unwrap();
    assert_eq!(
        ledger.record(window(0x2000, 0x100)),
        Err(RangeLedgerError::TooManyRanges)
    );
    assert_eq!(ledger.len(), 1);
}

#[test]
fn overlap_is_reported_before_a_full_buffer() {
    let mut storage = [None; 1];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x1000, 0x100)).unwrap();
    assert!(matches!(
        ledger.record(window(0x1000, 0x100)),
        Err(RangeLedgerError::Overlaps { .. })
    ));
}

#[test]
fn a_zero_capacity_ledger_is_full() {
    let mut storage: [Option<ResourceWindow>; 0] = [];
    let mut ledger = RangeLedger::new(&mut storage);
    assert_eq!(
        ledger.record(window(0, 1)),
        Err(RangeLedgerError::TooManyRanges)
    );
    assert_eq!(
        ledger.allocate_top_down(window(0, 0x1000), 1, 1),
        Err(RangeLedgerError::TooManyRanges)
    );
}

#[test]
fn allocation_takes_the_highest_aligned_free_block() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1000);
    let got = ledger.allocate_top_down(pool, 0x100, 0x100).unwrap();
    assert_eq!(got, window(0x1f00, 0x100));
    assert_eq!(ledger.len(), 1);
}

#[test]
fn allocation_aligns_down_when_the_pool_end_is_not_aligned() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1234);
    let got = ledger.allocate_top_down(pool, 0x100, 0x400).unwrap();
    assert_eq!(got, window(0x2000, 0x100));
}

#[test]
fn allocation_steps_below_a_recorded_range() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1000);
    ledger.record(window(0x1e00, 0x200)).unwrap();
    let got = ledger.allocate_top_down(pool, 0x100, 0x100).unwrap();
    assert_eq!(got, window(0x1d00, 0x100));
    assert_eq!(ledger.len(), 2);
}

#[test]
fn allocation_steps_below_several_recorded_ranges() {
    let mut storage = [None; 6];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1000);
    ledger.record(window(0x1c00, 0x100)).unwrap();
    ledger.record(window(0x1f00, 0x100)).unwrap();
    ledger.record(window(0x1d00, 0x100)).unwrap();
    let got = ledger.allocate_top_down(pool, 0x100, 0x100).unwrap();
    assert_eq!(got, window(0x1e00, 0x100));
    let next = ledger.allocate_top_down(pool, 0x400, 0x400).unwrap();
    assert_eq!(next, window(0x1800, 0x400));
}

#[test]
fn allocation_fits_exactly_when_the_pool_is_the_size() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x4000, 0x1000);
    assert_eq!(ledger.allocate_top_down(pool, 0x1000, 0x1000), Ok(pool));
    assert_eq!(
        ledger.allocate_top_down(pool, 1, 1),
        Err(RangeLedgerError::NoRoom)
    );
}

#[test]
fn allocation_returns_no_space_when_the_pool_is_too_small() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x100);
    assert_eq!(
        ledger.allocate_top_down(pool, 0x101, 1),
        Err(RangeLedgerError::NoRoom)
    );
    assert!(ledger.is_empty());
}

#[test]
fn allocation_returns_no_space_when_alignment_leaves_nothing_inside() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1010, 0xf0);
    assert_eq!(
        ledger.allocate_top_down(pool, 0x80, 0x1000),
        Err(RangeLedgerError::NoRoom)
    );
}

#[test]
fn allocation_returns_no_space_when_the_free_gap_is_too_small() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x400);
    ledger.record(window(0x1100, 0x300)).unwrap();
    assert_eq!(
        ledger.allocate_top_down(pool, 0x200, 0x100),
        Err(RangeLedgerError::NoRoom)
    );
    assert_eq!(ledger.len(), 1);
}

#[test]
fn a_range_at_the_pool_base_blocks_every_candidate_without_underflow() {
    let mut storage = [None; 3];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0, 0x1000);
    ledger.record(window(0, 0x1000)).unwrap();
    assert_eq!(
        ledger.allocate_top_down(pool, 0x10, 0x10),
        Err(RangeLedgerError::NoRoom)
    );
    let mut storage = [None; 3];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0, 0x10)).unwrap();
    ledger.record(window(0x10, 0xff0)).unwrap();
    assert_eq!(
        ledger.allocate_top_down(pool, 0x10, 0x10),
        Err(RangeLedgerError::NoRoom)
    );
}

#[test]
fn a_range_below_the_pool_base_does_not_block_the_pool() {
    let mut storage = [None; 3];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0, 0x1000)).unwrap();
    let pool = window(0x1000, 0x1000);
    assert_eq!(
        ledger.allocate_top_down(pool, 0x10, 0x10),
        Ok(window(0x1ff0, 0x10))
    );
    let high = window(0x4000, 0x1000);
    assert_eq!(ledger.allocate_top_down(high, 0x1000, 1), Ok(high));
}

#[test]
fn allocation_refuses_a_zero_size_and_a_bad_alignment() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1000);
    assert_eq!(
        ledger.allocate_top_down(pool, 0, 1),
        Err(RangeLedgerError::ZeroSize)
    );
    assert_eq!(
        ledger.allocate_top_down(pool, 0x10, 0),
        Err(RangeLedgerError::InvalidAlignment)
    );
    assert_eq!(
        ledger.allocate_top_down(pool, 0x10, 3),
        Err(RangeLedgerError::InvalidAlignment)
    );
    assert_eq!(
        ledger.allocate_top_down(pool, 0, 0),
        Err(RangeLedgerError::ZeroSize)
    );
    assert!(ledger.is_empty());
}

#[test]
fn a_full_ledger_refuses_allocation_before_searching() {
    let mut storage = [None; 1];
    let mut ledger = RangeLedger::new(&mut storage);
    ledger.record(window(0x9000, 0x10)).unwrap();
    assert_eq!(
        ledger.allocate_top_down(window(0x1000, 0x10), 0x1000, 1),
        Err(RangeLedgerError::TooManyRanges)
    );
}

#[test]
fn a_pool_ending_at_the_top_allocates_without_overflow() {
    let mut storage = [None; 4];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(u64::MAX - 0xfff, 0x1000);
    let got = ledger.allocate_top_down(pool, 0x100, 0x100).unwrap();
    assert_eq!(got, window(u64::MAX - 0xff, 0x100));
    assert_eq!(got.limit_bus_address(), u64::MAX);
    let next = ledger.allocate_top_down(pool, 0x100, 0x100).unwrap();
    assert_eq!(next, window(u64::MAX - 0x1ff, 0x100));
    let whole = window(0, u64::MAX);
    let mut storage = [None; 1];
    let mut ledger = RangeLedger::new(&mut storage);
    let low = ledger.allocate_top_down(whole, u64::MAX, 1).unwrap();
    assert_eq!(low, whole);
}

#[test]
fn what_allocation_returns_is_recorded() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let got = ledger
        .allocate_top_down(window(0x1000, 0x1000), 0x100, 0x100)
        .unwrap();
    assert!(matches!(
        ledger.record(got),
        Err(RangeLedgerError::Overlaps { existing, .. }) if existing == got
    ));
}

#[test]
fn display_names_both_ranges_for_an_overlap() {
    let error = RangeLedgerError::Overlaps {
        existing: window(0x1000, 0x100),
        requested: window(0x1080, 0x100),
    };
    let text = error.to_string();
    assert!(text.contains("0x1080..=0x117f"), "{text}");
    assert!(text.contains("0x1000..=0x10ff"), "{text}");
}

#[test]
fn display_carries_a_message_for_every_other_variant() {
    for error in [
        RangeLedgerError::NoRoom,
        RangeLedgerError::TooManyRanges,
        RangeLedgerError::InvalidAlignment,
        RangeLedgerError::ZeroSize,
    ] {
        assert!(!error.to_string().is_empty());
    }
    assert_ne!(
        RangeLedgerError::NoRoom.to_string(),
        RangeLedgerError::TooManyRanges.to_string()
    );
}

#[test]
fn the_error_implements_core_error() {
    fn assert_error<T: core::error::Error>() {}
    assert_error::<RangeLedgerError>();
}

#[test]
fn allocation_ends_the_next_candidate_just_below_the_blocking_range() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x1000);
    ledger.record(window(0x1e00, 0x200)).unwrap();
    let got = ledger.allocate_top_down(pool, 0x100, 1).unwrap();
    assert_eq!(got, window(0x1d00, 0x100));
}

#[test]
fn a_request_larger_than_the_pool_limit_is_refused_without_underflow() {
    let mut storage = [None; 2];
    let mut ledger = RangeLedger::new(&mut storage);
    let pool = window(0x1000, 0x100);
    assert_eq!(
        ledger.allocate_top_down(pool, 0x2000, 1),
        Err(RangeLedgerError::NoRoom)
    );
}
