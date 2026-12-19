"""Offline replay of AudioID matcher decisions from `audioid-cli eval --trace` files.

Replays what ListenEngine does with a preset: evaluate every `eval_ms` once 3 s are listened;
candidate = v1>=min_votes & v1>=ratio*max(v2,3) & span>=min_span & buckets>=min_buckets; the same
candidate (canonical id, offset within 2 frames) must repeat `confirmations` evaluations in a row.

Usage: audioid-cli eval --lib L --trace t.bin --trace-only ...; then
  python3 -I tools/preset_replay.py t.bin --cfg 14 2.5 2000 3 2 --cfg 14 2.5 3000 3 2
"""
import numpy as np

BLOCK_MS = 100
MIN_LISTEN_MS = 3000


def load_trace(path):
    """-> (cond[Q], true_id[Q], rows[Q,B,6] int32), clips padded with 'no votes' to the longest."""
    buf = open(path, "rb").read()
    pos, recs = 0, []
    while pos < len(buf):
        cond = int.from_bytes(buf[pos:pos + 4], "little")
        true = int.from_bytes(buf[pos + 4:pos + 12], "little", signed=True)
        n = int.from_bytes(buf[pos + 12:pos + 16], "little")
        pos += 16
        arr = np.frombuffer(buf, dtype="<i4", count=n * 6, offset=pos).reshape(n, 6)
        pos += n * 24
        recs.append((cond, true, arr))
    bmax = max(r[2].shape[0] for r in recs)
    rows = np.zeros((len(recs), bmax, 6), dtype=np.int32)
    rows[:, :, 0] = -1  # canon = -1: no votes
    for i, (_, _, a) in enumerate(recs):
        rows[i, :a.shape[0]] = a
        rows[i, :a.shape[0], 0] = np.where(a[:, 0] == -1, -1, a[:, 0])
    return (np.array([r[0] for r in recs]), np.array([r[1] for r in recs]), rows)


def eval_points(nblocks, k):
    idx = np.arange(k - 1, nblocks, k)
    return idx[(idx + 1) * BLOCK_MS >= MIN_LISTEN_MS]


def replay(rows, k, cfgs, chunk=64, reach=False):
    """cfgs: float array [C,5] = min_votes, ratio, min_span_ms, min_buckets, confirmations.
    -> first[C,Q] index into eval points (-1 = never), canon_at[C,Q], t_ms[C,Q] (inf = never)."""
    Q, B, _ = rows.shape
    idx = eval_points(B, k)
    E = len(idx)
    canon = rows[:, idx, 0]
    off = rows[:, idx, 1]
    v1 = rows[:, idx, 2].astype(np.float32)
    v2 = np.maximum(rows[:, idx, 3], 3).astype(np.float32)
    span = rows[:, idx, 4]
    bk = rows[:, idx, 5]
    has = canon >= 0
    same = np.zeros((Q, E), dtype=bool)
    same[:, 1:] = (canon[:, 1:] == canon[:, :-1]) & (np.abs(off[:, 1:] - off[:, :-1]) <= 2)
    C = len(cfgs)
    t_ms = np.full((C, Q), np.inf)
    canon_at = np.full((C, Q), -1, dtype=np.int32)
    ends = (idx + 1) * BLOCK_MS
    reach_cnt = np.zeros((C, 4), dtype=np.int64)
    for c0 in range(0, C, chunk):
        cf = cfgs[c0:c0 + chunk]
        mv = cf[:, 0][:, None, None]
        ra = cf[:, 1][:, None, None]
        ms = cf[:, 2][:, None, None]
        mb = cf[:, 3][:, None, None]
        cn = cf[:, 4][:, None]
        cand = (has[None] & (v1[None] >= mv) & (v1[None] >= ra * v2[None])
                & (span[None] >= ms) & (bk[None] >= mb))
        n = len(cf)
        s = np.zeros((n, Q), dtype=np.int16)
        prev = np.zeros((n, Q), dtype=bool)
        done = np.zeros((n, Q), dtype=bool)
        for e in range(E):
            ce = cand[:, :, e]
            s = np.where(ce, np.where(prev & same[None, :, e], s + 1, 1), 0)
            if reach:
                for L in range(4):
                    reach_cnt[c0:c0 + n, L] += (s == L + 1).sum(1)
            acc = ce & (s >= cn) & ~done
            if acc.any():
                t_ms[c0:c0 + n][acc] = ends[e]
                ca = np.broadcast_to(canon[None, :, e], acc.shape)
                canon_at[c0:c0 + n][acc] = ca[acc]
                done |= acc
            prev = ce
    if reach:
        return t_ms, canon_at, reach_cnt
    return t_ms, canon_at


