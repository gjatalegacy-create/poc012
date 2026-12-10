//! Synthetic controller timeline and pressure reference for the local experiment.
//! Timestamps use milliseconds, pressure uses pascals. A controller-reported
//! mode onset can span several consecutive windows.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_AGE_MS: u64 = 250;
pub const TOLERANCE_PA: u64 = 100;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Startup,
    Steady,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub asset: String,
    pub mode: Mode,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub cycle: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub mode_since_ms: u64,
    pub context: Context,
}

impl Window {
    fn contains(&self, time: u64) -> bool {
        self.start_ms <= time && time < self.end_ms
    }

    fn well_formed(&self) -> bool {
        !self.context.asset.trim().is_empty()
            && !self.context.revision.trim().is_empty()
            && self.mode_since_ms <= self.start_ms
            && self.start_ms < self.end_ms
    }

    fn accepts(&self, sample: &Sample) -> bool {
        self.well_formed()
            && sample.context == self.context
            && sample.arrival_ms >= self.start_ms
            && sample.controller_cycle.is_none_or(|id| id == self.cycle)
            && if sample.aligned {
                self.contains(sample.source_ms) && sample.source_ms <= sample.arrival_ms
            } else {
                // A trusted controller ID can tag a record for audit even with
                // incomparable clocks. Freshness and the residual remain unknown.
                sample.controller_cycle.is_some()
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub context: Context,
    pub controller_cycle: Option<u32>,
    pub source_ms: u64,
    pub arrival_ms: u64,
    pub pressure_pa: i64,
    pub reliable: bool,
    pub aligned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub cycle: u32,
    pub sample: Sample,
    pub window: Window,
}

/// A ramp of 1 Pa/ms saturating after 1000 ms, or a constant steady reference.
/// Values belong to this fixture and are measured from mode onset.
pub fn expected_pa(mode: Mode, elapsed_ms: u64) -> i64 {
    match mode {
        Mode::Startup => 1_000 + elapsed_ms.min(1_000) as i64,
        Mode::Steady => 6_000,
    }
}

pub fn attribute(windows: &[Window], sample: Sample) -> Result<Evidence, &'static str> {
    if sample.controller_cycle.is_none() && !sample.aligned {
        return Err("timestamp-only attribution needs an aligned source clock");
    }
    let mut matches = windows.iter().filter(|w| {
        w.context.asset == sample.context.asset
            && match sample.controller_cycle {
                Some(id) => w.cycle == id,
                None => w.contains(sample.source_ms),
            }
    });
    let selected = matches.next().ok_or("controller window missing")?;
    if matches.next().is_some() {
        return Err("controller attribution is ambiguous");
    }
    if !selected.accepts(&sample) {
        return Err("controller window and sample disagree");
    }
    // IDs are unique per asset. Overlapping intervals for the same asset make
    // the reported operating state contradictory, even if one ID is supplied.
    if windows.iter().any(|w| {
        !std::ptr::eq(w, selected)
            && w.context.asset == selected.context.asset
            && (w.cycle == selected.cycle
                || (w.start_ms < selected.end_ms && selected.start_ms < w.end_ms))
    }) {
        return Err("controller windows conflict");
    }
    let mut predecessors = windows.iter().filter(|w| {
        w.context.asset == selected.context.asset
            && w.well_formed()
            && w.end_ms <= selected.start_ms
    });
    if let Some(previous) = predecessors.clone().max_by_key(|w| w.end_ms) {
        if predecessors.any(|w| w.end_ms == previous.end_ms && !std::ptr::eq(w, previous)) {
            return Err("controller predecessor is ambiguous");
        }
        let same_mode = previous.context.mode == selected.context.mode;
        let same_run = same_mode && previous.mode_since_ms == selected.mode_since_ms;
        // At the half-open boundary a change of mode can start immediately.
        // A restart of the same mode needs an unobserved interval between runs.
        let new_run = selected.mode_since_ms >= previous.end_ms
            && (!same_mode || previous.end_ms < selected.start_ms);
        if !(same_run || new_run) {
            return Err("mode onset contradicts preceding controller window");
        }
    }
    Ok(Evidence {
        cycle: selected.cycle,
        sample,
        window: selected.clone(),
    })
}

impl Evidence {
    /// Check the structural facts inside a stored record. A trusted external
    /// checkpoint or timeline is required to establish its provenance.
    pub fn valid(&self) -> bool {
        self.cycle == self.window.cycle && self.window.accepts(&self.sample)
    }

