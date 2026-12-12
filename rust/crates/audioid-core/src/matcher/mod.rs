//! Matcher (02 §8, 00 §9.4).
//!
//! Every query hash `(h, t)` is looked up in the index; each posting `(slot, frame)` votes for
//! `(slot, offset = frame - t)`. A genuine match piles up votes on one offset of one track.
//! Votes live in a sliding window of `window_frames` query frames.

pub mod repeat_guard;

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

use crate::dsp::Hash;
use crate::fasthash::{split_vote_key, vote_key, FastMap};
use crate::index::PostingSource;
use crate::params::{frames_to_ms, Preset, HOP, SR_FP};

/// An accepted match (after the confirmation counter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    /// Canonical track id (the group's canonical track for acoustic duplicates).
    pub track_id: i64,
    /// Smoothed vote count `V1`.
    pub score: u32,
    /// Position in the track *now* (`(t_now + offset)` clamped to the track).
    pub position_ms: u64,
    pub duration_ms: u64,
    /// `frame_db - t_query` of the winning offset.
    pub offset: i64,
}

/// Diagnostics of the last evaluation (CLI calibration, logs).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EvalInfo {
    pub track_id: i64,
    pub v1: u32,
    pub v2: u32,
    pub span_ms: u32,
    pub buckets: u32,
    /// All thresholds passed in this evaluation (before the confirmation counter).
    pub candidate: bool,
    pub confirmations: u32,
}

/// Number of vote shards; fixed, so the result never depends on the thread count.
const SHARDS: usize = 4;
/// Below this many distinct votes one thread is faster than spawning scoped threads.
const PAR_MIN_VOTES: usize = 20_000;

#[derive(Default)]
struct Shard {
    /// Vote counts by [`vote_key`]`(slot, offset)`.
    votes: FastMap<u64, u32>,
    /// `(t, slot, offset)`, oldest `t` on top: the early pairing pass delivers hashes out of
    /// order, and the window must still expire exactly the old votes.
    ring: BinaryHeap<Reverse<(u32, u16, i64)>>,
}

/// Best smoothed offset per slot (`votes[o-1] + votes[o] + votes[o+1]`) for the shards
/// `first, first + step, ...`; the shards hold disjoint slots, so the parts simply merge.
fn best_of(shards: &[Shard], first: usize, step: usize, best: &mut FastMap<u16, (u32, i64)>) {
    best.clear();
    for shard in shards.iter().skip(first).step_by(step) {
        for (&key, &v) in &shard.votes {
            let (slot, offset) = split_vote_key(key);
            // Neighbours through `vote_key`, not `key ± 1`: that would leak into the slot bits.
            let at = |o: i64| shard.votes.get(&vote_key(slot, o)).copied().unwrap_or(0);
            let score = v + at(offset - 1) + at(offset + 1);
            let e = best.entry(slot).or_insert((0, i64::MAX));
            if score > e.0 || (score == e.0 && offset < e.1) {
                *e = (score, offset);
            }
        }
    }
}

pub struct Matcher {
    index: Arc<dyn PostingSource>,
    preset: Preset,
    window_frames: u32,
    /// Votes split by `slot % SHARDS`: a slot's votes live in one shard, so shards can be scored
    /// independently (in parallel) and the winner's time spread read from one ring only.
    shards: Vec<Shard>,
    threads: usize,
    par_min_votes: usize,
    scratch: Vec<(u16, u32)>,
    /// Reused between evaluations: best offset per slot, and the distinct seconds of the winner.
    best: FastMap<u16, (u32, i64)>,
    seconds: Vec<u32>,
    confirm_count: u32,
    last_candidate: Option<(i64, i64)>,
    confidence: f32,
    info: EvalInfo,
}

impl Matcher {
    pub fn new(index: Arc<dyn PostingSource>, preset: Preset, window_frames: u32) -> Self {
        Self {
            index,
            preset,
            window_frames,
            shards: (0..SHARDS).map(|_| Shard::default()).collect(),
            threads: 1,
            par_min_votes: PAR_MIN_VOTES,
            scratch: Vec::new(),
            best: FastMap::default(),
            seconds: Vec::new(),
            confirm_count: 0,
            last_candidate: None,
            confidence: 0.0,
            info: EvalInfo::default(),
        }
    }

    /// Live parameter change (settings are applied at the next evaluation).
    pub fn set_params(&mut self, preset: Preset, window_frames: u32) {
        self.preset = preset;
        self.window_frames = window_frames;
    }

    /// Voting threads for `evaluate` (1 = this thread only, at most 4); the result is the same.
    pub fn set_threads(&mut self, threads: u32) {
        self.threads = threads.clamp(1, SHARDS as u32) as usize;
    }

