use poc012::history_gate::{evaluate, Checkpoint, Decision, HistorySource};
use poc012::metrology::{attribute, Sample, Window};
use poc012::{ApprovalIssuer, Ledger, Outcome, SignedIntent, World};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{env, error::Error, fs, io, path::Path, process::ExitCode};

type Run<T> = Result<T, Box<dyn Error>>;
const FIXTURE: &str = include_str!("../../fixtures/five-cycles.json");
const FIXTURE_PUBLIC_KEY: [u8; 32] = [
    11, 81, 58, 217, 180, 146, 64, 21, 202, 9, 2, 237, 7, 144, 68, 211, 172, 93, 190, 194, 48, 111,
    6, 148, 140, 16, 218, 142, 182, 227, 159, 45,
];
const TERMS: &str = "review pump pressure alarm";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    cycle: u32,
    now_ms: u64,
    candidate: String,
    reading: Sample,
    reviewed_explanation: bool,
    delayed: Option<Sample>,
    simulate_required_import_failure: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    schema: u32,
    windows: Vec<Window>,
    frames: Vec<Frame>,
}

fn check(ok: bool, message: &str) -> Run<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}
fn read<T: DeserializeOwned>(p: &Path) -> Run<T> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn save<T: Serialize>(p: &Path, data: &T) -> Run<()> {
    fs::write(p, serde_json::to_vec_pretty(data)?)?;
    Ok(())
}

struct Invoices {
    stale: Ledger,
    alternate: Ledger,
    approval: Option<SignedIntent>,
}

impl Invoices {
    fn new(base: &Path) -> Run<Self> {
        let w = World {
            version: 9,
            status: "DRAFT".into(),
            cents: 1_250_000,
            epoch: 42,
            enabled: true,
        };
        Ok(Self {
            stale: Ledger::create(&base.join("stale.sqlite"), &w, &FIXTURE_PUBLIC_KEY)?,
            alternate: Ledger::create(&base.join("lost_reply.sqlite"), &w, &FIXTURE_PUBLIC_KEY)?,
            approval: None,
        })
    }

