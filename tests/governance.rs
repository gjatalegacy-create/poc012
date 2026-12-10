use poc012::{ApprovalIssuer, Ledger, Outcome, World, ACTION, ACTOR, INVOICE};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = "tx-inv409-v1";
const LIMIT_CENTS: i64 = 1_000_000;
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    directory: PathBuf,
    initial: World,
    issuer: ApprovalIssuer,
}

impl Fixture {
    fn new(cents: i64) -> Self {
        Self::with_scope(cents, true)
    }

    fn with_scope(cents: i64, enabled: bool) -> Self {
        let initial = World {
            version: 10,
            status: "PENDING_REVIEW".into(),
            cents,
            epoch: 42,
            enabled,
        };
        let suffix = NEXT.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "poc012-governance-{}-{}-{}",
            std::process::id(),
            time,
            suffix
        ));
        fs::create_dir(&directory).unwrap();
        let issuer = ApprovalIssuer::from_seed(&[0x35; 32]);
        Ledger::create(&Self::file(&directory), &initial, &issuer.public_key()).unwrap();
        Self {
            directory,
            initial,
            issuer,
        }
    }

    fn file(directory: &Path) -> PathBuf {
        directory.join("ledger.sqlite3")
    }

    fn open(&self) -> Ledger {
        Ledger::open(&Self::file(&self.directory)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for name in [
            "ledger.sqlite3",
            "ledger.sqlite3-shm",
            "ledger.sqlite3-wal",
            "ledger.sqlite3-journal",
        ] {
            let _ = fs::remove_file(self.directory.join(name));
        }
        let _ = fs::remove_dir(&self.directory);
    }
}

#[test]
fn limit_is_inclusive_and_next_cent_is_ineligible() {
    let f = Fixture::new(LIMIT_CENTS);
    let mut ledger = f.open();
    let at_limit = f.issuer.approve(KEY, &f.initial).unwrap();
    assert_eq!(at_limit.invoice, INVOICE);
    assert_eq!(at_limit.actor, ACTOR);
    assert_eq!(at_limit.action, ACTION);
    assert_eq!(
        ledger.execute(&at_limit, false).unwrap(),
        Outcome::Committed
    );
    assert_eq!(ledger.counts().unwrap(), (1, 1));

    let over = Fixture::new(LIMIT_CENTS + 1);
    assert!(over.issuer.approve(KEY, &over.initial).is_err());
    assert_eq!(over.open().counts().unwrap(), (0, 0));
}

#[test]
fn delayed_request_after_revocation_and_hold_has_no_effect() {
    let f = Fixture::new(950_000);
    let mut ledger = f.open();
    let intent = f.issuer.approve(KEY, &f.initial).unwrap();
    ledger.change_authority(43, false).unwrap();
    ledger.change_invoice("HOLD", 1_420_000).unwrap();
    assert_eq!(
        ledger.execute(&intent, false).unwrap(),
        Outcome::StaleAuthority
    );
    assert_eq!(ledger.counts().unwrap(), (0, 0));
    assert_eq!(ledger.reconcile(&intent).unwrap(), Outcome::NoReceipt);
}

#[test]
fn returning_to_previous_invoice_values_does_not_revive_old_approval() {
    let f = Fixture::new(950_000);
    let mut ledger = f.open();
    let old = f.issuer.approve(KEY, &f.initial).unwrap();
    ledger.change_invoice("HOLD", 1_420_000).unwrap();
    ledger.change_invoice("PENDING_REVIEW", 950_000).unwrap();
    let current = ledger.world().unwrap();
    assert_eq!(
        (current.status.as_str(), current.cents),
        ("PENDING_REVIEW", 950_000)
    );
    assert!(current.version > f.initial.version);
    assert_eq!(ledger.execute(&old, false).unwrap(), Outcome::StaleState);
    assert_eq!(ledger.counts().unwrap(), (0, 0));
    let new_intent = f.issuer.approve("tx-refreshed", &current).unwrap();
    assert_eq!(
        ledger.execute(&new_intent, false).unwrap(),
        Outcome::Committed
    );
}

#[test]
fn wrong_issuer_and_changed_signed_fields_are_rejected() {
    let f = Fixture::new(950_000);
    let mut ledger = f.open();
    let foreign_issuer = ApprovalIssuer::from_seed(&[0x51; 32]);
    let foreign = foreign_issuer.approve(KEY, &f.initial).unwrap();
    assert_eq!(
        ledger.execute(&foreign, false).unwrap(),
        Outcome::InvalidIntent
    );

    let mut changed = f.issuer.approve(KEY, &f.initial).unwrap();
    changed.key = "tx-inv409-changed".into();
    assert_eq!(
        ledger.execute(&changed, false).unwrap(),
        Outcome::InvalidIntent
    );

    let mut shifted = f.issuer.approve(KEY, &f.initial).unwrap();
    shifted.version += 1;
    assert_eq!(
        ledger.execute(&shifted, false).unwrap(),
        Outcome::InvalidIntent
    );
    assert_eq!(ledger.counts().unwrap(), (0, 0));
}