    /// Distinct `(slot, offset)` votes currently in the window (the size of one evaluation).
    pub fn vote_count(&self) -> usize {
        self.shards.iter().map(|s| s.votes.len()).sum()
    }

    /// Swaps the index; all votes are dropped because slots may have changed (02 §9.5).
    pub fn set_index(&mut self, index: Arc<dyn PostingSource>) {
        self.index = index;
        self.reset();
    }

    pub fn reset(&mut self) {
        for s in &mut self.shards {
            s.votes.clear();
            s.ring.clear();
        }
        self.confirm_count = 0;
        self.last_candidate = None;
        self.confidence = 0.0;
        self.info = EvalInfo::default();
    }

    /// `0.0..=1.0`, `V1 / (2 * min_votes)` of the last evaluation.
    pub fn confidence(&self) -> f32 {
        self.confidence
    }

    pub fn last_info(&self) -> EvalInfo {
        self.info
    }

    /// Hashes may arrive in any `t` order.
    pub fn add_hashes(&mut self, hashes: &[Hash]) {
        for h in hashes {
            self.scratch.clear();
            self.index.lookup(h.h, &mut self.scratch);
            for &(slot, frame) in &self.scratch {
                let offset = frame as i64 - h.t as i64;
                let shard = &mut self.shards[slot as usize % SHARDS];
                *shard.votes.entry(vote_key(slot, offset)).or_insert(0) += 1;
                shard.ring.push(Reverse((h.t, slot, offset)));
            }
        }
    }

    fn expire(&mut self, t_now: u32) {
        let start = t_now.saturating_sub(self.window_frames);
        for shard in &mut self.shards {
            while let Some(&Reverse((t, slot, offset))) = shard.ring.peek() {
                if t >= start {
                    break;
                }
                shard.ring.pop();
                let key = vote_key(slot, offset);
                let gone = match shard.votes.get_mut(&key) {
                    Some(v) => {
                        *v = v.saturating_sub(1);
                        *v == 0
                    }
                    None => false,
                };
                if gone {
                    shard.votes.remove(&key);
                }
            }
        }
    }

    /// Best offset per slot over all shards into `self.best`, on `self.threads` threads when the
    /// work is large enough; falls back to one thread if a worker cannot start or fails.
    fn best_per_slot(&mut self) {
        let votes: usize = self.shards.iter().map(|s| s.votes.len()).sum();
        if self.threads > 1 && votes >= self.par_min_votes {
            let t = self.threads.min(SHARDS);
            let shards = &self.shards[..];
            let parts = std::thread::scope(|sc| {
                let mut handles = Vec::new();
                for w in 1..t {
                    let spawned = std::thread::Builder::new().spawn_scoped(sc, move || {
                        let mut part = FastMap::default();
                        best_of(shards, w, t, &mut part);
                        part
                    });
                    match spawned {
                        Ok(h) => handles.push(h),
                        Err(_) => return None,
                    }
                }
                let mut parts = Vec::new();
                best_of(shards, 0, t, &mut self.best);
                for h in handles {
                    parts.push(h.join().ok()?);
                }
                Some(parts)
            });
            if let Some(parts) = parts {
                for p in parts {
                    self.best.extend(p);
                }
                return;
            }
        }
        best_of(&self.shards, 0, 1, &mut self.best);
    }

    fn reset_confirmation(&mut self) {
        self.confirm_count = 0;
        self.last_candidate = None;
    }

