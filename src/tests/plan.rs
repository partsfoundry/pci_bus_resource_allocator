use pci_configuration_space::{
    BUS_NUMBERS_REGISTER, BusDeviceFunction, COMMAND_REGISTER, Register, SegmentGroup,
    VENDOR_ID_REGISTER,
};

use super::simulated_buses::{BridgeNumbers, SimulatedBuses, number_as_firmware};
use super::topology::{
    LINK_CHOICES, bridge, endpoint, function_at, is_tree_of_four, link_choice, numbers,
};
use crate::{
    BusDescription, BusNumberRange, BusStorage, BusTopology, FunctionDescription, FunctionKind,
    PlanError, PlanStorage, RegisterWrite, RootBusWindows, plan_bus_resources,
};

/// No root window: the buses of these tests have no register.
const NO_ROOT_BUS_WINDOWS: RootBusWindows = RootBusWindows {
    io: None,
    memory: None,
    prefetchable_memory: None,
};

/// The plan of these buses with storage of these lengths.
fn planned_with(
    functions: &[Vec<FunctionDescription>],
    bus_number_range: BusNumberRange,
    bus_entries: usize,
    write_entries: usize,
) -> Result<Vec<RegisterWrite>, PlanError> {
    let buses: Vec<_> = functions
        .iter()
        .map(|functions| BusDescription { functions })
        .collect();
    let topology = BusTopology::new(&buses, bus_number_range).unwrap();
    let mut bus_storage = vec![BusStorage::EMPTY; bus_entries];
    let mut writes = vec![RegisterWrite::PLACEHOLDER; write_entries];
    let mut ranges = [None; 64];
    plan_bus_resources(
        &topology,
        NO_ROOT_BUS_WINDOWS,
        PlanStorage {
            writes: &mut writes,
            buses: &mut bus_storage,
            ranges: &mut ranges,
        },
    )
    .map(<[RegisterWrite]>::to_vec)
}

/// The plan of these buses with ample storage.
fn planned(
    functions: &[Vec<FunctionDescription>],
    bus_number_range: BusNumberRange,
) -> Vec<RegisterWrite> {
    planned_with(functions, bus_number_range, functions.len(), 4096).unwrap()
}

fn command_write(function: BusDeviceFunction, value: u16) -> RegisterWrite {
    RegisterWrite {
        function,
        register: Register::new(COMMAND_REGISTER.offset()),
        value: u32::from(value),
    }
}

fn numbers_write(function: BusDeviceFunction, value: u32) -> RegisterWrite {
    RegisterWrite {
        function,
        register: BUS_NUMBERS_REGISTER,
        value,
    }
}

/// The six writes that close all windows of a bridge.
fn closed_windows(function: BusDeviceFunction) -> [RegisterWrite; 6] {
    let write = |offset, value| RegisterWrite {
        function,
        register: Register::new(offset),
        value,
    };
    [
        write(0x1c, 0x0000_0010),
        write(0x30, 0),
        write(0x20, 0x0000_0010),
        write(0x24, 0x0000_0010),
        write(0x28, 0),
        write(0x2c, 0),
    ]
}

fn with_command(mut function: FunctionDescription, command: u16) -> FunctionDescription {
    function.command = command;
    function
}

/// The numbers a plan gives, by a recursive pre-order numbering.
fn number_in_order(
    buses: &[Vec<FunctionDescription>],
    bus: usize,
    number: u8,
    next: &mut u8,
    expected: &mut [Vec<Option<BridgeNumbers>>],
) {
    for (index, function) in buses[bus].iter().enumerate() {
        let FunctionKind::Bridge(link) = function.kind else {
            continue;
        };
        let secondary = *next;
        *next += 1;
        if let Some(child_bus_index) = link.child_bus_index {
            number_in_order(buses, child_bus_index, secondary, next, expected);
        }
        expected[bus][index] = Some([number, secondary, *next - 1]);
    }
}

