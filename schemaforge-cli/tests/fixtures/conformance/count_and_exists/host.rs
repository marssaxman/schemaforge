use schemaforge_generated_count_and_exists::{Db, Error};

const SOURCE: &str = include_str!("count_and_exists.schemaforge");

#[test]
fn terminals_count_matching_occurrences_and_handle_empty_inputs() {
    let mut db = Db::new();
    assert_eq!(db.count_entries(5).unwrap(), 0);
    assert!(!db.any_entries().unwrap());
    db.add(5).unwrap();
    db.add(5).unwrap();
    db.add(3).unwrap();
    assert_eq!(db.count_entries(5).unwrap(), 2);
    assert_eq!(db.count_entries(6).unwrap(), 0);
    assert!(db.any_entries().unwrap());

    assert_eq!(db.count_all(vec![5, 5, 9]).unwrap(), 3);
    assert_eq!(db.count_fives(vec![5, 5, 9]).unwrap(), 2);
    assert_eq!(db.count_fives(vec![9]).unwrap(), 0);
    assert_eq!(db.count_fives(vec![]).unwrap(), 0);
    assert!(db.has_five(vec![5, 5, 9]).unwrap());
    assert!(!db.has_five(vec![9]).unwrap());
    assert!(!db.has_five(vec![]).unwrap());
}

#[test]
fn terminals_accept_calls_and_nested_pipelines_as_sources() {
    let db = Db::new();
    assert_eq!(db.count_from_call(vec![5, 9, 5]).unwrap(), 2);
    assert_eq!(db.count_from_call(vec![9]).unwrap(), 0);
    assert!(db.exists_from_pipeline(vec![0, 5]).unwrap());
    assert!(!db.exists_from_pipeline(vec![0, 9]).unwrap());
}

#[test]
fn a_late_filter_failure_reaches_both_terminals() {
    let db = Db::new();
    assert_eq!(db.checked_count(vec![2, 1]).unwrap(), 1);
    assert!(db.checked_exists(vec![2, 1]).unwrap());
    assert_overflow(db.checked_count(vec![2, 0]).unwrap_err(), "checked_count");
    assert_overflow(
        db.checked_exists(vec![2, 0]).unwrap_err(),
        "checked_exists",
    );
}

#[test]
fn sequence_consumers_observe_failures_evaluating_their_input() {
    let db = Db::new();
    assert_eq!(db.count_value(vec![5, 5, 9]).unwrap(), 3);
    assert_eq!(db.count_value(vec![]).unwrap(), 0);
    assert!(db.exists_value(vec![0]).unwrap());
    assert!(!db.exists_value(vec![]).unwrap());
    assert_eq!(db.count_all(vec![2, 0]).unwrap(), 2);
    assert_eq!(db.count_projected(vec![2, 1]).unwrap(), 2);
    assert!(db.exists_projected(vec![1]).unwrap());
    assert!(!db.exists_projected(vec![]).unwrap());
    assert!(db.exists_from_checked_pipeline(vec![1]).unwrap());

    assert_overflow(
        db.count_projected(vec![2, 0]).unwrap_err(),
        "count_projected",
    );
    assert_overflow(
        db.exists_projected(vec![2, 0]).unwrap_err(),
        "exists_projected",
    );
    assert_overflow(
        db.exists_from_checked_pipeline(vec![2, 0]).unwrap_err(),
        "exists_from_checked_pipeline",
    );
}

#[test]
fn reference_liveness_and_optional_presence_are_independent() {
    let mut db = Db::new();
    let Err(Error::MissingValue {
        span: Some((start, end)),
    }) = db.exists_required_ref(None)
    else {
        panic!("expected a failure evaluating the reference operand");
    };
    assert_eq!(&SOURCE[start..end], "require id");

    let id = db.add(5).unwrap();
    let survivor = db.add(7).unwrap();
    assert!(db.exists_ref(id).unwrap());
    assert!(db.exists_optional_ref(Some(id)).unwrap());
    assert!(!db.exists_optional_ref(None).unwrap());
    db.remove(id).unwrap();

    assert!(!db.exists_ref(id).unwrap());
    assert!(db.exists_ref(survivor).unwrap());
    assert!(db.exists_optional_ref(Some(id)).unwrap());
    assert!(!db.exists_required_ref(Some(id)).unwrap());
    assert!(matches!(Db::new().exists_ref(id), Err(Error::WrongStore)));
}

fn assert_overflow(error: Error, query: &str) {
    let Error::IntegerOverflow {
        span: Some((start, end)),
    } = error
    else {
        panic!("expected an integer overflow in {query}, got {error:?}");
    };
    let body = SOURCE.find(&format!("query {query}(")).unwrap();
    let expression = "n - 1";
    let expected = body + SOURCE[body..].find(expression).unwrap();
    assert_eq!((start, end), (expected, expected + expression.len()));
}