    fn step(&mut self, n: u32, base: &Path, recorded: Option<&Path>) -> Run<Value> {
        match n {
            1 => Ok(json!({"tick":0,"initial":self.stale.world()?})),
            2 => {
                self.stale.change_invoice("PENDING_REVIEW", 950_000)?;
                self.alternate.change_invoice("PENDING_REVIEW", 950_000)?;
                let world = self.stale.world()?;
                let approval: SignedIntent = if let Some(dir) = recorded {
                    read(&dir.join("approval.json"))?
                } else {
                    ApprovalIssuer::from_seed(&[12; 32])
                        .approve("tx-inv409-v1", &world)
                        .map_err(io::Error::other)?
                };
                check(approval.verify(&FIXTURE_PUBLIC_KEY) && approval.key=="tx-inv409-v1"
                    && approval.invoice==poc012::INVOICE && approval.actor==poc012::ACTOR && approval.action==poc012::ACTION
                    && approval.state_digest==world.digest() && approval.epoch==world.epoch && approval.version==world.version,
                    "captured invoice approval differs from the observed state or registered issuer")?;
                let binding = format!(
                    "{:x}",
                    sha2::digest::Output::<Sha256>::from(approval.binding())
                );
                save(&base.join("approval.json"), &approval)?;
                self.approval = Some(approval);
                Ok(json!({"ticks":[1,2],"world":world,"approval_binding":binding}))
            }
            3 => {
                self.stale.change_authority(43, false)?;
                Ok(json!({"tick":3,"authority_epoch":self.stale.world()?.epoch}))
            }
            4 => {
                self.stale.change_invoice("HOLD", 1_420_000)?;
                Ok(json!({"tick":4,"world":self.stale.world()?}))
            }
            5 => {
                let approval = self.approval.as_ref().ok_or("missing original approval")?;
                let stale = self.stale.execute(approval, false)?;
                let lost = self.alternate.execute(approval, true)?;
                let snapshots = |dir: &Path| -> Run<_> {
                    let mut stale_db = Ledger::open_readonly(&dir.join("stale.sqlite"))?;
                    let mut paid_db = Ledger::open_readonly(&dir.join("lost_reply.sqlite"))?;
                    Ok((
                        stale_db.receipt_snapshot(approval)?,
                        paid_db.receipt_snapshot(approval)?,
                    ))
                };
                let (stale_snapshot, paid_snapshot) = snapshots(base)?;
                if let Some(original) = recorded {
                    let (original_stale, original_paid) = snapshots(original)?;
                    check(
                        original_stale == stale_snapshot,
                        "recorded stale ledger differs from replay",
                    )?;
                    check(
                        original_paid == paid_snapshot,
                        "recorded lost-reply ledger differs from replay",
                    )?;
                }
                let absent = stale_snapshot.receipt;
                let recovered = paid_snapshot.receipt;
                let stale_counts = stale_snapshot.counts;
                let paid_counts = paid_snapshot.counts;
                check(
                    stale == Outcome::StaleAuthority
                        && lost == Outcome::Ambiguous
                        && absent == Outcome::NoReceipt
                        && recovered == Outcome::Confirmed
                        && stale_counts == (0, 0)
                        && paid_counts == (1, 1),
                    "invoice acceptance differs from PoC012 contract",
                )?;
                Ok(
                    json!({"ticks":[5,6,7],"stale":format!("{stale:?}"),"stale_counts":stale_counts,
                    "stale_readback":format!("{absent:?}"),"lost":format!("{lost:?}"),"recovered":format!("{recovered:?}"),"paid_counts":paid_counts}),
                )
            }
            _ => Err("unknown invoice stage".into()),
        }
    }
}

fn source<'a>(p: &'a Path, checkpoint: Option<&'a Checkpoint>) -> HistorySource<'a> {
    match checkpoint {
        None => HistorySource::FirstRun,
        Some(c) => HistorySource::Required {
            path: p,
            checkpoint: c,
        },
    }
}

