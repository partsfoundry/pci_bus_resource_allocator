use pci_configuration_space::{
    BASE_ADDRESS_REGISTER_0, BaseAddressRegister, BaseAddressRegisterSlot, BusDeviceFunction,
    ConfigurationAccess, Register, SegmentGroup, read_base_address_register,
};

use crate::{
    BridgeRequest, BusNumbers, BusRequest, BusTopology, FunctionKind, FunctionRequest,
    TopologyError,
};

/// One memory base address register of 4 KiB in slot 0, 32-bit or 64-bit.
struct OneRegister {
    is_64_bit: bool,
    probing: [core::cell::Cell<bool>; 2],
}

impl ConfigurationAccess for OneRegister {
    fn read_u32(&self, _: BusDeviceFunction, register: Register<u32>) -> u32 {
        let lower = register == BASE_ADDRESS_REGISTER_0;
        let upper = register.offset() == BASE_ADDRESS_REGISTER_0.offset() + 4;
        let kind = if self.is_64_bit { 0b100 } else { 0 };
        if lower && self.probing[0].get() {
            0xffff_f000 | kind
        } else if lower {
            kind
        } else if upper && self.is_64_bit && self.probing[1].get() {
            u32::MAX
        } else {
            0
        }
    }

    fn write_u32(&self, _: BusDeviceFunction, register: Register<u32>, value: u32) {
        for (index, probing) in self.probing.iter().enumerate() {
            if register.offset() == BASE_ADDRESS_REGISTER_0.offset() + 4 * index as u32 {
                probing.set(value == u32::MAX);
            }
        }
    }
}

fn sized_register(is_64_bit: bool) -> BaseAddressRegister {
    let access = OneRegister {
        is_64_bit,
        probing: Default::default(),
    };
    match read_base_address_register(function_at(0, 0, 0), &access, 0) {
        Ok(BaseAddressRegisterSlot::Sized(register)) => {
            assert_eq!(register.is_64_bit(), is_64_bit);
            register
        }
        other => panic!("the register was not sized: {other:?}"),
    }
}

pub(super) fn function_at(bus: u8, device: u8, function: u8) -> BusDeviceFunction {
    BusDeviceFunction::new(bus, device, function).unwrap()
}

pub(super) fn endpoint(bus: u8, device: u8) -> FunctionRequest {
    FunctionRequest {
        bus_device_function: function_at(bus, device, 0),
        kind: FunctionKind::Endpoint,
        command: 0,
        base_address_registers: [None; 6],
        expansion_rom: None,
    }
}

pub(super) fn bridge(
    bus: u8,
    device: u8,
    child_bus: Option<usize>,
    secondary_bus_number: u8,
) -> FunctionRequest {
    FunctionRequest {
        kind: FunctionKind::Bridge(BridgeRequest {
            child_bus,
            secondary_bus_number,
            has_io_window: true,
            io_is_32_bit: false,
            has_prefetchable_memory_window: true,
            prefetchable_memory_is_64_bit: true,
        }),
        ..endpoint(bus, device)
    }
}

fn with_register(mut function: FunctionRequest, slot: usize, is_64_bit: bool) -> FunctionRequest {
    function.base_address_registers[slot] = Some(sized_register(is_64_bit));
    function
}

pub(super) fn numbers(root_bus_number: u8, ceiling: u16) -> BusNumbers {
    BusNumbers::new(root_bus_number, ceiling).unwrap()
}

/// What `BusTopology::new` says about these buses, with any bus number available.
fn refusal(buses: &[&[FunctionRequest]]) -> Result<(), TopologyError> {
    refusal_within(buses, numbers(0, 256))
}

fn refusal_within(
    buses: &[&[FunctionRequest]],
    bus_numbers: BusNumbers,
) -> Result<(), TopologyError> {
    let buses: Vec<_> = buses
        .iter()
        .map(|functions| BusRequest { functions })
        .collect();
    BusTopology::new(&buses, bus_numbers).map(|_| ())
}

#[test]
fn accepts_an_empty_root_bus_and_a_bridge_with_nothing_behind_it() {
    assert_eq!(refusal(&[&[]]), Ok(()));
    assert_eq!(refusal(&[&[bridge(0, 1, None, 9)]]), Ok(()));
}

