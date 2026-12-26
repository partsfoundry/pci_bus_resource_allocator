use std::iter::successors;

use super::topology::{LINK_CHOICES, bridge, endpoint, is_tree_of_four, link_choice};
use crate::walk::{
    FunctionPosition, first_position, last_position, next_position, previous_position,
    record_holders,
};
use crate::{BusDescription, BusStorage, FunctionDescription, FunctionKind};

fn recursive_walk(buses: &[BusDescription<'_>], bus: usize, visited: &mut Vec<FunctionPosition>) {
    for (index, function) in buses[bus].functions.iter().enumerate() {
        visited.push(FunctionPosition { bus, index });
        if let FunctionKind::Bridge(link) = function.kind
            && let Some(child_bus_index) = link.child_bus_index
        {
            recursive_walk(buses, child_bus_index, visited);
        }
    }
}

/// Checks both walks of these buses against a recursive one, and returns the number of positions.
fn check_both_ways(functions: &[Vec<FunctionDescription>]) -> usize {
    let buses: Vec<_> = functions
        .iter()
        .map(|functions| BusDescription { functions })
        .collect();
    let mut storage = vec![BusStorage::EMPTY; buses.len()];
    record_holders(&buses, &mut storage);
    let mut expected = Vec::new();
    recursive_walk(&buses, 0, &mut expected);
    // One position more than the topology has functions shows a walk that does not end.
    let bound = functions.iter().map(Vec::len).sum::<usize>() + 1;

    let forward: Vec<_> = successors(first_position(&buses), |&position| {
        next_position(&buses, &storage, position)
    })
    .take(bound)
    .collect();
    assert_eq!(forward, expected);

    let backward: Vec<_> = successors(last_position(&buses), |&position| {
        previous_position(&buses, &storage, position)
    })
    .take(bound)
    .collect();
    expected.reverse();
    assert_eq!(backward, expected);
    expected.len()
}

#[test]
fn visits_every_small_tree_both_ways() {
    let mut trees = 0;
    for case in 0..LINK_CHOICES {
        let (links, functions) = link_choice(case);
        if is_tree_of_four(&links) {
            check_both_ways(&functions);
            trees += 1;
        }
    }
    assert_eq!(trees, 40);
}

#[test]
fn passes_bridges_to_buses_without_functions_and_endpoints_between_bridges() {
    let root = vec![
        bridge(0, 1, Some(1), 1),
        endpoint(0, 2),
        bridge(0, 3, Some(2), 2),
        bridge(0, 4, Some(3), 3),
        bridge(0, 5, Some(4), 4),
    ];
    let near_child = vec![endpoint(1, 0), bridge(1, 1, Some(5), 5)];
    let far_child = vec![endpoint(3, 0)];
    let visited = check_both_ways(&[
        root,
        near_child,
        Vec::new(),
        far_child,
        Vec::new(),
        Vec::new(),
    ]);
    assert_eq!(visited, 8);
}

#[test]
fn has_no_position_when_the_root_bus_has_no_function() {
    let buses = [BusDescription { functions: &[] }];
    assert_eq!(first_position(&buses), None);
    assert_eq!(last_position(&buses), None);
}
