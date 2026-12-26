use super::registers::{
    IO_TYPE_BITS, MEMORY_32_BIT_TYPE_BITS, MEMORY_64_BIT_TYPE_BITS, PREFETCHABLE_32_BIT_TYPE_BITS,
    PREFETCHABLE_64_BIT_TYPE_BITS, holding, sized_expansion_rom, sized_register,
};
use super::topology::{bridge, endpoint, function_at, numbers};
use crate::sizing::{Requirement, window_requirement};
use crate::{
    BridgeDescription, BusDescription, BusStorage, BusTopology, FunctionDescription, FunctionKind,
    PlanError, PlanStorage, RegisterWrite, ResourceSpace, ResourceWindow, RootBusWindows,
    plan_bus_resources,
};

const KIBIBYTE: u64 = 1 << 10;
const MEBIBYTE: u64 = 1 << 20;
const GIBIBYTE: u64 = 1 << 30;

/// One bus for each entry: bus number `i` is the bus at index `i`.
type Buses = Vec<Vec<FunctionDescription>>;

/// All three root windows.
fn all_windows() -> RootBusWindows {
    let window = ResourceWindow::new(0, u64::MAX);
    RootBusWindows {
        io: window,
        memory: window,
        prefetchable_memory: window,
    }
}

/// All three root windows but the one of `space`.
fn without(space: ResourceSpace) -> RootBusWindows {
    let mut root_bus_windows = all_windows();
    match space {
        ResourceSpace::Io => root_bus_windows.io = None,
        ResourceSpace::Memory => root_bus_windows.memory = None,
        ResourceSpace::PrefetchableMemory => root_bus_windows.prefetchable_memory = None,
    }
    root_bus_windows
}

const NO_WINDOWS: RootBusWindows = RootBusWindows {
    io: None,
    memory: None,
    prefetchable_memory: None,
};

/// The plan of these buses in this storage.
fn planned_in(
    functions: &Buses,
    root_bus_windows: RootBusWindows,
    bus_storage: &mut [BusStorage],
    writes: &mut [RegisterWrite],
) -> Result<Vec<RegisterWrite>, PlanError> {
    let buses: Vec<_> = functions
        .iter()
        .map(|functions| BusDescription { functions })
        .collect();
    let topology = BusTopology::new(&buses, numbers(0, 256)).unwrap();
    let mut ranges = [None; 64];
    let storage = PlanStorage {
        writes,
        buses: bus_storage,
        ranges: &mut ranges,
    };
    plan_bus_resources(&topology, root_bus_windows, storage).map(<[RegisterWrite]>::to_vec)
}

/// The answer of a plan with ample storage.
fn answer(functions: &Buses, root_bus_windows: RootBusWindows) -> Result<(), PlanError> {
    let mut bus_storage = vec![BusStorage::EMPTY; functions.len()];
    let mut writes = [RegisterWrite::PLACEHOLDER; 256];
    planned_in(functions, root_bus_windows, &mut bus_storage, &mut writes).map(|_| ())
}

fn unavailable(bus: u8, device: u8, space: ResourceSpace) -> Result<(), PlanError> {
    let function = function_at(bus, device, 0);
    Err(PlanError::WindowUnavailable { function, space })
}

fn too_wide(bus: u8, device: u8, space: ResourceSpace) -> Result<(), PlanError> {
    let function = function_at(bus, device, 0);
    Err(PlanError::WindowTooLarge { function, space })
}

/// A bridge at `bus`:`device` to the bus at index and number `child_bus_index`, then changed.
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