#[test]
fn returns_what_a_three_level_tree_was_built_from() {
    let root = [bridge(0, 1, Some(1), 1)];
    let middle = [bridge(1, 0, Some(2), 2)];
    let leaf = [endpoint(2, 0)];
    let buses = [
        BusRequest { functions: &root },
        BusRequest { functions: &middle },
        BusRequest { functions: &leaf },
    ];
    let topology = BusTopology::new(&buses, numbers(0, 3)).unwrap();
    assert!(core::ptr::eq(topology.buses(), &buses[..]));
    assert_eq!(topology.bus_numbers(), numbers(0, 3));
}

#[test]
fn refuses_no_root_bus() {
    assert_eq!(refusal(&[]), Err(TopologyError::NoRootBus));
}

#[test]
fn refuses_more_bridges_than_bus_numbers() {
    let two: &[&[FunctionRequest]] = &[&[bridge(0, 1, None, 0), bridge(0, 2, None, 0)]];
    assert_eq!(
        refusal_within(two, numbers(0, 2)),
        Err(TopologyError::BusNumbersExhausted {
            function: function_at(0, 1, 0),
            ceiling: 2,
        })
    );
    assert_eq!(refusal_within(two, numbers(0, 3)), Ok(()));
    assert_eq!(
        refusal_within(&[&[bridge(5, 1, None, 0)]], numbers(5, 7)),
        Ok(())
    );
    assert_eq!(
        refusal_within(
            &[&[bridge(5, 1, None, 0), bridge(5, 2, None, 0)]],
            numbers(5, 7)
        ),
        Err(TopologyError::BusNumbersExhausted {
            function: function_at(5, 1, 0),
            ceiling: 7,
        })
    );
}

#[test]
fn refuses_a_child_bus_that_is_the_root_or_outside_the_slice() {
    for child_bus in [0, 2] {
        assert_eq!(
            refusal(&[&[bridge(0, 1, Some(child_bus), 1)], &[]]),
            Err(TopologyError::InvalidChildBus {
                function: function_at(0, 1, 0),
                child_bus,
            })
        );
    }
}

#[test]
fn refuses_two_bridges_that_name_one_bus() {
    assert_eq!(
        refusal(&[&[bridge(0, 1, Some(1), 1), bridge(0, 2, Some(1), 1)], &[]]),
        Err(TopologyError::SharedChildBus {
            function: function_at(0, 2, 0),
            child_bus: 1,
        })
    );
}

#[test]
fn refuses_a_bus_that_the_root_does_not_reach() {
    let unreachable = Err(TopologyError::UnreachableBus { bus: 1 });
    assert_eq!(refusal(&[&[], &[]]), unreachable);
    assert_eq!(
        refusal(&[
            &[],
            &[bridge(1, 0, Some(2), 2)],
            &[bridge(2, 0, Some(1), 1)]
        ]),
        unreachable
    );
    assert_eq!(refusal(&[&[], &[bridge(1, 0, Some(1), 1)]]), unreachable);
}

#[test]
fn refuses_another_segment_group() {
    let mut other = endpoint(0, 2);
    other.bus_device_function =
        BusDeviceFunction::with_segment_group(SegmentGroup::new(1), 0, 2, 0).unwrap();
    assert_eq!(
        refusal(&[&[endpoint(0, 1), other]]),
        Err(TopologyError::MixedSegmentGroups {
            function: other.bus_device_function,
        })
    );
}

fn mismatch(bus: u8, device: u8, expected: u8) -> Result<(), TopologyError> {
    Err(TopologyError::BusNumberMismatch {
        function: function_at(bus, device, 0),
        expected,
    })
}

#[test]
fn refuses_a_function_on_another_bus_number() {
    assert_eq!(refusal(&[&[endpoint(1, 3)]]), mismatch(1, 3, 0));
    let root = [bridge(0, 1, Some(1), 4)];
    assert_eq!(refusal(&[&root, &[endpoint(5, 0)]]), mismatch(5, 0, 4));
    assert_eq!(
        refusal(&[&root, &[endpoint(4, 0), endpoint(5, 1)]]),
        mismatch(5, 1, 4)
    );
}

#[test]
fn refuses_crossed_child_bus_links() {
    let root = [bridge(0, 1, Some(2), 1), bridge(0, 2, Some(1), 2)];
    assert_eq!(
        refusal(&[&root, &[endpoint(1, 0)], &[endpoint(2, 0)]]),
        mismatch(1, 0, 2)
    );
}

#[test]
fn refuses_two_buses_with_one_bus_number() {
    let root = [bridge(0, 1, Some(1), 3), bridge(0, 2, Some(2), 3)];
    assert_eq!(
        refusal(&[&root, &[endpoint(3, 0)], &[endpoint(3, 1)]]),
        Err(TopologyError::SharedBusNumber {
            function: function_at(3, 1, 0),
        })
    );
}

