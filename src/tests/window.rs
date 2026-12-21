use std::collections::HashSet;

use crate::{ResourceSpace, ResourceWindow};

fn window(base: u64, size: u64) -> ResourceWindow {
    ResourceWindow::new(base, size).unwrap()
}

#[test]
fn a_zero_size_is_refused() {
    assert_eq!(ResourceWindow::new(0x1000, 0), None);
}

#[test]
fn an_end_past_the_address_space_is_refused() {
    assert_eq!(ResourceWindow::new(u64::MAX, 2), None);
    assert_eq!(ResourceWindow::new(2, u64::MAX), None);
    assert_eq!(ResourceWindow::new(u64::MAX - 1, 3), None);
}

#[test]
fn a_window_ending_at_the_top_is_accepted() {
    let top = window(u64::MAX, 1);
    assert_eq!(top.limit_physical_address(), u64::MAX);
    let wide = window(0, u64::MAX);
    assert_eq!(wide.limit_physical_address(), u64::MAX - 1);
    let last_page = window(u64::MAX - 0xfff, 0x1000);
    assert_eq!(last_page.limit_physical_address(), u64::MAX);
}

#[test]
fn the_base_and_size_return_what_was_given() {
    let made = window(0x4000, 0x200);
    assert_eq!(made.base_physical_address(), 0x4000);
    assert_eq!(made.size_bytes(), 0x200);
}

#[test]
fn the_limit_is_base_plus_size_minus_one() {
    assert_eq!(window(0x4000, 0x200).limit_physical_address(), 0x41ff);
    assert_eq!(window(7, 1).limit_physical_address(), 7);
}

#[test]
fn a_window_overlaps_itself() {
    let made = window(0x1000, 0x100);
    assert!(made.overlaps(&made));
}

#[test]
fn partial_overlap_and_containment_overlap_both_ways() {
    let low = window(0x1000, 0x100);
    let high = window(0x1080, 0x100);
    assert!(low.overlaps(&high) && high.overlaps(&low));
    let outer = window(0x1000, 0x1000);
    let inner = window(0x1400, 0x10);
    assert!(outer.overlaps(&inner) && inner.overlaps(&outer));
}

#[test]
fn adjacent_and_disjoint_windows_do_not_overlap() {
    let low = window(0x1000, 0x100);
    let adjacent = window(0x1100, 0x100);
    let apart = window(0x3000, 0x100);
    assert!(!low.overlaps(&adjacent) && !adjacent.overlaps(&low));
    assert!(!low.overlaps(&apart) && !apart.overlaps(&low));
}

#[test]
fn overlap_is_safe_at_the_top_of_the_address_space() {
    let top = window(u64::MAX - 0xff, 0x100);
    let below = window(u64::MAX - 0x1ff, 0x100);
    assert!(top.overlaps(&top));
    assert!(!top.overlaps(&below) && !below.overlaps(&top));
    let straddling = window(u64::MAX - 0x17f, 0x100);
    assert!(top.overlaps(&straddling) && straddling.overlaps(&top));
}

#[test]
fn the_types_are_copy_and_a_window_hashes() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<ResourceSpace>();
    assert_copy::<ResourceWindow>();
    let mut seen = HashSet::new();
    seen.insert(window(0x1000, 0x100));
    seen.insert(window(0x1000, 0x100));
    seen.insert(window(0x2000, 0x100));
    assert_eq!(seen.len(), 2);
    let mut spaces = HashSet::new();
    spaces.insert(ResourceSpace::Io);
    spaces.insert(ResourceSpace::Memory);
    spaces.insert(ResourceSpace::PrefetchableMemory);
    spaces.insert(ResourceSpace::Io);
    assert_eq!(spaces.len(), 3);
}
