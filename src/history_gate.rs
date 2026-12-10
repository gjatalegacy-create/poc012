//! Scoped reuse of a previous human-reviewed synthetic judgement.
//! Reuse is a language/evidence outcome. Financial and physical actions have separate owners.
use crate::metrology::{Context, Evidence};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

const SCHEMA: u32 = 1;

pub fn tokens(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Jaccard numerator and denominator, with one intersection traversal.
pub fn overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> (usize, usize) {
    let intersection = a.intersection(b).count();
    (intersection, a.len() - intersection + b.len())
}

pub fn passes(intersection: usize, union: usize) -> bool {
    intersection <= union && 20 * intersection as u128 > 17 * union as u128
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub schema: u32,
    pub cycle: u32,
    pub count: usize,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewedDisposition {
    SyntheticExplanationAccepted,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    text: String,
    evidence: Evidence,
    reviewed_ms: u64,
    disposition: ReviewedDisposition,
}

impl Review {
    fn identity(&self, evidence_digest: &str) -> String {
        let mut hash = Sha256::new();
        let disposition: &[u8] = match self.disposition {
            ReviewedDisposition::SyntheticExplanationAccepted => b"synthetic_explanation_accepted",
        };
        for field in [
            b"poc012.review.v1".as_slice(),
            self.text.as_bytes(),
            disposition,
            evidence_digest.as_bytes(),
            &self.reviewed_ms.to_be_bytes(),
        ] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field);
        }
        format!("{:x}", hash.finalize())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema: u32,
    cycle: u32,
    records: Vec<Review>,
}

struct Indexed {
    review: Review,
    tokens: BTreeSet<String>,
    digest: String,
    review_id: String,
}

pub struct History {
    by_context: BTreeMap<Context, BTreeMap<String, Indexed>>,
}

impl History {
    pub fn empty() -> Self {
        Self {
            by_context: BTreeMap::new(),
        }
    }

    /// Explicit fixture judgement: a reviewer accepts the synthetic explanation for this sample.
    pub fn record(&mut self, text: &str, evidence: Evidence, now_ms: u64) -> Result<(), String> {
        if evidence.cycle == 0 || !evidence.usable(now_ms) {
            return Err("review requires consistent source evidence at review time".into());
        }
        let words = tokens(text);
        if words.is_empty() {
            return Err("review requires candidate terms".into());
        }
        let digest = evidence.digest();
        let bucket = self
            .by_context
            .entry(evidence.sample.context.clone())
            .or_default();
        let review = Review {
            text: text.into(),
            evidence,
            reviewed_ms: now_ms,
            disposition: ReviewedDisposition::SyntheticExplanationAccepted,
        };
        let review_id = review.identity(&digest);
        bucket.entry(review_id.clone()).or_insert_with(|| Indexed {
            review,
            review_id,
            tokens: words,
            digest,
        });
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.by_context.values().map(BTreeMap::len).sum()
    }

    pub fn records_in(&self, context: &Context) -> usize {
        self.by_context.get(context).map_or(0, BTreeMap::len)
    }

    pub fn is_empty(&self) -> bool {
        self.by_context.is_empty()
    }

    /// Publish the completed cycle's immutable document. The expected digest belongs to the caller.
    pub fn checkpoint(&self, path: &Path, cycle: u32) -> Result<Checkpoint, String> {
        if cycle == 0 {
            return Err("invalid checkpoint cycle".into());
        }
        let records: Vec<_> = self
            .by_context
            .values()
            .flat_map(BTreeMap::values)
            .map(|entry| entry.review.clone())
            .collect();
        if records.iter().any(|entry| entry.evidence.cycle > cycle) {
            return Err("checkpoint contains evidence from a later cycle".into());
        }
        let count = records.len();
        let snapshot = Snapshot {
            schema: SCHEMA,
            cycle,
            records,
        };
        let bytes = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
        let descriptor = Checkpoint {
            schema: SCHEMA,
            cycle,
            count,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        };

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(descriptor)
    }
}

pub enum HistorySource<'a> {
    FirstRun,
    Required {
        path: &'a Path,
        checkpoint: &'a Checkpoint,
    },
}

