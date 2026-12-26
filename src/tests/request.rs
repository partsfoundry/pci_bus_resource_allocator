use crate::BusNumberRange;

#[test]
fn bus_numbers_accept_ceilings_up_to_256() {
    assert_eq!(BusNumberRange::new(0, 0), None);
    let all = BusNumberRange::new(0, 256).unwrap();
    assert_eq!((all.root_bus_number(), all.ceiling()), (0, 256));
    assert_eq!(BusNumberRange::new(0, 257), None);
}

#[test]
fn bus_numbers_need_a_root_below_the_ceiling() {
    assert_eq!(BusNumberRange::new(7, 7), None);
    let one = BusNumberRange::new(6, 7).unwrap();
    assert_eq!((one.root_bus_number(), one.ceiling()), (6, 7));
}
