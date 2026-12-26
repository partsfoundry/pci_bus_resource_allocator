use pci_configuration_space::{
    BusDeviceFunction, COMMAND_BUS_MASTER_ENABLE, COMMAND_IO_SPACE_ENABLE,
    COMMAND_MEMORY_SPACE_ENABLE, COMMAND_REGISTER, Register,
};

use super::registers::{
    IO_TYPE_BITS, MEMORY_32_BIT_TYPE_BITS, MEMORY_64_BIT_TYPE_BITS, PREFETCHABLE_32_BIT_TYPE_BITS,
    PREFETCHABLE_64_BIT_TYPE_BITS, holding, sized_expansion_rom, sized_register,
};
use super::simulated_buses::{SimulatedBuses, number_as_firmware};
use super::topology::{
    LINK_CHOICES, bridge, endpoint, function_at, is_tree_of_four, link_choice, numbers,
};
use crate::{
    BridgeDescription, BusDescription, BusStorage, BusTopology, FunctionDescription, FunctionKind,
    PlanError, PlanStorage, RegisterWrite, ResourceSpace, ResourceWindow, RootBusWindows,
    plan_bus_resources,
};

const KIBIBYTE: u64 = 1 << 10;
const MEBIBYTE: u64 = 1 << 20;

/// One bus for each entry: bus number `i` is the bus at index `i`.
type Buses = Vec<Vec<FunctionDescription>>;

/// The first and the last address.
type Ends = (u64, u64);

fn window(base: u64, limit: u64) -> Option<ResourceWindow> {
    ResourceWindow::new(base, limit - base + 1)
}

/// Root windows with these ends.
fn root(io: Option<Ends>, memory: Option<Ends>, prefetchable: Option<Ends>) -> RootBusWindows {
    let made = |ends: Option<Ends>| ends.and_then(|(base, limit)| window(base, limit));
    RootBusWindows {
        io: made(io),
        memory: made(memory),
        prefetchable_memory: made(prefetchable),
    }
}

/// A memory root window alone.
fn memory_root(base: u64, limit: u64) -> RootBusWindows {
    root(None, Some((base, limit)), None)
}

/// Root windows with room for every tree of these tests.
fn roomy() -> RootBusWindows {
    root(
        Some((0x1000, 0xffff)),
        Some((0x8000_0000, 0xbfff_ffff)),
        Some((0xc000_0000, 0x1_ffff_ffff)),
    )
}

/// The plan with storage of these lengths.
fn planned_with(
    functions: &Buses,
    root_bus_windows: RootBusWindows,
    range_entries: usize,
    write_entries: usize,
) -> Result<Vec<RegisterWrite>, PlanError> {
    let buses: Vec<_> = functions
        .iter()
        .map(|functions| BusDescription { functions })
        .collect();
    let topology = BusTopology::new(&buses, numbers(0, 256)).unwrap();
    let mut bus_storage = vec![BusStorage::EMPTY; functions.len()];
    let mut writes = vec![RegisterWrite::PLACEHOLDER; write_entries];
    let mut ranges = vec![None; range_entries];
    let storage = PlanStorage {
        writes: &mut writes,
        buses: &mut bus_storage,
        ranges: &mut ranges,
    };
    plan_bus_resources(&topology, root_bus_windows, storage).map(<[RegisterWrite]>::to_vec)
}

/// The plan with ample storage.
fn planned(
    functions: &Buses,
    root_bus_windows: RootBusWindows,
) -> Result<Vec<RegisterWrite>, PlanError> {
    planned_with(functions, root_bus_windows, 64, 1024)
}

fn write(function: BusDeviceFunction, offset: u32, value: u32) -> RegisterWrite {
    RegisterWrite {
        function,
        register: Register::new(offset),
        value,
    }
}

fn command_write(function: BusDeviceFunction, value: u16) -> RegisterWrite {
    write(function, COMMAND_REGISTER.offset(), u32::from(value))
}

/// An endpoint at `bus`:`device` with registers of these type bits and sizes.
fn holder(bus: u8, device: u8, registers: &[(u32, u64)]) -> FunctionDescription {
    let registers: Vec<_> = registers
        .iter()
        .map(|&(type_bits, size_bytes)| sized_register(type_bits, size_bytes))
        .collect();
    holding(endpoint(bus, device), &registers)
}

