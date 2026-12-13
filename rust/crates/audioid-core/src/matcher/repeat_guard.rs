//! Repeat guard (00 §9.5, 02 §8.6): the same *playback* of a track must not be announced twice,
//! while a new playback of the same track (repeat, replay, long gap) must be.
//!
//! The guard follows a virtual playhead: after a match at monotonic time `m` and position `p`,
//! the track is expected at `p + (now - m)` later. A new match near that position is the same
//! playback; a position that jumped, or a match after the track must have ended, is a new one.
//! The clock is monotonic and keeps running while the microphone is paused (cooldown).

use std::collections::HashMap;

/// A match position within this distance of the expected playhead is "the same playback".
pub const TOLERANCE_MS: i64 = 4_000;
/// Extra time after the expected end of the track before it counts as finished.
pub const END_GRACE_MS: i64 = 10_000;
/// Entries not seen for this long are forgotten (bounds memory in a long session).
pub const TTL_MS: i64 = 6 * 3600 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Announce this match.
    Fire,
    /// Same playback (or a new one too soon after the last announcement): stay quiet.
    Suppress,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    /// Monotonic time and track position of the latest sighting of this playback.
    last_seen_ms: i64,
    last_pos_ms: i64,
    /// Monotonic time of the last announcement.
    last_fire_ms: i64,
}

#[derive(Default)]
pub struct RepeatGuard {
    entries: HashMap<i64, Entry>,
}

impl RepeatGuard {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// `now_ms` is monotonic (`elapsedRealtime`), `pos_ms` the position in the track *now*,
    /// `duration_ms` the track length, `min_gap_ms` = `listen.repeat_min_gap_s * 1000`.
    pub fn check(
        &mut self,
        track_id: i64,
        now_ms: i64,
        pos_ms: i64,
        duration_ms: i64,
        min_gap_ms: i64,
    ) -> Verdict {
        self.entries
            .retain(|_, e| now_ms - e.last_seen_ms <= TTL_MS);

        let Some(e) = self.entries.get_mut(&track_id) else {
            self.entries.insert(
                track_id,
                Entry {
                    last_seen_ms: now_ms,
                    last_pos_ms: pos_ms,
                    last_fire_ms: now_ms,
                },
            );
            return Verdict::Fire;
        };

        let expected = e.last_pos_ms + (now_ms - e.last_seen_ms);
        let on_track = (pos_ms - expected).abs() <= TOLERANCE_MS;
        let remaining = (duration_ms - e.last_pos_ms).max(0);
        let still_playing = now_ms < e.last_seen_ms + remaining + END_GRACE_MS;

        e.last_seen_ms = now_ms;
        e.last_pos_ms = pos_ms;

        if on_track && still_playing {
            return Verdict::Suppress;
        }
        // A new playback — but never announce twice within `min_gap_ms`.
        if now_ms - e.last_fire_ms < min_gap_ms {
            return Verdict::Suppress;
        }
        e.last_fire_ms = now_ms;
        Verdict::Fire
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1000;
    const GAP: i64 = 30 * S;
    const DUR: i64 = 200 * S;

    #[test]
    fn first_sighting_fires() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
    }

    #[test]
    fn continuing_playback_is_suppressed_even_across_a_microphone_pause() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        // 5 s later still playing (position advanced by the same amount)
        assert_eq!(g.check(1, 5 * S, 25 * S, DUR, GAP), Verdict::Suppress);
        // mic paused for 60 s, track kept playing
        assert_eq!(g.check(1, 65 * S, 85 * S, DUR, GAP), Verdict::Suppress);
        // and again
        assert_eq!(g.check(1, 130 * S, 150 * S, DUR, GAP), Verdict::Suppress);
    }

    #[test]
    fn replay_from_the_start_after_the_gap_fires() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        // 100 s later the position is back at 10 s: the track was restarted
        assert_eq!(g.check(1, 100 * S, 10 * S, DUR, GAP), Verdict::Fire);
    }

    #[test]
    fn replay_within_the_min_gap_is_suppressed() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        // position jumps back after 12 s: new playback, but < 30 s since the announcement
        assert_eq!(g.check(1, 12 * S, 3 * S, DUR, GAP), Verdict::Suppress);
    }

    #[test]
    fn seek_within_the_track_counts_as_new_only_when_outside_the_tolerance() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        // small drift (+3 s) is tolerated
        assert_eq!(g.check(1, 40 * S, 63 * S, DUR, GAP), Verdict::Suppress);
        // a 60 s seek forward is a new listen once the gap has passed
        assert_eq!(g.check(1, 80 * S, 160 * S, DUR, GAP), Verdict::Fire);
    }

    #[test]
    fn track_that_must_have_ended_fires_again_even_at_a_similar_position() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 190 * S, DUR, GAP), Verdict::Fire);
        // 10 s of track left, +10 s grace; 60 s later the same position shows up again
        assert_eq!(g.check(1, 60 * S, 190 * S, DUR, GAP), Verdict::Fire);
    }

    #[test]
    fn different_tracks_do_not_interfere() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        assert_eq!(g.check(2, S, 50 * S, DUR, GAP), Verdict::Fire);
        assert_eq!(g.check(1, 5 * S, 25 * S, DUR, GAP), Verdict::Suppress);
    }

    #[test]
    fn old_entries_expire() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        let later = TTL_MS + 1;
        // same expected position, but the memory is gone → fires like a first sighting
        assert_eq!(g.check(1, later, 20 * S + later, DUR, GAP), Verdict::Fire);
    }

    #[test]
    fn clear_forgets_everything() {
        let mut g = RepeatGuard::new();
        assert_eq!(g.check(1, 0, 20 * S, DUR, GAP), Verdict::Fire);
        g.clear();
        assert_eq!(g.check(1, 5 * S, 25 * S, DUR, GAP), Verdict::Fire);
    }
}
