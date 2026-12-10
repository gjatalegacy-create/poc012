use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn invoke(action: &str, directory: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_poc012"))
        .arg(action)
        .arg(directory)
        .output()
        .unwrap()
}

#[test]
fn fresh_process_recovers_and_two_clean_runs_replay_identically() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("poc012-replay-{}-{nonce}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut traces = Vec::new();
    for run in ["first", "second"] {
        let dir = root.join(run);
        let first = invoke("run", &dir);
        assert!(
            first.status.success(),
            "{}",
            String::from_utf8_lossy(&first.stderr)
        );
        assert!(
            !invoke("run", &dir).status.success(),
            "refuse to overwrite sealed demo data"
        );
        let recovered = invoke("recover", &dir);
        assert!(
            recovered.status.success(),
            "{}",
            String::from_utf8_lossy(&recovered.stderr)
        );
        let lines: Vec<serde_json::Value> = String::from_utf8(recovered.stdout.clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0]["data"]["outcome"], "NoReceipt");
        assert_eq!(lines[1]["data"]["outcome"], "Confirmed");
        assert_eq!(lines[1]["data"]["effects"], 1);
        traces.push((first.stdout, recovered.stdout));
    }
    assert_eq!(traces[0], traces[1]);
    fs::remove_dir_all(root).unwrap();
}
