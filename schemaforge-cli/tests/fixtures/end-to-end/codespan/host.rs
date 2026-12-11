use schemaforge_generated_source_lines::{ByteRange, Db, Error, LineStart};

#[test]
fn empty_lines_have_present_ranges() {
    let mut db = Db::new();
    let bytes = "é\nx\n".as_bytes();
    let name = b"same-name.rs".to_vec();
    let file = db
        .add_file(
            name.clone(),
            bytes.len().try_into().unwrap(),
            vec![
                LineStart {
                    ordinal: 0,
                    start: 0,
                },
                LineStart {
                    ordinal: 2,
                    start: 5,
                },
                LineStart {
                    ordinal: 1,
                    start: 3,
                },
            ],
        )
        .unwrap();

    let observe_original = |db: &Db| {
        for (byte, line) in [(2, 0), (3, 1), (5, 2), (99, 2)] {
            assert_eq!(db.line_index(file, byte).unwrap(), Some(line));
        }
        assert_eq!(db.line_index(file, -1).unwrap(), None);
        assert_eq!(
            db.line_range(file, 0).unwrap(),
            Some(ByteRange { start: 0, end: 3 })
        );
        assert_eq!(
            db.line_range(file, 1).unwrap(),
            Some(ByteRange { start: 3, end: 5 })
        );
        assert_eq!(
            db.line_range(file, 2).unwrap(),
            Some(ByteRange { start: 5, end: 5 })
        );
        assert_eq!(db.line_range(file, 3).unwrap(), None);
    };
    observe_original(&db);

    let empty = db
        .add_file(
            name,
            0,
            vec![LineStart {
                ordinal: 0,
                start: 0,
            }],
        )
        .unwrap();
    assert_ne!(file, empty);
    assert_eq!(
        db.line_range(empty, 0).unwrap(),
        Some(ByteRange { start: 0, end: 0 })
    );
    assert_eq!(db.line_range(empty, 1).unwrap(), None);
    observe_original(&db);
}

#[test]
fn file_references_belong_to_the_issuing_store() {
    let add_empty = |db: &mut Db| {
        db.add_file(
            b"empty.rs".to_vec(),
            0,
            vec![LineStart {
                ordinal: 0,
                start: 0,
            }],
        )
        .unwrap()
    };
    let mut db = Db::new();
    let local = add_empty(&mut db);
    let foreign = add_empty(&mut Db::new());

    assert_ne!(local, foreign);
    assert_eq!(db.line_index(foreign, 0), Err(Error::WrongStore));
    assert_eq!(db.line_index(local, 0), Ok(Some(0)));
}