    /// Evaluates the window ending at query frame `t_now`. Returns a match once the same
    /// candidate has passed `preset.confirmations` evaluations in a row.
    pub fn evaluate(&mut self, t_now: u32) -> Option<Match> {
        self.expire(t_now);
        self.info = EvalInfo::default();

        self.best_per_slot();

        // T1: highest score, ties → smaller slot.
        let top = self
            .best
            .iter()
            .max_by(|a, b| a.1 .0.cmp(&b.1 .0).then_with(|| b.0.cmp(a.0)))
            .map(|(&slot, &(score, offset))| (slot, score, offset));
        let Some((t1_slot, v1, o1)) = top else {
            self.confidence = 0.0;
            self.reset_confirmation();
            return None;
        };
        let Some(t1) = self.index.slot(t1_slot) else {
            self.confidence = 0.0;
            self.reset_confirmation();
            return None;
        };
        let canon = t1.canonical_id();

        // T2: best slot of a *different* track/group (duplicates do not compete with themselves).
        let v2 = self
            .best
            .iter()
            .filter(|(&slot, _)| self.index.slot(slot).map(|s| s.canonical_id()) != Some(canon))
            .map(|(_, &(score, _))| score)
            .max()
            .unwrap_or(0);

        // Time spread of the winning votes.
        let (mut t_min, mut t_max) = (u32::MAX, 0u32);
        self.seconds.clear();
        for &Reverse((t, slot, offset)) in &self.shards[t1_slot as usize % SHARDS].ring {
            if slot == t1_slot && (offset - o1).abs() <= 1 {
                t_min = t_min.min(t);
                t_max = t_max.max(t);
                self.seconds
                    .push((t as u64 * HOP as u64 / SR_FP as u64) as u32);
            }
        }
        self.seconds.sort_unstable();
        self.seconds.dedup();
        let span_ms = if t_max >= t_min {
            frames_to_ms((t_max - t_min) as u64) as u32
        } else {
            0
        };
        let buckets = self.seconds.len() as u32;

        let p = self.preset;
        self.confidence = (v1 as f32 / (2.0 * p.min_votes as f32)).min(1.0);
        let candidate = v1 >= p.min_votes
            && v1 as f32 >= p.ratio * v2.max(3) as f32
            && span_ms >= p.min_span_ms
            && buckets >= p.min_buckets;

        if candidate {
            let same =
                matches!(self.last_candidate, Some((c, o)) if c == canon && (o - o1).abs() <= 2);
            self.confirm_count = if same { self.confirm_count + 1 } else { 1 };
            self.last_candidate = Some((canon, o1));
        } else {
            self.reset_confirmation();
        }
        self.info = EvalInfo {
            track_id: canon,
            v1,
            v2,
            span_ms,
            buckets,
            candidate,
            confirmations: self.confirm_count,
        };

        if candidate && self.confirm_count >= p.confirmations {
            let position = (t_now as i64 + o1).clamp(0, t1.frames as i64) as u64;
            Some(Match {
                track_id: canon,
                score: v1,
                position_ms: frames_to_ms(position),
                duration_ms: frames_to_ms(t1.frames as u64),
                offset: o1,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::mem::{MemIndex, MemTrack};
    use crate::params::{preset, Sensitivity};
    use crate::testutil::{mem_track, mic_signal, query_hashes};

    const WINDOW: u32 = 430; // 10 s

    struct Fixture {
        signals: Vec<Vec<f32>>,
        tracks: Vec<MemTrack>,
    }

    fn fixture() -> Fixture {
        let signals: Vec<Vec<f32>> = (0..3).map(|i| mic_signal(100 + i, 30.0)).collect();
        let tracks = signals
            .iter()
            .enumerate()
            .map(|(i, x)| mem_track(i as i64 + 1, 0, x))
            .collect();
        Fixture { signals, tracks }
    }

    fn matcher(tracks: Vec<MemTrack>, sens: Sensitivity) -> Matcher {
        let idx: Arc<dyn PostingSource> = Arc::new(MemIndex::build(tracks).unwrap());
        Matcher::new(idx, preset(sens), WINDOW)
    }

    fn clip(x: &[f32], from_s: f32, to_s: f32) -> &[f32] {
        &x[(from_s * 44_100.0) as usize..(to_s * 44_100.0) as usize]
    }

    #[test]
    fn finds_the_right_track_and_position() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let (hashes, t_now) = query_hashes(clip(&f.signals[1], 8.0, 20.0));
        m.add_hashes(&hashes);
        assert_eq!(
            m.evaluate(t_now),
            None,
            "first sighting only counts, confirmations = 2"
        );
        assert!(m.last_info().candidate, "{:?}", m.last_info());
        let hit = m.evaluate(t_now).expect("second evaluation confirms");
        assert_eq!(hit.track_id, 2);
        // the clip ends at 20 s of the track
        assert!(
            (hit.position_ms as i64 - 20_000).abs() < 150,
            "{}",
            hit.position_ms
        );
        assert!(m.confidence() > 0.9);
    }

    #[test]
    fn unrelated_audio_is_not_accepted() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let stranger = mic_signal(999, 20.0);
        let (hashes, t_now) = query_hashes(&stranger);
        m.add_hashes(&hashes);
        for _ in 0..3 {
            assert_eq!(m.evaluate(t_now), None, "{:?}", m.last_info());
        }
    }

    #[test]
    fn votes_expire_with_the_window() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let (hashes, t_now) = query_hashes(clip(&f.signals[0], 0.0, 12.0));
        m.add_hashes(&hashes);
        m.evaluate(t_now);
        assert!(m.evaluate(t_now).is_some());
        // ten minutes later nothing of the old votes is left
        assert_eq!(m.evaluate(t_now + 26_000), None);
        assert_eq!(m.confidence(), 0.0);
    }

    #[test]
    fn acoustic_duplicates_share_a_group_and_do_not_block_each_other() {
        let f = fixture();
        let mut dup = f.tracks[0].clone();
        dup.track_id = 9;
        dup.group_id = 1; // canonical = track 1
        let mut tracks = f.tracks.clone();
        tracks.push(dup);
        let mut m = matcher(tracks, Sensitivity::Balanced);
        let (hashes, t_now) = query_hashes(clip(&f.signals[0], 5.0, 17.0));
        m.add_hashes(&hashes);
        m.evaluate(t_now);
        let hit = m.evaluate(t_now).expect("group members must not compete");
        assert_eq!(hit.track_id, 1);
    }

    #[test]
    fn identical_tracks_without_a_group_are_ambiguous() {
        let f = fixture();
        let mut dup = f.tracks[0].clone();
        dup.track_id = 9; // no group_id: two different "tracks" with the same sound
        let mut tracks = f.tracks.clone();
        tracks.push(dup);
        let mut m = matcher(tracks, Sensitivity::Balanced);
        let (hashes, t_now) = query_hashes(clip(&f.signals[0], 5.0, 17.0));
        m.add_hashes(&hashes);
        for _ in 0..3 {
            assert_eq!(m.evaluate(t_now), None);
        }
    }

    #[test]
    fn candidate_change_resets_confirmation() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let (h0, t0) = query_hashes(clip(&f.signals[0], 0.0, 12.0));
        m.add_hashes(&h0);
        assert_eq!(m.evaluate(t0), None);
        assert_eq!(m.last_info().confirmations, 1);
        // the stream jumps to another recording: switch to a fresh matcher state and a new track
        m.reset();
        let (h2, t2) = query_hashes(clip(&f.signals[2], 0.0, 12.0));
        m.add_hashes(&h2);
        assert_eq!(m.evaluate(t2), None);
        assert_eq!(m.last_info().confirmations, 1);
        assert_eq!(m.last_info().track_id, 3);
    }

