use schemaforge_generated_sequence_selection::{Db, Error};

#[test]
fn sequence_order_selects_one_occurrence_after_filtering() {
    let db = Db::new();
    let values = vec![0, 5, 9, 2, 7, 0];
    assert_eq!(db.first_matching(values.clone()).unwrap(), Some(5));
    assert_eq!(db.last_matching(values).unwrap(), Some(7));
    assert_eq!(db.first_matching(vec![0, 1]).unwrap(), None);
    assert_eq!(db.last_matching(vec![]).unwrap(), None);
    assert_eq!(db.first_matching(vec![2]).unwrap(), Some(2));

    assert!(matches!(
        db.first_with_checked_filter(vec![2, 0]),
        Err(Error::IntegerOverflow { .. })
    ));
    assert_eq!(
        db.first_with_checked_projection(vec![2, 0]).unwrap(),
        Some(1)
    );
}

#[test]
fn sequence_count_preserves_multiplicity_and_projection_errors() {
    let db = Db::new();
    assert_eq!(db.length(vec![5, 5, 9]).unwrap(), 3);
    assert_eq!(db.length(vec![]).unwrap(), 0);
    assert!(matches!(
        db.count_with_checked_projection(vec![2, 0]),
        Err(Error::IntegerOverflow { .. })
    ));
}
