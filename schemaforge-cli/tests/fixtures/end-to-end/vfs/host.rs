use std::sync::Arc;

use schemaforge_generated_virtual_files::{ChangeKind, Error};

type Db = schemaforge_generated_virtual_files::Db<Arc<str>>;

const SOURCE: &str = include_str!("virtual_files.schemaforge");

#[test]
fn coalesces_changes_and_keeps_path_identity() {
    let mut db = Db::new();
    let path = || b"file".to_vec();
    assert!(db.put_checked(path(), 11, Arc::from("A"), true).unwrap());
    assert!(db.put_checked(path(), 22, Arc::from("B"), true).unwrap());
    let [change] = &db.drain_checked(true).unwrap()[..] else {
        panic!("expected one coalesced change");
    };
    let id = change.file;
    assert_eq!(change.kind, ChangeKind::Create);
    assert_eq!(change.contents.as_deref(), Some("B"));
    assert!(db.drain_checked(true).unwrap().is_empty());
    assert!(!db.put_checked(path(), 22, Arc::from("B"), true).unwrap());
    assert!(db.drain_checked(true).unwrap().is_empty());

    assert!(db.remove(path()).unwrap());
    assert!(db.lookup(path()).unwrap().is_none());
    assert_eq!(db.interned_path(path()).unwrap(), Some(id));
    assert!(db.existing_files().unwrap().is_empty());
    assert!(db.put_checked(path(), 33, Arc::from("C"), true).unwrap());
    let lookup = db.lookup(path()).unwrap().unwrap();
    assert_eq!(lookup.id, id);
    assert!(!lookup.excluded);
    assert_eq!(db.existing_files().unwrap(), vec![id]);
    let [change] = &db.drain_checked(true).unwrap()[..] else {
        panic!("expected one coalesced change after recreation");
    };
    assert_eq!(change.file, id);
    assert_eq!(change.kind, ChangeKind::Modify);
    assert_eq!(change.contents.as_deref(), Some("C"));

    let fresh = || b"fresh".to_vec();
    assert!(db.lookup(fresh()).unwrap().is_none());
    assert!(db.put_checked(fresh(), 44, Arc::from("E"), true).unwrap());
    let fresh_id = db.lookup(fresh()).unwrap().unwrap().id;
    assert_ne!(id, fresh_id);
    assert!(db.remove(fresh()).unwrap());
    assert!(db.lookup(fresh()).unwrap().is_none());
    let [change] = &db.drain_checked(true).unwrap()[..] else {
        panic!("expected one change after create and delete");
    };
    assert_eq!(change.file, fresh_id);
    assert_eq!(change.kind, ChangeKind::Delete);
    assert!(change.contents.is_none());
}

#[test]
fn excluded_paths_leave_pending_changes_alone() {
    let mut db = Db::new();
    let path = || b"excluded".to_vec();
    db.add_excluded(path()).unwrap();
    let original = db.lookup(path()).unwrap().unwrap();
    assert!(original.excluded);
    assert!(!db
        .put_checked(path(), 55, Arc::from("ignored"), true)
        .unwrap());
    assert!(!db.remove(path()).unwrap());
    let current = db.lookup(path()).unwrap().unwrap();
    assert_eq!(current, original);
    assert!(db.existing_files().unwrap().is_empty());
    assert!(db.drain_checked(true).unwrap().is_empty());
}

#[test]
fn a_late_assertion_restores_the_hash_and_nested_replacement() {
    let (mut db, _) = seeded_store();
    let error = db
        .put_checked(b"u".to_vec(), 33, Arc::from("B"), false)
        .expect_err("the outer assertion rejects the replacement");
    assert_assertion(error, SOURCE.find("assert confirm;").unwrap());
    assert!(!db
        .put_checked(b"u".to_vec(), 11, Arc::from("A"), true)
        .unwrap());
    assert_drain(&mut db, "A");
}

#[test]
fn a_late_assertion_restores_all_taken_rows_in_order() {
    let (mut db, _) = seeded_store();
    let Err(error) = db.drain_checked(false) else {
        panic!("the assertion should reject the drain");
    };
    assert_assertion(error, SOURCE.rfind("assert confirm;").unwrap());
    assert_drain(&mut db, "A");
}

#[test]
fn successful_replacement_keeps_its_ticket_and_host_copies_survive() {
    let (mut db, retained) = seeded_store();
    assert!(db
        .put_checked(b"u".to_vec(), 33, Arc::from("B"), true)
        .unwrap());
    let drained = assert_drain(&mut db, "B");
    drop(db);
    assert_eq!(retained.as_ref(), "A");
    assert_eq!(drained.as_ref(), "B");
}

fn seeded_store() -> (Db, Arc<str>) {
    let mut db = Db::new();
    let original: Arc<str> = Arc::from("A");
    assert!(db
        .put_checked(b"u".to_vec(), 11, original.clone(), true)
        .unwrap());
    assert!(db
        .put_checked(b"v".to_vec(), 22, Arc::from("D"), true)
        .unwrap());
    (db, original)
}

fn assert_drain(db: &mut Db, first: &str) -> Arc<str> {
    let u = db.interned_path(b"u".to_vec()).unwrap().unwrap();
    let v = db.interned_path(b"v".to_vec()).unwrap().unwrap();
    let pending = db.drain_checked(true).unwrap();
    let [a, d] = &pending[..] else {
        panic!("expected the two original tickets");
    };
    for (event, id, ticket, text) in [(a, u, 0, first), (d, v, 1, "D")] {
        assert_eq!(event.file, id);
        assert_eq!(event.ticket, ticket);
        assert_eq!(event.kind, ChangeKind::Create);
        assert_eq!(event.contents.as_deref(), Some(text));
    }
    assert!(db.drain_checked(true).unwrap().is_empty());
    a.contents.as_ref().unwrap().clone()
}

fn assert_assertion(error: Error, start: usize) {
    assert_eq!(
        error,
        Error::AssertionFailed {
            span: Some((start, start + "assert confirm;".len()))
        },
    );
}
