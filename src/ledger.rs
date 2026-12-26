//! The range ledger: the crate's own record of assigned address ranges.
//!
//! This module owns [`RangeLedger`], which keeps the ranges a Peripheral Component Interconnect
//! (PCI) planner has handed out in caller-provided storage, and [`RangeLedgerError`], the reasons it
//! refuses a request. The ledger never allocates: its capacity is the length of the slice the
//! caller gives it. It checks overlap only against the ranges in its own storage.

use core::fmt;

use crate::window::ResourceWindow;

/// The caller's record of assigned ranges, kept in a slice the caller provides.
///
/// The ledger refuses a range that overlaps one it already holds and picks the highest aligned
/// free block of a pool. The first `recorded_count` entries of the storage are `Some`; the rest
/// are unused.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug)]
pub struct RangeLedger<'a> {
    storage: &'a mut [Option<ResourceWindow>],
    recorded_count: usize,
}

/// The reasons a [`RangeLedger`] refuses a request.
///
/// Name: ratified 2026-12-25 (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RangeLedgerError {
    /// The requested range overlaps a range the ledger already holds.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    Overlaps {
        /// The first overlapping range, in the order the ledger recorded them.
        ///
        /// Name: ratified 2026-12-25 (UTC).
        existing: ResourceWindow,
        /// The range the caller asked to record.
        ///
        /// Name: ratified 2026-12-25 (UTC).
        requested: ResourceWindow,
    },
    /// No aligned free block in the pool can hold the request.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    NoRoom,
    /// The storage slice has no room for another record.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    TooManyRanges,
    /// The alignment is zero or not a power of two.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    InvalidAlignment,
    /// The requested size is zero.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    ZeroSize,
}

impl fmt::Display for RangeLedgerError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overlaps {
                existing,
                requested,
            } => write!(
                output,
                "range {:#x}..={:#x} overlaps the recorded range {:#x}..={:#x}",
                requested.base_bus_address(),
                requested.limit_bus_address(),
                existing.base_bus_address(),
                existing.limit_bus_address(),
            ),
            Self::NoRoom => output.write_str("no aligned free block in the pool holds the request"),
            Self::TooManyRanges => {
                output.write_str("the ledger storage has no room for another range")
            }
            Self::InvalidAlignment => {
                output.write_str("the alignment in bytes is zero or not a power of two")
            }
            Self::ZeroSize => output.write_str("the size in bytes is zero"),
        }
    }
}

impl core::error::Error for RangeLedgerError {}

impl<'a> RangeLedger<'a> {
    /// Starts an empty ledger over `storage`, which it uses from index 0 and whose earlier
    /// contents it ignores.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub fn new(storage: &'a mut [Option<ResourceWindow>]) -> Self {
        Self {
            storage,
            recorded_count: 0,
        }
    }

    /// Records `range` as assigned.
    ///
    /// Returns [`RangeLedgerError::Overlaps`] when `range` overlaps a recorded range, naming the
    /// first such range in recorded order, and [`RangeLedgerError::TooManyRanges`] when the storage has no
    /// room. Overlap is checked before fullness. A refusal leaves the ledger unchanged.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub fn record(&mut self, range: ResourceWindow) -> Result<(), RangeLedgerError> {
        if let Some(existing) = self.first_overlap(&range) {
            return Err(RangeLedgerError::Overlaps {
                existing,
                requested: range,
            });
        }
        self.append(range)
    }

    /// Picks the highest base inside `pool` that fits `size_bytes` at `alignment_bytes`, records
    /// the range and returns it.
    ///
    /// The chosen range lies wholly inside `pool`, starts at a multiple of `alignment_bytes` and
    /// overlaps no recorded range. The refusals are checked in order:
    /// [`RangeLedgerError::ZeroSize`] when `size_bytes` is zero,
    /// [`RangeLedgerError::InvalidAlignment`] when `alignment_bytes` is zero or not a power of two,
    /// [`RangeLedgerError::TooManyRanges`] when the storage has no room, and
    /// [`RangeLedgerError::NoRoom`] when no such base exists. A refusal leaves the ledger
    /// unchanged.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    pub fn allocate_top_down(
        &mut self,
        pool: ResourceWindow,
        size_bytes: u64,
        alignment_bytes: u64,
    ) -> Result<ResourceWindow, RangeLedgerError> {
        if size_bytes == 0 {
            return Err(RangeLedgerError::ZeroSize);
        }
        if !alignment_bytes.is_power_of_two() {
            return Err(RangeLedgerError::InvalidAlignment);
        }
        if self.recorded_count == self.storage.len() {
            return Err(RangeLedgerError::TooManyRanges);
        }
        let pool_base_bus_address = pool.base_bus_address();
        // The inclusive last address the next candidate may end at. Each recorded range bounds it
        // at most once, because the next limit lies below that range's base.
        let mut limit_bus_address = pool.limit_bus_address();
        for _ in 0..=self.recorded_count {
            let span = u128::from(limit_bus_address) - u128::from(pool_base_bus_address) + 1;
            if span < u128::from(size_bytes) {
                return Err(RangeLedgerError::NoRoom);
            }
            let highest_base_bus_address = limit_bus_address - (size_bytes - 1);
            let base_bus_address = highest_base_bus_address & !(alignment_bytes - 1);
            if base_bus_address < pool_base_bus_address {
                return Err(RangeLedgerError::NoRoom);
            }
            let Some(candidate) = ResourceWindow::new(base_bus_address, size_bytes) else {
                return Err(RangeLedgerError::NoRoom);
            };
            match self.first_overlap(&candidate) {
                None => {
                    self.append(candidate)?;
                    return Ok(candidate);
                }
                Some(existing) => {
                    if existing.base_bus_address() <= pool_base_bus_address {
                        return Err(RangeLedgerError::NoRoom);
                    }
                    limit_bus_address = existing.base_bus_address() - 1;
                }
            }
        }
        Err(RangeLedgerError::NoRoom)
    }

    /// The number of ranges recorded.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub fn len(&self) -> usize {
        self.recorded_count
    }

    /// Whether no range is recorded.
    ///
    /// Name: ratified 2026-12-25 (UTC).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.recorded_count == 0
    }

    /// The first recorded range, in recorded order, that overlaps `range`.
    fn first_overlap(&self, range: &ResourceWindow) -> Option<ResourceWindow> {
        for entry in &self.storage[..self.recorded_count] {
            if let Some(existing) = entry
                && existing.overlaps(range)
            {
                return Some(*existing);
            }
        }
        None
    }

    /// Stores `range` after the last recorded entry, or refuses when the storage is full.
    fn append(&mut self, range: ResourceWindow) -> Result<(), RangeLedgerError> {
        let Some(slot) = self.storage.get_mut(self.recorded_count) else {
            return Err(RangeLedgerError::TooManyRanges);
        };
        *slot = Some(range);
        self.recorded_count += 1;
        Ok(())
    }
}
