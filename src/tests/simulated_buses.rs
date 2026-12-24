//! A simulated machine that routes configuration writes as bridges do.

use pci_configuration_space::{
    BUS_NUMBERS_REGISTER, BusDeviceFunction, COMMAND_REGISTER, SegmentGroup,
};

use crate::{BusNumbers, FunctionKind, FunctionRequest, RegisterWrite};

/// The primary, secondary and subordinate bus numbers of a bridge.
pub(super) type BridgeNumbers = [u8; 3];

/// The bus numbers of every bridge, by the index of its bus and its index on that bus.
pub(super) type FirmwareNumbers = Vec<Vec<Option<BridgeNumbers>>>;

/// What the machine holds for one function.
pub(super) struct SimulatedFunction {
    device: u8,
    function: u8,
    pub(super) command: u16,
    pub(super) numbers: Option<BridgeNumbers>,
    child_bus: Option<usize>,
}

/// The buses of a machine, with the current command and bus numbers of every function.
pub(super) struct SimulatedBuses {
    pub(super) functions: Vec<Vec<SimulatedFunction>>,
    root_bus_number: u8,
    segment_group: SegmentGroup,
}

/// `bus_device_function` on bus `bus`.
pub(super) fn with_bus(bus_device_function: BusDeviceFunction, bus: u8) -> BusDeviceFunction {
    BusDeviceFunction::with_segment_group(
        bus_device_function.segment_group(),
        bus,
        bus_device_function.device(),
        bus_device_function.function(),
    )
    .unwrap()
}

/// Numbers the buses as a firmware that differs from the planner would: the bridges of each bus in
/// reverse slice order, with a gap of 2 after each number. Gives every function its address and
/// every bridge its secondary number, and returns the three numbers of each bridge.
pub(super) fn number_as_firmware(
    buses: &mut [Vec<FunctionRequest>],
    bus_numbers: BusNumbers,
) -> FirmwareNumbers {
    let mut numbers = buses.iter().map(|bus| vec![None; bus.len()]).collect();
    let root_bus_number = bus_numbers.root_bus_number();
    // The gap after the root bus number comes first.
    let mut next = root_bus_number + 3;
    number_bus(buses, 0, root_bus_number, &mut next, &mut numbers);
    numbers
}

fn number_bus(
    buses: &mut [Vec<FunctionRequest>],
    bus: usize,
    number: u8,
    next: &mut u8,
    numbers: &mut FirmwareNumbers,
) {
    for index in (0..buses[bus].len()).rev() {
        let function = &mut buses[bus][index];
        function.bus_device_function = with_bus(function.bus_device_function, number);
        let FunctionKind::Bridge(mut bridge) = function.kind else {
            continue;
        };
        let secondary = *next;
        *next += 3;
        bridge.secondary_bus_number = secondary;
        function.kind = FunctionKind::Bridge(bridge);
        if let Some(child_bus) = bridge.child_bus {
            number_bus(buses, child_bus, secondary, next, numbers);
        }
        numbers[bus][index] = Some([number, secondary, *next - 1]);
    }
}

impl SimulatedBuses {
    pub(super) fn new(
        buses: &[Vec<FunctionRequest>],
        numbers: &FirmwareNumbers,
        bus_numbers: BusNumbers,
    ) -> Self {
        let functions = buses
            .iter()
            .zip(numbers)
            .map(|(bus, numbers)| {
                bus.iter()
                    .zip(numbers)
                    .map(|(request, &numbers)| SimulatedFunction {
                        device: request.bus_device_function.device(),
                        function: request.bus_device_function.function(),
                        command: request.command,
                        numbers,
                        child_bus: match request.kind {
                            FunctionKind::Endpoint => None,
                            FunctionKind::Bridge(bridge) => bridge.child_bus,
                        },
                    })
                    .collect()
            })
            .collect();
        Self {
            functions,
            root_bus_number: bus_numbers.root_bus_number(),
            segment_group: SegmentGroup::new(0),
        }
    }

    /// The bus that a write to bus number `target` arrives at.
    fn route(&self, target: u8) -> usize {
        let mut bus = 0;
        let mut number = self.root_bus_number;
        for _ in 0..=self.functions.len() {
            if number == target {
                return bus;
            }
            let forwarding: Vec<_> = self.functions[bus]
                .iter()
                .filter(|function| {
                    function.numbers.is_some_and(|[_, secondary, subordinate]| {
                        (secondary..=subordinate).contains(&target)
                    })
                })
                .collect();
            let [bridge] = forwarding[..] else {
                panic!(
                    "{} bridges forward bus number {target:02x}",
                    forwarding.len()
                );
            };
            number = bridge.numbers.unwrap()[1];
            bus = bridge.child_bus.expect("the write is lost behind a bridge");
        }
        panic!("the bridges forward bus number {target:02x} without end");
    }

    /// Applies one write, and fails the test when it is lost, misrouted or of another register.
    pub(super) fn apply(&mut self, write: &RegisterWrite) {
        let bus_device_function = write.function;
        assert_eq!(bus_device_function.segment_group(), self.segment_group);
        let bus = self.route(bus_device_function.bus());
        let function = self.functions[bus]
            .iter_mut()
            .find(|function| {
                function.device == bus_device_function.device()
                    && function.function == bus_device_function.function()
            })
            .unwrap_or_else(|| panic!("no function answers at {bus_device_function}"));
        if write.register.offset() == COMMAND_REGISTER.offset() {
            function.command = u16::try_from(write.value).expect("the status half is zero");
        } else {
            assert_eq!(write.register.offset(), BUS_NUMBERS_REGISTER.offset());
            assert!(
                function.numbers.is_some(),
                "{bus_device_function} is no bridge"
            );
            let [primary, secondary, subordinate, latency_timer] = write.value.to_le_bytes();
            assert_eq!(latency_timer, 0);
            function.numbers = Some([primary, secondary, subordinate]);
        }
    }
}
