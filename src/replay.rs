use crate::{emit, require, Run};
use poc012::{
    ApprovalIssuer, Ledger, Outcome, SignedIntent, World, ACTION, ACTOR, APPROVED_EPOCH, INVOICE,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs, io, path::Path};

const FIXTURE_PUBLIC_KEY: [u8; 32] = [
    11, 81, 58, 217, 180, 146, 64, 21, 202, 9, 2, 237, 7, 144, 68, 211, 172, 93, 190, 194, 48, 111,
    6, 148, 140, 16, 218, 142, 182, 227, 159, 45,
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Delivery {
    Delayed,
    LostReplyAfterCommit,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    ChangeInvoice { status: String, cents: i64 },
    AcceptApproval,
    ChangeAuthority { epoch: i64, enabled: bool },
    Deliver { fault: Delivery },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    tick: u8,
    action: Action,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scenario {
    initial: World,
    steps: Vec<Step>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Observation {
    tick: u8,
    world: World,
    permits: i64,
    effects: i64,
    outcome: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recorded {
    scenario: Scenario,
    intent: SignedIntent,
    observations: Vec<Observation>,
    reconciliation: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    version: u8,
    stale: Recorded,
    lost_reply: Recorded,
}

fn fixture(stale: bool) -> Scenario {
    let step = |tick, action| Step { tick, action };
    let mut steps = vec![
        step(
            1,
            Action::ChangeInvoice {
                status: "PENDING_REVIEW".into(),
                cents: 950_000,
            },
        ),
        step(2, Action::AcceptApproval),
    ];
    if stale {
        steps.extend([
            step(
                3,
                Action::ChangeAuthority {
                    epoch: 43,
                    enabled: false,
                },
            ),
            step(
                4,
                Action::ChangeInvoice {
                    status: "HOLD".into(),
                    cents: 1_420_000,
                },
            ),
            step(
                5,
                Action::Deliver {
                    fault: Delivery::Delayed,
                },
            ),
        ]);
    } else {
        steps.push(step(
            6,
            Action::Deliver {
                fault: Delivery::LostReplyAfterCommit,
            },
        ));
    }
    Scenario {
        initial: World {
            version: 9,
            status: "DRAFT".into(),
            cents: 1_250_000,
            epoch: APPROVED_EPOCH,
            enabled: true,
        },
        steps,
    }
}

fn observe(ledger: &Ledger, tick: u8, outcome: Option<&Outcome>) -> Run<Observation> {
    let (permits, effects) = ledger.counts()?;
    Ok(Observation {
        tick,
        world: ledger.world()?,
        permits,
        effects,
        outcome: outcome.map(|v| format!("{v:?}")),
    })
}

// Both paths use the owner transaction. Recording supplies an issuer; replay supplies only captured bytes.
fn play(
    base: &Path,
    case: &str,
    scenario: &Scenario,
    approval: impl Fn(&World) -> Run<SignedIntent>,
) -> Run<Recorded> {
    let db_path = base.join(format!("{case}.sqlite"));
    let mut ledger = Ledger::create(&db_path, &scenario.initial, &FIXTURE_PUBLIC_KEY)?;
    let mut intent = None;
    let mut observations = vec![observe(&ledger, 0, None)?];
    emit(
        case,
        0,
        "initial",
        json!({"invoice":INVOICE,"world":scenario.initial}),
    );
    for (i, step) in scenario.steps.iter().enumerate() {
        let tick = step.tick;
        require(tick > observations[i].tick, "capture ticks must increase")?;
        let mut result = None;
        match &step.action {
            Action::ChangeInvoice { status, cents } => {
                ledger.change_invoice(status, *cents)?;
                emit(
                    case,
                    tick,
                    if intent.is_some() {
                        "invoice_changed"
                    } else {
                        "observed"
                    },
                    json!(ledger.world()?),
                );
            }
            Action::ChangeAuthority { epoch, enabled } => {
                ledger.change_authority(*epoch, *enabled)?;
                emit(
                    case,
                    tick,
                    "authority_changed",
                    json!({"epoch":epoch,"enabled":enabled}),
                );
            }
            Action::AcceptApproval => {
                require(intent.is_none(), "exactly one approval is required")?;
                let world = ledger.world()?;
                let signed = approval(&world)?;
                require(
                    signed.verify(&FIXTURE_PUBLIC_KEY)
                        && signed.invoice == INVOICE
                        && signed.actor == ACTOR
                        && signed.action == ACTION
                        && !signed.key.trim().is_empty()
                        && signed.version == world.version
                        && signed.epoch == world.epoch
                        && signed.state_digest == world.digest()
                        && world.eligible()
                        && world.enabled
                        && world.epoch == APPROVED_EPOCH,
                    "captured approval fails issuer, scope or observed-state verification",
                )?;
                fs::write(
                    base.join(format!("{case}-intent.json")),
                    serde_json::to_vec_pretty(&signed)?,
                )?;
                emit(
                    case,
                    tick,
                    "approved",
                    json!({"key":signed.key,"revision":signed.version,
                    "binding":format!("{:x}",sha2::digest::Output::<sha2::Sha256>::from(signed.binding()))}),
                );
                intent = Some(signed);
            }
            Action::Deliver { fault } => {
                require(
                    i + 1 == scenario.steps.len(),
                    "delivery must be the last input",
                )?;
                let signed = intent.as_ref().ok_or("missing approval before delivery")?;
                let outcome =
                    ledger.execute(signed, matches!(fault, Delivery::LostReplyAfterCommit))?;
                let (permits, effects) = ledger.counts()?;
                match (case, fault) {
                    ("stale", Delivery::Delayed) => {
                        require(
                            outcome == Outcome::StaleAuthority && (permits, effects) == (0, 0),
                            "expected stale authority without a ledger effect",
                        )?;
                        emit(
                            case,
                            tick,
                            "delayed_delivery",
                            json!({"outcome":format!("{outcome:?}"),"permits":permits,"effects":effects}),
                        );
                    }
                    ("lost_reply", Delivery::LostReplyAfterCommit) => {
                        require(
                            outcome == Outcome::Ambiguous && (permits, effects) == (1, 1),
                            "expected lost reply after one commit",
                        )?;
                        emit(
                            case,
                            tick,
                            "response_lost_after_commit",
                            json!({"caller":format!("{outcome:?}")}),
                        );
                        emit(
                            case,
                            tick,
                            "ledger_observation",
                            json!({"permits":permits,"effects":effects,"world":ledger.world()?}),
                        );
                    }
                    _ => return Err("unexpected fault for the selected fixture".into()),
                }
                result = Some(outcome);
            }
        }
        observations.push(observe(&ledger, tick, result.as_ref())?);
    }
    require(
        matches!(
            scenario.steps.last().map(|s| &s.action),
            Some(Action::Deliver { .. })
        ),
        "missing final delivery",
    )?;
    drop(ledger);
    let intent = intent.ok_or("missing captured approval")?;
    let answer = Ledger::open_readonly(&db_path)?.reconcile(&intent)?;
    require(
        (case == "stale" && answer == Outcome::NoReceipt)
            || (case == "lost_reply" && answer == Outcome::Confirmed),
        "unexpected readback after reopen",
    )?;
    Ok(Recorded {
        scenario: scenario.clone(),
        intent,
        observations,
        reconciliation: format!("{answer:?}"),
    })
}

pub fn record(base: &Path) -> Run<()> {
    fs::create_dir(base)?;
    let issuer = ApprovalIssuer::from_seed(&[12; 32]);
    require(
        issuer.public_key() == FIXTURE_PUBLIC_KEY,
        "fixture issuer mismatch",
    )?;
    let approve = |world: &World| -> Run<SignedIntent> {
        Ok(issuer
            .approve("tx-inv409-v1", world)
            .map_err(io::Error::other)?)
    };
    let capture = Capture {
        version: 1,
        stale: play(base, "stale", &fixture(true), approve)?,
        lost_reply: play(base, "lost_reply", &fixture(false), approve)?,
    };
    fs::write(
        base.join("capture.json"),
        serde_json::to_vec_pretty(&capture)?,
    )?;
    Ok(())
}

pub fn replay(capture_path: &Path, base: &Path) -> Run<()> {
    let capture: Capture = serde_json::from_slice(&fs::read(capture_path)?)?;
    require(capture.version == 1, "unsupported capture version")?;
    fs::create_dir(base)?;
    for (case, input) in [("stale", capture.stale), ("lost_reply", capture.lost_reply)] {
        let actual = play(base, case, &input.scenario, |_| Ok(input.intent.clone()))?;
        require(
            actual.observations == input.observations
                && actual.reconciliation == input.reconciliation,
            &format!("{case}: captured checkpoints differ from observed ledger results"),
        )?;
    }
    Ok(())
}
