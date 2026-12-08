//! Adaptive bitrate: picks the encoder's bitrate tier from the deck's stats
//! and from the frames this PC couldn't send.
//!
//! ffmpeg can't change bitrate while it runs, so a change restarts the capture
//! and the encoder (a fresh key frame, a short hitch). Changes are therefore
//! rare: down after about 4 s of lost or waiting frames, or 8 s of frames that
//! only travel unevenly; up after 16 s of clean video, and twice as long after
//! every step down. Never twice within 10 s.
//!
//! The screen only sends a frame when something on it changes. So few frames,
//! or frames at odd moments, say nothing about the link.

use std::time::{Duration, Instant};

/// Bitrate tiers in kbit/s, lowest first.
pub const TIERS: [u32; 5] = [3_000, 5_000, 8_000, 12_000, 20_000];
/// Where a stream starts.
pub const START_TIER: usize = 2;
const MIN_GAP: Duration = Duration::from_secs(10);
/// Fewer new frames than this in a report are too few to judge the link by.
const MIN_FRAMES: u64 = 20;
/// Trouble adds up to this before a step down: lost or waiting frames count
/// double, an uneven journey once.
const TROUBLE_TO_DROP: u32 = 4;
/// Trouble longer ago than this is forgotten.
const TROUBLE_LASTS: Duration = Duration::from_secs(7);
/// Clean reports before a step up, at first and at most.
const GOOD_TO_RAISE: u32 = 8;
const GOOD_TO_RAISE_MAX: u32 = 64;
/// Frames queued in the deck's decoder before it counts as falling behind.
const BACKLOG_BAD: u32 = 3;
/// Uneven travel (ms) that counts as a struggling link.
const TRAVEL_BAD: f64 = 15.0;

/// One stats report from the deck (every 2 s).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Report {
    /// Frames decoded since the stream started.
    pub decoded: u64,
    /// Frames dropped since the stream started.
    pub dropped: u64,
    /// Frames waiting in the decoder now.
    pub backlog: u32,
    /// How unevenly the frames of the last 2 s travelled, in ms. 0 from older decks.
    pub travel_ms: f64,
    /// Times this PC's queue to the deck was full, since the stream started.
    pub held: u64,
}

#[derive(Debug)]
pub struct Abr {
    tier: usize,
    max_tier: usize,
    trouble: u32,
    troubled: Option<Instant>,
    good: u32,
    good_to_raise: u32,
    last: Report,
    changed: Option<Instant>,
}

impl Abr {
    /// `max_kbps` caps the tiers (a quality preset); None = no cap.
    pub fn new(max_kbps: Option<u32>) -> Self {
        let max_tier = max_kbps.map_or(TIERS.len() - 1, |m| TIERS.iter().rposition(|&t| t <= m).unwrap_or(0));
        Self {
            tier: START_TIER.min(max_tier),
            max_tier,
            trouble: 0,
            troubled: None,
            good: 0,
            good_to_raise: GOOD_TO_RAISE,
            last: Report::default(),
            changed: None,
        }
    }

    pub fn kbps(&self) -> u32 {
        TIERS[self.tier]
    }