/// A bridge with a 16-bit input and output (I/O) window and a 64-bit prefetchable window.
fn plain(bus: u8, device: u8, child_bus_index: u8) -> FunctionDescription {
    link(bus, device, child_bus_index, |_| {})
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

/// The root bus with `bridge` on it, and one endpoint with these registers behind it.
fn behind(bridge: FunctionDescription, registers: &[(u32, u64)]) -> Buses {
    vec![vec![bridge], vec![holder(1, 0, registers)]]
}

#[test]
fn moves_a_prefetchable_register_to_memory_when_its_own_window_is_absent() {
    let space = ResourceSpace::PrefetchableMemory;
    let root = vec![vec![holder(
        0,
        1,
        &[(PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE)],
    )]];
    assert_eq!(answer(&root, without(space)), Ok(()));
    assert_eq!(answer(&root, without(ResourceSpace::Memory)), Ok(()));
    let neither = RootBusWindows {
        memory: None,
        ..without(space)
    };
    assert_eq!(answer(&root, neither), unavailable(0, 1, space));

    let narrow = link(0, 1, 1, |link| link.has_prefetchable_memory_window = false);
    let nested = behind(narrow, &[(PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE)]);
    assert_eq!(answer(&nested, all_windows()), Ok(()));
    assert_eq!(
        answer(&nested, without(ResourceSpace::Memory)),
        unavailable(1, 0, space)
    );
    // What moved to memory is held by the 32-bit memory window.
    let moved = behind(
        narrow,
        &[
            (PREFETCHABLE_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
            (PREFETCHABLE_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
            (PREFETCHABLE_64_BIT_TYPE_BITS, MEBIBYTE),
        ],
    );
    assert_eq!(
        answer(&moved, all_windows()),
        too_wide(0, 1, ResourceSpace::Memory)
    );
}

#[test]
fn refuses_a_register_on_a_bus_without_its_space() {
    let cases = [
        (holder(0, 1, &[(IO_TYPE_BITS, 4)]), ResourceSpace::Io),
        (
            holder(0, 1, &[(MEMORY_32_BIT_TYPE_BITS, 16)]),
            ResourceSpace::Memory,
        ),
        (
            holder(0, 1, &[(MEMORY_64_BIT_TYPE_BITS, 16)]),
            ResourceSpace::Memory,
        ),
        (
            with_expansion_rom(endpoint(0, 1), 2 * KIBIBYTE),
            ResourceSpace::Memory,
        ),
    ];
    for (function, space) in cases {
        let root = vec![vec![function]];
        assert_eq!(answer(&root, without(space)), unavailable(0, 1, space));
        assert_eq!(answer(&root, all_windows()), Ok(()));
    }
}

#[test]
fn refuses_an_io_register_behind_a_bridge_without_an_io_window() {
    let without_io = link(0, 1, 1, |link| link.has_io_window = false);
    assert_eq!(
        answer(&behind(without_io, &[(IO_TYPE_BITS, 4)]), all_windows()),
        unavailable(1, 0, ResourceSpace::Io)
    );
    let two_deep = vec![
        vec![without_io],
        vec![plain(1, 0, 2)],
        vec![holder(2, 0, &[(IO_TYPE_BITS, 4)])],
    ];
    assert_eq!(
        answer(&two_deep, all_windows()),
        unavailable(2, 0, ResourceSpace::Io)
    );
}

#[test]
fn reports_one_register_by_tree_and_slot_order() {
    let first = |registers: &[(u32, u64)]| {
        let function = with_expansion_rom(holder(0, 1, registers), 2 * KIBIBYTE);
        answer(&vec![vec![function]], NO_WINDOWS)
    };
    assert_eq!(
        first(&[(MEMORY_32_BIT_TYPE_BITS, 16), (IO_TYPE_BITS, 4)]),
        unavailable(0, 1, ResourceSpace::Memory)
    );
    // The expansion ROM asks for memory, and comes after the slots.
    assert_eq!(
        first(&[(IO_TYPE_BITS, 4), (MEMORY_32_BIT_TYPE_BITS, 16)]),
        unavailable(0, 1, ResourceSpace::Io)
    );
    let buses = vec![
        vec![
            plain(0, 1, 1),
            holder(0, 2, &[(MEMORY_32_BIT_TYPE_BITS, 16)]),
        ],
        vec![holder(1, 0, &[(IO_TYPE_BITS, 4)])],
    ];
    assert_eq!(
        answer(&buses, NO_WINDOWS),
        unavailable(1, 0, ResourceSpace::Io)
    );
    let own = holding(
        plain(0, 1, 1),
        &[sized_register(MEMORY_32_BIT_TYPE_BITS, 16)],
    );
    assert_eq!(
        answer(&behind(own, &[(IO_TYPE_BITS, 4)]), NO_WINDOWS),
        unavailable(0, 1, ResourceSpace::Memory)
    );
}

#[test]
fn asks_nothing_of_buses_without_registers() {
    let buses = vec![
        vec![plain(0, 1, 1), bridge(0, 2, None, 0), endpoint(0, 3)],
        vec![endpoint(1, 0)],
    ];
    assert_eq!(answer(&buses, NO_WINDOWS), Ok(()));
}

#[test]
fn limits_a_16_bit_io_window_to_64_kibibytes() {
    let full = [(IO_TYPE_BITS, 32 * KIBIBYTE), (IO_TYPE_BITS, 32 * KIBIBYTE)];
    let over = [full[0], full[1], (IO_TYPE_BITS, 4)];
    let narrow = plain(0, 1, 1);
    let wide = link(0, 1, 1, |link| link.io_is_32_bit = true);
    assert_eq!(answer(&behind(narrow, &full), all_windows()), Ok(()));
    assert_eq!(
        answer(&behind(narrow, &over), all_windows()),
        too_wide(0, 1, ResourceSpace::Io)
    );
    assert_eq!(answer(&behind(wide, &over), all_windows()), Ok(()));
}

#[test]
fn rounds_each_io_window_up_to_4_kibibytes() {
    let with_inner_bridges = |count: u8| {
        let inner = (0..count).map(|device| plain(1, device, 2 + device));
        let mut buses = vec![vec![plain(0, 1, 1)], inner.collect()];
        buses.extend((0..count).map(|device| vec![holder(2 + device, 0, &[(IO_TYPE_BITS, 4)])]));
        answer(&buses, all_windows())
    };
    assert_eq!(with_inner_bridges(16), Ok(()));
    assert_eq!(with_inner_bridges(17), too_wide(0, 1, ResourceSpace::Io));
}

#[test]
fn limits_a_memory_window_to_4_gibibytes() {
    let full = [
        (MEMORY_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
        (MEMORY_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
    ];
    let over = [full[0], full[1], (MEMORY_64_BIT_TYPE_BITS, 16)];
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &full), all_windows()),
        Ok(())
    );
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &over), all_windows()),
        too_wide(0, 1, ResourceSpace::Memory)
    );
}

