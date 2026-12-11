use schemaforge_generated_creature_tracker::{Db, Error, Square};

#[test]
fn swap_two_occupied_squares_preserves_roster_positions() {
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
    assert_eq!(tracker.occupant_at(p).unwrap(), Some(b));
    assert_eq!(tracker.occupant_at(q).unwrap(), Some(a));
    assert_eq!(tracker.position_of(a).unwrap(), Some(0));
    assert_eq!(tracker.position_of(b).unwrap(), Some(1));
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
    let source = include_str!("schema.schemaforge");
    assert_eq!(
        &source[edit_start..edit_end],
        "insert Occupant { monster = monster, square = square };"
    );
    assert_eq!(&source[constraint_start..constraint_end], "unique (square)");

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
