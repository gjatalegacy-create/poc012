use poc012::{ApprovalIssuer, Ledger, Outcome, SignedIntent, World};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD_FLAG: &str = "POC012_TEST_STOP_AT";

fn child_boundary(base: &Path, stage: &str) {
    let intent: SignedIntent =
        serde_json::from_slice(&fs::read(base.join("approval.json")).unwrap()).unwrap();
    let mut owner = Ledger::open(&base.join("ledger.db")).unwrap();
    if stage == "after_commit" {
        assert_eq!(owner.execute(&intent, true).unwrap(), Outcome::Ambiguous);
    }
    // Separate test observer. No application acknowledgement reaches the caller.
    fs::write(base.join("observer-ready"), b"ready").unwrap();
    loop {
        thread::park();
    }
}

#[test]
fn same_missing_acknowledgement_has_two_distinct_durable_outcomes() {
    if let Ok(stage) = std::env::var(CHILD_FLAG) {
        let base = std::env::var_os("POC012_TEST_DIRECTORY").unwrap();
        return child_boundary(Path::new(&base), &stage);
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let issuer = ApprovalIssuer::from_seed(&[23; 32]);
    let observed = World {
        version: 10,
        status: "PENDING_REVIEW".into(),
        cents: 950_000,
        epoch: 42,
        enabled: true,
    };
    let intent = issuer.approve("stopped", &observed).unwrap();
    for (stage, expected, n) in [
        ("before_delivery", Outcome::NoReceipt, 0),
        ("after_commit", Outcome::Confirmed, 1),
    ] {
        let root = std::env::temp_dir().join(format!(
            "poc012-stop-{}-{stamp}-{stage}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let db = root.join("ledger.db");
        drop(Ledger::create(&db, &observed, &issuer.public_key()).unwrap());
        fs::write(
            root.join("approval.json"),
            serde_json::to_vec(&intent).unwrap(),
        )
        .unwrap();
        let mut process = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "same_missing_acknowledgement_has_two_distinct_durable_outcomes",
            ])
            .env(CHILD_FLAG, stage)
            .env("POC012_TEST_DIRECTORY", &root)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let ready = root.join("observer-ready");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ready.exists() && Instant::now() < deadline && process.try_wait().unwrap().is_none()
        {
            thread::sleep(Duration::from_millis(10));
        }
        if process.try_wait().unwrap().is_none() {
            process.kill().unwrap();
        }
        let status = process.wait().unwrap();
        assert!(
            ready.exists() && !status.success(),
            "child must stop at the requested boundary"
        );
        let reopened = Ledger::open_readonly(&db).unwrap();
        assert_eq!(reopened.reconcile(&intent).unwrap(), expected);
        assert_eq!(reopened.counts().unwrap(), (n, n));
        drop(reopened);
        fs::remove_dir_all(root).unwrap();
    }
}