#[test]
fn counts_an_expansion_rom_in_the_memory_window() {
    let with_rom = |registers: &[(u32, u64)]| {
        let function = with_expansion_rom(holder(1, 0, registers), 2 * GIBIBYTE);
        answer(&vec![vec![plain(0, 1, 1)], vec![function]], all_windows())
    };
    let half = (MEMORY_64_BIT_TYPE_BITS, 2 * GIBIBYTE);
    assert_eq!(with_rom(&[half]), Ok(()));
    assert_eq!(
        with_rom(&[half, (MEMORY_64_BIT_TYPE_BITS, 16)]),
        too_wide(0, 1, ResourceSpace::Memory)
    );
}

#[test]
fn counts_the_registers_of_a_bridge_on_its_own_bus() {
    let inner = holding(
        plain(1, 0, 2),
        &[sized_register(IO_TYPE_BITS, 32 * KIBIBYTE)],
    );
    let with_neighbor = |size_bytes| {
        let buses = vec![
            vec![plain(0, 1, 1)],
            vec![inner, holder(1, 1, &[(IO_TYPE_BITS, size_bytes)])],
            vec![],
        ];
        answer(&buses, all_windows())
    };
    assert_eq!(with_neighbor(32 * KIBIBYTE), Ok(()));
    assert_eq!(
        with_neighbor(64 * KIBIBYTE),
        too_wide(0, 1, ResourceSpace::Io)
    );
}

#[test]
fn limits_a_32_bit_prefetchable_window_to_4_gibibytes() {
    let full = [
        (PREFETCHABLE_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
        (PREFETCHABLE_64_BIT_TYPE_BITS, 2 * GIBIBYTE),
    ];
    let over = [full[0], full[1], (PREFETCHABLE_64_BIT_TYPE_BITS, 16)];
    let narrow = link(0, 1, 1, |link| link.prefetchable_memory_is_64_bit = false);
    let wide = plain(0, 1, 1);
    assert_eq!(answer(&behind(narrow, &full), all_windows()), Ok(()));
    assert_eq!(
        answer(&behind(narrow, &over), all_windows()),
        too_wide(0, 1, ResourceSpace::PrefetchableMemory)
    );
    assert_eq!(answer(&behind(wide, &full), all_windows()), Ok(()));
    assert_eq!(answer(&behind(wide, &over), all_windows()), Ok(()));
}

#[test]
fn keeps_a_whole_window_below_the_lowest_limit_behind_it() {
    let low = (PREFETCHABLE_32_BIT_TYPE_BITS, MEBIBYTE);
    let large = (PREFETCHABLE_64_BIT_TYPE_BITS, 8 * GIBIBYTE);
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &[low, large]), all_windows()),
        too_wide(0, 1, ResourceSpace::PrefetchableMemory)
    );
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &[large]), all_windows()),
        Ok(())
    );
    // The limit travels up through a second bridge.
    let two_deep = vec![
        vec![plain(0, 1, 1)],
        vec![plain(1, 0, 2), holder(1, 1, &[large])],
        vec![holder(2, 0, &[low])],
    ];
    assert_eq!(
        answer(&two_deep, all_windows()),
        too_wide(0, 1, ResourceSpace::PrefetchableMemory)
    );
}