fn run(base: &Path, recorded: Option<&Path>) -> Run<()> {
    let inputs: Inputs = if let Some(old) = recorded {
        read(&old.join("inputs.json"))?
    } else {
        serde_json::from_str(FIXTURE)?
    };
    check(
        inputs.schema == 1 && inputs.frames.len() == 5 && inputs.windows.len() == 5,
        "expected five controller windows and five frames",
    )?;
    fs::create_dir(base)?;
    save(&base.join("inputs.json"), &inputs)?;
    let mut invoices = Invoices::new(base)?;
    let mut prior = None;
    let mut trace = String::new();
    for (i, frame) in inputs.frames.iter().enumerate() {
        let n = (i + 1) as u32;
        let window = &inputs.windows[i];
        check(
            frame.cycle == n
                && window.cycle == n
                && frame.now_ms >= window.start_ms
                && frame.now_ms < window.end_ms,
            "cycle or evaluation instant disagrees with controller window",
        )?;
        if i > 0 {
            check(
                inputs.windows[i - 1].end_ms <= window.start_ms,
                "controller windows must be ordered",
            )?;
        }
        let ev = attribute(&inputs.windows, frame.reading.clone())?;
        let prev_path = base.join(format!("history-{}.json", n - 1));
        let mut late = Value::Null;
        if let Some(raw) = &frame.delayed {
            check(
                raw.arrival_ms >= window.start_ms && raw.arrival_ms <= frame.now_ms,
                "late reading not delivered in this frame",
            )?;
            let old = attribute(&inputs.windows, raw.clone())?;
            let mut calls = 0;
            let (_, result) = evaluate(
                source(&prev_path, prior.as_ref()),
                n,
                &frame.candidate,
                &old,
                frame.now_ms,
                || calls += 1,
            )?;
            check(
                old.cycle < n && result == Decision::InsufficientEvidence && calls == 0,
                "late evidence must not initiate current review",
            )?;
            late = json!({"source_cycle":old.cycle,"arrival_cycle":n,"source_ms":raw.source_ms,"arrival_ms":raw.arrival_ms,
                "evidence_sha256":old.digest(),"decision":result,"proposal_calls":calls});
        }
        let mut fault = Value::Null;
        if frame.simulate_required_import_failure {
            let checkpoint = prior.as_ref().ok_or("fault requires prior history")?;
            let unavailable = base.join("unavailable-history.json");
            let mut calls = 0;
            let attempt = evaluate(
                HistorySource::Required {
                    path: &unavailable,
                    checkpoint,
                },
                n,
                &frame.candidate,
                &ev,
                frame.now_ms,
                || calls += 1,
            );
            check(
                attempt.is_err() && calls == 0 && !unavailable.exists(),
                "required import must stop before proposal",
            )?;
            fault = json!({"result":"RequiredHistoryUnavailable","proposal_calls":calls,"required_sha256":checkpoint.sha256});
        }
        let mut proposal = None;
        let (mut history, decision) = evaluate(
            source(&prev_path, prior.as_ref()),
            n,
            &frame.candidate,
            &ev,
            frame.now_ms,
            || {
                proposal = Some(
                    json!({"kind":"local_review_candidate","cycle":n,"evidence_sha256":ev.digest(),
                "absolute_residual_pa":ev.residual_pa(),"within_model_envelope":ev.usable(frame.now_ms)}),
                );
            },
        )?;
        let history_before = history.len();
        let context_bucket = history.records_in(&ev.sample.context);
        if frame.reviewed_explanation {
            check(
                decision == Decision::FreshEvaluation && frame.candidate == TERMS,
                "fixture review requires a new candidate for the recorded judgement",
            )?;
            history.record(&frame.candidate, ev.clone(), frame.now_ms)?;
        }
        let filename = format!("history-{n}.json");
        let checkpoint = history.checkpoint(&base.join(&filename), n)?;
        if let Some(old) = recorded {
            check(
                fs::read(old.join(&filename))? == fs::read(base.join(&filename))?,
                "recorded history snapshot differs",
            )?;
        }
        let frame_hash = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&("poc012.frame.v1", window, frame))?)
        );
        let event = json!({"cycle":n,"input_sha256":frame_hash,"measurement_sha256":ev.digest(),"context":ev.sample.context,
            "candidate":frame.candidate,"source_ms":ev.sample.source_ms,"arrival_ms":ev.sample.arrival_ms,
            "pressure_pa":ev.sample.pressure_pa,"absolute_residual_pa":ev.residual_pa(),
            "decision":decision,"proposal_calls":u8::from(proposal.is_some()),"proposal":proposal,
            "history_count_before":history_before,"context_bucket_before":context_bucket,"review_completed":frame.reviewed_explanation,"required_checkpoint":prior,"checkpoint":checkpoint,
            "late":late,"import_fault":fault,"invoice":invoices.step(n,base,recorded)?});
        trace.push_str(&serde_json::to_string(&event)?);
        trace.push('\n');
        prior = Some(checkpoint);
    }
    if let Some(old) = recorded {
        check(
            fs::read_to_string(old.join("trace.jsonl"))? == trace,
            "recorded five-cycle trace differs",
        )?;
    }
    fs::write(base.join("trace.jsonl"), trace.as_bytes())?;
    print!("{trace}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let result=match args.as_slice(){
        [op,path] if op=="run"=>run(Path::new(path),None),
        [op,original,path] if op=="replay"=>run(Path::new(path),Some(Path::new(original))),
        _=>Err("usage: poc012-cycles run <new-directory> | replay <recorded-directory> <new-directory>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
