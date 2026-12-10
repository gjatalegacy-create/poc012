//! Exhaustive oracle for one invoice and five labelled events. Time is the event index.
use poc012::{ApprovalIssuer, Ledger, Outcome, World};
use serde_json::json;
use std::{error::Error, path::Path};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Revoke,
    Edit,
    DeliverA,
    DeliverB,
    Read,
}

fn permutations(seq: &mut [Step; 5], depth: usize, visit: &mut impl FnMut(&[Step; 5])) {
    if depth == seq.len() {
        visit(seq);
        return;
    }
    for i in depth..seq.len() {
        seq.swap(depth, i);
        permutations(seq, depth + 1, visit);
        seq.swap(depth, i);
    }
}

#[derive(Default)]
struct Totals {
    histories: usize,
    transitions: usize,
    paid: usize,
}

// Predict solely from the ordering of events, independently of the runtime's decision code.
fn one(order: &[Step; 5], lost_mask: u8, totals: &mut Totals) -> Result<(), Box<dyn Error>> {
    let issuer = ApprovalIssuer::from_seed(&[23; 32]);
    let initial = World {
        version: 10,
        status: "PENDING_REVIEW".into(),
        cents: 950_000,
        epoch: 42,
        enabled: true,
    };
    let proposal = issuer.approve("model", &initial)?;
    let mut ledger = Ledger::create(Path::new(":memory:"), &initial, &issuer.public_key())?;
    let position = |step| order.iter().position(|&s| s == step).unwrap();
    let revoke = position(Step::Revoke);
    let edit = position(Step::Edit);
    let first = position(Step::DeliverA).min(position(Step::DeliverB));
    let commit_possible = first < revoke && first < edit;
    for (t, step) in order.iter().enumerate() {
        let already = commit_possible && first < t;
        match step {
            Step::Revoke => ledger.change_authority(43, false)?,
            Step::Edit => {
                // PAID is terminal in the mock. An edit ordered after payment is refused.
                assert_eq!(ledger.change_invoice("HOLD", 1_420_000).is_ok(), !already);
            }
            Step::Read => {
                let expected = if already {
                    Outcome::Confirmed
                } else {
                    Outcome::NoReceipt
                };
                assert_eq!(ledger.reconcile(&proposal)?, expected, "{order:?} at {t}");
            }
            Step::DeliverA | Step::DeliverB => {
                let mask = if *step == Step::DeliverA { 1 } else { 2 };
                let lost = lost_mask & mask != 0;
                let expected = if already {
                    Outcome::Ambiguous
                } else if revoke < t {
                    Outcome::StaleAuthority
                } else if edit < t {
                    Outcome::StaleState
                } else if lost {
                    Outcome::Ambiguous
                } else {
                    Outcome::Committed
                };
                assert_eq!(
                    ledger.execute(&proposal, lost)?,
                    expected,
                    "{order:?}, loss mask {lost_mask} at {t}"
                );
            }
        }
        let paid = commit_possible && first <= t;
        let expected_count = i64::from(paid);
        assert_eq!(
            ledger.counts()?,
            (expected_count, expected_count),
            "{order:?} at {t}"
        );
        let world = ledger.world()?;
        assert_eq!(world.status == "PAID", paid);
        let edited = edit <= t && !(commit_possible && first < edit);
        assert_eq!(world.cents, if edited { 1_420_000 } else { 950_000 });
        assert_eq!(world.version, 10 + i64::from(edited) + expected_count);
        assert_eq!(world.epoch, if revoke <= t { 43 } else { 42 });
        assert_eq!(world.enabled, revoke > t);
        totals.transitions += 1;
    }
    totals.histories += 1;
    totals.paid += usize::from(commit_possible);
    Ok(())
}

fn check() -> Totals {
    let mut totals = Totals::default();
    let mut events = [
        Step::Revoke,
        Step::Edit,
        Step::DeliverA,
        Step::DeliverB,
        Step::Read,
    ];
    permutations(&mut events, 0, &mut |order| {
        for loss in 0..4 {
            one(order, loss, &mut totals).unwrap();
        }
    });
    assert_eq!(
        (totals.histories, totals.transitions, totals.paid),
        (480, 2400, 240)
    );
    totals
}

fn main() {
    let t = check();
    println!(
        "{}",
        json!({"model":"one_invoice_five_events_v1","event_orders":120,"loss_masks":4,"histories":t.histories,"transitions":t.transitions,"one_effect":t.paid,"zero_effects":t.histories-t.paid})
    );
}

#[test]
fn all_event_orders_and_delivery_acknowledgements_agree_with_the_oracle() {
    check();
}