#[test]
fn a_bus_without_functions_causes_no_bus_number_refusal() {
    let root = [bridge(0, 1, Some(1), 0), bridge(0, 2, Some(2), 0)];
    assert_eq!(refusal(&[&root, &[], &[]]), Ok(()));
}

#[test]
fn refuses_one_function_described_twice() {
    assert_eq!(
        refusal(&[&[endpoint(0, 1), endpoint(0, 2), endpoint(0, 1)]]),
        Err(TopologyError::DuplicateFunction {
            function: function_at(0, 1, 0),
        })
    );
    let mut other = endpoint(0, 1);
    other.bus_device_function = function_at(0, 1, 1);
    assert_eq!(refusal(&[&[endpoint(0, 1), other]]), Ok(()));
}

#[test]
fn refuses_a_slot_the_header_lacks() {
    assert_eq!(
        refusal(&[&[with_register(bridge(0, 1, None, 0), 2, false)]]),
        Err(TopologyError::SlotOutOfRange {
            function: function_at(0, 1, 0),
            slot: 2,
        })
    );
    assert_eq!(
        refusal(&[&[with_register(endpoint(0, 1), 5, false)]]),
        Ok(())
    );
    assert_eq!(
        refusal(&[&[with_register(bridge(0, 1, None, 0), 1, false)]]),
        Ok(())
    );
}

#[test]
fn refuses_a_64_bit_register_in_the_last_slot() {
    for (function, slot) in [(endpoint(0, 1), 5), (bridge(0, 1, None, 0), 1)] {
        assert_eq!(
            refusal(&[&[with_register(function, slot, true)]]),
            Err(TopologyError::UpperHalfOutOfRange {
                function: function_at(0, 1, 0),
                slot,
            })
        );
    }
}

#[test]
fn refuses_a_register_in_the_upper_half_of_another() {
    let lower = with_register(endpoint(0, 1), 2, true);
    assert_eq!(
        refusal(&[&[with_register(lower, 3, false)]]),
        Err(TopologyError::UpperHalfOccupied {
            function: function_at(0, 1, 0),
            slot: 2,
        })
    );
    assert_eq!(
        refusal(&[&[with_register(endpoint(0, 1), 4, true)]]),
        Ok(())
    );
}

#[test]
fn reports_the_check_that_runs_first() {
    let wrong_slot = with_register(bridge(0, 1, Some(7), 1), 2, false);
    assert_eq!(
        refusal(&[&[wrong_slot]]),
        Err(TopologyError::InvalidChildBus {
            function: function_at(0, 1, 0),
            child_bus: 7,
        })
    );
    assert_eq!(
        refusal(&[&[endpoint(1, 1), endpoint(1, 1)]]),
        mismatch(1, 1, 0)
    );
}

#[test]
fn checks_the_functions_behind_a_bridge_too() {
    let root = [bridge(0, 1, Some(1), 1)];
    let behind = |functions: &[FunctionRequest]| refusal(&[&root, functions]);

    let mut other = endpoint(1, 0);
    other.bus_device_function =
        BusDeviceFunction::with_segment_group(SegmentGroup::new(1), 1, 0, 0).unwrap();
    assert_eq!(
        behind(&[other]),
        Err(TopologyError::MixedSegmentGroups {
            function: other.bus_device_function,
        })
    );
    let function = function_at(1, 0, 0);
    assert_eq!(
        behind(&[endpoint(1, 0), endpoint(1, 0)]),
        Err(TopologyError::DuplicateFunction { function })
    );
    assert_eq!(
        behind(&[with_register(endpoint(1, 0), 5, true)]),
        Err(TopologyError::UpperHalfOutOfRange { function, slot: 5 })
    );
    assert_eq!(
        refusal_within(&[&root, &[bridge(1, 0, None, 0)]], numbers(0, 2)),
        Err(TopologyError::BusNumbersExhausted {
            function: function_at(0, 1, 0),
            ceiling: 2,
        })
    );
}