fn with_expansion_rom(mut function: FunctionDescription, size_bytes: u64) -> FunctionDescription {
    function.expansion_rom = Some(sized_expansion_rom(size_bytes));
    function
}

fn with_command(mut function: FunctionDescription, command: u16) -> FunctionDescription {
    function.command = command;
    function
}

/// The bridge at `bus`:`device` to the bus at index and number `child_bus_index`, then changed.
fn link(
    bus: u8,
    device: u8,
    child_bus_index: u8,
    change: impl FnOnce(&mut BridgeDescription),
) -> FunctionDescription {
    let mut function = bridge(
        bus,
        device,
        Some(usize::from(child_bus_index)),
        child_bus_index,
    );
    let FunctionKind::Bridge(mut description) = function.kind else {
        panic!("not a bridge");
    };
    change(&mut description);
    function.kind = FunctionKind::Bridge(description);
    function
}

/// The root bus with a bridge at 00:01.0, and one endpoint with these registers behind it.
fn behind(registers: &[(u32, u64)]) -> Buses {
    vec![vec![link(0, 1, 1, |_| {})], vec![holder(1, 0, registers)]]
}

/// The values the plan writes to the register at `offset` of `function`.
fn values(writes: &[RegisterWrite], function: BusDeviceFunction, offset: u32) -> Vec<u32> {
    writes
        .iter()
        .filter(|write| write.function == function && write.register.offset() == offset)
        .map(|write| write.value)
        .collect()
}

#[test]
fn writes_the_whole_plan_of_one_32_bit_register_from_the_top() {
    let buses = vec![vec![holder(
        0,
        1,
        &[(MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE)],
    )]];
    let function = function_at(0, 1, 0);
    assert_eq!(
        planned(&buses, memory_root(0x8000_0000, 0x8fff_ffff)),
        Ok(vec![
            write(function, 0x10, 0x8fff_f000),
            command_write(function, COMMAND_MEMORY_SPACE_ENABLE),
        ])
    );
}

#[test]
fn writes_both_halves_of_a_64_bit_register_low_first() {
    let buses = vec![vec![holder(
        0,
        1,
        &[(PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE)],
    )]];
    let function = function_at(0, 1, 0);
    let root_bus_windows = root(None, None, Some((0x1_0000_0000, 0x1_0fff_ffff)));
    assert_eq!(
        planned(&buses, root_bus_windows),
        Ok(vec![
            write(function, 0x10, 0x0ff0_0000),
            write(function, 0x14, 1),
            command_write(function, COMMAND_MEMORY_SPACE_ENABLE),
        ])
    );
}

#[test]
fn writes_an_io_register() {
    let buses = vec![vec![holder(0, 1, &[(IO_TYPE_BITS, 32)])]];
    let function = function_at(0, 1, 0);
    assert_eq!(
        planned(&buses, root(Some((0x1000, 0xffff)), None, None)),
        Ok(vec![
            write(function, 0x10, 0xffe0),
            command_write(function, COMMAND_IO_SPACE_ENABLE),
        ])
    );
}

#[test]
fn writes_the_expansion_rom_of_an_endpoint_and_of_a_bridge_disabled() {
    let root_bus_windows = memory_root(0x8000_0000, 0x8fff_ffff);
    let function = function_at(0, 1, 0);
    let one = vec![vec![with_expansion_rom(endpoint(0, 1), 64 * KIBIBYTE)]];
    assert_eq!(
        planned(&one, root_bus_windows),
        Ok(vec![
            write(function, 0x30, 0x8fff_0000),
            command_write(function, COMMAND_MEMORY_SPACE_ENABLE),
        ])
    );

    let bridge = with_expansion_rom(bridge(0, 1, None, 0), 64 * KIBIBYTE);
    let writes = planned(&vec![vec![bridge]], root_bus_windows).unwrap();
    assert_eq!(values(&writes, function, 0x38), [0x8fff_0000]);
    assert!(
        values(&writes, function, 0x30)
            .iter()
            .all(|&upper| upper == 0)
    );
}

