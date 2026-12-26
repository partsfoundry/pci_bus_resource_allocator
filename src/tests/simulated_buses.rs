//! A simulated machine that routes configuration writes as bridges do, keeps the read-only bits of
//! each register, and says which functions claim an address.

use pci_configuration_space::{
    BUS_NUMBERS_REGISTER, BaseAddressRegister, BaseAddressRegisterSpace, BusDeviceFunction,
    COMMAND_IO_SPACE_ENABLE, COMMAND_MEMORY_SPACE_ENABLE, COMMAND_REGISTER,
    ExpansionRomBaseAddressRegister, SegmentGroup,
};

use crate::{
    BridgeDescription, BusNumberRange, FunctionDescription, FunctionKind, RegisterWrite,
    ResourceSpace,
};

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
    child_bus_index: Option<usize>,
    base_address_registers: [Option<BaseAddressRegister>; 6],
    slots: [u32; 6],
    expansion_rom: Option<ExpansionRomBaseAddressRegister>,
    expansion_rom_value: u32,
    bridge: Option<BridgeRegisters>,
}

/// The window registers of a bridge.
struct BridgeRegisters {
    description: BridgeDescription,
    /// The double words at 0x1c, 0x30, 0x20, 0x24, 0x28 and 0x2c.
    values: [u32; 6],
}

/// The offsets of the window registers, in the order of [`BridgeRegisters::values`].
const WINDOW_OFFSETS: [u32; 6] = [0x1c, 0x30, 0x20, 0x24, 0x28, 0x2c];

impl BridgeRegisters {
    /// What a write of `value` to the window register number `which` leaves in it.
    fn held(&self, which: usize, value: u32) -> u32 {
        let description = &self.description;
        let io_32_bit = description.has_io_window && description.io_is_32_bit;
        let prefetchable = description.has_prefetchable_memory_window;
        let prefetchable_64_bit = prefetchable && description.prefetchable_memory_is_64_bit;
        let (writable, read_only) = match which {
            0 if description.has_io_window => (0xf0f0, if io_32_bit { 0x0101 } else { 0 }),
            1 if io_32_bit => (u32::MAX, 0),
            2 => (0xfff0_fff0, 0),
            3 if prefetchable => (
                0xfff0_fff0,
                if prefetchable_64_bit { 0x0001_0001 } else { 0 },
            ),
            4 | 5 if prefetchable_64_bit => (u32::MAX, 0),
            _ => (0, 0),
        };
        (value & writable) | read_only
    }

    /// The first and last address of the window in `space`. The base is above the limit when the
    /// window is closed or absent.
    fn window(&self, space: ResourceSpace) -> (u64, u64) {
        let [io, io_upper, memory, prefetchable, base_upper, limit_upper] = self.values;
        let pair = |value: u32| {
            let base = u64::from(value & 0xfff0) << 16;
            let limit = (u64::from((value >> 16) & 0xfff0) << 16) | 0xf_ffff;
            (base, limit)
        };
        let present = match space {
            ResourceSpace::Io => self.description.has_io_window,
            ResourceSpace::Memory => true,
            ResourceSpace::PrefetchableMemory => self.description.has_prefetchable_memory_window,
        };
        if !present {
            return (1, 0);
        }
        match space {
            ResourceSpace::Io => (
                (u64::from(io & 0xf0) << 8) | (u64::from(io_upper & 0xffff) << 16),
                u64::from(io & 0xf000) | (u64::from(io_upper >> 16) << 16) | 0xfff,
            ),
            ResourceSpace::Memory => pair(memory),
            ResourceSpace::PrefetchableMemory => {
                let (base, limit) = pair(prefetchable);
                (
                    base | u64::from(base_upper) << 32,
                    limit | u64::from(limit_upper) << 32,
                )
            }
        }
    }
}

