# Changelog

Dates are UTC. One line per release, what changed and why, so a reader of the diff has the
sentence beside it.

## Unreleased

- Add `pci_bus_resource_allocator` (provisional name) with the window types `ResourceWindow` and `ResourceSpace`. Add `RangeLedger`, which records assigned ranges, refuses overlaps and allocates the highest aligned block of a pool.
- Add `BusTopology`, which checks once the buses, functions and bridges that a caller describes, and refuses with `TopologyError`. The crate now depends on `pci_configuration_space`.
- Rename the ends of a `ResourceWindow` to `base_bus_address` and `limit_bus_address`. A window lies in the address space of the bus, which a bridge may translate to a different physical address.
- Add `plan_bus_resources`, which plans the register writes that turn decode off and assign bus numbers to a checked topology, in storage the caller lends.
- Take the windows of the root bus in `RootBusWindows`, a new parameter of `plan_bus_resources`, and size every bridge window. A plan refuses a register that no window can reach, and a bridge window that its registers cannot describe.
- Assign an address to every register, expansion ROM and bridge window in `plan_bus_resources`, write them and turn decode on again. `PlanStorage` gains `ranges`, and `PlanError` gains `TooManyRanges` and `NoRoom`.
- Ratify the crate's 112 provisional public names, and rename 21 of them. `RootResources` is now `RootBusWindows`. `BusNumbers` is now `BusNumberRange`, and `BusTopology::bus_numbers` is now `bus_number_range`.
- Rename `BusRequest`, `FunctionRequest` and `BridgeRequest` to `BusDescription`, `FunctionDescription` and `BridgeDescription`.
- Rename the field `child_bus` of `BridgeRequest`, `TopologyError::InvalidChildBus` and `TopologyError::SharedChildBus` to `child_bus_index`. Rename the field `bus` of `TopologyError::UnreachableBus` to `bus_index`.
- Rename `TopologyError::BusNumbersExhausted` to `TooManyBridges`. Rename `NoSpace` to `NoRoom` in `PlanError` and `RangeLedgerError`. Rename `PlanError::WindowTooWide` to `WindowTooLarge`, and `RegisterWrite::EMPTY` to `PLACEHOLDER`.
- Rename `TopologyError::SharedChildBus` to `DuplicateChildBus`, and `TopologyError::SharedBusNumber` to `DuplicateBusNumber`.
- Rename `PlanError::TooFewBuses`, `PlanError::TooFewWrites` and `PlanError::TooFewRanges` to `TooManyBuses`, `TooManyWrites` and `TooManyRanges`. Rename `RangeLedgerError::Full` to `TooManyRanges`.

## BUGS

- The template's lag check guards the CI pin, not this file; a change that matters to a user of
  the crate belongs in a release line here.