#[test]
fn writes_the_six_window_registers_of_a_bridge_in_order() {
    let registers = [
        (IO_TYPE_BITS, 32),
        (PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE),
        (MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE),
    ];
    let buses = vec![
        vec![link(0, 1, 1, |link| link.io_is_32_bit = true)],
        vec![holder(1, 0, &registers)],
    ];
    let root_bus_windows = root(
        Some((0x1_0000, 0x1_ffff)),
        Some((0x8000_0000, 0x8fff_ffff)),
        Some((0x1_0000_0000, 0x1_0fff_ffff)),
    );
    let outer = function_at(0, 1, 0);
    let inner = function_at(1, 0, 0);
    let decode = COMMAND_IO_SPACE_ENABLE | COMMAND_MEMORY_SPACE_ENABLE;
    assert_eq!(
        planned(&buses, root_bus_windows),
        Ok(vec![
            write(outer, 0x18, 0),
            write(outer, 0x18, 0x0001_0100),
            write(outer, 0x1c, 0x0000_f0f0),
            write(outer, 0x30, 0x0001_0001),
            write(outer, 0x20, 0x8ff0_8ff0),
            write(outer, 0x24, 0x0ff0_0ff0),
            write(outer, 0x28, 1),
            write(outer, 0x2c, 1),
            write(inner, 0x10, 0x0001_ffe0),
            write(inner, 0x14, 0x0ff0_0000),
            write(inner, 0x18, 1),
            write(inner, 0x1c, 0x8fff_f000),
            command_write(inner, decode),
            command_write(outer, decode),
        ])
    );
}

#[test]
fn closes_every_window_of_a_bridge_with_no_child_bus() {
    let buses = vec![vec![bridge(0, 1, None, 0)]];
    let function = function_at(0, 1, 0);
    assert_eq!(
        planned(&buses, roomy()),
        Ok(vec![
            write(function, 0x18, 0),
            write(function, 0x18, 0x0001_0100),
            write(function, 0x1c, 0x0000_0010),
            write(function, 0x30, 0),
            write(function, 0x20, 0x0000_0010),
            write(function, 0x24, 0x0000_0010),
            write(function, 0x28, 0),
            write(function, 0x2c, 0),
        ])
    );
}

#[test]
fn moves_a_prefetchable_register_behind_a_bridge_to_the_memory_window() {
    let buses = behind(&[
        (PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE),
        (IO_TYPE_BITS, 32),
    ]);
    let io = Some((0x1000, 0x9_ffff));
    let memory = Some((0x8000_0000, 0x8fff_ffff));
    let (outer, inner) = (function_at(0, 1, 0), function_at(1, 0, 0));

    let without = planned(&buses, root(io, memory, None)).unwrap();
    assert_eq!(values(&without, inner, 0x10), [0x8ff0_0000]);
    assert_eq!(values(&without, inner, 0x14), [0]);
    assert_eq!(values(&without, outer, 0x20), [0x8ff0_8ff0]);
    assert_eq!(values(&without, outer, 0x24), [0x0000_0010]);

    let prefetchable = Some((0x1_0000_0000, 0x1_0fff_ffff));
    let with = planned(&buses, root(io, memory, prefetchable)).unwrap();
    assert_eq!(values(&with, inner, 0x10), [0x0ff0_0000]);
    assert_eq!(values(&with, inner, 0x14), [1]);
    assert_eq!(values(&with, outer, 0x20), [0x0000_0010]);
    assert_eq!(values(&with, outer, 0x24), [0x0ff0_0ff0]);

    // The bridge has a 16-bit I/O window, so it lies below 64 KiB.
    for writes in [without, with] {
        assert_eq!(values(&writes, outer, 0x1c), [0x0000_f0f0]);
        assert_eq!(values(&writes, outer, 0x30), [0]);
    }
}

