"""Search the six recognition numbers of one preset (DECISIONS_LOG I-50).

Needs traces written by `audioid-cli eval --trace ... --trace-only` (clips of the library) and by
`audioid-cli eval-fp --trace-seg-s 240 --trace ...` (whole-file audio that is NOT in the library);
`tools/preset_replay.py` documents the replay. The rule, in short:

  * risk: false candidates are counted as episodes on the foreign audio, by how long they last,
    at a 200 ms resolution: N(tau) = episodes lasting at least tau ms. A configuration
    (interval k, votes, ratio, span, buckets, confirmations) is allowed when, on every negative
    set, N(0), N(one confirmation short) and N(accept time) are no larger than with the current
    preset, and its accept time (confirmations - 1) * k is not shorter;
  * speed: among the allowed ones, the lowest mean time to recognition over all conditions, with
    no condition slower than the current preset (+0.1 s), recall not lower (-1.1 pp) and no
    more wrong matches;
  * ties (within 0.03 s) go to the safest numbers (highest votes, ratio, span, buckets).

Example:
  python3 tools/preset_search.py --base 5,14,2.5,2000,3,2 --min-conf 2 --pos tune.bin \\
      --neg A=negA_clean.bin,negA_noise.bin --neg B=negB_clean.bin
"""
import argparse
import math
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # the sibling tools/preset_replay.py
import preset_replay as R  # noqa: E402

VOTES = list(range(8, 42, 2))
RATIO = [1.5 + 0.25 * i for i in range(11)]
SPAN = list(range(1500, 6500, 500))
BUCKETS = [1, 2, 3, 4, 5]
INTERVALS = [2, 3, 4, 5, 6, 7, 8, 10]      # in 100 ms blocks
LEVELS = 12


def episodes(rows, grid):
    """N[g, L-1]: episodes of >= L consecutive candidate evaluations (200 ms apart)."""
    idx = R.eval_points(rows.shape[1], 2)
    canon, off = rows[:, idx, 0], rows[:, idx, 1]
    v1 = rows[:, idx, 2].astype(np.float32)
    v2 = np.maximum(rows[:, idx, 3], 3).astype(np.float32)
    span, bk = rows[:, idx, 4], rows[:, idx, 5]
    has = canon >= 0
    same = np.zeros(canon.shape, bool)
    same[:, 1:] = (canon[:, 1:] == canon[:, :-1]) & (np.abs(off[:, 1:] - off[:, :-1]) <= 2)
    q, e = canon.shape
    out = np.zeros((len(grid), LEVELS), np.int32)
    for c0 in range(0, len(grid), 256):
        g = grid[c0:c0 + 256]
        cand = (has[None] & (v1[None] >= g[:, 0, None, None]) & (v1[None] >= g[:, 1, None, None] * v2[None])
                & (span[None] >= g[:, 2, None, None]) & (bk[None] >= g[:, 3, None, None]))
        st = np.zeros((len(g), q), np.int16)
        prev = np.zeros((len(g), q), bool)
        for t in range(e):
            ce = cand[:, :, t]
            st = np.where(ce, np.where(prev & same[None, :, t], st + 1, 1), 0)
            for lv in range(LEVELS):
                out[c0:c0 + len(g), lv] += (st == lv + 1).sum(1)
            prev = ce
    return out


