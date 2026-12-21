# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

- Add `pci_bus_resource_allocator` (provisional name) with the window types `ResourceWindow` and `ResourceSpace`. Add `RangeLedger`, which records assigned ranges, refuses overlaps and allocates the highest aligned block of a pool.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
