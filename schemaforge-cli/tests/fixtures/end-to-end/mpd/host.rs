use schemaforge_generated_music_queue::{Db, Error, RankAssignment, __SfRef1};

const SOURCE: &str = include_str!("music_queue.schemaforge");

#[test]
fn moves_and_deletes_occurrences_with_either_playback_order() {
    for playback_indices in [[2, 0, 1], [1, 2, 0]] {
        let (mut db, entries) = seeded_queue();
        let [a, b, c] = entries;
        let [first, second, third] =
            playback_indices.map(|index| entries[index]);
        let playback = [first, second, third];
        db.set_playback(vec![
            assignment(second, 1),
            assignment(third, 2),
            assignment(first, 0),
        ])
        .unwrap();
        assert_orders(&db, &[a, b, c], &playback);

        db.move_entry(c, 0).unwrap();
        assert_orders(&db, &[c, a, b], &playback);

        db.delete_entry(a).unwrap();
        let remaining: Vec<_> =
            playback.into_iter().filter(|entry| *entry != a).collect();
        assert_orders(&db, &[c, b], &remaining);
        assert_eq!(db.position_of(a).unwrap(), None);
        assert_eq!(db.playback_rank_of(a).unwrap(), None);
    }
}

#[test]
fn failed_updates_preserve_both_queue_orders() {
    let (mut db, [a, b, c]) = seeded_queue();
    db.set_playback(vec![assignment(b, 0), assignment(c, 1), assignment(a, 2)])
        .unwrap();
    db.move_entry(c, 0).unwrap();
    let visible = [c, a, b];
    let playback = [b, c, a];
    assert_orders(&db, &visible, &playback);

    for (assignments, assertion) in [
        (
            vec![assignment(a, 0), assignment(b, 1)],
            "assert count(ranks) == size;",
        ),
        (
            vec![assignment(a, 3), assignment(b, 0), assignment(c, 1)],
            "assert not (exists out_of_bounds);",
        ),
    ] {
        let error = db.set_playback(assignments).unwrap_err();
        let Error::AssertionFailed {
            span: Some((start, end)),
        } = error
        else {
            panic!("expected a rank assertion failure, got {error:?}");
        };
        assert_eq!(&SOURCE[start..end], assertion);
        assert_orders(&db, &visible, &playback);
    }

    let missing = db
        .set_playback(vec![
            assignment(a, 0),
            assignment(a, 1),
            assignment(b, 2),
        ])
        .unwrap_err();
    let Error::MissingValue {
        span: Some((start, end)),
    } = missing
    else {
        panic!("expected a missing rank assignment, got {missing:?}");
    };
    assert!(SOURCE[start..end].starts_with("require ("));
    assert!(SOURCE[start..end].contains("select first assignment.rank"));
    assert_orders(&db, &visible, &playback);

    let duplicate = db
        .set_playback(vec![
            assignment(a, 0),
            assignment(b, 1),
            assignment(c, 1),
        ])
        .unwrap_err();
    let Error::Unique {
        table: "Entry",
        fields: ["playback_rank"],
        edit: Some((start, end)),
        constraint: Some((key_start, key_end)),
    } = duplicate
    else {
        panic!("expected a duplicate playback rank, got {duplicate:?}");
    };
    assert!(SOURCE[start..end]
        .starts_with("update entry in Entry\n    set playback_rank"));
    assert_eq!(&SOURCE[key_start..key_end], "unique (playback_rank)");
    assert_orders(&db, &visible, &playback);

    let error = db.move_entry(c, 3).unwrap_err();
    let Error::MissingValue {
        span: Some((start, end)),
    } = error
    else {
        panic!("expected a missing move destination, got {error:?}");
    };
    assert!(SOURCE[start..end].contains("entry.position == dst"));
    assert_orders(&db, &visible, &playback);
}

fn seeded_queue() -> (Db, [__SfRef1; 3]) {
    let mut db = Db::new();
    db.set_playback(Vec::new()).unwrap();
    assert_orders(&db, &[], &[]);
    let a = db.append(b"X".to_vec()).unwrap();
    let b = db.append(b"Y".to_vec()).unwrap();
    let c = db.append(b"X".to_vec()).unwrap();
    assert_ne!(a, c);
    assert_orders(&db, &[a, b, c], &[a, b, c]);
    (db, [a, b, c])
}

fn assignment(entry: __SfRef1, rank: u64) -> RankAssignment {
    RankAssignment { entry, rank }
}

fn assert_orders(db: &Db, visible: &[__SfRef1], playback: &[__SfRef1]) {
    assert_eq!(db.visible_order().unwrap(), visible);
    assert_eq!(db.playback_order().unwrap(), playback);
    for (position, &entry) in visible.iter().enumerate() {
        assert_eq!(db.position_of(entry).unwrap(), Some(position as u64));
    }
    for (rank, &entry) in playback.iter().enumerate() {
        assert_eq!(db.playback_rank_of(entry).unwrap(), Some(rank as u64));
    }
}