/// The type bits of a base address register, which are read-only.
fn type_bits(register: &BaseAddressRegister) -> u32 {
    match register.space() {
        BaseAddressRegisterSpace::Io => 0b0001,
        BaseAddressRegisterSpace::Memory => {
            u32::from(register.is_64_bit()) << 2 | u32::from(register.is_prefetchable()) << 3
        }
    }
}

impl SimulatedFunction {
    fn new(description: &FunctionDescription, numbers: Option<BridgeNumbers>) -> Self {
        let base_address_registers = description.base_address_registers;
        let slots =
            core::array::from_fn(|slot| base_address_registers[slot].as_ref().map_or(0, type_bits));
        let (child_bus_index, bridge) = match description.kind {
            FunctionKind::Endpoint => (None, None),
            FunctionKind::Bridge(bridge) => {
                let mut registers = BridgeRegisters {
                    description: bridge,
                    values: [0; 6],
                };
                // Firmware left every bit it could set, the upper halves among them.
                registers.values = core::array::from_fn(|which| registers.held(which, u32::MAX));
                (bridge.child_bus_index, Some(registers))
            }
        };
        Self {
            device: description.bus_device_function.device(),
            function: description.bus_device_function.function(),
            command: description.command,
            numbers,
            child_bus_index,
            base_address_registers,
            slots,
            expansion_rom: description.expansion_rom,
            expansion_rom_value: 0,
            bridge,
        }
    }

    /// The address that the base address register in `slot` holds.
    pub(super) fn register_bus_address(&self, slot: usize) -> u64 {
        let register = self.base_address_registers[slot].unwrap();
        let low = match register.space() {
            BaseAddressRegisterSpace::Io => self.slots[slot] & !0b11,
            BaseAddressRegisterSpace::Memory => self.slots[slot] & !0b1111,
        };
        let high = if register.is_64_bit() {
            self.slots[slot + 1]
        } else {
            0
        };
        u64::from(high) << 32 | u64::from(low)
    }

    /// The address that the expansion read-only memory (ROM) register holds.
    pub(super) fn expansion_rom_bus_address(&self) -> u64 {
        u64::from(self.expansion_rom_value & !1)
    }

    /// The first and last address of the window of this bridge in `space`.
    pub(super) fn window(&self, space: ResourceSpace) -> (u64, u64) {
        self.bridge.as_ref().unwrap().window(space)
    }

    /// Whether a register of this function decodes `address` in the I/O or the memory space.
    fn decodes(&self, io: bool, bus_address: u64) -> bool {
        let registers = self.base_address_registers.iter().enumerate();
        let register = registers.into_iter().any(|(slot, register)| {
            register.is_some_and(|register| {
                (register.space() == BaseAddressRegisterSpace::Io) == io
                    && bus_address
                        .checked_sub(self.register_bus_address(slot))
                        .is_some_and(|offset| offset < register.size_bytes())
            })
        });
        let rom = !io
            && self.expansion_rom_value & 1 == 1
            && self.expansion_rom.is_some_and(|rom| {
                bus_address
                    .checked_sub(self.expansion_rom_bus_address())
                    .is_some_and(|offset| offset < rom.size_bytes())
            });
        register || rom
    }

    /// Whether this bridge has a window in the I/O or the memory space that holds `address`.
    fn forwards(&self, io: bool, bus_address: u64) -> bool {
        let spaces: &[ResourceSpace] = if io {
            &[ResourceSpace::Io]
        } else {
            &[ResourceSpace::Memory, ResourceSpace::PrefetchableMemory]
        };
        self.bridge.is_some()
            && spaces.iter().any(|&space| {
                let (base, limit) = self.window(space);
                (base..=limit).contains(&bus_address)
            })
    }

