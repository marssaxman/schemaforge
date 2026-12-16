use schemaforge_generated_named_optionals::{Db, Error, KeySetting, Revision};

const SOURCE: &str = include_str!("named_optionals.schemaforge");
const INSERT: &str =
    "insert Entry { id = id, key = key, cohort = cohort, revision = revision };";
const UPDATE: &str =
    "update just_one row in Entry where row.id == id set key = key, revision = revision;";

type Store = Db<Vec<u8>>;

#[test]
fn constructors_and_literals_keep_each_optional_layer() {
    let db = Store::new();
    let key: KeySetting = db.construct(Some(9)).unwrap();
    assert_eq!(key, Some(9));
    assert_eq!(db.construct(None).unwrap(), None);
    assert_eq!(db.absent_key().unwrap(), None);
    assert_eq!(db.literal_key().unwrap(), Some(7));
    assert_eq!(db.constructed_literal().unwrap(), Some(7));
    assert!(db.key_matches(key, 9).unwrap());
    assert!(!db.key_matches(None, 9).unwrap());
    assert!(db.key_present(key).unwrap());
    assert!(!db.key_present(None).unwrap());
    assert!(!db.peer_optional_literals(9).unwrap());

    let revision: Revision = Some(None);
    assert!(db.revision_present(revision).unwrap());
    assert!(!db.revision_present(None).unwrap());
    assert_eq!(db.revision_key(revision).unwrap(), None);
    assert_eq!(db.revision_key(Some(key)).unwrap(), key);
    let Error::MissingValue {
        span: Some((start, end)),
    } = db.revision_key(None).unwrap_err()
    else {
        panic!("expected an absent optional diagnostic");
    };
    assert_eq!(&SOURCE[start..end], "require value");

    assert_eq!(db.copy_payload(None).unwrap(), None);
    assert_eq!(db.copy_payload(Some(vec![1, 2])).unwrap(), Some(vec![1, 2]));
}

#[test]
fn named_unique_keys_skip_absence_and_roll_back_conflicts() {
    let mut db = Store::new();
    db.register(1, None, 7, None).unwrap();
    db.register(2, None, 7, None).unwrap();
    db.register(3, Some(30), 7, Some(None)).unwrap();
    db.register(4, Some(40), 7, Some(Some(1))).unwrap();

    let error = db.register(5, Some(50), 7, Some(None)).unwrap_err();
    assert_unique(error, INSERT, &["cohort", "revision"]);
    assert_eq!(db.key_at(5).unwrap(), None);
    let error = db.register(5, Some(30), 7, None).unwrap_err();
    assert_unique(error, INSERT, &["key"]);
    assert_eq!(db.key_at(5).unwrap(), None);

    db.change_keys(4, None, None).unwrap();
    let error = db.change_keys(4, Some(41), Some(None)).unwrap_err();
    assert_unique(error, UPDATE, &["cohort", "revision"]);
    let error = db.change_keys(4, Some(30), Some(Some(2))).unwrap_err();
    assert_unique(error, UPDATE, &["key"]);
    assert_eq!(db.key_at(4).unwrap(), Some(None));
    assert_eq!(db.revision_at(4).unwrap(), Some(None));
    assert_eq!(db.key_at(3).unwrap(), Some(Some(30)));
    assert_eq!(db.revision_at(3).unwrap(), Some(Some(None)));
}

#[test]
fn named_optional_references_check_payloads_and_clear_on_removal() {
    let mut db = Store::new();
    let owner = db.add_owner(b"Ada".to_vec()).unwrap();
    let mut other = Store::new();
    let foreign = other.add_owner(b"Elsewhere".to_vec()).unwrap();
    assert!(matches!(
        db.remember_owner(Some(foreign)),
        Err(Error::WrongStore)
    ));
    assert_eq!(db.remembered_owner().unwrap(), None);

    db.remember_owner(Some(owner)).unwrap();
    assert_eq!(db.remembered_owner().unwrap(), Some(Some(owner)));
    assert_eq!(db.owner_label(Some(owner)).unwrap(), b"Ada");
    db.remove_owner(owner).unwrap();

    assert_eq!(db.remembered_owner().unwrap(), Some(None));
    assert!(db.owner_present(Some(owner)).unwrap());
    assert!(!db.owner_present(None).unwrap());
    assert!(matches!(
        db.owner_label(Some(owner)),
        Err(Error::MissingTarget { .. })
    ));
    assert!(matches!(
        db.remember_owner(Some(owner)),
        Err(Error::StoredReference { .. })
    ));
    assert_eq!(db.remembered_owner().unwrap(), Some(None));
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
