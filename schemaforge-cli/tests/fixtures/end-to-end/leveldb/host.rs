use std::cell::RefCell;
use std::rc::Rc;

use schemaforge_generated_cache::{Db, Error};

type CleanupLog = Rc<RefCell<Vec<&'static str>>>;

struct Resource {
    value: &'static str,
    cleanups: CleanupLog,
}

impl Drop for Resource {
    fn drop(&mut self) {
        self.cleanups.borrow_mut().push(self.value);
    }
}

fn payload(value: &'static str, cleanups: &CleanupLog) -> Rc<Resource> {
    Rc::new(Resource {
        value,
        cleanups: cleanups.clone(),
    })
}

fn key() -> Vec<u8> {
    b"k".to_vec()
}

#[test]
fn pins_survive_replacement_and_erase_until_released() {
    let cleanups = CleanupLog::default();
    let mut db = Db::new();
    let a = db.install(key(), payload("A", &cleanups)).unwrap();
    assert!(a.retired.is_none());
    assert_eq!(db.read_payload(a.pin).unwrap().unwrap().value, "A");
    let entry_a = db.pinned_entry(a.pin).unwrap().unwrap();

    let b = db.install(key(), payload("B", &cleanups)).unwrap();
    assert!(b.retired.is_none());
    assert_ne!(a.pin, b.pin);
    assert_eq!(db.read_payload(a.pin).unwrap().unwrap().value, "A");
    let temporary = db.acquire(key()).unwrap().unwrap();
    assert_eq!(db.read_payload(temporary).unwrap().unwrap().value, "B");
    assert!(db.release(temporary).unwrap().is_none());
    assert!(db.read_payload(temporary).unwrap().is_none());
    assert_eq!(db.read_payload(b.pin).unwrap().unwrap().value, "B");
    assert!(cleanups.borrow().is_empty());

    let retired = db.release(a.pin).unwrap().unwrap();
    assert_eq!(retired.id, entry_a);
    assert_eq!(retired.payload.value, "A");
    assert!(db.read_payload(a.pin).unwrap().is_none());
    assert!(db.reclaimable(entry_a).unwrap().is_none());
    assert!(cleanups.borrow().is_empty());
    drop(retired);
    assert_eq!(*cleanups.borrow(), ["A"]);

    assert!(db.erase(key()).unwrap().is_none());
    assert!(db.acquire(key()).unwrap().is_none());
    assert_eq!(db.read_payload(b.pin).unwrap().unwrap().value, "B");
    let retired = db.release(b.pin).unwrap().unwrap();
    assert_eq!(retired.payload.value, "B");
    assert!(db.read_payload(b.pin).unwrap().is_none());
    assert!(matches!(db.release(b.pin), Err(Error::MissingValue { .. })));
    drop(retired);
    drop(db);
    assert_eq!(*cleanups.borrow(), ["A", "B"]);
}

#[test]
fn a_host_payload_copy_outlives_the_pin_and_store() {
    let cleanups = CleanupLog::default();
    let mut db = Db::new();
    let installed = db.install(key(), payload("A", &cleanups)).unwrap();
    let retained = db.read_payload(installed.pin).unwrap().unwrap();
    assert!(db.erase(key()).unwrap().is_none());
    drop(db.release(installed.pin).unwrap().unwrap());
    assert!(db.read_payload(installed.pin).unwrap().is_none());
    drop(db);
    assert!(cleanups.borrow().is_empty());
    assert_eq!(retained.value, "A");
    drop(retained);
    assert_eq!(*cleanups.borrow(), ["A"]);
}

#[test]
fn replacing_an_unpinned_entry_returns_it_immediately() {
    let cleanups = CleanupLog::default();
    let mut db = Db::new();
    let installed = db.install(key(), payload("A", &cleanups)).unwrap();
    assert!(db.release(installed.pin).unwrap().is_none());
    let replacement = db.install(key(), payload("B", &cleanups)).unwrap();
    let retired = replacement.retired.unwrap();
    assert_eq!(retired.payload.value, "A");
    assert!(db.reclaimable(retired.id).unwrap().is_none());
    assert!(cleanups.borrow().is_empty());
    drop(retired);
    assert_eq!(*cleanups.borrow(), ["A"]);
}