#[test]
fn places_by_alignment_then_slice_then_slot_then_rom_then_window() {
    let small = holder(
        0,
        1,
        &[
            (MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE),
            (MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE),
        ],
    );
    let middle = holding(
        link(0, 2, 1, |_| {}),
        &[sized_register(MEMORY_32_BIT_TYPE_BITS, MEBIBYTE)],
    );
    let buses = vec![
        vec![
            with_expansion_rom(small, 4 * KIBIBYTE),
            with_expansion_rom(middle, MEBIBYTE),
            holder(0, 3, &[(MEMORY_32_BIT_TYPE_BITS, MEBIBYTE)]),
        ],
        vec![holder(1, 0, &[(MEMORY_32_BIT_TYPE_BITS, 16)])],
    ];
    let writes = planned(&buses, memory_root(0x8000_0000, 0x8fff_ffff)).unwrap();
    let (plain, bridged) = (function_at(0, 1, 0), function_at(0, 2, 0));
    assert_eq!(values(&writes, bridged, 0x10), [0x8ff0_0000]);
    assert_eq!(values(&writes, bridged, 0x38), [0x8fe0_0000]);
    assert_eq!(values(&writes, bridged, 0x20), [0x8fd0_8fd0]);
    assert_eq!(values(&writes, function_at(0, 3, 0), 0x10), [0x8fc0_0000]);
    assert_eq!(values(&writes, plain, 0x10), [0x8fbf_f000]);
    assert_eq!(values(&writes, plain, 0x14), [0x8fbf_e000]);
    assert_eq!(values(&writes, plain, 0x30), [0x8fbf_d000]);
}

#[test]
fn places_a_32_bit_register_below_4_gibibytes() {
    let root_bus_windows = memory_root(0xf000_0000, 0x1_0fff_ffff);
    let function = function_at(0, 1, 0);
    let size = 16 * MEBIBYTE;
    let narrow = vec![vec![holder(0, 1, &[(MEMORY_32_BIT_TYPE_BITS, size)])]];
    let writes = planned(&narrow, root_bus_windows).unwrap();
    assert_eq!(values(&writes, function, 0x10), [0xff00_0000]);
    let wide = vec![vec![holder(0, 1, &[(MEMORY_64_BIT_TYPE_BITS, size)])]];
    let writes = planned(&wide, root_bus_windows).unwrap();
    assert_eq!(values(&writes, function, 0x10), [0x0f00_0000]);
    assert_eq!(values(&writes, function, 0x14), [1]);

    assert_eq!(
        planned(&narrow, memory_root(0x1_0000_0000, 0x1_0fff_ffff)),
        Err(PlanError::NoRoom {
            function,
            space: ResourceSpace::Memory
        })
    );
}

#[test]
fn keeps_a_window_below_the_lowest_limit_behind_it() {
    let buses = behind(&[(PREFETCHABLE_32_BIT_TYPE_BITS, 256 * MEBIBYTE)]);
    let root_bus_windows = root(None, None, Some((0xc000_0000, 0x1_3fff_ffff)));
    let writes = planned(&buses, root_bus_windows).unwrap();
    let (outer, inner) = (function_at(0, 1, 0), function_at(1, 0, 0));
    assert_eq!(values(&writes, outer, 0x24), [0xfff0_f000]);
    assert_eq!(values(&writes, outer, 0x28), [0]);
    assert_eq!(values(&writes, outer, 0x2c), [0]);
    assert_eq!(values(&writes, inner, 0x10), [0xf000_0000]);
}

#[test]
fn gives_nothing_twice_from_equal_memory_windows() {
    let buses = vec![vec![holder(
        0,
        1,
        &[
            (MEMORY_32_BIT_TYPE_BITS, MEBIBYTE),
            (PREFETCHABLE_32_BIT_TYPE_BITS, MEBIBYTE),
        ],
    )]];
    let ends = Some((0x8000_0000, 0x8fff_ffff));
    let writes = planned(&buses, root(None, ends, ends)).unwrap();
    let function = function_at(0, 1, 0);
    assert_eq!(values(&writes, function, 0x10), [0x8ff0_0000]);
    assert_eq!(values(&writes, function, 0x14), [0x8fe0_0000]);
}