#[test]
fn identical_key_for_a_different_signed_snapshot_cannot_claim_the_receipt() {
    let f = Fixture::new(950_000);
    let mut ledger = f.open();
    let old_snapshot = f.issuer.approve(KEY, &f.initial).unwrap();
    ledger.change_invoice("PENDING_REVIEW", 955_000).unwrap();
    let fresh = f.issuer.approve(KEY, &ledger.world().unwrap()).unwrap();
    assert_eq!(ledger.execute(&fresh, false).unwrap(), Outcome::Committed);
    assert_eq!(
        ledger.execute(&old_snapshot, false).unwrap(),
        Outcome::KeyConflict
    );
    assert_eq!(
        ledger.reconcile(&old_snapshot).unwrap(),
        Outcome::KeyConflict
    );
    assert_eq!(ledger.reconcile(&fresh).unwrap(), Outcome::Confirmed);
    assert_eq!(ledger.counts().unwrap(), (1, 1));
}

#[test]
fn lost_acknowledgement_is_confirmed_after_reopen_using_the_original_intent() {
    let f = Fixture::new(950_000);
    let intent = f.issuer.approve(KEY, &f.initial).unwrap();
    let unknown = f.issuer.approve("tx-not-submitted", &f.initial).unwrap();
    {
        let mut first = f.open();
        assert_eq!(first.execute(&intent, true).unwrap(), Outcome::Ambiguous);
    }
    let mut later = f.open();
    assert_eq!(later.reconcile(&unknown).unwrap(), Outcome::NoReceipt);
    assert_eq!(later.execute(&intent, false).unwrap(), Outcome::Ambiguous);
    assert_eq!(later.reconcile(&intent).unwrap(), Outcome::Confirmed);
    assert_eq!(later.counts().unwrap(), (1, 1));
}

#[test]
fn thirty_two_independent_connections_commit_once_at_the_barrier() {
    const WORKERS: usize = 32;
    let f = Fixture::new(950_000);
    let barrier = Arc::new(Barrier::new(WORKERS));
    let mut workers = Vec::with_capacity(WORKERS);
    for _ in 0..WORKERS {
        let barrier = Arc::clone(&barrier);
        let path = Fixture::file(&f.directory);
        let intent = f.issuer.approve(KEY, &f.initial).unwrap();
        workers.push(thread::spawn(move || {
            let ready = Ledger::open(&path);
            barrier.wait();
            let mut ledger = ready.unwrap();
            ledger.execute(&intent, false).unwrap()
        }));
    }
    let mut committed = 0;
    let mut ambiguous = 0;
    for worker in workers {
        match worker.join().unwrap() {
            Outcome::Committed => committed += 1,
            Outcome::Ambiguous => ambiguous += 1,
            other => panic!("unexpected concurrent result {other:?}"),
        }
    }
    assert_eq!((committed, ambiguous), (1, WORKERS - 1));
    let ledger = f.open();
    let same = f.issuer.approve(KEY, &f.initial).unwrap();
    assert_eq!(ledger.reconcile(&same).unwrap(), Outcome::Confirmed);
    assert_eq!(ledger.counts().unwrap(), (1, 1));
}

#[test]
fn equally_numbered_snapshots_with_different_amounts_require_fresh_evidence() {
    let f = Fixture::new(950_000);
    let mut ledger = f.open();
    let observed = World {
        cents: 951_000,
        ..f.initial.clone()
    };
    assert_eq!(observed.version, f.initial.version);
    assert_ne!(observed.digest(), f.initial.digest());
    let intent = f.issuer.approve(KEY, &observed).unwrap();
    assert_eq!(ledger.execute(&intent, false).unwrap(), Outcome::StaleState);
    assert_eq!(ledger.counts().unwrap(), (0, 0));
}

#[test]
fn disabled_scope_is_checked_independently_of_epoch_and_invoice_version() {
    let f = Fixture::with_scope(950_000, false);
    let mut ledger = f.open();
    let observed = World {
        enabled: true,
        ..f.initial.clone()
    };
    assert_eq!(observed.epoch, f.initial.epoch);
    assert_eq!(observed.digest(), f.initial.digest());
    let intent = f.issuer.approve(KEY, &observed).unwrap();
    assert_eq!(
        ledger.execute(&intent, false).unwrap(),
        Outcome::ScopeDenied
    );
    assert_eq!(ledger.counts().unwrap(), (0, 0));
}

#[test]
fn effect_storage_error_rolls_back_permit_before_a_clean_retry() {
    let f = Fixture::new(950_000);
    let intent = f.issuer.approve(KEY, &f.initial).unwrap();
    let db = rusqlite::Connection::open(Fixture::file(&f.directory)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER test_unavailable_storage BEFORE INSERT ON effects
         BEGIN SELECT RAISE(ABORT, 'test effect storage unavailable'); END;",
    )
    .unwrap();

    let mut ledger = f.open();
    let error = ledger.execute(&intent, false).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("test effect storage unavailable"),
        "unexpected storage error: {error}"
    );
    drop(ledger);
    let mut reopened = f.open();
    assert_eq!(reopened.counts().unwrap(), (0, 0));
    assert_eq!(reopened.world().unwrap(), f.initial);
    assert_eq!(reopened.reconcile(&intent).unwrap(), Outcome::NoReceipt);

    db.execute_batch("DROP TRIGGER test_unavailable_storage;")
        .unwrap();
    assert_eq!(
        reopened.execute(&intent, false).unwrap(),
        Outcome::Committed
    );
    assert_eq!(reopened.reconcile(&intent).unwrap(), Outcome::Confirmed);
    assert_eq!(reopened.counts().unwrap(), (1, 1));
}