    /// Writes a register that is neither the command nor the bus numbers, and fails the test when
    /// the function does not have it.
    fn write_register(&mut self, offset: u32, value: u32) {
        if let Some(bridge) = &mut self.bridge
            && let Some(which) = WINDOW_OFFSETS.iter().position(|&window| window == offset)
        {
            bridge.values[which] = bridge.held(which, value);
            return;
        }
        let rom_offset = if self.bridge.is_some() { 0x38 } else { 0x30 };
        if offset == rom_offset {
            let size_bytes = self.expansion_rom.expect("no expansion ROM").size_bytes();
            self.expansion_rom_value = value & (!(size_bytes as u32 - 1) | 1);
            return;
        }
        let slot = (offset.wrapping_sub(0x10) / 4) as usize;
        assert!(offset % 4 == 0 && slot < 6, "no register at {offset:#x}");
        if let Some(register) = self.base_address_registers[slot] {
            let mask = !(register.size_bytes() - 1);
            self.slots[slot] = (value & mask as u32) | type_bits(&register);
        } else {
            let register = slot
                .checked_sub(1)
                .and_then(|below| self.base_address_registers[below])
                .filter(BaseAddressRegister::is_64_bit)
                .unwrap_or_else(|| panic!("no register at {offset:#x}"));
            let mask = !(register.size_bytes() - 1);
            self.slots[slot] = value & (mask >> 32) as u32;
        }
    }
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
    buses: &mut [Vec<FunctionDescription>],
    bus_number_range: BusNumberRange,
) -> FirmwareNumbers {
    let mut numbers = buses.iter().map(|bus| vec![None; bus.len()]).collect();
    let root_bus_number = bus_number_range.root_bus_number();
    // The gap after the root bus number comes first.
    let mut next = root_bus_number + 3;
    number_bus(buses, 0, root_bus_number, &mut next, &mut numbers);
    numbers
}

fn number_bus(
    buses: &mut [Vec<FunctionDescription>],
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
        if let Some(child_bus_index) = bridge.child_bus_index {
            number_bus(buses, child_bus_index, secondary, next, numbers);
        }
        numbers[bus][index] = Some([number, secondary, *next - 1]);
    }
}

impl SimulatedBuses {
    pub(super) fn new(
        buses: &[Vec<FunctionDescription>],
        numbers: &FirmwareNumbers,
        bus_number_range: BusNumberRange,
    ) -> Self {
        let functions = buses
            .iter()
            .zip(numbers)
            .map(|(bus, numbers)| {
                bus.iter()
                    .zip(numbers)
                    .map(|(description, &numbers)| SimulatedFunction::new(description, numbers))
                    .collect()
            })
            .collect();
        Self {
            functions,
            root_bus_number: bus_number_range.root_bus_number(),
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
            bus = bridge
                .child_bus_index
                .expect("the write is lost behind a bridge");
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
        } else if write.register.offset() == BUS_NUMBERS_REGISTER.offset()
            && function.numbers.is_some()
        {
            let [primary, secondary, subordinate, latency_timer] = write.value.to_le_bytes();
            assert_eq!(latency_timer, 0);
            function.numbers = Some([primary, secondary, subordinate]);
        } else {
            function.write_register(write.register.offset(), write.value);
        }
    }

    /// The functions that claim `address` in the I/O or the memory space, as (bus, index),
    /// starting at the root bus and following each bridge whose window holds the address and whose
    /// decode bit is on.
    pub(super) fn claimants(&self, io: bool, bus_address: u64) -> Vec<(usize, usize)> {
        let mut claimants = Vec::new();
        self.claim(0, io, bus_address, &mut claimants);
        claimants
    }

    fn claim(&self, bus: usize, io: bool, bus_address: u64, claimants: &mut Vec<(usize, usize)>) {
        let enable = if io {
            COMMAND_IO_SPACE_ENABLE
        } else {
            COMMAND_MEMORY_SPACE_ENABLE
        };
        for (index, function) in self.functions[bus].iter().enumerate() {
            if function.command & enable == 0 {
                continue;
            }
            if function.decodes(io, bus_address) {
                claimants.push((bus, index));
            }
            if function.forwards(io, bus_address)
                && let Some(child_bus_index) = function.child_bus_index
            {
                self.claim(child_bus_index, io, bus_address, claimants);
            }
        }
    }
}