/// Whether the links make a tree of four buses, decided without the crate: by marking buses from
/// bus 0 until nothing changes. `links` holds the holding bus and the child bus of each bridge.
pub(super) fn is_tree_of_four(links: &[(usize, Option<usize>)]) -> bool {
    let children: Vec<usize> = links.iter().filter_map(|link| link.1).collect();
    let in_range = children.iter().all(|child| (1..4).contains(child));
    let distinct = (0..children.len()).all(|i| !children[i + 1..].contains(&children[i]));
    let mut marked = [true, false, false, false];
    for _ in 0..4 {
        for &(holder, child) in links {
            if let Some(child) = child
                && child < 4
                && marked[holder]
            {
                marked[child] = true;
            }
        }
    }
    in_range && distinct && marked == [true; 4]
}

/// The number of ways to choose the links of [`link_choice`].
pub(super) const LINK_CHOICES: usize = 6_usize.pow(6);

/// The holding bus and the child bus of six bridges, and the functions of four buses.
type LinkChoice = ([(usize, Option<usize>); 6], [Vec<FunctionRequest>; 4]);

/// The choice of links that has the number `case`, below [`LINK_CHOICES`].
pub(super) fn link_choice(case: usize) -> LinkChoice {
    // Two bridges on buses 0 and 1, one on buses 2 and 3; each link is `None` or 0 to 4.
    let holders: [(usize, u8); 6] = [(0, 1), (0, 2), (1, 1), (1, 2), (2, 1), (3, 1)];
    let mut digits = case;
    let mut functions: [Vec<FunctionRequest>; 4] = Default::default();
    let links = holders.map(|(holder, device)| {
        let child_bus = (digits % 6).checked_sub(1);
        digits /= 6;
        let number = child_bus.unwrap_or(0) as u8;
        functions[holder].push(bridge(holder as u8, device, child_bus, number));
        (holder, child_bus)
    });
    (links, functions)
}

#[test]
fn accepts_exactly_the_trees_among_every_set_of_links() {
    let mut accepted = 0;
    for case in 0..LINK_CHOICES {
        let (links, [a, b, c, d]) = link_choice(case);
        let result = refusal(&[&a, &b, &c, &d]);
        assert_eq!(
            result.is_ok(),
            is_tree_of_four(&links),
            "{links:?} {result:?}"
        );
        accepted += usize::from(result.is_ok());
    }
    assert_eq!(accepted, 40);
}

#[test]
fn refuses_a_bus_number_shared_with_a_bus_further_back() {
    let root = [bridge(0, 1, Some(1), 1), bridge(0, 2, Some(2), 0)];
    assert_eq!(
        refusal(&[&root, &[endpoint(1, 0)], &[endpoint(0, 3)]]),
        Err(TopologyError::SharedBusNumber {
            function: function_at(0, 3, 0),
        })
    );
}

#[test]
fn displays_every_refusal() {
    let function = function_at(16, 2, 1);
    let cases = [
        (TopologyError::NoRootBus, "the topology has no root bus"),
        (
            TopologyError::BusNumbersExhausted {
                function,
                ceiling: 32,
            },
            "bridge 10:02.1 is one of more bridges than fit below the bus number ceiling 32",
        ),
        (
            TopologyError::InvalidChildBus {
                function,
                child_bus: 12,
            },
            "bridge 10:02.1 names child bus index 12, which no bus behind a bridge has",
        ),
        (
            TopologyError::SharedChildBus {
                function,
                child_bus: 12,
            },
            "bridge 10:02.1 names child bus index 12, which another bridge already names",
        ),
        (
            TopologyError::UnreachableBus { bus: 12 },
            "no chain of bridges leads from the root bus to bus index 12",
        ),
        (
            TopologyError::MixedSegmentGroups { function },
            "function 10:02.1 is in another segment group than the first function",
        ),
        (
            TopologyError::BusNumberMismatch {
                function,
                expected: 16,
            },
            "function 10:02.1 is on a bus that has bus number 10",
        ),
        (
            TopologyError::SharedBusNumber { function },
            "function 10:02.1 is on a bus number that an earlier bus has",
        ),
        (
            TopologyError::DuplicateFunction { function },
            "function 10:02.1 is described twice",
        ),
        (
            TopologyError::SlotOutOfRange { function, slot: 2 },
            "function 10:02.1 has a base address register in slot 2, which its header lacks",
        ),
        (
            TopologyError::UpperHalfOutOfRange { function, slot: 5 },
            "function 10:02.1 has a 64-bit base address register in slot 5, the last one",
        ),
        (
            TopologyError::UpperHalfOccupied { function, slot: 3 },
            "function 10:02.1 has a 64-bit base address register in slot 3 and another register in the slot after it",
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
        let _: &dyn core::error::Error = &error;
    }
}