    /// Repeat attribution against an independently supplied controller schedule.
    pub fn verified_against(&self, windows: &[Window]) -> bool {
        attribute(windows, self.sample.clone()).is_ok_and(|current| current == *self)
    }

    /// A reliable aligned reading may be evidence of an anomaly.
    pub fn observed(&self, now_ms: u64) -> bool {
        self.valid()
            && self.sample.aligned
            && self.sample.reliable
            && self.sample.arrival_ms <= now_ms
            && now_ms
                .checked_sub(self.sample.source_ms)
                .is_some_and(|age| age <= MAX_AGE_MS)
    }

    pub fn residual_pa(&self) -> Option<u64> {
        if !self.sample.aligned || !self.valid() {
            return None;
        }
        let elapsed = self
            .sample
            .source_ms
            .checked_sub(self.window.mode_since_ms)?;
        Some(
            self.sample
                .pressure_pa
                .abs_diff(expected_pa(self.window.context.mode, elapsed)),
        )
    }

    /// Eligibility for reusing a matching prior observation.
    pub fn usable(&self, now_ms: u64) -> bool {
        self.observed(now_ms) && self.residual_pa().is_some_and(|v| v <= TOLERANCE_PA)
    }

    /// Versioned, length-prefixed binary representation. The first fields bind
    /// the model, constants, units and time basis as well as the evidence.
    pub fn digest(&self) -> String {
        fn field(hash: &mut Sha256, bytes: &[u8]) {
            hash.update((bytes.len() as u64).to_be_bytes());
            hash.update(bytes);
        }
        fn context(hash: &mut Sha256, ctx: &Context) {
            field(hash, ctx.asset.as_bytes());
            field(
                hash,
                match ctx.mode {
                    Mode::Startup => b"startup",
                    Mode::Steady => b"steady",
                },
            );
            field(hash, ctx.revision.as_bytes());
        }
        let mut hash = Sha256::new();
        field(
            &mut hash,
            b"poc012.evidence.v1;controller-ms;pressure-Pa;ramp-1000+min(ms,1000);steady-6000",
        );
        field(&mut hash, &MAX_AGE_MS.to_be_bytes());
        field(&mut hash, &TOLERANCE_PA.to_be_bytes());
        field(&mut hash, &self.cycle.to_be_bytes());
        field(&mut hash, &self.window.cycle.to_be_bytes());
        field(&mut hash, &self.window.start_ms.to_be_bytes());
        field(&mut hash, &self.window.end_ms.to_be_bytes());
        field(&mut hash, &self.window.mode_since_ms.to_be_bytes());
        context(&mut hash, &self.window.context);
        context(&mut hash, &self.sample.context);
        match self.sample.controller_cycle {
            Some(id) => {
                field(&mut hash, b"id");
                field(&mut hash, &id.to_be_bytes());
            }
            None => field(&mut hash, b"time"),
        }
        field(&mut hash, &self.sample.source_ms.to_be_bytes());
        field(&mut hash, &self.sample.arrival_ms.to_be_bytes());
        field(&mut hash, &self.sample.pressure_pa.to_be_bytes());
        field(&mut hash, &[u8::from(self.sample.reliable)]);
        field(&mut hash, &[u8::from(self.sample.aligned)]);
        format!("{:x}", hash.finalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(cycle: u32, from: u64, mode: Mode) -> Window {
        Window {
            cycle,
            start_ms: from,
            end_ms: from + 100,
            mode_since_ms: 900,
            context: Context {
                asset: "bench-A".into(),
                mode,
                revision: "a".into(),
            },
        }
    }

    fn reading(w: &Window, source_ms: u64, arrival_ms: u64) -> Sample {
        Sample {
            context: w.context.clone(),
            controller_cycle: Some(w.cycle),
            source_ms,
            arrival_ms,
            pressure_pa: expected_pa(w.context.mode, source_ms - w.mode_since_ms),
            reliable: true,
            aligned: true,
        }
    }

    #[test]
    fn delayed_and_boundary_samples_use_controller_event_time() {
        let windows = [
            window(1, 1000, Mode::Startup),
            window(2, 1100, Mode::Startup),
        ];
        let explicit = reading(&windows[0], 1099, 1120);
        let tagged = attribute(&windows, explicit.clone()).unwrap();
        assert_eq!(tagged.cycle, 1);
        assert_eq!(tagged.residual_pa(), Some(0));
        assert!(tagged.verified_against(&windows));
        let mut aligned = explicit;
        aligned.controller_cycle = None;
        assert_eq!(attribute(&windows, aligned.clone()).unwrap().cycle, 1);
        aligned.source_ms = 1100;
        aligned.pressure_pa = 1200;
        let next = attribute(&windows, aligned).unwrap();
        assert_eq!(next.cycle, 2);
        assert_eq!(next.residual_pa(), Some(0));
        let mut wrong = reading(&windows[0], 1100, 1120);
        assert!(attribute(&windows, wrong.clone()).is_err());
        wrong.controller_cycle = Some(99);
        assert!(attribute(&windows, wrong).is_err());
    }

    #[test]
    fn incompatible_clocks_cannot_establish_age_or_residual() {
        let w = window(1, 1000, Mode::Startup);
        let mut s = reading(&w, 1020, 1040);
        s.aligned = false;
        s.source_ms = u64::MAX;
        let e = attribute(std::slice::from_ref(&w), s.clone()).unwrap();
        assert!(e.valid());
        assert!(!e.observed(1050) && !e.usable(1050));
        assert_eq!(e.residual_pa(), None);
        s.controller_cycle = None;
        assert!(attribute(std::slice::from_ref(&w), s).is_err());
        assert!(attribute(std::slice::from_ref(&w), reading(&w, 1060, 1040)).is_err());
    }

    #[test]
    fn ambiguous_or_contradictory_controller_metadata_is_rejected() {
        let w = window(1, 1000, Mode::Startup);
        let s = reading(&w, 1075, 1090);
        let companion = window(2, 1050, Mode::Steady);
        assert!(attribute(&[w.clone(), companion.clone()], s.clone()).is_err());
        let mut other_asset = companion;
        other_asset.context.asset = "independent".into();
        assert!(attribute(&[w.clone(), other_asset], s.clone()).is_ok());
        let duplicate = window(1, 1200, Mode::Startup);
        assert!(attribute(&[w.clone(), duplicate], s.clone()).is_err());
        let mut wrong_context = s.clone();
        wrong_context.context.revision = "b".into();
        assert!(attribute(std::slice::from_ref(&w), wrong_context).is_err());
        let mut bad = w.clone();
        bad.mode_since_ms = 1200;
        assert!(attribute(&[bad], s.clone()).is_err());
        let mut asset = s;
        asset.context.asset = "unknown".into();
        assert!(attribute(&[w], asset).is_err());
    }

    #[test]
    fn reliable_anomaly_and_absent_or_stale_evidence_are_distinct() {
        let w = window(1, 1000, Mode::Steady);
        let mut s = reading(&w, 1020, 1040);
        let ok = attribute(std::slice::from_ref(&w), s.clone()).unwrap();
        assert!(!ok.observed(1039));
        assert!(ok.usable(1270));
        assert!(!ok.observed(1271));
        s.pressure_pa += 100;
        assert!(attribute(std::slice::from_ref(&w), s.clone())
            .unwrap()
            .usable(1040));
        s.pressure_pa = 1200;
        let anomaly = attribute(std::slice::from_ref(&w), s.clone()).unwrap();
        assert!(anomaly.observed(1040) && !anomaly.usable(1040));
        assert_eq!(anomaly.residual_pa(), Some(4800));
        s.reliable = false;
        assert!(!attribute(std::slice::from_ref(&w), s)
            .unwrap()
            .observed(1040));
        assert_eq!(expected_pa(Mode::Startup, u64::MAX), 2000);
    }

    #[test]
    fn mode_onset_agrees_with_the_previous_observation_of_the_same_asset() {
        let previous = window(1, 1000, Mode::Startup); // [1000,1100), started at 900
        let cases = [
            (1100, Mode::Startup, 900, true), // firmware update in continuous startup
            (1100, Mode::Startup, 1100, false), // resets continuous startup
            (1100, Mode::Steady, 1099, false), // contradicts startup at 1099
            (1100, Mode::Steady, 1100, true),
            (1200, Mode::Startup, 900, true), // same mode could persist across the gap
            (1200, Mode::Startup, 1099, false),
            (1200, Mode::Startup, 1150, true), // could have restarted inside the gap
            (1200, Mode::Steady, 1099, false),
            (1200, Mode::Steady, 1100, true),
            (1200, Mode::Steady, 1150, true),
        ];
        for (start, mode, onset, expected) in cases {
            let mut current = window(4, start, mode);
            current.mode_since_ms = onset;
            current.context.revision = "beta".into();
            let mut unrelated = window(3, 1050, Mode::Steady);
            unrelated.context.asset = "another-pump".into();
            let mut older = window(2, 800, Mode::Steady);
            let sample = reading(&current, start + 10, start + 15);
            older.mode_since_ms = 750;
            let windows = [unrelated, current, older, previous.clone()];
            assert_eq!(
                attribute(&windows, sample).is_ok(),
                expected,
                "window={start} mode={mode:?} onset={onset}"
            );
        }
    }

    #[test]
    fn conflicting_nearest_predecessors_are_rejected_in_either_order() {
        let earlier = window(1, 1000, Mode::Startup);
        let mut conflicting = window(2, 1050, Mode::Steady);
        conflicting.end_ms = earlier.end_ms;
        conflicting.mode_since_ms = 1050;
        let current = window(3, 1100, Mode::Startup);
        let sample = reading(&current, 1110, 1115);
        let orders = [
            [earlier.clone(), conflicting.clone(), current.clone()],
            [conflicting, earlier, current],
        ];
        assert_eq!(
            orders.map(|schedule| attribute(&schedule, sample.clone()).is_ok()),
            [false, false],
            "equally recent contradictory intervals cannot provide a unique predecessor"
        );
    }

    #[test]
    fn hashes_bind_raw_readings_cycle_time_basis_config_and_model_origin() {
        let w = window(1, 1000, Mode::Startup);
        let e = attribute(std::slice::from_ref(&w), reading(&w, 1020, 1040)).unwrap();
        let original = e.digest();
        assert_eq!(
            serde_json::from_slice::<Evidence>(&serde_json::to_vec(&e).unwrap())
                .unwrap()
                .digest(),
            original
        );
        let changes: &[fn(&mut Evidence)] = &[
            |x| x.cycle += 1,
            |x| x.window.mode_since_ms += 1,
            |x| x.window.end_ms += 1,
            |x| x.sample.pressure_pa += 1,
            |x| x.sample.source_ms += 1,
            |x| x.sample.arrival_ms += 1,
            |x| x.sample.controller_cycle = None,
            |x| x.sample.aligned = false,
            |x| x.sample.reliable = false,
            |x| x.sample.context.revision.push('b'),
            |x| x.window.context.asset.push('X'),
            |x| x.window.context.mode = Mode::Steady,
        ];
        for change in changes {
            let mut altered = e.clone();
            change(&mut altered);
            assert_ne!(altered.digest(), original);
        }
        let mut altered = e.clone();
        altered.window.mode_since_ms += 1;
        assert!(altered.valid());
        assert!(!altered.verified_against(&[w]));
        altered.cycle += 1;
        assert!(!altered.valid());
    }
}
