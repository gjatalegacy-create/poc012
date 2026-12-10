use poc012::{ApprovalIssuer, Ledger, Outcome, SignedIntent, World, APPROVED_EPOCH, INVOICE};
use rusqlite::{params, Connection};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static SERIAL: AtomicUsize = AtomicUsize::new(0);
const OP: &str = "fixture-settlement";

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "poc012-receipt-{}-{nonce}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("test.sqlite")
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.file());
        let _ = fs::remove_dir(&self.0);
    }
}

fn snapshot() -> World {
    World {
        version: 10,
        status: "PENDING_REVIEW".into(),
        cents: 950_000,
        epoch: APPROVED_EPOCH,
        enabled: true,
    }
}

#[derive(Clone, Copy, Debug)]
enum HistoricalRow {
    Complete,
    Amount,
    Invoice,
    Revision,
    Epoch,
    Limits,
    PermitOnly,
    EffectOnly,
    BindingPair,
    Neither,
}

// Model historical material exactly as presented to the reader. Each case starts with a blank, disposable db.
fn write_historical_rows(
    path: &Path,
    issuer: &ApprovalIssuer,
    intent: &SignedIntent,
    variant: HistoricalRow,
) {
    let db = Connection::open(path).unwrap();
    db.execute_batch("CREATE TABLE issuer(singleton INTEGER PRIMARY KEY, public_key BLOB);
        CREATE TABLE world(singleton INTEGER PRIMARY KEY, version INTEGER, status TEXT, cents INTEGER, epoch INTEGER, enabled INTEGER);
        CREATE TABLE permits(op TEXT PRIMARY KEY,binding BLOB);
        CREATE TABLE effects(op TEXT PRIMARY KEY,binding BLOB,invoice TEXT, version INTEGER,cents INTEGER,epoch INTEGER);").unwrap();
    db.execute("INSERT INTO issuer VALUES(1,?1)", [issuer.public_key()])
        .unwrap();
    db.execute("INSERT INTO world VALUES(1,11,'PAID',950000,43,0)", [])
        .unwrap();
    let binding = intent.binding();
    if !matches!(variant, HistoricalRow::EffectOnly | HistoricalRow::Neither) {
        db.execute(
            "INSERT INTO permits VALUES(?1,?2)",
            params![OP, binding.as_slice()],
        )
        .unwrap();
    }
    if !matches!(variant, HistoricalRow::PermitOnly | HistoricalRow::Neither) {
        let invoice = if matches!(variant, HistoricalRow::Invoice) {
            "invoice:OTHER"
        } else {
            INVOICE
        };
        let version = if matches!(variant, HistoricalRow::Revision) {
            9
        } else {
            10
        };
        let epoch = if matches!(variant, HistoricalRow::Epoch) {
            43
        } else {
            APPROVED_EPOCH
        };
        let cents = match variant {
            HistoricalRow::Amount => 949_999,
            HistoricalRow::Limits => 1_000_001,
            _ => 950_000,
        };
        let effect = if matches!(variant, HistoricalRow::BindingPair) {
            [0xFF; 32]
        } else {
            binding
        };
        db.execute(
            "INSERT INTO effects VALUES(?1,?2,?3,?4,?5,?6)",
            params![OP, effect.as_slice(), invoice, version, cents, epoch],
        )
        .unwrap();
    }
}

#[test]
fn inconsistent_historical_rows_cannot_confirm_or_infer_absence() {
    let issuer = ApprovalIssuer::from_seed(&[41; 32]);
    let intent = issuer.approve(OP, &snapshot()).unwrap();
    let mut failures = Vec::new();
    for variant in [
        HistoricalRow::Amount,
        HistoricalRow::Invoice,
        HistoricalRow::Revision,
        HistoricalRow::Epoch,
        HistoricalRow::Limits,
        HistoricalRow::PermitOnly,
        HistoricalRow::EffectOnly,
        HistoricalRow::BindingPair,
    ] {
        let dir = Temp::new();
        let path = dir.file();
        write_historical_rows(&path, &issuer, &intent, variant);
        let reader = Ledger::open_readonly(&path).unwrap();
        let counts = reader.counts().unwrap();
        let read = reader.reconcile(&intent);
        drop(reader);
        let mut writer = Ledger::open(&path).unwrap();
        let execute = writer.execute(&intent, false);
        assert_eq!(writer.counts().unwrap(), counts);
        if !matches!(read, Ok(Outcome::InconsistentEvidence))
            || !matches!(execute, Ok(Outcome::InconsistentEvidence))
        {
            failures.push(format!(
                "{variant:?}: read={read:?}, duplicate execution={execute:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn readback_distinguishes_verified_historical_commit_from_absent_record() {
    let issuer = ApprovalIssuer::from_seed(&[41; 32]);
    let intent = issuer.approve(OP, &snapshot()).unwrap();
    for (variant, expected) in [
        (HistoricalRow::Complete, Outcome::Confirmed),
        (HistoricalRow::Neither, Outcome::NoReceipt),
    ] {
        let dir = Temp::new();
        write_historical_rows(&dir.file(), &issuer, &intent, variant);
        let reader = Ledger::open_readonly(&dir.file()).unwrap();
        let before = reader.counts().unwrap();
        assert_eq!(reader.reconcile(&intent).unwrap(), expected);
        assert_eq!(reader.counts().unwrap(), before);
    }
}

#[test]
fn authentic_history_remains_readable_after_scope_and_epoch_change() {
    let dir = Temp::new();
    let issuer = ApprovalIssuer::from_seed(&[41; 32]);
    let observed = snapshot();
    let intent = issuer.approve(OP, &observed).unwrap();
    let mut ledger = Ledger::create(&dir.file(), &observed, &issuer.public_key()).unwrap();
    assert_eq!(ledger.execute(&intent, true).unwrap(), Outcome::Ambiguous);
    ledger.change_authority(43, false).unwrap();
    drop(ledger);
    let reader = Ledger::open_readonly(&dir.file()).unwrap();
    assert_eq!(reader.reconcile(&intent).unwrap(), Outcome::Confirmed);
    assert_eq!(reader.counts().unwrap(), (1, 1));
}
