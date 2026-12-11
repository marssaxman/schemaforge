use schemaforge_generated_reference_edits::{Db, Error};

const SOURCE: &str = include_str!("reference_edits.schemaforge");

#[test]
fn removals_check_surviving_references_and_restore_optional_links_on_rollback()
{
    let mut db = Db::new();
    let original = db.add(b"A".to_vec()).unwrap();
    let other = db.add(b"B".to_vec()).unwrap();
    db.attach(original).unwrap();
    db.remember(original).unwrap();

    let Error::MultipleMatches {
        span: Some((start, end)),
    } = db.reclaim_any().unwrap_err()
    else {
        panic!("expected take cardinality failure");
    };
    assert_eq!(&SOURCE[start..end], "maybe_one");

    for (error, edit) in [
        (
            db.discard(original).unwrap_err(),
            "delete just_one row in Entry where row.id == id;",
        ),
        (
            db.reclaim(original, true).unwrap_err(),
            "from row in Entry where row.id == id take maybe_one row",
        ),
    ] {
        let Error::StoredReference {
            table,
            field,
            edit: Some((start, end)),
            constraint: Some((field_start, field_end)),
        } = error
        else {
            panic!("expected a stored-reference error, got {error:?}");
        };
        assert_eq!((table, field), ("Required", "entry"));
        assert_eq!(&SOURCE[start..end], edit);
        let expected =
            SOURCE.find("Required { entry").unwrap() + "Required { ".len();
        assert_eq!(
            (field_start, field_end),
            (expected, expected + "entry".len())
        );
        assert_eq!(db.lookup(original).unwrap().as_deref(), Some(&b"A"[..]));
        assert_eq!(db.remembered().unwrap(), Some(Some(original)));
    }

    db.detach(original).unwrap();
    assert!(matches!(
        db.reclaim(original, false),
        Err(Error::AssertionFailed { .. })
    ));
    assert_eq!(db.lookup(original).unwrap().as_deref(), Some(&b"A"[..]));
    assert_eq!(db.remembered().unwrap(), Some(Some(original)));

    let removed = db.reclaim(original, true).unwrap().unwrap();
    assert_eq!(removed.id, original);
    assert_eq!(removed.label, b"A");
    assert_eq!(db.lookup(original).unwrap(), None);
    assert_eq!(db.lookup(other).unwrap().as_deref(), Some(&b"B"[..]));
    assert_eq!(db.remembered().unwrap(), Some(None));
    assert!(matches!(
        db.navigate(original),
        Err(Error::MissingTarget { .. })
    ));
    assert!(matches!(
        db.discard(original),
        Err(Error::ExpectedOne { matches: 0, .. })
    ));
    assert!(matches!(
        db.attach(original),
        Err(Error::StoredReference { .. })
    ));
    assert!(matches!(Db::new().lookup(original), Err(Error::WrongStore)));
}
