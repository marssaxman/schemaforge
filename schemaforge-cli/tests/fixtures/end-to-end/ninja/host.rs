use schemaforge_generated_job_pools::{Db, JobPhase};

const POOL: i64 = 1;

#[test]
fn running_job_holds_its_slot_until_failed_completion() {
    let mut db = seeded_pool(1, &[(7, 10), (4, 10)]);
    db.admit(POOL).unwrap();
    assert_eq!(db.job_phase(4).unwrap(), Some(JobPhase::Ready));
    assert_eq!(db.job_phase(7).unwrap(), Some(JobPhase::Waiting));

    assert_eq!(db.find_work().unwrap(), Some(4));
    assert_eq!(db.job_phase(4).unwrap(), Some(JobPhase::Running));
    assert_eq!(db.find_work().unwrap(), None);
    assert_eq!(db.job_succeeded(4).unwrap(), None);

    db.finish_job(4, false).unwrap();
    assert_eq!(db.job_phase(4).unwrap(), Some(JobPhase::Finished));
    assert_eq!(db.job_succeeded(4).unwrap(), Some(false));
    assert_eq!(db.job_phase(7).unwrap(), Some(JobPhase::Ready));
    assert_eq!(db.find_work().unwrap(), Some(7));
}

#[test]
fn zero_depth_admits_every_waiting_job() {
    let mut db = seeded_pool(0, &[(7, 10), (4, 10)]);
    db.admit(POOL).unwrap();
    assert_eq!(db.find_work().unwrap(), Some(4));
    assert_eq!(db.find_work().unwrap(), Some(7));
    assert_eq!(db.find_work().unwrap(), None);
}

#[test]
fn bounded_admission_orders_by_priority_then_job_id() {
    let mut db = seeded_pool(2, &[(4, 10), (7, 10), (9, 20)]);
    db.admit(POOL).unwrap();
    assert_eq!(db.job_phase(4).unwrap(), Some(JobPhase::Ready));
    assert_eq!(db.job_phase(7).unwrap(), Some(JobPhase::Waiting));
    assert_eq!(db.job_phase(9).unwrap(), Some(JobPhase::Ready));
    assert_eq!(db.find_work().unwrap(), Some(9));
    assert_eq!(db.find_work().unwrap(), Some(4));
    assert_eq!(db.find_work().unwrap(), None);
}

fn seeded_pool(depth: u64, jobs: &[(i64, i64)]) -> Db {
    let mut db = Db::new();
    db.add_pool(POOL, depth).unwrap();
    for &(job, priority) in jobs {
        db.add_job(job, POOL, priority).unwrap();
    }
    db
}
