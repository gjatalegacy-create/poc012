use poc012::history_gate::{overlap, passes, tokens};
use serde_json::json;
use std::{collections::BTreeSet, hint::black_box, time::Instant};

const ENTRIES: usize = 100_000;
const ROUNDS: usize = 7;
type Terms = BTreeSet<String>;
type Counts = (usize, usize);

fn explicit_counts(a: &Terms, b: &Terms) -> Counts {
    (a.intersection(b).count(), a.union(b).count())
}

fn reference_verdict((intersection, union): Counts) -> bool {
    union != 0 && 20 * intersection > 17 * union
}

fn dataset() -> (Terms, Vec<Terms>) {
    let vocabulary: Vec<_> = (0..20).map(|i| format!("term{i:02}")).collect();
    let query = vocabulary.iter().cloned().collect();
    let mut rows = Vec::with_capacity(ENTRIES);
    for row in 0..ENTRIES {
        let common = (row * 17) % 21;
        let extras = (row / 21) % 4;
        let mut terms = Terms::new();
        for i in 0..common {
            terms.insert(vocabulary[(row + i) % vocabulary.len()].clone());
        }
        for i in 0..extras {
            terms.insert(format!("outside{row}-{i}"));
        }
        rows.push(terms);
    }
    (query, rows)
}

// Count crossings and accumulate both integer cardinalities so every score is observed.
fn scan(
    query: &Terms,
    rows: &[Terms],
    score: impl Fn(&Terms, &Terms) -> Counts,
    gate: impl Fn(Counts) -> bool,
) -> (usize, usize, usize) {
    let mut totals = (0, 0, 0);
    for row in rows {
        let pair = score(query, row);
        totals.0 += pair.0;
        totals.1 += pair.1;
        totals.2 += usize::from(gate(pair));
    }
    totals
}

fn timed<T>(f: impl FnOnce() -> T) -> (u64, T) {
    let start = Instant::now();
    let answer = black_box(f());
    (start.elapsed().as_nanos().try_into().unwrap(), answer)
}

fn median_ns(values: &[u64]) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted[sorted.len() / 2]
}

fn firmware_pair() -> Counts {
    // Separate illustrative input: fifteen identical words and one changed firmware label.
    let base = "pump pressure alarm observed during startup for the same asset controller cycle mode signal firmware";
    let alpha = tokens(&format!("{base} alpha"));
    let beta = tokens(&format!("{base} beta"));
    let score = overlap(&alpha, &beta);
    assert_eq!(score, (15, 17));
    assert_eq!(score, explicit_counts(&alpha, &beta));
    assert!(passes(score.0, score.1));
    score
}

fn main() {
    let firmware = firmware_pair();
    let (query, rows) = dataset();
    for (index, row) in rows.iter().enumerate() {
        let expected = explicit_counts(&query, row);
        let actual = overlap(&query, row);
        assert_eq!(actual, expected, "score at entry {index}");
        assert_eq!(
            passes(actual.0, actual.1),
            reference_verdict(expected),
            "verdict at entry {index}"
        );
    }
    let reference = || {
        scan(
            black_box(&query),
            black_box(&rows),
            explicit_counts,
            reference_verdict,
        )
    };
    let optimized = || {
        scan(black_box(&query), black_box(&rows), overlap, |(i, u)| {
            passes(i, u)
        })
    };
    let totals = black_box(reference());
    assert_eq!(black_box(optimized()), totals);
    let mut ref_ns = Vec::new();
    let mut opt_ns = Vec::new();
    for round in 0..ROUNDS {
        let (old, new) = if round % 2 == 0 {
            (timed(reference), timed(optimized))
        } else {
            let new = timed(optimized);
            (timed(reference), new)
        };
        assert_eq!(old.1, totals);
        assert_eq!(new.1, totals);
        ref_ns.push(old.0);
        opt_ns.push(new.0);
    }
    let ref_median = median_ns(&ref_ns);
    let opt_median = median_ns(&opt_ns);
    println!(
        "{}",
        json!({
            "experiment": "single_query_full_history_jaccard",
            "host_os": std::env::consts::OS, "host_arch": std::env::consts::ARCH,
            "debug_assertions": cfg!(debug_assertions),
            "history_entries": rows.len(), "exact_scores_verified": rows.len(), "verdicts_verified": rows.len(),
            "above_threshold": totals.2, "threshold": "J > 17/20",
            "warmup_scans_per_implementation": 1, "timed_scans_per_implementation": ROUNDS,
            "reference_scan_ns": ref_ns, "optimized_scan_ns": opt_ns,
            "reference_median_ns": ref_median, "optimized_median_ns": opt_median,
            "median_speed_ratio": ref_median as f64 / opt_median as f64,
            "illustrative_firmware_pair": {"intersection":firmware.0,"union":firmware.1}
        })
    );
}

#[test]
fn firmware_only_similarity_exceeds_the_strict_threshold() {
    firmware_pair();
    assert!(!passes(17, 20));
    assert!(!passes(0, 0));
}