    /// Takes a report; Some(new kbps) when the encoder should restart at it.
    pub fn report(&mut self, r: Report, now: Instant) -> Option<u32> {
        let enough = r.decoded.saturating_sub(self.last.decoded) >= MIN_FRAMES;
        let lost = r.dropped > self.last.dropped || r.held > self.last.held || r.backlog >= BACKLOG_BAD;
        self.last = r;
        if self.troubled.is_some_and(|t| now.duration_since(t) > TROUBLE_LASTS) {
            self.trouble = 0;
        }
        let trouble = match (lost, enough && r.travel_ms >= TRAVEL_BAD) {
            (true, _) => 2,
            (false, true) => 1,
            (false, false) => 0,
        };
        if trouble > 0 {
            self.trouble += trouble;
            self.troubled = Some(now);
            self.good = 0;
        } else if enough {
            self.trouble = 0;
            self.good += 1;
        }
        if self.changed.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
            return None;
        }
        if self.trouble >= TROUBLE_TO_DROP && self.tier > 0 {
            self.tier -= 1;
            self.good_to_raise = (self.good_to_raise * 2).min(GOOD_TO_RAISE_MAX);
        } else if self.good >= self.good_to_raise && self.tier < self.max_tier {
            self.tier += 1;
        } else {
            return None;
        }
        self.trouble = 0;
        self.good = 0;
        self.changed = Some(now);
        Some(self.kbps())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds one report every 2 s; returns the changes as (second, kbps).
    fn run(a: &mut Abr, from: Instant, reports: impl IntoIterator<Item = Report>) -> Vec<(u64, u32)> {
        let at = |i: usize| 2 * i as u64;
        reports
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| a.report(r, from + Duration::from_secs(at(i))).map(|k| (at(i), k)))
            .collect()
    }

    /// `n` reports of smooth video, `fps` frames a second.
    fn video(n: u64, fps: u64) -> impl Iterator<Item = Report> {
        (1..=n).map(move |i| Report { decoded: i * fps * 2, travel_ms: 2.0, ..Report::default() })
    }

    #[test]
    fn a_steady_link_climbs_slowly_to_the_cap() {
        let mut a = Abr::new(None);
        assert_eq!(a.kbps(), 8_000);
        assert_eq!(run(&mut a, Instant::now(), video(60, 60)), [(14, 12_000), (30, 20_000)]);
    }

    #[test]
    fn lost_or_waiting_frames_step_down_after_two_reports() {
        let t0 = Instant::now();
        let bad: [fn(u64) -> Report; 3] = [
            |_| Report { backlog: 6, ..Report::default() },
            |i| Report { dropped: i, ..Report::default() },
            |i| Report { held: i, ..Report::default() },
        ];
        for f in bad {
            // few frames get through a bad link, so they count here however few
            let mut a = Abr::new(None);
            assert_eq!(run(&mut a, t0, (1..=20).map(f)), [(2, 5_000), (12, 3_000)], "then never below the lowest");
        }
    }

    #[test]
    fn a_queue_that_fills_every_other_report_still_steps_down() {
        // after a full queue the PC waits for the next key frame, so the report in between is quiet
        let mut a = Abr::new(None);
        let r = (1..=4u64).map(|i| Report { held: i.div_ceil(2), decoded: i, ..Report::default() });
        assert_eq!(run(&mut a, Instant::now(), r), [(4, 5_000)]);
    }

    #[test]
    fn old_trouble_is_forgotten() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        assert_eq!(a.report(Report { dropped: 3, ..Report::default() }, t0), None);
        // the same total of drops, reported again, is not new trouble
        assert_eq!(a.report(Report { dropped: 3, ..Report::default() }, t0 + Duration::from_secs(2)), None);
        assert_eq!(a.report(Report { dropped: 4, ..Report::default() }, t0 + Duration::from_secs(60)), None);
    }

    #[test]
    fn an_uneven_journey_alone_takes_longer_and_needs_enough_frames() {
        let uneven =
            |fps: u64| (1..=4u64).map(move |i| Report { decoded: i * fps * 2, travel_ms: 30.0, ..Report::default() });
        assert_eq!(run(&mut Abr::new(None), Instant::now(), uneven(30)), [(6, 5_000)]);
        assert_eq!(run(&mut Abr::new(None), Instant::now(), uneven(5)), []);
    }

    #[test]
    fn every_step_down_makes_the_next_step_up_wait_longer() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        let mut climbs = vec![];
        for round in 0..5u64 {
            let t = t0 + Duration::from_secs(1000 * round);
            a.last = Report::default();
            assert_eq!(run(&mut a, t, (1..=2).map(|i| Report { dropped: i, ..Report::default() })), [(2, 5_000)]);
            a.last = Report::default();
            let up = run(&mut a, t + Duration::from_secs(100), video(64, 60));
            climbs.push(up[0]);
            a.tier = START_TIER;
        }
        assert_eq!(climbs, [(30, 8_000), (62, 8_000), (126, 8_000), (126, 8_000), (126, 8_000)]);
    }

    /// Archie to the EliteBook on the LAN, 2026-12-08: no frame lost, yet the
    /// bitrate changed six times in three minutes. (2 and 3 are frames decoded
    /// in all; 229 to 1129 came in 40 s, at odd moments but without delay.)
    #[test]
    fn a_quiet_screen_on_a_good_link_is_left_alone() {
        let t0 = Instant::now();
        let mut a = Abr::new(None);
        let at = |s: u64, decoded: u64| (t0 + Duration::from_secs(s), Report { decoded, ..Report::default() });
        // 22:46:56 to 22:49:00: an idle desktop
        for s in (0..124).step_by(2) {
            let (t, r) = at(s, if s < 8 { 2 } else { 3 });
            assert_eq!(a.report(r, t), None, "nothing to judge by at {s} s");
        }
        // 22:49:02 to 22:49:44, through the totals in the log
        let log = [(126, 120), (128, 229), (140, 558), (158, 870), (168, 1129)];
        let mut changes = vec![];
        for w in log.windows(2) {
            let ((s0, d0), (s1, d1)) = (w[0], w[1]);
            for s in (s0 + 2..=s1).step_by(2) {
                let (t, r) = at(s, d0 + (d1 - d0) * (s - s0) / (s1 - s0));
                changes.extend(a.report(r, t));
            }
        }
        assert_eq!(changes, [12_000, 20_000], "only up, once there is video to judge by");
    }

    #[test]
    fn a_preset_caps_the_bitrate() {
        let mut a = Abr::new(Some(5_000));
        assert_eq!(a.kbps(), 5_000, "starts at the cap when the cap is below the start");
        assert_eq!(run(&mut a, Instant::now(), video(60, 30)), []);
        assert_eq!(Abr::new(Some(100)).kbps(), 3_000, "a cap below every tier means the lowest");
    }
}