impl HistorySource<'_> {
    fn load(self, current: u32) -> Result<History, String> {
        let (path, expected) = match self {
            Self::FirstRun if current == 1 => return Ok(History::empty()),
            Self::FirstRun => return Err("first-run bootstrap is valid only for cycle 1".into()),
            Self::Required { path, checkpoint } => (path, checkpoint),
        };
        if expected.schema != SCHEMA
            || expected.cycle == 0
            || expected.cycle.checked_add(1) != Some(current)
        {
            return Err("required history has wrong schema or predecessor cycle".into());
        }
        let bytes = fs::read(path).map_err(|e| format!("required history unavailable: {e}"))?;
        if format!("{:x}", Sha256::digest(&bytes)) != expected.sha256 {
            return Err("required history digest mismatch".into());
        }
        let snapshot: Snapshot = serde_json::from_slice(&bytes)
            .map_err(|e| format!("required history cannot be decoded: {e}"))?;
        if snapshot.schema != SCHEMA
            || snapshot.cycle != expected.cycle
            || snapshot.records.len() != expected.count
        {
            return Err("required history metadata mismatch".into());
        }
        let mut history = History::empty();
        for record in snapshot.records {
            if record.evidence.cycle > expected.cycle {
                return Err("required history contains a future-cycle review".into());
            }
            history.record(&record.text, record.evidence, record.reviewed_ms)?;
        }
        if history.len() != expected.count {
            return Err("required history contains duplicate reviews".into());
        }
        Ok(history)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    FreshEvaluation,
    Reuse {
        source_cycle: u32,
        evidence_sha256: String,
        review_sha256: String,
        disposition: ReviewedDisposition,
    },
    InsufficientEvidence,
}

struct Match<'a> {
    index: &'a Indexed,
    intersection: usize,
    union: usize,
}

impl Match<'_> {
    fn rank(&self, other: &Self) -> Ordering {
        (self.intersection as u128 * other.union as u128)
            .cmp(&(other.intersection as u128 * self.union as u128))
            .then_with(|| {
                self.index
                    .review
                    .evidence
                    .cycle
                    .cmp(&other.index.review.evidence.cycle)
            })
            .then_with(|| {
                self.index
                    .review
                    .reviewed_ms
                    .cmp(&other.index.review.reviewed_ms)
            })
            .then_with(|| Reverse(&self.index.review_id).cmp(&Reverse(&other.index.review_id)))
    }
}

