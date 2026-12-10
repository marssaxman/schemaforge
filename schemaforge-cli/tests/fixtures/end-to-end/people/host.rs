use schemaforge_generated_people_demo::{Db, PersonSummary};

#[test]
fn people_can_be_inserted_and_projected() {
    let mut db = Db::new();
    let empty = db.list_names_and_ids().expect("query an empty store");
    assert!(empty.is_empty());

    db.insert_person(41, b"Ada".to_vec(), 37)
        .expect("insert Ada");
    db.insert_person(7, b"Grace".to_vec(), 48)
        .expect("insert Grace");

    let mut summaries = db.list_names_and_ids().expect("query both people");
    summaries.sort_by_key(|person| person.id);
    assert_eq!(
        summaries,
        [
            PersonSummary {
                name: b"Grace".to_vec(),
                id: 7
            },
            PersonSummary {
                name: b"Ada".to_vec(),
                id: 41
            },
        ],
    );
}

#[test]
fn projected_text_preserves_bytes_and_belongs_to_the_caller() {
    let mut db = Db::new();
    db.insert_person(1, b"Ada\xff".to_vec(), 37)
        .expect("insert text containing non-UTF-8 bytes");
    let mut first = db.list_names_and_ids().expect("first query");
    first[0].name[0] = b'Z';
    let second = db.list_names_and_ids().expect("second query");
    drop(db);
    assert_eq!(second[0].name, b"Ada\xff");
}