#[test]
fn gives_an_io_and_a_memory_register_one_value() {
    let registers = [(IO_TYPE_BITS, 16), (MEMORY_32_BIT_TYPE_BITS, 16)];
    let buses = vec![vec![holder(0, 1, &registers)]];
    let ends = Some((0x1000, 0x10ff));
    let writes = planned(&buses, root(ends, ends, None)).unwrap();
    let function = function_at(0, 1, 0);
    assert_eq!(values(&writes, function, 0x10), [0x10f0]);
    assert_eq!(values(&writes, function, 0x14), [0x10f0]);
}

fn no_space(device: u8) -> Result<Vec<RegisterWrite>, PlanError> {
    Err(PlanError::NoRoom {
        function: function_at(0, device, 0),
        space: ResourceSpace::Memory,
    })
}

#[test]
fn names_the_first_request_in_placement_order_that_does_not_fit() {
    let buses = vec![vec![
        holder(0, 1, &[(MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE)]),
        holder(0, 2, &[(MEMORY_32_BIT_TYPE_BITS, 8 * KIBIBYTE)]),
    ]];
    let base = 0x8000_0000;
    assert!(planned(&buses, memory_root(base, base + 12 * KIBIBYTE - 1)).is_ok());
    assert_eq!(
        planned(&buses, memory_root(base, base + 8 * KIBIBYTE - 1)),
        no_space(1)
    );

    let rom = vec![vec![
        holder(0, 1, &[(MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE)]),
        with_expansion_rom(endpoint(0, 2), 4 * KIBIBYTE),
    ]];
    assert!(planned(&rom, memory_root(base, base + 8 * KIBIBYTE - 1)).is_ok());
    assert_eq!(
        planned(&rom, memory_root(base, base + 4 * KIBIBYTE - 1)),
        no_space(2)
    );

    let windows = vec![
        vec![link(0, 1, 1, |_| {}), link(0, 2, 2, |_| {})],
        vec![holder(1, 0, &[(MEMORY_32_BIT_TYPE_BITS, 16)])],
        vec![holder(2, 0, &[(MEMORY_32_BIT_TYPE_BITS, 16)])],
    ];
    assert!(planned(&windows, memory_root(base, base + 2 * MEBIBYTE - 1)).is_ok());
    assert_eq!(
        planned(&windows, memory_root(base, base + MEBIBYTE - 1)),
        no_space(2)
    );
}

#[test]
fn reports_the_range_length_that_suffices() {
    let io = (IO_TYPE_BITS, 16);
    let memory = (MEMORY_32_BIT_TYPE_BITS, 16);
    for registers in [[io, io, io, memory], [io, memory, memory, memory]] {
        let buses = vec![vec![holder(0, 1, &registers)]];
        let refused = Err(PlanError::TooManyRanges { needed: 3 });
        assert_eq!(planned_with(&buses, roomy(), 2, 16), refused);
        assert_eq!(planned_with(&buses, roomy(), 0, 16), refused);
        assert!(planned_with(&buses, roomy(), 3, 16).is_ok());
    }
}

#[test]
fn checks_the_refusals_of_short_storage_and_no_room_in_order() {
    let registers = [(MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE); 2];
    let buses = vec![vec![holder(0, 1, &registers)]];
    let small = memory_root(0x8000_0000, 0x8000_0fff);
    assert_eq!(
        planned_with(&buses, small, 1, 0),
        Err(PlanError::TooManyRanges { needed: 2 })
    );
    assert_eq!(planned_with(&buses, small, 2, 0), no_space(1));
    assert_eq!(
        planned_with(&buses, roomy(), 2, 0),
        Err(PlanError::TooManyWrites { needed: 3 })
    );
}

