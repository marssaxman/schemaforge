use std::collections::BTreeMap;

use schemaforge_generated_resolved_dependencies::{Db, Neighbor, Witness};

const A: i64 = 1;
const B: i64 = 2;
const C: i64 = 3;
const B2: i64 = 4;
const UNRELATED: i64 = 5;

const NORMAL: i64 = 20;
const BUILD: i64 = 40;
const DEV: i64 = 10;
const B_DEV: i64 = 15;

#[test]
fn replay_resolved_dependency_views() {
    let declarations = BTreeMap::from([
        (NORMAL, "[dependencies]\nb = \"1\""),
        (BUILD, "[build-dependencies]\nb = \"1\""),
        (DEV, "[dev-dependencies]\nc = \"2\""),
        (B_DEV, "[dev-dependencies]\nb = \"1\""),
    ]);
    let mut db = Db::new();
    for package in [A, C, B2, UNRELATED, B] {
        db.add_package(package).unwrap();
    }
    // Insert the larger transitive declaration first to distinguish ordering
    // by declaration ID from first match in scan order.
    db.add_reason(A, B, BUILD, true).unwrap();
    db.add_reason(A, C, DEV, false).unwrap();
    db.add_reason(A, B, NORMAL, true).unwrap();

    let original = [(B, B, vec![NORMAL, BUILD]), (C, C, vec![DEV])];
    assert_eq!(neighbor_groups(db.neighbors(A, false).unwrap()), original);
    assert!(db.neighbors(UNRELATED, false).unwrap().is_empty());

    db.add_replacement(B, B2).unwrap();
    assert_eq!(
        neighbor_groups(db.neighbors(A, true).unwrap()),
        [(B, B2, vec![NORMAL, BUILD]), (C, C, vec![DEV])]
    );
    assert_eq!(neighbor_groups(db.neighbors(A, false).unwrap()), original);

    db.add_replacement(C, B2).unwrap();
    let effective = neighbor_groups(db.neighbors(A, true).unwrap());
    assert_eq!(
        effective,
        [(B, B2, vec![NORMAL, BUILD]), (C, B2, vec![DEV])]
    );
    assert_eq!(neighbor_groups(db.neighbors(A, false).unwrap()), original);

    let recovered: Vec<_> = effective
        .iter()
        .map(|(original, _, reasons)| {
            let reasons = reasons
                .iter()
                .map(|id| declarations[id])
                .collect::<Vec<_>>();
            (*original, reasons)
        })
        .collect();
    assert_eq!(
        recovered,
        [
            (
                B,
                vec![
                    "[dependencies]\nb = \"1\"",
                    "[build-dependencies]\nb = \"1\""
                ]
            ),
            (C, vec!["[dev-dependencies]\nc = \"2\""]),
        ]
    );

    let witness = [Witness {
        target: B,
        declaration: NORMAL,
    }];
    assert_eq!(db.transitive_neighbors(A).unwrap(), witness);

    db.add_reason(A, B, B_DEV, false).unwrap();
    assert_eq!(db.transitive_neighbors(A).unwrap(), witness);
}

fn neighbor_groups(neighbors: Vec<Neighbor>) -> Vec<(i64, i64, Vec<i64>)> {
    let mut groups: Vec<_> = neighbors
        .into_iter()
        .map(|neighbor| {
            let mut declarations = neighbor.declarations;
            declarations.sort_unstable();
            (neighbor.original, neighbor.target, declarations)
        })
        .collect();
    groups.sort_unstable();
    groups
}