#[test]
fn refuses_a_window_that_does_not_fit_the_address_space() {
    let half = (PREFETCHABLE_64_BIT_TYPE_BITS, 1 << 63);
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &[half]), all_windows()),
        Ok(())
    );
    assert_eq!(
        answer(&behind(plain(0, 1, 1), &[half, half]), all_windows()),
        too_wide(0, 1, ResourceSpace::PrefetchableMemory)
    );
}

#[test]
fn rounds_a_window_up_to_its_largest_alignment() {
    let first = vec![holder(
        2,
        0,
        &[(IO_TYPE_BITS, 32 * KIBIBYTE), (IO_TYPE_BITS, 4)],
    )];
    let one = vec![vec![plain(0, 1, 1)], vec![plain(1, 0, 2)], first.clone()];
    assert_eq!(answer(&one, all_windows()), Ok(()));
    let two = vec![
        vec![plain(0, 1, 1)],
        vec![plain(1, 0, 2), plain(1, 1, 3)],
        first,
        vec![holder(3, 0, &[(IO_TYPE_BITS, 4)])],
    ];
    assert_eq!(
        answer(&two, all_windows()),
        too_wide(0, 1, ResourceSpace::Io)
    );
}

#[test]
fn names_a_bridge_with_no_faulty_bridge_behind_it() {
    let large = [(IO_TYPE_BITS, 64 * KIBIBYTE), (IO_TYPE_BITS, 4)];
    let three_deep = vec![
        vec![plain(0, 1, 1)],
        vec![plain(1, 0, 2)],
        vec![plain(2, 0, 3)],
        vec![holder(3, 0, &large)],
    ];
    assert_eq!(
        answer(&three_deep, all_windows()),
        too_wide(2, 0, ResourceSpace::Io)
    );
    // Of two faulty branches, the one that comes last in slice order is named.
    let branches = vec![
        vec![plain(0, 1, 1), plain(0, 2, 3)],
        vec![plain(1, 0, 2)],
        vec![holder(2, 0, &large)],
        vec![holder(3, 0, &large)],
    ];
    assert_eq!(
        answer(&branches, all_windows()),
        too_wide(0, 2, ResourceSpace::Io)
    );
}

#[test]
fn names_io_first_for_a_bridge_with_two_windows_too_wide() {
    let buses = vec![
        vec![plain(0, 1, 1)],
        vec![
            holder(1, 0, &[(IO_TYPE_BITS, 64 * KIBIBYTE), (IO_TYPE_BITS, 4)]),
            holder(
                1,
                1,
                &[
                    (MEMORY_64_BIT_TYPE_BITS, 4 * GIBIBYTE),
                    (MEMORY_64_BIT_TYPE_BITS, 16),
                ],
            ),
        ],
    ];
    assert_eq!(
        answer(&buses, all_windows()),
        too_wide(0, 1, ResourceSpace::Io)
    );
}