#[test]
fn reaches_the_documented_bounds_with_a_full_endpoint_and_a_full_bridge() {
    let six = [(MEMORY_32_BIT_TYPE_BITS, 16); 6];
    let full = with_command(
        with_expansion_rom(holder(0, 1, &six), 2 * KIBIBYTE),
        COMMAND_MEMORY_SPACE_ENABLE,
    );
    let endpoint_only = vec![vec![full]];
    assert_eq!(
        planned_with(&endpoint_only, roomy(), 7, 9).unwrap().len(),
        9
    );
    assert_eq!(
        planned_with(&endpoint_only, roomy(), 6, 9),
        Err(PlanError::TooManyRanges { needed: 7 })
    );

    let two = [(MEMORY_32_BIT_TYPE_BITS, 16); 2];
    let bridge = holding(
        link(0, 1, 1, |_| {}),
        &two.map(|(type_bits, size_bytes)| sized_register(type_bits, size_bytes)),
    );
    let bridge = with_command(
        with_expansion_rom(bridge, 2 * KIBIBYTE),
        COMMAND_MEMORY_SPACE_ENABLE,
    );
    let behind = [
        (MEMORY_32_BIT_TYPE_BITS, 16),
        (PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE),
    ];
    let buses = vec![vec![bridge], vec![holder(1, 0, &behind)]];
    let writes = planned_with(&buses, roomy(), 5, 64).unwrap();
    let outer = function_at(0, 1, 0);
    assert_eq!(
        writes
            .iter()
            .filter(|write| write.function == outer)
            .count(),
        13
    );
    assert_eq!(
        planned_with(&buses, roomy(), 4, 64),
        Err(PlanError::TooManyRanges { needed: 5 })
    );
}

#[test]
fn leaves_each_command_with_the_bits_it_needs_and_no_other_change() {
    let other = COMMAND_BUS_MASTER_ENABLE | 0x0140;
    let memory = (MEMORY_32_BIT_TYPE_BITS, 16);
    let buses = vec![vec![
        // Needed and off.
        with_command(holder(0, 1, &[memory]), other),
        // I/O on and not needed, memory needed.
        with_command(
            holder(0, 2, &[memory]),
            other | COMMAND_IO_SPACE_ENABLE | COMMAND_MEMORY_SPACE_ENABLE,
        ),
        // Nothing on and nothing needed.
        with_command(endpoint(0, 3), other),
        // On and not needed.
        with_command(endpoint(0, 4), other | COMMAND_MEMORY_SPACE_ENABLE),
    ]];
    let writes = planned(&buses, roomy()).unwrap();
    let command = |device| {
        values(
            &writes,
            function_at(0, device, 0),
            COMMAND_REGISTER.offset(),
        )
    };
    let needed = u32::from(other | COMMAND_MEMORY_SPACE_ENABLE);
    assert_eq!(command(1), [needed]);
    assert_eq!(command(2), [u32::from(other), needed]);
    assert_eq!(command(3), Vec::<u32>::new());
    assert_eq!(command(4), [u32::from(other)]);
}

#[test]
fn displays_the_refusals_of_the_allocation() {
    assert_eq!(
        PlanError::TooManyRanges { needed: 7 }.to_string(),
        "the plan needs 7 range entries, more than the range storage holds"
    );
    let function = function_at(16, 2, 1);
    let space = ResourceSpace::PrefetchableMemory;
    assert_eq!(
        PlanError::NoRoom { function, space }.to_string(),
        "the prefetchable memory window of the bus of function 10:02.1 has no room for it"
    );
}

/// The endpoint that the exhaustive test puts on bus `bus`.
fn mixed_endpoint(bus: u8) -> FunctionDescription {
    let (registers, rom): (&[(u32, u64)], Option<u64>) = match bus {
        0 => (
            &[
                (IO_TYPE_BITS, 32),
                (MEMORY_32_BIT_TYPE_BITS, 4 * KIBIBYTE),
                (PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE),
            ],
            None,
        ),
        1 => (
            &[(MEMORY_64_BIT_TYPE_BITS, 16 * KIBIBYTE)],
            Some(64 * KIBIBYTE),
        ),
        2 => (
            &[
                (PREFETCHABLE_32_BIT_TYPE_BITS, 2 * MEBIBYTE),
                (IO_TYPE_BITS, 256),
            ],
            None,
        ),
        _ => (&[(MEMORY_32_BIT_TYPE_BITS, 16)], Some(2 * KIBIBYTE)),
    };
    let function = holder(bus, 3, registers);
    match rom {
        Some(size_bytes) => with_expansion_rom(function, size_bytes),
        None => function,
    }
}

