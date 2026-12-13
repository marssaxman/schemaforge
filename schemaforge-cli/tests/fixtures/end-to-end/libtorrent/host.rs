use schemaforge_generated_piece_availability::{Db, Error};

const SOURCE: &str = include_str!("piece_availability.schemaforge");
const A: i64 = 10;
const B: i64 = 20;

#[test]
fn bulk_and_individual_reports_produce_the_same_trace() {
    let mut bulk = registered_pieces();
    bulk.report_all(A).unwrap();

    let mut individual = registered_pieces();
    for piece in [0, 1, 2] {
        individual.report_piece(A, piece).unwrap();
    }

    for mut db in [bulk, individual] {
        assert_eq!(db.availability().unwrap(), [1, 1, 1]);
        db.withdraw_piece(A, 1).unwrap();
        assert_eq!(db.availability().unwrap(), [1, 0, 1]);
        db.report_piece(B, 1).unwrap();
        assert_eq!(db.availability().unwrap(), [1, 1, 1]);
        db.peer_leaves(A).unwrap();
        assert_eq!(db.availability().unwrap(), [0, 1, 0]);

        let duplicate = db.report_all(B).unwrap_err();
        let Error::Unique {
            table: "Has",
            fields: ["peer", "piece"],
            edit: Some((start, end)),
            constraint: Some((key_start, key_end)),
        } = duplicate
        else {
            panic!("expected a duplicate peer and piece, got {duplicate:?}");
        };
        assert!(SOURCE[start..end]
            .starts_with("insert Has\n    from piece in Piece"));
        assert_eq!(&SOURCE[key_start..key_end], "unique (peer, piece)");
        assert_eq!(db.availability().unwrap(), [0, 1, 0]);

        db.peer_leaves(A).unwrap();
        assert_eq!(db.availability().unwrap(), [0, 1, 0]);
    }
}

#[test]
fn counts_each_peer_and_returns_pieces_in_number_order() {
    let mut db = Db::new();
    db.report_all(A).unwrap();
    assert!(db.availability().unwrap().is_empty());

    for piece in [2, 0, 1] {
        db.add_piece(piece).unwrap();
    }
    db.report_all(A).unwrap();
    db.report_piece(B, 0).unwrap();
    db.withdraw_piece(A, 1).unwrap();
    assert_eq!(db.availability().unwrap(), [2, 0, 1]);
}

fn registered_pieces() -> Db {
    let mut db = Db::new();
    for piece in [0, 1, 2] {
        db.add_piece(piece).unwrap();
    }
    assert_eq!(db.availability().unwrap(), [0, 0, 0]);
    db
}
