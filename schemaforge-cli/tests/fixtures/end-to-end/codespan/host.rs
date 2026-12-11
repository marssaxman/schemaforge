use std::sync::Arc;

use schemaforge_generated_source_lines::{ByteRange, Error, LineStart};

#[derive(Clone)]
struct Source(Arc<[u8]>);

type Db = schemaforge_generated_source_lines::Db<Source>;

const SOURCE: &str = include_str!("source_lines.schemaforge");

#[test]
fn empty_lines_have_present_ranges() {
    let mut db = Db::new();
    let bytes = "é\nx\n".as_bytes();
    let name = b"same-name.rs".to_vec();
    let file = db
        .add_file(
            name.clone(),
            bytes.len().try_into().unwrap(),
            Source(Arc::from(bytes)),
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
        assert_eq!(db.file_length(file).unwrap(), Some(5));
        assert_eq!(db.line_start(file, 2).unwrap(), Some(5));
        assert_eq!(db.line_start(file, 3).unwrap(), None);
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
        .add_file(name, 0, Source(Arc::from(&b""[..])), one_line())
        .unwrap();
    assert_ne!(file, empty);
    assert_eq!(db.file_length(empty).unwrap(), Some(0));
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
            Source(Arc::from(&b""[..])),
            one_line(),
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

#[test]
fn source_handle_outlives_edits_and_the_store() {
    let mut db = Db::new();
    let input = Source(Arc::from(&b"first"[..]));
    let file = db
        .add_file(b"first.rs".to_vec(), 5, input.clone(), one_line())
        .unwrap();
    drop(input);

    let retained = db.read_source(file).unwrap().expect("stored source");
    let other = db
        .add_file(
            b"other.rs".to_vec(),
            6,
            Source(Arc::from(&b"second"[..])),
            one_line(),
        )
        .unwrap();
    assert_eq!(&*db.read_source(other).unwrap().unwrap().0, b"second");
    assert_eq!(&*retained.0, b"first");

    drop(db);
    assert_eq!(&*retained.0, b"first");
}

#[test]
fn rejected_line_batch_rolls_back_the_file_insert() {
    for (field, ordinal, start) in [("ordinal", 0, 2), ("start", 1, 0)] {
        let mut db = Db::new();
        let add_file = |db: &mut Db, ordinal, start| {
            db.add_file(
                b"same-name.rs".to_vec(),
                3,
                Source(Arc::from(&b"x\ny"[..])),
                vec![
                    LineStart {
                        ordinal: 0,
                        start: 0,
                    },
                    LineStart { ordinal, start },
                ],
            )
        };
        let original = add_file(&mut db, 1, 2).expect("add the original file");

        let error = add_file(&mut db, ordinal, start).unwrap_err();
        let Error::Unique {
            table,
            fields,
            edit: Some((edit_start, edit_end)),
            constraint: Some((constraint_start, constraint_end)),
        } = error
        else {
            panic!("expected uniqueness error for duplicate {field} with both spans, got {error:?}");
        };
        assert_eq!(table, "Line");
        assert_eq!(fields, ["file", field]);
        assert_eq!(
            &SOURCE[edit_start..edit_end],
            concat!(
                "insert Line\n",
                "    from line in starts\n",
                "    values { file = file, ordinal = line.ordinal, start = line.start };"
            )
        );
        assert_eq!(
            &SOURCE[constraint_start..constraint_end],
            format!("unique (file, {field})")
        );

        assert_eq!(db.all_file_ids().unwrap(), vec![original]);
        assert_eq!(
            db.line_range(original, 0).unwrap(),
            Some(ByteRange { start: 0, end: 2 })
        );
        assert_eq!(
            db.line_range(original, 1).unwrap(),
            Some(ByteRange { start: 2, end: 3 })
        );

        let retry = add_file(&mut db, 1, 2).expect("retry with valid starts");
        assert_ne!(original, retry);
        let ids = db.all_file_ids().unwrap();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&original));
        assert!(ids.contains(&retry));
        assert_eq!(
            db.line_range(retry, 1).unwrap(),
            Some(ByteRange { start: 2, end: 3 })
        );
    }
}

fn one_line() -> Vec<LineStart> {
    vec![LineStart {
        ordinal: 0,
        start: 0,
    }]
}
