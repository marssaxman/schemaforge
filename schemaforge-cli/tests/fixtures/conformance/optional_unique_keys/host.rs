use schemaforge_generated_optional_unique_keys::{Db, Error};

const SOURCE: &str = include_str!("optional_unique_keys.schemaforge");
const INSERT: &str =
    "insert Entry { id = id, single = single, cohort = cohort, region = region, revision = revision };";
const UPDATE: &str = concat!(
    "update just_one entry in Entry\n",
    "    where entry.id == id\n",
    "    set single = single, region = region, revision = revision;"
);

#[test]
fn single_key_skips_absent_values_and_reports_present_duplicates() {
    let mut db = Db::new();
    db.register(1, None, 1, Some(5), Some(None)).unwrap();
    db.register(2, None, 2, Some(5), Some(None)).unwrap();
    db.register(3, Some(9), 1, None, None).unwrap();

    let error = db.register(4, Some(9), 2, None, None).unwrap_err();
    assert_unique(error, INSERT, &["single"]);
    assert!(db.entry_at(4).unwrap().is_none());
    assert_eq!(db.entry_at(3).unwrap().unwrap().single, Some(9));
}

#[test]
fn composite_key_checks_outer_presence_and_compares_the_entire_value() {
    let mut db = Db::new();
    db.register(1, Some(1), 7, None, Some(None)).unwrap();
    db.register(2, Some(2), 7, None, Some(None)).unwrap();
    db.register(3, Some(3), 7, Some(5), None).unwrap();
    db.register(4, Some(4), 7, Some(5), None).unwrap();
    db.register(5, Some(5), 7, Some(5), Some(None)).unwrap();
    db.register(6, Some(6), 7, Some(5), Some(Some(1))).unwrap();
    db.register(7, Some(7), 8, Some(5), Some(None)).unwrap();

    let error = db.register(8, Some(8), 7, Some(5), Some(None)).unwrap_err();
    assert_unique(error, INSERT, &["cohort", "region", "revision"]);
    assert!(db.entry_at(8).unwrap().is_none());
    assert_eq!(db.entry_at(5).unwrap().unwrap().revision, Some(None));
    assert_eq!(db.entry_at(6).unwrap().unwrap().revision, Some(Some(1)));
}

#[test]
fn updates_can_clear_keys_and_roll_back_conflicting_replacements() {
    let mut db = Db::new();
    db.register(1, None, 7, None, Some(None)).unwrap();
    db.register(2, Some(20), 7, Some(5), Some(None)).unwrap();
    db.register(3, Some(30), 7, Some(6), Some(None)).unwrap();

    db.change_keys(3, None, None, Some(None)).unwrap();
    let cleared = db.entry_at(3).unwrap().unwrap();
    assert_eq!(
        (cleared.single, cleared.region, cleared.revision),
        (None, None, Some(None))
    );

    let error = db
        .change_keys(3, Some(31), Some(5), Some(None))
        .unwrap_err();
    assert_unique(error, UPDATE, &["cohort", "region", "revision"]);
    assert_eq!(db.entry_at(3).unwrap().unwrap(), cleared);

    let error = db
        .change_keys(3, Some(20), Some(7), Some(None))
        .unwrap_err();
    assert_unique(error, UPDATE, &["single"]);
    assert_eq!(db.entry_at(3).unwrap().unwrap(), cleared);
}

fn assert_unique(error: Error, edit_source: &str, expected_fields: &[&str]) {
    let Error::Unique {
        table: "Entry",
        fields,
        edit: Some((edit_start, edit_end)),
        constraint: Some((constraint_start, constraint_end)),
    } = error
    else {
        panic!(
            "expected an Entry uniqueness error with both spans, got {error:?}"
        );
    };
    assert_eq!(fields, expected_fields);
    assert_eq!(&SOURCE[edit_start..edit_end], edit_source);
    assert_eq!(
        &SOURCE[constraint_start..constraint_end],
        format!("unique ({})", expected_fields.join(", "))
    );
}
