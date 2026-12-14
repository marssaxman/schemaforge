use schemaforge_generated_ordered_edits::{Db, Error};

const SOURCE: &str = include_str!("ordered_edits.schemaforge");

#[test]
fn ordered_selectors_and_updates_apply_to_the_selected_rows() {
    let mut db = seeded_entries();
    assert_eq!(db.best_score().unwrap(), Some(4));
    assert_eq!(db.last_number().unwrap(), Some(3));

    db.change_best(1).unwrap();
    assert_eq!(db.scores().unwrap(), [None, None, Some(5)]);
    assert!(matches!(
        db.change_best(2),
        Err(Error::ExpectedOne { matches: 2, .. })
    ));
    assert!(matches!(
        db.change_best(0),
        Err(Error::ExpectedOne { matches: 0, .. })
    ));
    assert_eq!(db.scores().unwrap(), [None, None, Some(5)]);

    db.clear_scores().unwrap();
    assert_eq!(db.scores().unwrap(), [None, None, None]);
}

#[test]
fn sort_key_errors_precede_selectors_and_limits() {
    let mut db = seeded_entries();
    assert!(matches!(
        db.first_with_checked_key(),
        Err(Error::MissingValue { .. })
    ));
    assert!(matches!(
        db.change_with_checked_key(),
        Err(Error::MissingValue { .. })
    ));
    let Err(Error::NegativeLimit {
        span: Some((start, end)),
    }) = db.change_best(-1)
    else {
        panic!("expected a negative limit diagnostic");
    };
    assert_eq!(&SOURCE[start..end], "maximum");
    assert!(matches!(
        db.reject_negative_literal(),
        Err(Error::NegativeLimit { .. })
    ));
    assert_eq!(db.scores().unwrap(), [None, None, Some(4)]);
}

fn seeded_entries() -> Db {
    let mut db = Db::new();
    db.add(3, 1, None).unwrap();
    db.add(1, 1, None).unwrap();
    db.add(4, 2, Some(4)).unwrap();
    db
}