#[test]
fn numbers_every_small_tree_without_losing_a_write() {
    // One command for each bridge, the second with no decode bit.
    const COMMANDS: [u16; 6] = [0x0007, 0x0004, 0x0142, 0x0001, 0x0002, 0x0147];
    let mut trees = 0;
    for case in 0..LINK_CHOICES {
        let (links, mut functions) = link_choice(case);
        if !is_tree_of_four(&links) {
            continue;
        }
        trees += 1;
        for (function, command) in functions.iter_mut().flatten().zip(COMMANDS) {
            function.command = command;
        }
        for root_bus_number in [0, 7] {
            let bus_number_range = numbers(root_bus_number, 256);
            let firmware = number_as_firmware(&mut functions, bus_number_range);
            let mut machine = SimulatedBuses::new(&functions, &firmware, bus_number_range);
            for write in planned(&functions, bus_number_range) {
                machine.apply(&write);
            }

            let mut expected: Vec<_> = functions.iter().map(|bus| vec![None; bus.len()]).collect();
            let mut next = root_bus_number + 1;
            number_in_order(&functions, 0, root_bus_number, &mut next, &mut expected);
            for (bus, functions) in functions.iter().enumerate() {
                for (index, description) in functions.iter().enumerate() {
                    let function = &machine.functions[bus][index];
                    assert_eq!(function.command, description.command & !0x0003, "{links:?}");
                    assert_eq!(function.numbers, expected[bus][index], "{links:?}");
                }
            }
        }
    }
    assert_eq!(trees, 40);
}

#[test]
fn returns_the_whole_write_list_in_order() {
    let root = vec![with_command(bridge(0, 1, Some(1), 5), 0x0007)];
    let mut leaf = with_command(endpoint(5, 0), 0x0142);
    leaf.bus_device_function = function_at(5, 3, 0);
    let behind = vec![with_command(bridge(5, 2, Some(2), 6), 0x0004), leaf];
    let mut expected = vec![
        command_write(function_at(0, 1, 0), 0x0004),
        command_write(function_at(5, 3, 0), 0x0140),
        numbers_write(function_at(5, 2, 0), 0),
        numbers_write(function_at(0, 1, 0), 0),
        numbers_write(function_at(0, 1, 0), 0x0002_0100),
        numbers_write(function_at(1, 2, 0), 0x0002_0201),
    ];
    expected.extend(closed_windows(function_at(0, 1, 0)));
    expected.extend(closed_windows(function_at(1, 2, 0)));
    assert_eq!(
        planned(&[root, behind, Vec::new()], numbers(0, 256)),
        expected
    );
}

#[test]
fn keeps_the_segment_group_in_every_write() {
    let in_group = |bus, device| {
        BusDeviceFunction::with_segment_group(SegmentGroup::new(3), bus, device, 0).unwrap()
    };
    let mut root = with_command(bridge(0, 1, Some(1), 5), 0x0001);
    root.bus_device_function = in_group(0, 1);
    let mut behind = with_command(bridge(5, 2, None, 0), 0x0002);
    behind.bus_device_function = in_group(5, 2);
    let mut expected = vec![
        command_write(in_group(0, 1), 0),
        command_write(in_group(5, 2), 0),
        numbers_write(in_group(5, 2), 0),
        numbers_write(in_group(0, 1), 0),
        numbers_write(in_group(0, 1), 0x0002_0100),
        numbers_write(in_group(1, 2), 0x0002_0201),
    ];
    expected.extend(closed_windows(in_group(0, 1)));
    expected.extend(closed_windows(in_group(1, 2)));
    assert_eq!(
        planned(&[vec![root], vec![behind]], numbers(0, 256)),
        expected
    );
}

#[test]
fn gives_one_number_to_a_bridge_with_no_described_bus() {
    let root = vec![bridge(0, 1, None, 0), bridge(0, 2, None, 0)];
    let mut expected = vec![
        numbers_write(function_at(0, 2, 0), 0),
        numbers_write(function_at(0, 1, 0), 0),
        numbers_write(function_at(0, 1, 0), 0x0001_0100),
        numbers_write(function_at(0, 2, 0), 0x0002_0200),
    ];
    expected.extend(closed_windows(function_at(0, 1, 0)));
    expected.extend(closed_windows(function_at(0, 2, 0)));
    assert_eq!(planned(&[root], numbers(0, 256)), expected);
}

