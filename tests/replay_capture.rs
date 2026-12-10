use poc012::{ApprovalIssuer, World};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("poc012-capture-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn record(&self) -> Value {
        let base = self.0.join("record");
        let output = Command::new(env!("CARGO_BIN_EXE_poc012"))
            .arg("run")
            .arg(&base)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&fs::read(base.join("capture.json")).unwrap()).unwrap()
    }

    fn replay(&self, capture: &Value, destination: &Path) -> std::process::Output {
        let path = self.0.join("input.json");
        fs::write(&path, serde_json::to_vec_pretty(capture).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_poc012"))
            .arg("replay")
            .arg(path)
            .arg(destination)
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn replay_uses_the_supplied_valid_approval_and_refuses_existing_destinations() {
    let fixture = Fixture::new();
    let mut capture = fixture.record();
    let snapshot: World =
        serde_json::from_value(capture["stale"]["observations"][1]["world"].clone()).unwrap();
    let signed = ApprovalIssuer::from_seed(&[12; 32])
        .approve("another-signed-operation", &snapshot)
        .unwrap();
    capture["stale"]["intent"] = serde_json::to_value(&signed).unwrap();
    let dest = fixture.0.join("new");
    let result = fixture.replay(&capture, &dest);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let persisted: Value =
        serde_json::from_slice(&fs::read(dest.join("stale-intent.json")).unwrap()).unwrap();
    assert_eq!(persisted, capture["stale"]["intent"]);
    assert!(!fixture.replay(&capture, &dest).status.success());
}

#[test]
fn replay_rejects_changed_external_input_invalid_signature_and_false_receipt_checkpoint() {
    let fixture = Fixture::new();
    let original = fixture.record();
    let mut changed_input = original.clone();
    changed_input["stale"]["scenario"]["steps"][3]["action"]["cents"] = 1_420_001.into();
    let mut bad_signature = original.clone();
    let first = bad_signature["stale"]["intent"]["signature"][0]
        .as_u64()
        .unwrap();
    bad_signature["stale"]["intent"]["signature"][0] = (first ^ 1).into();
    let mut bad_checkpoint = original.clone();
    bad_checkpoint["lost_reply"]["reconciliation"] = "NoReceipt".into();
    let mut wrong_count = original.clone();
    wrong_count["lost_reply"]["observations"][3]["effects"] = 0.into();
    let mut wrong_order = original.clone();
    wrong_order["stale"]["scenario"]["steps"][1]["tick"] = 1.into();
    for (i, (capture, message)) in [
        (changed_input, "checkpoints differ"),
        (bad_signature, "approval fails"),
        (bad_checkpoint, "checkpoints differ"),
        (wrong_count, "checkpoints differ"),
        (wrong_order, "ticks must increase"),
    ]
    .into_iter()
    .enumerate()
    {
        let result = fixture.replay(&capture, &fixture.0.join(format!("changed-{i}")));
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
