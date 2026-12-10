use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "poc012-five-cli-{}-{stamp}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn record(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_poc012-cycles"))
        .arg("run")
        .arg(path)
        .output()
        .unwrap()
}

fn replay(input: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_poc012-cycles"))
        .arg("replay")
        .arg(input)
        .arg(output)
        .output()
        .unwrap()
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn inventory(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(dir: &Path, root: &Path, map: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                visit(&path, root, map)
            } else {
                map.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut map = BTreeMap::new();
    visit(root, root, &mut map);
    map
}

fn is_digest(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
    })
}

#[test]
fn five_cycles_continue_one_history_and_replay_the_original_approval() {
    let scratch = Scratch::new();
    let original = scratch.0.join("original");
    let output = success(record(&original));
    let rows: Vec<Value> = String::from_utf8(output.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 5);
    let calls = [1, 0, 1, 1, 1];
    for (index, row) in rows.iter().enumerate() {
        let cycle = index + 1;
        assert_eq!(row["cycle"], cycle);
        assert_eq!(row["proposal_calls"], calls[index]);
        assert!(is_digest(&row["input_sha256"]));
        let checkpoint = &row["checkpoint"];
        assert_eq!(checkpoint["cycle"], cycle);
        assert!(checkpoint["count"].as_u64().is_some());
        let bytes = fs::read(original.join(format!("history-{cycle}.json"))).unwrap();
        assert_eq!(
            checkpoint["sha256"],
            format!("{:x}", Sha256::digest(&bytes))
        );
        if cycle == 2 {
            let reused = &row["decision"]["Reuse"];
            assert_eq!(reused["source_cycle"], 1);
            assert!(is_digest(&reused["evidence_sha256"]));
            assert!(is_digest(&reused["review_sha256"]));
        } else {
            assert_eq!(row["decision"], "FreshEvaluation");
        }
    }
    let late = &rows[3]["late"];
    assert_eq!(late["source_cycle"], 3);
    assert_eq!(late["arrival_cycle"], 4);
    assert_eq!(late["decision"], "InsufficientEvidence");
    assert_eq!(late["proposal_calls"], 0);
    assert_eq!(rows[4]["import_fault"]["proposal_calls"], 0);
    let invoice = &rows[4]["invoice"];
    assert_eq!(invoice["stale"], "StaleAuthority");
    assert_eq!(invoice["stale_counts"], serde_json::json!([0, 0]));
    assert_eq!(invoice["lost"], "Ambiguous");
    assert_eq!(invoice["recovered"], "Confirmed");
    assert_eq!(invoice["paid_counts"], serde_json::json!([1, 1]));

    let sealed = inventory(&original);
    let dest = scratch.0.join("replayed");
    assert_eq!(success(replay(&original, &dest)), output);
    for name in ["trace.jsonl", "approval.json"] {
        assert_eq!(
            fs::read(dest.join(name)).unwrap(),
            fs::read(original.join(name)).unwrap()
        );
    }
    // Cross-platform process stdout may encode newlines differently from the files.
    let trace = fs::read_to_string(original.join("trace.jsonl")).unwrap();
    let expected: Vec<Value> = trace
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(expected, rows);
    assert!(!record(&original).status.success());
    assert!(!replay(&original, &original).status.success());
    assert!(!replay(&original, &dest).status.success());
    assert_eq!(inventory(&original), sealed);
}

#[test]
fn replay_rejects_altered_checkpoint_sensor_input_and_approval() {
    let scratch = Scratch::new();
    let original = scratch.0.join("original");
    success(record(&original));
    let history = original.join("history-2.json");
    let history_bytes = fs::read(&history).unwrap();
    let mut whitespace = history_bytes.clone();
    whitespace.push(b' ');
    fs::write(&history, whitespace).unwrap();
    assert!(!replay(&original, &scratch.0.join("wrong-checkpoint"))
        .status
        .success());
    fs::remove_file(&history).unwrap();
    assert!(!replay(&original, &scratch.0.join("missing-checkpoint"))
        .status
        .success());
    fs::write(&history, &history_bytes).unwrap();

    let inputs = original.join("inputs.json");
    let inputs_bytes = fs::read(&inputs).unwrap();
    let mut body: Value = serde_json::from_slice(&inputs_bytes).unwrap();
    let observed = &mut body["frames"][0]["reading"]["pressure_pa"];
    *observed = Value::from(observed.as_i64().unwrap() + 1);
    fs::write(&inputs, serde_json::to_vec(&body).unwrap()).unwrap();
    assert!(!replay(&original, &scratch.0.join("changed-measurement"))
        .status
        .success());
    fs::write(&inputs, &inputs_bytes).unwrap();

    let approval = original.join("approval.json");
    let approval_bytes = fs::read(&approval).unwrap();
    let mut body: Value = serde_json::from_slice(&approval_bytes).unwrap();
    let first = &mut body["signature"][0];
    *first = Value::from(first.as_u64().unwrap() ^ 1);
    fs::write(&approval, serde_json::to_vec(&body).unwrap()).unwrap();
    assert!(!replay(&original, &scratch.0.join("bad-signature"))
        .status
        .success());
    fs::write(&approval, &approval_bytes).unwrap();
    success(replay(&original, &scratch.0.join("restored")));
}

#[test]
fn replay_requires_the_original_invoice_databases_and_their_receipts() {
    use poc012::{ApprovalIssuer, Ledger};
    let scratch = Scratch::new();
    let original = scratch.0.join("original");
    success(record(&original));
    let stale = original.join("stale.sqlite");
    let paid = original.join("lost_reply.sqlite");
    let stale_bytes = fs::read(&stale).unwrap();
    let paid_bytes = fs::read(&paid).unwrap();
    let mut unreported = Vec::new();
    let mut expect_failure = |case: &'static str| {
        let before = inventory(&original);
        let response = replay(&original, &scratch.0.join(case));
        assert_eq!(
            before,
            inventory(&original),
            "{case} modified source evidence"
        );
        if response.status.success() {
            unreported.push(case);
        }
    };
    for (name, path, bytes) in [
        ("missing-stale-db", &stale, &stale_bytes),
        ("missing-paid-db", &paid, &paid_bytes),
    ] {
        fs::remove_file(path).unwrap();
        expect_failure(name);
        fs::write(path, bytes).unwrap();
    }

    // The absence of an effect can still belong to a different invoice revision.
    let world = Ledger::open_readonly(&stale).unwrap().world().unwrap();
    Ledger::open(&stale)
        .unwrap()
        .change_invoice("HOLD", world.cents + 1)
        .unwrap();
    expect_failure("stale-world-differs");
    fs::write(&stale, &stale_bytes).unwrap();

    // The same empty result and invoice state must be owned by the trusted issuer.
    let other = ApprovalIssuer::from_seed(&[37; 32]);
    fs::remove_file(&stale).unwrap();
    drop(Ledger::create(&stale, &world, &other.public_key()).unwrap());
    expect_failure("unrelated-issuer");
    fs::write(&stale, &stale_bytes).unwrap();

    // Each leg needs its own durable outcome when the gateway reply is lost.
    fs::copy(&stale, &paid).unwrap();
    expect_failure("paid-receipt-absent");
    fs::write(&paid, &paid_bytes).unwrap();
    success(replay(&original, &scratch.0.join("restored")));
    assert!(unreported.is_empty(), "replay accepted {unreported:?}");
}