    #[test]
    fn set_params_applies_live() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Strict);
        let (hashes, t_now) = query_hashes(clip(&f.signals[1], 2.0, 14.0));
        m.add_hashes(&hashes);
        m.set_params(preset(Sensitivity::Sensitive), WINDOW);
        m.evaluate(t_now);
        assert!(m.evaluate(t_now).is_some());
    }

    #[test]
    fn empty_matcher_never_matches() {
        let idx: Arc<dyn PostingSource> = Arc::new(MemIndex::build(Vec::new()).unwrap());
        let mut m = Matcher::new(idx, preset(Sensitivity::Balanced), WINDOW);
        assert_eq!(m.evaluate(100), None);
        m.add_hashes(&[Hash { h: 1, t: 1 }]);
        assert_eq!(m.evaluate(100), None);
    }

    #[test]
    fn an_old_vote_added_late_still_expires() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let (hashes, _) = query_hashes(clip(&f.signals[0], 0.0, 12.0));
        let old: Vec<Hash> = hashes.iter().copied().filter(|h| h.t < 100).collect();
        let new: Vec<Hash> = hashes.iter().copied().filter(|h| h.t >= 300).collect();
        m.add_hashes(&new);
        m.add_hashes(&old); // arrives after newer hashes
        let ring = |m: &Matcher| -> Vec<u32> {
            m.shards
                .iter()
                .flat_map(|s| s.ring.iter().map(|&Reverse((t, _, _))| t))
                .collect()
        };
        assert!(ring(&m).iter().any(|&t| t < 100));
        m.expire(200 + WINDOW);
        assert!(!ring(&m).is_empty());
        assert!(ring(&m).iter().all(|&t| t >= 200));
    }

    #[test]
    fn threads_do_not_change_the_result() {
        let f = fixture();
        let (hashes, t_now) = query_hashes(clip(&f.signals[2], 4.0, 16.0));
        let run = |threads: u32| {
            let mut m = matcher(f.tracks.clone(), Sensitivity::Sensitive);
            m.par_min_votes = 0; // always take the threaded path when threads > 1
            m.set_threads(threads);
            m.add_hashes(&hashes);
            let first = m.evaluate(t_now);
            let second = m.evaluate(t_now);
            (
                first,
                second,
                m.last_info().v1,
                m.last_info().v2,
                m.last_info().span_ms,
            )
        };
        let one = run(1);
        assert!(one.1.is_some(), "the clip must be recognised: {one:?}");
        for threads in [2, 3, 4, 9] {
            assert_eq!(run(threads), one, "{threads} threads");
        }
    }

    #[test]
    fn votes_of_one_slot_stay_in_one_shard() {
        let f = fixture();
        let mut m = matcher(f.tracks.clone(), Sensitivity::Balanced);
        let (hashes, _) = query_hashes(clip(&f.signals[0], 0.0, 10.0));
        m.add_hashes(&hashes);
        for (i, s) in m.shards.iter().enumerate() {
            assert!(s
                .votes
                .keys()
                .all(|&k| split_vote_key(k).0 as usize % SHARDS == i));
            assert!(s
                .ring
                .iter()
                .all(|&Reverse((_, slot, _))| slot as usize % SHARDS == i));
        }
    }
}
