mod replay;
use poc012::{Ledger, Outcome, SignedIntent};
use serde_json::{json, Value};
use std::{env, error::Error, fs, io, path::Path, process::ExitCode};

type Run<T> = Result<T, Box<dyn Error>>;

fn emit(case: &str, tick: u8, event: &str, data: Value) {
    println!(
        "{}",
        json!({"case":case,"tick":tick,"event":event,"data":data})
    );
}

fn require(ok: bool, message: &str) -> Run<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}

fn recover(base: &Path) -> Run<()> {
    for (case, expected, counts) in [
        ("stale", Outcome::NoReceipt, (0, 0)),
        ("lost_reply", Outcome::Confirmed, (1, 1)),
    ] {
        let ledger = Ledger::open_readonly(&base.join(format!("{case}.sqlite")))?;
        let approval: SignedIntent =
            serde_json::from_slice(&fs::read(base.join(format!("{case}-intent.json")))?)?;
        let actual = ledger.reconcile(&approval)?;
        let (permits, effects) = ledger.counts()?;
        require(
            actual == expected && (permits, effects) == counts,
            "persisted evidence differs from expected scenario",
        )?;
        emit(
            case,
            7,
            "read_only_reconciliation",
            json!({"outcome":format!("{actual:?}"),"permits":permits,"effects":effects}),
        );
    }
    Ok(())
}

fn cli() -> Run<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [op, path] if op == "run" => replay::record(Path::new(path)),
        [op, path] if op == "recover" => recover(Path::new(path)),
        [op, capture, path] if op == "replay" => replay::replay(Path::new(capture), Path::new(path)),
        _ => Err("usage: poc012 run <new-directory> | recover <existing-directory> | replay <capture.json> <new-directory>".into()),
    }
}

fn main() -> ExitCode {
    match cli() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