#[test]
fn numbers_a_chain_of_255_bridges_up_to_the_ceiling() {
    let chain: Vec<_> = (0..255_u8)
        .map(|bus| {
            let child_bus_index = (bus < 254).then(|| usize::from(bus) + 1);
            vec![bridge(bus, 0, child_bus_index, bus + 1)]
        })
        .collect();
    let writes = planned(&chain, numbers(0, 256));
    // Each bridge has its bus numbers cleared and assigned, and its six windows closed.
    assert_eq!(writes.len(), 255 * 8);
    assert_eq!(
        writes[509],
        numbers_write(function_at(254, 0, 0), 0x00ff_fffe)
    );
}

#[test]
fn reports_the_length_that_short_storage_needs() {
    let buses = [vec![bridge(0, 1, Some(1), 1)], Vec::new()];
    let bus_number_range = numbers(0, 256);
    let needed = Err(PlanError::TooManyWrites { needed: 8 });
    assert_eq!(planned_with(&buses, bus_number_range, 2, 7), needed);
    assert_eq!(planned_with(&buses, bus_number_range, 2, 0), needed);
    assert_eq!(
        planned_with(&buses, bus_number_range, 1, 0),
        Err(PlanError::TooManyBuses { needed: 2 })
    );
    let exact = planned_with(&buses, bus_number_range, 2, 8).unwrap();
    assert_eq!(exact.len(), 8);
    assert_eq!(planned_with(&buses, bus_number_range, 5, 9), Ok(exact));
}

#[test]
fn plans_the_same_in_storage_that_held_another_plan() {
    let nested = [
        vec![bridge(0, 1, Some(1), 1), bridge(0, 2, Some(2), 3)],
        vec![bridge(1, 1, None, 0)],
        vec![bridge(3, 1, None, 0)],
    ];
    let crossed = [
        vec![bridge(0, 1, Some(2), 2), bridge(0, 2, Some(1), 1)],
        Vec::new(),
        vec![endpoint(2, 0)],
    ];
    let mut bus_storage = [BusStorage::EMPTY; 3];
    let mut writes = [RegisterWrite::PLACEHOLDER; 64];
    let mut ranges = [None; 8];
    for functions in [&nested, &crossed] {
        let buses: Vec<_> = functions
            .iter()
            .map(|functions| BusDescription { functions })
            .collect();
        let topology = BusTopology::new(&buses, numbers(0, 256)).unwrap();
        let storage = PlanStorage {
            writes: &mut writes,
            buses: &mut bus_storage,
            ranges: &mut ranges,
        };
        let reused = plan_bus_resources(&topology, NO_ROOT_BUS_WINDOWS, storage).unwrap();
        assert_eq!(reused, planned(functions, numbers(0, 256)));
    }
}

#[test]
fn plans_nothing_for_an_empty_root_bus() {
    assert_eq!(
        planned_with(&[Vec::new()], numbers(0, 256), 1, 0),
        Ok(Vec::new())
    );
}

#[test]
fn has_entries_to_fill_static_storage_with() {
    static WRITES: [RegisterWrite; 2] = [RegisterWrite::PLACEHOLDER; 2];
    static BUSES: [BusStorage; 2] = [BusStorage::EMPTY; 2];
    for write in WRITES {
        assert_eq!(write.function, function_at(0, 0, 0));
        assert_eq!(write.register, VENDOR_ID_REGISTER);
        assert_eq!(write.value, 0);
    }
    for bus in BUSES {
        assert_eq!((bus.bridges_behind, bus.bus_number), (0, 0));
    }
}

#[test]
fn displays_both_refusals() {
    let cases = [
        (
            PlanError::TooManyBuses { needed: 3 },
            "the topology has 3 buses, more than the bus storage holds",
        ),
        (
            PlanError::TooManyWrites { needed: 12 },
            "the plan has 12 writes, more than the write storage holds",
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
        let _: &dyn core::error::Error = &error;
    }
}
