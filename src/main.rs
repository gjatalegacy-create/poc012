use poc012::{ApprovalIssuer, Ledger, Outcome, SignedIntent, World, APPROVED_EPOCH, INVOICE};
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

fn issue(base: &Path, case: &str) -> Run<(Ledger, SignedIntent)> {
    // Public fixture key only, so two clean runs produce identical signatures and traces.
    let issuer = ApprovalIssuer::from_seed(&[12; 32]);
    let initial = World {
        version: 9,
        status: "DRAFT".into(),
        cents: 1_250_000,
        epoch: APPROVED_EPOCH,
        enabled: true,
    };
    let mut ledger = Ledger::create(
        &base.join(format!("{case}.sqlite")),
        &initial,
        &issuer.public_key(),
    )?;
    emit(
        case,
        0,
        "initial",
        json!({"invoice":INVOICE,"world":initial}),
    );
    ledger.change_invoice("PENDING_REVIEW", 950_000)?;
    let observed = ledger.world()?;
    emit(case, 1, "observed", json!(observed));
    let intent = issuer
        .approve("tx-inv409-v1", &observed)
        .map_err(io::Error::other)?;
    fs::write(
        base.join(format!("{case}-intent.json")),
        serde_json::to_vec_pretty(&intent)?,
    )?;
    emit(
        case,
        2,
        "approved",
        json!({"key":intent.key,"revision":intent.version,"binding":format!("{:x}",sha2::digest::Output::<sha2::Sha256>::from(intent.binding()))}),
    );
    Ok((ledger, intent))
}

fn run(base: &Path) -> Run<()> {
    fs::create_dir(base)?;
    let (mut stale, approval) = issue(base, "stale")?;
    stale.change_authority(43, false)?;
    emit(
        "stale",
        3,
        "authority_changed",
        json!({"epoch":43,"enabled":false}),
    );
    stale.change_invoice("HOLD", 1_420_000)?;
    emit("stale", 4, "invoice_changed", json!(stale.world()?));
    let denied = stale.execute(&approval, false)?;
    require(
        denied == Outcome::StaleAuthority && stale.counts()? == (0, 0),
        "revoked approval must have zero effects",
    )?;
    emit(
        "stale",
        5,
        "delayed_delivery",
        json!({"outcome":format!("{denied:?}"),"permits":0,"effects":0}),
    );

    let (mut live, approval) = issue(base, "lost_reply")?;
    let lost = live.execute(&approval, true)?;
    require(
        lost == Outcome::Ambiguous && live.counts()? == (1, 1),
        "lost response must leave a single committed record",
    )?;
    emit(
        "lost_reply",
        6,
        "response_lost_after_commit",
        json!({"caller":format!("{lost:?}")}),
    );
    let (permits, effects) = live.counts()?;
    emit(
        "lost_reply",
        6,
        "ledger_observation",
        json!({"permits":permits,"effects":effects,"world":live.world()?}),
    );
    Ok(())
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
        [op, path] if op == "run" => run(Path::new(path)),
        [op, path] if op == "recover" => recover(Path::new(path)),
        _ => Err("usage: poc012 run <new-directory> | poc012 recover <existing-directory>".into()),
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