/// Both fresh PRO calls and history reuse pass through this single entry point.
pub fn evaluate(
    source: HistorySource<'_>,
    cycle: u32,
    text: &str,
    evidence: &Evidence,
    now_ms: u64,
    activate: impl FnOnce(),
) -> Result<(History, Decision), String> {
    let history = source.load(cycle)?;
    let candidate = tokens(text);
    if candidate.is_empty()
        || evidence.cycle != cycle
        || !(evidence.window.start_ms..evidence.window.end_ms).contains(&now_ms)
        || !evidence.observed(now_ms)
    {
        return Ok((history, Decision::InsufficientEvidence));
    }
    if evidence.usable(now_ms) {
        let best = history
            .by_context
            .get(&evidence.sample.context)
            .into_iter()
            .flat_map(BTreeMap::values)
            .filter(|r| {
                r.review.evidence.cycle < cycle
                    && r.review.reviewed_ms <= now_ms
                    && r.review.evidence.usable(now_ms)
            })
            .filter_map(|index| {
                let (intersection, union) = overlap(&candidate, &index.tokens);
                passes(intersection, union).then_some(Match {
                    index,
                    intersection,
                    union,
                })
            })
            .max_by(|a, b| a.rank(b));
        if let Some(found) = best {
            let decision = Decision::Reuse {
                source_cycle: found.index.review.evidence.cycle,
                evidence_sha256: found.index.digest.clone(),
                review_sha256: found.index.review_id.clone(),
                disposition: found.index.review.disposition,
            };
            return Ok((history, decision));
        }
    }
    activate();
    Ok((history, Decision::FreshEvaluation))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrology::{attribute, expected_pa, Mode, Sample, Window};
    use std::{
        cell::Cell,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering as AtomicOrder},
    };

    fn ctx(asset: &str, mode: Mode, revision: &str) -> Context {
        Context {
            asset: asset.into(),
            mode,
            revision: revision.into(),
        }
    }

    fn observation(cycle: u32, at: u64, context: Context) -> Evidence {
        let window = Window {
            cycle,
            start_ms: at,
            end_ms: at + 100,
            mode_since_ms: at,
            context: context.clone(),
        };
        let sample = Sample {
            context: context.clone(),
            controller_cycle: Some(cycle),
            source_ms: at + 5,
            arrival_ms: at + 10,
            pressure_pa: expected_pa(context.mode, 5),
            reliable: true,
            aligned: true,
        };
        attribute(&[window], sample).unwrap()
    }

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "poc012-history-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                SEQ.fetch_add(1, AtomicOrder::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn required<'a>(path: &'a Path, checkpoint: &'a Checkpoint) -> HistorySource<'a> {
        HistorySource::Required { path, checkpoint }
    }

    #[test]
    fn history_preconditions_are_checked_before_any_fresh_pro_callback() {
        let dir = Scratch::new();
        let file = dir.0.join("snapshot.json");
        let cx = ctx("P", Mode::Startup, "alpha");
        let current = observation(2, 100, cx.clone());
        let count = Cell::new(0);
        let call = || count.set(count.get() + 1);
        let result = evaluate(
            HistorySource::FirstRun,
            1,
            "low pressure",
            &observation(1, 0, cx),
            15,
            call,
        )
        .unwrap();
        assert_eq!(result.1, Decision::FreshEvaluation);
        assert_eq!(count.replace(0), 1);
        let cp = result.0.checkpoint(&file, 1).unwrap();
        assert_eq!(cp.count, 0);
        assert_eq!(
            evaluate(required(&file, &cp), 2, "low pressure", &current, 120, call)
                .unwrap()
                .1,
            Decision::FreshEvaluation
        );
        assert_eq!(count.replace(0), 1);

        assert!(evaluate(
            HistorySource::FirstRun,
            2,
            "low pressure",
            &current,
            120,
            call
        )
        .is_err());
        assert!(evaluate(
            required(&dir.0.join("missing"), &cp),
            2,
            "low pressure",
            &current,
            120,
            call
        )
        .is_err());
        for bad in [
            Checkpoint {
                count: 1,
                ..cp.clone()
            },
            Checkpoint {
                cycle: 8,
                ..cp.clone()
            },
            Checkpoint {
                schema: 2,
                ..cp.clone()
            },
        ] {
            assert!(evaluate(
                required(&file, &bad),
                2,
                "low pressure",
                &current,
                120,
                call
            )
            .is_err());
        }
        // Re-publishing over the sealed file is refused. A different file's digest is rejected.
        assert!(History::empty().checkpoint(&file, 1).is_err());
        let mut changed = fs::read(&file).unwrap();
        changed.push(b' ');
        fs::write(&file, &changed).unwrap();
        assert!(evaluate(required(&file, &cp), 2, "low pressure", &current, 120, call).is_err());
        fs::write(&file, b"unreadable-document").unwrap();
        let located = Checkpoint {
            sha256: format!("{:x}", Sha256::digest(b"unreadable-document")),
            ..cp
        };
        assert!(evaluate(
            required(&file, &located),
            2,
            "low pressure",
            &current,
            120,
            call
        )
        .is_err());
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn same_words_require_separate_scope_freshness_and_process_checks() {
        let dir = Scratch::new();
        let path = dir.0.join("one.json");
        let cx = ctx("P", Mode::Startup, "alpha");
        let past = observation(1, 0, cx.clone());
        let mut hist = History::empty();
        hist.record("low pressure", past.clone(), 12).unwrap();
        let cp = hist.checkpoint(&path, 1).unwrap();
        let count = Cell::new(0);
        let gate = |e: &Evidence, t| {
            evaluate(required(&path, &cp), 2, "low pressure", e, t, || {
                count.set(count.get() + 1)
            })
            .unwrap()
            .1
        };
        let current = observation(2, 100, cx.clone());
        match gate(&current, 115) {
            Decision::Reuse {
                source_cycle,
                evidence_sha256,
                review_sha256,
                disposition,
            } => {
                assert_eq!(source_cycle, 1);
                assert_eq!(evidence_sha256, past.digest());
                assert_eq!(review_sha256.len(), 64);
                assert_ne!(evidence_sha256, review_sha256);
                assert_eq!(
                    disposition,
                    ReviewedDisposition::SyntheticExplanationAccepted
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(count.get(), 0);
        for context in [
            ctx("P", Mode::Steady, "alpha"),
            ctx("P", Mode::Startup, "beta"),
            ctx("Q", Mode::Startup, "alpha"),
        ] {
            assert_eq!(
                gate(&observation(2, 100, context), 115),
                Decision::FreshEvaluation
            );
        }
        assert_eq!(count.replace(0), 3);
        let mut anomaly = current.clone();
        anomaly.sample.pressure_pa = -1;
        assert!(anomaly.observed(115));
        assert!(!anomaly.usable(115));
        assert_eq!(gate(&anomaly, 115), Decision::FreshEvaluation);
        assert_eq!(
            gate(&observation(2, 300, cx), 315),
            Decision::FreshEvaluation,
            "expired historical read must not be reused"
        );
        assert_eq!(count.replace(0), 2);
        let mut unreliable = current.clone();
        unreliable.sample.reliable = false;
        assert_eq!(gate(&unreliable, 115), Decision::InsufficientEvidence);
        assert_eq!(gate(&past, 115), Decision::InsufficientEvidence);
        assert_eq!(gate(&current, 105), Decision::InsufficientEvidence);
        assert_eq!(gate(&current, 200), Decision::InsufficientEvidence); // Fresh sample, but the declared controller cycle has ended.
        assert_eq!(gate(&current, 500), Decision::InsufficientEvidence);
        assert_eq!(count.get(), 0);
    }

    #[test]
    fn exact_score_and_review_identity_respect_the_source_contract() {
        let a = tokens("a b c d e f g h i j k l m n o alpha");
        let b = tokens("a b c d e f g h i j k l m n o beta");
        assert_eq!(overlap(&a, &b), (15, 17));
        assert!(passes(15, 17));
        assert!(!passes(17, 20));
        assert!(!passes(0, 0));
        assert!(!passes(0, 4));
        assert_eq!(tokens("Pressure, PRESSURE"), tokens("pressure"));
        let evidence = observation(1, 0, ctx("P", Mode::Startup, "alpha"));
        let review = Review {
            text: "low pressure".into(),
            evidence: evidence.clone(),
            reviewed_ms: 15,
            disposition: ReviewedDisposition::SyntheticExplanationAccepted,
        };
        let base = review.identity(&evidence.digest());
        assert_ne!(
            base,
            Review {
                text: "Pressure low".into(),
                ..review.clone()
            }
            .identity(&evidence.digest())
        );
        assert_ne!(
            base,
            Review {
                reviewed_ms: 16,
                ..review.clone()
            }
            .identity(&evidence.digest())
        );
        let other = observation(1, 0, ctx("Q", Mode::Startup, "alpha"));
        assert_ne!(base, review.identity(&other.digest()));
        let json = serde_json::to_value(review).unwrap();
        assert_eq!(json["disposition"], "synthetic_explanation_accepted");
    }
}
