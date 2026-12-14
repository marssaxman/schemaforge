use schemaforge_generated_ignore_rules::{Db, Error, RuleInfo};

const ORIGIN: &[u8] = b".gitignore";
const SOURCE: &str = include_str!("ignore_rules.schemaforge");

#[test]
fn highest_eligible_ordinal_wins_with_its_provenance() {
    let wildcard = rule(1, b"*.tmp", false, false);
    let whitelist = rule(2, b"!keep.tmp", true, false);
    let directory = rule(3, b"keep.tmp/", false, true);

    // Exercise both declaration order and a different physical row order.
    for registration in [
        [&wildcard, &whitelist, &directory],
        [&whitelist, &directory, &wildcard],
    ] {
        let mut db = Db::new();
        for rule in registration {
            register(&mut db, rule);
        }

        // The caller supplies the glob matches before directory filtering.
        for candidates in [vec![1, 2, 3], vec![3, 1, 2], vec![3, 1, 2, 3]] {
            assert_eq!(
                db.decide(candidates.clone(), false).unwrap(),
                Some(whitelist.clone())
            );
            assert_eq!(
                db.decide(candidates, true).unwrap(),
                Some(directory.clone())
            );
        }

        assert_eq!(db.decide(vec![1], false).unwrap(), Some(wildcard.clone()));
        assert_eq!(db.decide(vec![], false).unwrap(), None);
        assert_eq!(db.decide(vec![3], false).unwrap(), None);
    }
}

#[test]
fn duplicate_registration_preserves_the_original_rule() {
    let mut db = Db::new();
    let original = rule(2, b"!keep.tmp", true, false);
    register(&mut db, &original);
    assert_eq!(db.rule(2).unwrap(), Some(original.clone()));

    let error = db
        .add_rule(
            2,
            b"nested/.gitignore".to_vec(),
            b"keep.tmp/".to_vec(),
            false,
            true,
        )
        .unwrap_err();
    let Error::Unique {
        table: "Rule",
        fields: ["ordinal"],
        constraint: Some((start, end)),
        ..
    } = error
    else {
        panic!("expected the ordinal uniqueness error, got {error:?}");
    };
    assert_eq!(&SOURCE[start..end], "unique (ordinal)");
    assert_eq!(db.rule(2).unwrap(), Some(original.clone()));
    assert_eq!(db.decide(vec![2], false).unwrap(), Some(original));
}

fn rule(
    ordinal: i64,
    pattern: &[u8],
    whitelist: bool,
    only_dir: bool,
) -> RuleInfo {
    RuleInfo {
        ordinal,
        origin: ORIGIN.to_vec(),
        pattern: pattern.to_vec(),
        whitelist,
        only_dir,
    }
}

fn register(db: &mut Db, rule: &RuleInfo) {
    db.add_rule(
        rule.ordinal,
        rule.origin.clone(),
        rule.pattern.clone(),
        rule.whitelist,
        rule.only_dir,
    )
    .unwrap();
}
