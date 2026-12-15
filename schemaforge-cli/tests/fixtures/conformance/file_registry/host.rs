use std::rc::Rc;

use schemaforge_generated_file_registry::{Db, Error};

const SOURCE: &str = include_str!("file_registry.schemaforge");
const REGISTER: &str = "insert File { id = id, path = path, state = state };";
const RENAME: &str = concat!(
    "update just_one file in File\n",
    "    where file.id == id\n",
    "    set path = new_path;"
);

#[derive(Clone)]
struct Payload(Rc<str>);

type Registry = Db<Payload>;

#[test]
fn rename_to_a_free_path_preserves_the_id_and_payload() {
    let mut db = seeded_registry();
    db.rename(7, b"c".to_vec()).unwrap();

    assert_file(&db, 7, b"c", "A");
    assert_file(&db, 9, b"b", "B");
    assert_eq!(db.find_id(b"a".to_vec()).unwrap(), None);
}

#[test]
fn rename_to_the_same_path_succeeds() {
    let mut db = seeded_registry();
    db.rename(7, b"a".to_vec()).unwrap();
    assert_original_registry(&db);
}

#[test]
fn rename_to_an_occupied_path_preserves_the_registry() {
    let mut db = seeded_registry();
    let error = db.rename(7, b"b".to_vec()).unwrap_err();
    assert_unique(error, RENAME, &["path"]);
    assert_original_registry(&db);
}

#[test]
fn renaming_a_missing_file_reports_required_selection_first() {
    for path in [b"b", b"c"] {
        let mut db = seeded_registry();
        let error = db.rename(8, path.to_vec()).unwrap_err();
        let Error::ExpectedOne {
            matches: 0,
            span: Some((start, end)),
        } = error
        else {
            panic!("expected a required selection error, got {error:?}");
        };
        assert_eq!(&SOURCE[start..end], "just_one");
        assert_original_registry(&db);
    }
}

#[test]
fn duplicate_registration_preserves_the_registry() {
    for (id, path, allowed_fields) in [
        (8, b"a", &["path"][..]),
        (7, b"c", &["id"][..]),
        (7, b"b", &["id", "path"][..]),
    ] {
        let mut db = seeded_registry();
        let error = db
            .register(id, path.to_vec(), Payload(Rc::from("C")))
            .unwrap_err();
        assert_unique(error, REGISTER, allowed_fields);
        assert_original_registry(&db);
    }
}

#[test]
fn nonunique_lookup_checks_cardinality_at_runtime() {
    let db = seeded_registry();
    assert_eq!(db.find_after(9).unwrap(), None);
    assert_eq!(db.find_after(7).unwrap(), Some(9));
    let error = db.find_after(6).unwrap_err();
    let Error::MultipleMatches {
        span: Some((start, end)),
    } = error
    else {
        panic!("expected a multiple matches error, got {error:?}");
    };
    let selector = SOURCE.rfind("maybe_one").unwrap();
    assert_eq!((start, end), (selector, selector + "maybe_one".len()));
    assert_original_registry(&db);
}

fn seeded_registry() -> Registry {
    let mut db = Db::new();
    db.register(7, b"a".to_vec(), Payload(Rc::from("A")))
        .unwrap();
    db.register(9, b"b".to_vec(), Payload(Rc::from("B")))
        .unwrap();
    db
}

fn assert_original_registry(db: &Registry) {
    assert_file(db, 7, b"a", "A");
    assert_file(db, 9, b"b", "B");
    assert_eq!(db.find_id(b"c".to_vec()).unwrap(), None);
    assert_eq!(db.path_of(8).unwrap(), None);
    assert!(db.read_state(8).unwrap().is_none());
}

fn assert_file(db: &Registry, id: i64, path: &[u8], payload: &str) {
    assert_eq!(db.find_id(path.to_vec()).unwrap(), Some(id));
    assert_eq!(db.path_of(id).unwrap().as_deref(), Some(path));
    assert_eq!(db.read_state(id).unwrap().unwrap().0.as_ref(), payload);
}

fn assert_unique(error: Error, edit_source: &str, allowed_fields: &[&str]) {
    let Error::Unique {
        table: "File",
        fields: [field],
        edit: Some((edit_start, edit_end)),
        constraint: Some((constraint_start, constraint_end)),
    } = error
    else {
        panic!(
            "expected a file uniqueness error with both spans, got {error:?}"
        );
    };
    assert!(allowed_fields.contains(field), "unexpected key {field}");
    assert_eq!(&SOURCE[edit_start..edit_end], edit_source);
    assert_eq!(
        &SOURCE[constraint_start..constraint_end],
        format!("unique ({field})")
    );
}