/// One range that a bus places: whether it is I/O, its ends, and the spaces of the windows of the
/// bus that may hold it.
struct Placed {
    io: bool,
    ends: Ends,
    spaces: &'static [ResourceSpace],
}

fn placed_on(machine: &SimulatedBuses, functions: &Buses, bus: usize) -> Vec<Placed> {
    const IO: &[ResourceSpace] = &[ResourceSpace::Io];
    const MEMORY: &[ResourceSpace] = &[ResourceSpace::Memory];
    const EITHER: &[ResourceSpace] = &[ResourceSpace::Memory, ResourceSpace::PrefetchableMemory];
    const PREFETCHABLE: &[ResourceSpace] = &[ResourceSpace::PrefetchableMemory];
    let mut placed = Vec::new();
    for (index, description) in functions[bus].iter().enumerate() {
        let function = &machine.functions[bus][index];
        for (slot, register) in description.base_address_registers.iter().enumerate() {
            let Some(register) = register else { continue };
            let base = function.register_bus_address(slot);
            let io = register.space() == pci_configuration_space::BaseAddressRegisterSpace::Io;
            let spaces = match (io, register.is_prefetchable()) {
                (true, _) => IO,
                (false, false) => MEMORY,
                (false, true) => EITHER,
            };
            let ends = (base, base + (register.size_bytes() - 1));
            placed.push(Placed { io, ends, spaces });
        }
        if let Some(rom) = description.expansion_rom {
            let base = function.expansion_rom_bus_address();
            let ends = (base, base + (rom.size_bytes() - 1));
            placed.push(Placed {
                io: false,
                ends,
                spaces: MEMORY,
            });
        }
        if let FunctionKind::Bridge(_) = description.kind {
            for (space, spaces) in [
                (ResourceSpace::Io, IO),
                (ResourceSpace::Memory, MEMORY),
                (ResourceSpace::PrefetchableMemory, PREFETCHABLE),
            ] {
                let ends = function.window(space);
                if ends.0 <= ends.1 {
                    let io = space == ResourceSpace::Io;
                    placed.push(Placed { io, ends, spaces });
                }
            }
        }
    }
    placed
}

/// The ends of the window of bus `bus` in `space`, the root window for bus 0.
fn window_of_bus(
    machine: &SimulatedBuses,
    functions: &Buses,
    bus: usize,
    space: ResourceSpace,
) -> Ends {
    if bus == 0 {
        let root = roomy();
        let window = match space {
            ResourceSpace::Io => root.io,
            ResourceSpace::Memory => root.memory,
            ResourceSpace::PrefetchableMemory => root.prefetchable_memory,
        };
        let window = window.unwrap();
        return (window.base_bus_address(), window.limit_bus_address());
    }
    for (holder, descriptions) in functions.iter().enumerate() {
        for (index, description) in descriptions.iter().enumerate() {
            if let FunctionKind::Bridge(link) = description.kind
                && link.child_bus_index == Some(bus)
            {
                return machine.functions[holder][index].window(space);
            }
        }
    }
    panic!("no bridge names bus {bus}");
}

/// The decode bits that the registers of `function` and of everything behind it need.
fn needs(functions: &Buses, function: &FunctionDescription) -> u16 {
    let mut bits = 0;
    for register in function.base_address_registers.iter().flatten() {
        bits |= if register.space() == pci_configuration_space::BaseAddressRegisterSpace::Io {
            COMMAND_IO_SPACE_ENABLE
        } else {
            COMMAND_MEMORY_SPACE_ENABLE
        };
    }
    if function.expansion_rom.is_some() {
        bits |= COMMAND_MEMORY_SPACE_ENABLE;
    }
    if let FunctionKind::Bridge(link) = function.kind
        && let Some(child_bus_index) = link.child_bus_index
    {
        for behind in &functions[child_bus_index] {
            bits |= needs(functions, behind);
        }
    }
    bits
}

