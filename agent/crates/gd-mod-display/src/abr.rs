//! Adaptive bitrate: picks the encoder's bitrate tier from the deck's stats.
//!
//! ffmpeg can't change bitrate while it runs, so a change restarts the
//! encoder (a fresh key frame, a short hitch). Changes are therefore rare:
//! down after two bad reports in a row (~4 s), up after five clean ones
//! (~10 s), and never twice within 10 s.

use std::time::{Duration, Instant};

/// Bitrate tiers in kbit/s, lowest first.
pub const TIERS: [u32; 5] = [3_000, 5_000, 8_000, 12_000, 20_000];
/// Where a stream starts.
pub const START_TIER: usize = 2;
const MIN_GAP: Duration = Duration::from_secs(10);
const BAD_TO_DROP: u32 = 2;
const GOOD_TO_RAISE: u32 = 5;
/// Frames queued in the deck's decoder before it counts as falling behind.
const BACKLOG_BAD: u32 = 3;
/// Arrival jitter (ms) that counts as a struggling link.
const JITTER_BAD: f64 = 15.0;

/// One stats report from the deck (every 2 s).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Report {
    /// Frames decoded since the stream started.
    pub decoded: u64,
    /// Frames dropped since the stream started.
    pub dropped: u64,
    /// Frames waiting in the decoder now.
    pub backlog: u32,
    /// How unevenly frames arrived over the last 2 s, in ms.
    pub jitter_ms: f64,
}

#[derive(Debug)]
pub struct Abr {
    tier: usize,
    max_tier: usize,
    bad: u32,
    good: u32,
    last_dropped: u64,
    changed: Option<Instant>,
}

impl Abr {
    /// `max_kbps` caps the tiers (a quality preset); None = no cap.
    pub fn new(max_kbps: Option<u32>) -> Self {
        let max_tier = max_kbps.map_or(TIERS.len() - 1, |m| TIERS.iter().rposition(|&t| t <= m).unwrap_or(0));
        Self { tier: START_TIER.min(max_tier), max_tier, bad: 0, good: 0, last_dropped: 0, changed: None }
    }

    pub fn kbps(&self) -> u32 {
        TIERS[self.tier]
    }

    /// Takes a report; Some(new kbps) when the encoder should restart at it.
    pub fn report(&mut self, r: Report, now: Instant) -> Option<u32> {
        let new_drops = r.dropped.saturating_sub(self.last_dropped);
        self.last_dropped = r.dropped;
        let struggling = r.backlog >= BACKLOG_BAD || new_drops > 0 || r.jitter_ms >= JITTER_BAD;
        if struggling {
            self.bad += 1;
            self.good = 0;
        } else {
            self.good += 1;
            self.bad = 0;
        }
        if self.changed.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
            return None;
        }
        let next = if self.bad >= BAD_TO_DROP && self.tier > 0 {
            self.tier - 1
        } else if self.good >= GOOD_TO_RAISE && self.tier < self.max_tier {
            self.tier + 1
        } else {
            return None;
        };
        self.tier = next;
        self.bad = 0;
        self.good = 0;
        self.changed = Some(now);
        Some(TIERS[next])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(decoded: u64) -> Report {
        Report { decoded, ..Report::default() }
    }

    #[test]
    fn steady_link_climbs_slowly_to_the_cap() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        assert_eq!(a.kbps(), 8_000);
        let mut changes = vec![];
        for i in 0..40u64 {
            if let Some(k) = a.report(clean(i * 120), t0 + Duration::from_secs(2 * i)) {
                changes.push((2 * i, k));
            }
        }
        assert_eq!(changes, vec![(8, 12_000), (18, 20_000)], "every 10 s at most, then stays at the top");
    }

    #[test]
    fn a_struggling_deck_steps_down_after_two_bad_reports() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        let bad = Report { backlog: 6, ..Report::default() };
        assert_eq!(a.report(bad, t0), None, "one bad report isn't enough");
        assert_eq!(a.report(bad, t0 + Duration::from_secs(2)), Some(5_000));
        // still bad, but not twice within 10 s
        assert_eq!(a.report(bad, t0 + Duration::from_secs(4)), None);
        assert_eq!(a.report(bad, t0 + Duration::from_secs(6)), None);
        assert_eq!(a.report(bad, t0 + Duration::from_secs(12)), Some(3_000));
        assert_eq!(a.report(bad, t0 + Duration::from_secs(30)), None, "never below the lowest tier");
        assert_eq!(a.report(bad, t0 + Duration::from_secs(32)), None);
    }

    #[test]
    fn new_drops_and_jitter_count_as_trouble_but_old_drops_dont() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        let drop = Report { dropped: 3, ..Report::default() };
        assert_eq!(a.report(drop, t0), None);
        assert_eq!(a.report(Report { dropped: 5, ..drop }, t0 + Duration::from_secs(2)), Some(5_000));
        let mut b = Abr::new(None);
        let j = Report { jitter_ms: 30.0, ..Report::default() };
        b.report(j, t0);
        assert_eq!(b.report(j, t0 + Duration::from_secs(2)), Some(5_000));
        // the same total of drops, reported again, is not new trouble
        let mut c = Abr::new(None);
        c.report(Report { dropped: 3, ..Report::default() }, t0);
        for i in 1..6u64 {
            assert_ne!(
                c.report(Report { dropped: 3, ..Report::default() }, t0 + Duration::from_secs(2 * i)),
                Some(5_000)
            );
        }
    }

    #[test]
    fn a_preset_caps_the_bitrate() {
        let t0 = Instant::now();
        let mut a = Abr::new(Some(5_000));
        assert_eq!(a.kbps(), 5_000, "starts at the cap when the cap is below the start");
        for i in 0..30u64 {
            assert_eq!(a.report(clean(i), t0 + Duration::from_secs(2 * i)), None);
        }
        assert_eq!(Abr::new(Some(100)).kbps(), 3_000, "a cap below every tier means the lowest");
    }
}