def level(tau_ms):
    return min(int(math.ceil(tau_ms / 200.0)) + 1, LEVELS)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--base", required=True, help="current preset: k(100 ms blocks),votes,ratio,span,buckets,confirmations")
    ap.add_argument("--pos", required=True, help="trace of library clips (eval --trace)")
    ap.add_argument("--neg", action="append", required=True, metavar="NAME=FILE[,FILE]")
    ap.add_argument("--min-conf", type=int, default=2, help="2 for strict and balanced, 1 for sensitive")
    ap.add_argument("--top", type=int, default=8)
    a = ap.parse_args()
    base = tuple(float(x) for x in a.base.split(","))
    kb, cb = int(base[0]), int(base[5])
    grid = np.array([[v, r, s, b] for v in VOTES for r in RATIO for s in SPAN for b in BUCKETS], float)
    key = {tuple(r): i for i, r in enumerate(grid)}
    negs = {}
    for spec in a.neg:
        name, files = spec.split("=")
        rows = np.concatenate([R.load_trace(f)[2] for f in files.split(",")])
        negs[name] = episodes(rows, grid)

    gb = key[tuple(base[1:5])]
    tau_b = (cb - 1) * kb * 100
    budget = {n: (N[gb, 0], N[gb, level(max(cb - 2, 0) * kb * 100) - 1], N[gb, level(tau_b) - 1]) for n, N in negs.items()}
    print("budget (candidate, one short, accept) per negative set:", {n: tuple(int(x) for x in v) for n, v in budget.items()})

    allowed = []
    for k in INTERVALS:
        for c in range(a.min_conf, 4):
            if (c - 1) * k * 100 < tau_b:
                continue
            ok = np.ones(len(grid), bool)
            for n, N in negs.items():
                ok &= N[:, 0] <= budget[n][0]
                ok &= N[:, level(max(c - 2, 0) * k * 100) - 1] <= budget[n][1]
                ok &= N[:, level((c - 1) * k * 100) - 1] <= budget[n][2]
            for g in np.nonzero(ok)[0]:
                allowed.append((k, *grid[g], c))
    allowed = np.array(allowed, float)
    print(len(allowed), "configurations allowed by the risk rule")

    cond, true_id, rows = R.load_trace(a.pos)

    def evaluate(cfgs):
        parts = []
        for k in sorted(set(cfgs[:, 0])):
            sub = cfgs[cfgs[:, 0] == k]
            for c0 in range(0, len(sub), 256):
                t, ca = R.replay(rows, int(k), sub[c0:c0 + 256, 1:], chunk=256)
                parts.append((sub[c0:c0 + 256], R.summarize(t, ca, true_id, cond)[0]))
        cf = np.concatenate([p[0] for p in parts])
        return cf, {m: np.concatenate([p[1][m] for p in parts]) for m in parts[0][1]}

    bc, br = evaluate(np.array([base], float))
    cf, r = evaluate(allowed)
    ok = (r["wrong"].sum(1) <= br["wrong"].sum()) & (r["rec_clip"] >= br["rec_clip"] - 0.011).all(1) \
        & (r["et"] <= br["et"] + 0.1).all(1)
    idx = np.nonzero(ok)[0]
    idx = idx[np.argsort(r["et"][idx].mean(1))]
    print(f"current: mean E[T] {br['et'].mean():.2f} s, recall {br['rec_clip'].mean() * 100:.1f} %, wrong {int(br['wrong'].sum())}")
    if not len(idx):
        print("nothing is allowed and not worse than the current preset")
        return
    best = r["et"][idx[0]].mean()
    for i in idx[:a.top]:
        k, v, ra, s, b, c = cf[i]
        print(f"  interval {int(k) * 100} ms, votes {int(v)}, ratio {ra:.2f}, span {int(s)} ms, buckets {int(b)}, "
              f"confirmations {int(c)}: mean E[T] {r['et'][i].mean():.2f} s, recall {r['rec_clip'][i].mean() * 100:.1f} %")
    tie = [i for i in idx if r["et"][i].mean() <= best + 0.03]
    safest = max(tie, key=lambda i: (cf[i][1], cf[i][2], cf[i][3], cf[i][4], cf[i][5]))
    k, v, ra, s, b, c = cf[safest]
    print(f"safest within 0.03 s of the best ({len(tie)} ties): interval {int(k) * 100} ms, votes {int(v)}, "
          f"ratio {ra:.2f}, span {int(s)} ms, buckets {int(b)}, confirmations {int(c)}")


if __name__ == "__main__":
    main()
