use schemaforge_generated_selection::{Db, SelectionEdit};

#[test]
fn replays_selection_requests_across_a_reordered_view() {
    let mut db = Db::new();
    let mut expected = Vec::new();
    let original_view = [90, 12, 45];
    let reordered_view = [45, 90, 12];

    apply(
        &mut db,
        &mut expected,
        &original_view,
        &[(0, 1, true)],
        &[90, 12],
    );
    apply(
        &mut db,
        &mut expected,
        &reordered_view,
        &[(2, 2, true)],
        &[90, 12],
    );

    let mut deselect_only = Db::new();
    let mut deselect_expected = Vec::new();
    apply(
        &mut deselect_only,
        &mut deselect_expected,
        &original_view,
        &[(0, 1, true)],
        &[90, 12],
    );
    apply(
        &mut deselect_only,
        &mut deselect_expected,
        &reordered_view,
        &[(1, 1, false)],
        &[12],
    );

    apply(
        &mut db,
        &mut expected,
        &reordered_view,
        &[(1, 1, false), (0, 1, true)],
        &[12, 45, 90],
    );
    apply(&mut db, &mut expected, &reordered_view, &[], &[12, 45, 90]);
    apply(
        &mut db,
        &mut expected,
        &reordered_view,
        &[(2, 0, true)],
        &[12, 45, 90],
    );
}

#[test]
fn later_deselect_cancels_an_earlier_select_in_the_same_batch() {
    let mut db = Db::new();
    let mut expected = Vec::new();
    let view = [90, 12, 45];

    apply(
        &mut db,
        &mut expected,
        &view,
        &[(2, 0, true), (1, 1, false), (2, 2, true)],
        &[45, 90],
    );
}

fn apply(
    db: &mut Db,
    expected: &mut Vec<i64>,
    view: &[i64],
    requests: &[(usize, usize, bool)],
    order: &[i64],
) {
    let mut edits = Vec::new();
    for &(start, end, selecting) in requests {
        let mut indices: Vec<_> = (start.min(end)..=start.max(end)).collect();
        if start > end {
            indices.reverse();
        }
        for index in indices {
            let asset = view[index];
            edits.push(SelectionEdit {
                asset,
                selecting,
                ordinal: u64::try_from(edits.len()).unwrap(),
            });
            if selecting {
                if !expected.contains(&asset) {
                    expected.push(asset);
                }
            } else {
                expected.retain(|selected| *selected != asset);
            }
        }
    }
    assert_eq!(expected, order);
    db.apply(edits).unwrap();
    let selected = db.selection_order().unwrap();
    assert_eq!(selected.len(), order.len());
    assert_eq!(selected, *expected);
    for &asset in view {
        assert_eq!(
            db.contains(asset).unwrap(),
            expected.contains(&asset).then_some(asset)
        );
    }
}
