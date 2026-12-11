use schemaforge_generated_creature_tracker::{Db, Error, Square};

const SOURCE: &str = include_str!("creature_tracker.schemaforge");

#[test]
fn swap_then_remove_compacts_the_roster() {
    let mut tracker = Db::new();
    let p = Square { x: 3, y: 7, z: 0 };
    let q = Square { x: 4, y: 7, z: 0 };
    let (a, b) = (41, 79);

    tracker.add(a, p.clone()).expect("add A at P");
    tracker.add(b, q.clone()).expect("add B at Q");
    assert_eq!(tracker.occupant_at(p.clone()).unwrap(), Some(a));
    assert_eq!(tracker.occupant_at(q.clone()).unwrap(), Some(b));

    tracker
        .swap(a, b)
        .expect("swap two occupied squares in one edit");
    assert_eq!(tracker.occupant_at(p.clone()).unwrap(), Some(b));
    assert_eq!(tracker.occupant_at(q.clone()).unwrap(), Some(a));
    assert_eq!(tracker.square_of(a).unwrap(), Some(q.clone()));
    assert_eq!(tracker.square_of(b).unwrap(), Some(p.clone()));
    assert_eq!(tracker.position_of(a).unwrap(), Some(0));
    assert_eq!(tracker.position_of(b).unwrap(), Some(1));

    let missing = 103;
    let error = tracker.swap(a, missing).unwrap_err();
    let Error::MissingValue {
        span: Some((start, end)),
    } = error
    else {
        panic!("expected a missing swap participant, got {error:?}");
    };
    assert_eq!(&SOURCE[start..end], "require square_of(b)");
    assert_eq!(tracker.occupant_at(p.clone()).unwrap(), Some(b));
    assert_eq!(tracker.occupant_at(q.clone()).unwrap(), Some(a));

    tracker.remove(a).expect("remove A after the swap");
    assert_eq!(tracker.occupant_at(q).unwrap(), None);
    assert_eq!(tracker.occupant_at(p).unwrap(), Some(b));
    assert_eq!(tracker.square_of(a).unwrap(), None);
    assert_eq!(tracker.position_of(a).unwrap(), None);
    assert_eq!(tracker.position_of(b).unwrap(), Some(0));
    assert_eq!(tracker.monster_at_position(0).unwrap(), Some(b));
    assert_eq!(tracker.monster_at_position(1).unwrap(), None);
}

#[test]
fn roster_uniqueness_is_enforced() {
    let mut tracker = Db::new();
    let p = Square { x: 3, y: 7, z: 0 };
    let q = Square { x: 4, y: 7, z: 0 };
    tracker.add(41, p.clone()).unwrap();

    let error = tracker.add(41, q.clone()).unwrap_err();
    assert!(matches!(
        error,
        Error::Unique {
            table: "Roster",
            fields: ["monster"],
            ..
        }
    ));
    assert_eq!(tracker.occupant_at(p).unwrap(), Some(41));
    assert_eq!(tracker.occupant_at(q).unwrap(), None);
}

#[test]
fn occupied_square_add_rolls_back_the_roster_insert() {
    let mut tracker = Db::new();
    let p = Square { x: 3, y: 7, z: 0 };
    let q = Square { x: 4, y: 7, z: 0 };
    let r = Square { x: 5, y: 7, z: 0 };
    let (a, b, c) = (41, 79, 103);

    tracker.add(a, p.clone()).expect("add A at P");
    tracker.add(b, q.clone()).expect("add B at Q");

    let error = tracker.add(c, p.clone()).unwrap_err();
    let Error::Unique {
        table,
        fields,
        edit: Some((edit_start, edit_end)),
        constraint: Some((constraint_start, constraint_end)),
    } = error
    else {
        panic!(
            "expected a uniqueness error with both source spans, got {error:?}"
        );
    };
    assert_eq!(table, "Occupant");
    assert_eq!(fields, ["square"]);
    assert_eq!(
        &SOURCE[edit_start..edit_end],
        "insert Occupant { monster = monster, square = square };"
    );
    assert_eq!(&SOURCE[constraint_start..constraint_end], "unique (square)");

    assert_eq!(tracker.position_of(c).unwrap(), None);
    assert_eq!(tracker.monster_at_position(2).unwrap(), None);
    assert_eq!(tracker.square_of(c).unwrap(), None);
    assert_eq!(tracker.position_of(a).unwrap(), Some(0));
    assert_eq!(tracker.position_of(b).unwrap(), Some(1));
    assert_eq!(tracker.occupant_at(p).unwrap(), Some(a));
    assert_eq!(tracker.occupant_at(q).unwrap(), Some(b));

    tracker
        .add(c, r.clone())
        .expect("retry C at an empty square");
    assert_eq!(tracker.position_of(c).unwrap(), Some(2));
    assert_eq!(tracker.occupant_at(r).unwrap(), Some(c));
}