#[test]
fn checks_the_refusals_in_order() {
    let large = [(IO_TYPE_BITS, 64 * KIBIBYTE), (IO_TYPE_BITS, 4)];
    let wide = behind(plain(0, 1, 1), &large);
    let mut both = wide.clone();
    both[0].push(holder(0, 2, &[(MEMORY_32_BIT_TYPE_BITS, 16)]));
    let root_bus_windows = without(ResourceSpace::Memory);
    let mut two_buses = [BusStorage::EMPTY; 2];

    let mut planned = |functions: &Buses, entries: usize| {
        planned_in(
            functions,
            root_bus_windows,
            &mut two_buses[..entries],
            &mut [],
        )
    };
    let function = function_at(0, 2, 0);
    let space = ResourceSpace::Memory;
    assert_eq!(
        planned(&both, 1),
        Err(PlanError::TooManyBuses { needed: 2 })
    );
    assert_eq!(
        planned(&both, 2),
        Err(PlanError::WindowUnavailable { function, space })
    );
    assert_eq!(
        planned(&wide, 2).map(|_| ()),
        too_wide(0, 1, ResourceSpace::Io)
    );
    let fits = behind(plain(0, 1, 1), &[(IO_TYPE_BITS, 4)]);
    assert!(matches!(
        planned(&fits, 2),
        Err(PlanError::TooManyWrites { .. })
    ));
}

#[test]
fn answers_the_same_in_storage_that_held_another_plan() {
    let without_io = link(0, 1, 1, |link| link.has_io_window = false);
    let wide = behind(
        plain(0, 1, 1),
        &[(IO_TYPE_BITS, 64 * KIBIBYTE), (IO_TYPE_BITS, 4)],
    );
    let fits = behind(plain(0, 1, 1), &[(IO_TYPE_BITS, 4)]);
    let bare = behind(without_io, &[(MEMORY_32_BIT_TYPE_BITS, 16)]);
    let mut bus_storage = [BusStorage::EMPTY; 2];
    let mut writes = [RegisterWrite::PLACEHOLDER; 64];
    for functions in [&wide, &fits, &bare, &fits, &wide] {
        let reused = planned_in(functions, all_windows(), &mut bus_storage, &mut writes);
        let fresh = planned_in(
            functions,
            all_windows(),
            &mut [BusStorage::EMPTY; 2],
            &mut [RegisterWrite::PLACEHOLDER; 64],
        );
        assert_eq!(reused, fresh);
    }
}

#[test]
fn sizes_a_window_at_the_edges_of_its_granularity() {
    let size = |size_bytes: u64, alignment_bytes| {
        let behind = Requirement {
            size_bytes: u128::from(size_bytes),
            alignment_bytes,
            highest_bus_address: u64::MAX,
        };
        let window = window_requirement(behind, MEBIBYTE, u64::MAX).unwrap();
        (window.size_bytes, window.alignment_bytes)
    };
    let one = (u128::from(MEBIBYTE), MEBIBYTE);
    let two = (u128::from(2 * MEBIBYTE), MEBIBYTE);
    assert_eq!(size(MEBIBYTE - 1, 16), one);
    assert_eq!(size(MEBIBYTE, 16), one);
    assert_eq!(size(MEBIBYTE + 1, 16), two);
    let above = (u128::from(8 * MEBIBYTE), 4 * MEBIBYTE);
    assert_eq!(size(4 * MEBIBYTE + 16, 4 * MEBIBYTE), above);
}

#[test]
fn ends_a_window_at_the_lower_highest_limit() {
    let window = |behind_highest, highest| {
        let behind = Requirement {
            size_bytes: u128::from(MEBIBYTE),
            alignment_bytes: MEBIBYTE,
            highest_bus_address: behind_highest,
        };
        window_requirement(behind, MEBIBYTE, highest).map(|window| window.highest_bus_address)
    };
    let fits = MEBIBYTE - 1;
    assert_eq!(window(fits, u64::MAX), Some(fits));
    assert_eq!(window(u64::MAX, fits), Some(fits));
    assert_eq!(window(fits - 1, u64::MAX), None);
    assert_eq!(window(u64::MAX, fits - 1), None);
}

#[test]
fn displays_the_window_refusals_with_each_space() {
    let function = function_at(16, 2, 1);
    let spaces = [
        (ResourceSpace::Io, "I/O"),
        (ResourceSpace::Memory, "memory"),
        (ResourceSpace::PrefetchableMemory, "prefetchable memory"),
    ];
    for (space, name) in spaces {
        assert_eq!(space.to_string(), name);
        assert_eq!(
            PlanError::WindowUnavailable { function, space }.to_string(),
            format!("function 10:02.1 needs {name} space, and no window of its bus provides it")
        );
        assert_eq!(
            PlanError::WindowTooLarge { function, space }.to_string(),
            format!("the window of bridge 10:02.1 in {name} space cannot hold what is behind it")
        );
    }
}