/// Checks the addresses and the commands of a machine that took the whole plan.
fn check_machine(machine: &SimulatedBuses, functions: &Buses) {
    for (bus, descriptions) in functions.iter().enumerate() {
        for (index, description) in descriptions.iter().enumerate() {
            let function = &machine.functions[bus][index];
            for (slot, register) in description.base_address_registers.iter().enumerate() {
                let Some(register) = register else { continue };
                let io = register.space() == pci_configuration_space::BaseAddressRegisterSpace::Io;
                let base = function.register_bus_address(slot);
                assert_eq!(base % register.size_bytes(), 0);
                for bus_address in [base, base + (register.size_bytes() - 1)] {
                    assert_eq!(machine.claimants(io, bus_address), [(bus, index)]);
                }
            }
            if let Some(rom) = description.expansion_rom {
                let base = function.expansion_rom_bus_address();
                assert_eq!(base % rom.size_bytes(), 0);
                for bus_address in [base, base + (rom.size_bytes() - 1)] {
                    assert_eq!(machine.claimants(false, bus_address), []);
                }
            }
            let kept =
                description.command & !(COMMAND_IO_SPACE_ENABLE | COMMAND_MEMORY_SPACE_ENABLE);
            assert_eq!(function.command, kept | needs(functions, description));
        }
        let placed = placed_on(machine, functions, bus);
        for (number, range) in placed.iter().enumerate() {
            let (base, limit) = range.ends;
            assert!(range.spaces.iter().any(|&space| {
                let (window_base, window_limit) = window_of_bus(machine, functions, bus, space);
                window_base <= base && limit <= window_limit
            }));
            for other in &placed[number + 1..] {
                assert!(range.io != other.io || limit < other.ends.0 || other.ends.1 < base);
            }
        }
        for (index, description) in descriptions.iter().enumerate() {
            let FunctionKind::Bridge(_) = description.kind else {
                continue;
            };
            for (space, granularity) in [
                (ResourceSpace::Io, 4 * KIBIBYTE),
                (ResourceSpace::Memory, MEBIBYTE),
                (ResourceSpace::PrefetchableMemory, MEBIBYTE),
            ] {
                let (base, limit) = machine.functions[bus][index].window(space);
                if base <= limit {
                    assert_eq!(base % granularity, 0);
                    assert_eq!((limit + 1) % granularity, 0);
                }
            }
        }
    }
}

#[test]
fn places_every_small_tree_so_that_each_register_has_one_owner() {
    const COMMANDS: [u16; 4] = [0x0007, 0x0004, 0x0142, 0x0001];
    let mut trees = 0;
    for case in 0..LINK_CHOICES {
        let (links, functions) = link_choice(case);
        if !is_tree_of_four(&links) {
            continue;
        }
        trees += 1;
        let mut functions: Buses = functions.into_iter().collect();
        for (bus, descriptions) in (0..).zip(&mut functions) {
            descriptions.push(mixed_endpoint(bus));
        }
        // One bridge has a register and a ROM of its own.
        let first = &mut functions[0][0];
        *first = with_expansion_rom(
            holding(
                *first,
                &[sized_register(MEMORY_32_BIT_TYPE_BITS, 8 * KIBIBYTE)],
            ),
            4 * KIBIBYTE,
        );
        for (function, &command) in functions.iter_mut().flatten().zip(COMMANDS.iter().cycle()) {
            function.command = command;
        }
        let bus_number_range = numbers(0, 256);
        let firmware = number_as_firmware(&mut functions, bus_number_range);
        let mut machine = SimulatedBuses::new(&functions, &firmware, bus_number_range);
        let writes = planned(&functions, roomy()).unwrap();

        let is_command = |write: &RegisterWrite| write.register.offset() == 0x04;
        let decode_off = writes.iter().position(|write| !is_command(write)).unwrap();
        let decode_on = writes.iter().rposition(|write| !is_command(write)).unwrap() + 1;
        assert!(writes[decode_off..decode_on].iter().all(|w| !is_command(w)));
        for (number, write) in writes.iter().enumerate() {
            machine.apply(write);
            if (decode_off.saturating_sub(1)..decode_on).contains(&number) {
                for function in machine.functions.iter().flatten() {
                    assert_eq!(function.command & 0x0003, 0, "{links:?}");
                }
            }
        }
        check_machine(&machine, &functions);
    }
    assert_eq!(trees, 40);
}