def summarize(t_ms, canon_at, true_id, cond, window_s=10, clip_s=30.0):
    """Per config and condition: recall in clip/window, wrong, mean time with a clip-length penalty.
    -> dict of arrays shaped [C, ncond]."""
    conds = np.unique(cond)
    C = t_ms.shape[0]
    out = {k: np.zeros((C, len(conds))) for k in
           ("rec_clip", "rec_win", "wrong", "med", "p95", "et")}
    for j, cd in enumerate(conds):
        m = cond == cd
        t = t_ms[:, m] / 1000.0
        ok = (canon_at[:, m] == true_id[m][None]) & np.isfinite(t)
        wrong = np.isfinite(t) & ~ok
        n = m.sum()
        out["rec_clip"][:, j] = ok.sum(1) / n
        out["rec_win"][:, j] = (ok & (t <= window_s)).sum(1) / n
        out["wrong"][:, j] = wrong.sum(1)
        tt = np.where(ok, t, np.nan)
        srt = np.sort(np.where(ok, t, np.inf), axis=1)
        cnt = ok.sum(1)
        for name, p in (("med", 0.5), ("p95", 0.95)):
            # same nearest-rank rule as audioid-cli `percentile` (round half up)
            ix = np.floor((np.maximum(cnt, 1) - 1) * p + 0.5).astype(int)
            v = srt[np.arange(C), ix]
            out[name][:, j] = np.where(cnt > 0, v, np.nan)
        out["et"][:, j] = np.where(ok, t, clip_s).mean(1)
    return out, conds


def false_accepts(t_ms, canon_at):
    """Number of accepts per config on negative segments (all are false)."""
    return np.isfinite(t_ms).sum(1)


def main():
    import argparse

    ap = argparse.ArgumentParser(
        description="Replay matcher thresholds on a trace written by `audioid-cli eval --trace`.")
    ap.add_argument("trace")
    ap.add_argument("--eval-ms", type=int, default=500, help="evaluation interval (multiple of 100)")
    ap.add_argument("--cfg", nargs=5, type=float, action="append", required=True,
                    metavar=("MIN_VOTES", "RATIO", "MIN_SPAN_MS", "MIN_BUCKETS", "CONFIRMATIONS"),
                    help="one set of thresholds; repeat the option to compare several")
    ap.add_argument("--window-s", type=float, default=10.0)
    ap.add_argument("--clip-s", type=float, default=30.0)
    a = ap.parse_args()
    cond, true_id, rows = load_trace(a.trace)
    t_ms, canon_at = replay(rows, max(1, a.eval_ms // BLOCK_MS), np.array(a.cfg, dtype=np.float64))
    out, conds = summarize(t_ms, canon_at, true_id, cond, a.window_s, a.clip_s)
    for i, cfg in enumerate(a.cfg):
        print("cfg", " ".join(f"{v:g}" for v in cfg))
        print("cond  recall(clip)  recall(window)  wrong  median_s  p95_s  E[T]_s")
        for j, cd in enumerate(conds):
            print(f"{cd:>4}  {out['rec_clip'][i, j] * 100:11.1f}%  {out['rec_win'][i, j] * 100:13.1f}%  "
                  f"{int(out['wrong'][i, j]):5d}  {out['med'][i, j]:8.1f}  {out['p95'][i, j]:5.1f}  "
                  f"{out['et'][i, j]:6.1f}")


if __name__ == "__main__":
    main()
