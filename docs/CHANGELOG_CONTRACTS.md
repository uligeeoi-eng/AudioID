# CHANGELOG_CONTRACTS

Shared file (00 §0 rule 4): every contract change needs an entry here and a `PROTOCOL_VERSION` bump. Do not change contracts silently.

## Android shell (03)
No contract change. The shell implements 00 §8 as written (all 41 UI commands of §8.3, the 9 internal commands of §8.3a, the
events of §8.4, `CoreApi` of §8.6). Open questions that may *lead* to a contract change are tracked in `DECISIONS_LOG.md`
(section "Open questions"), not here.

## Rust core (02)
No contract change. Where 02 deviates from 00 the deviation is softer than the contract and is listed in `DECISIONS_LOG.md` Part 1 (e.g. R-11: `library.list` accepts a missing `sort`/`offset`).

## Integration (2026-12-07)
No contract change. Clarification only: for `backup.*_to_fd`, `pack.*_to_fd`, `pack.import_from_fd`, `logs.export_to_fd` the caller (Kotlin) keeps ownership of `fd` and closes it after the reply; Rust works on a duplicate (DECISIONS_LOG I-02).

## Robust listening (2026-12-16)
Additive: a new boolean setting `listen.robust` (default `false`, 00 §7.4). While it is on, `ListenState.window_ms` is at least 20000. No command, event or shape changed, so `PROTOCOL_VERSION` stays as it is, like for `listen.threads` and `listen.custom.*` (DECISIONS_LOG I-48).

## Preset tuning (2026-12-19)
No contract change. The default of `listen.custom.min_span_ms` is now 2000 (was 3000), so a fresh `custom` equals `balanced`; the setting's type, range and key are the same, `PROTOCOL_VERSION` stays as it is. The built-in presets `strict` and `balanced` changed their thresholds (DECISIONS_LOG I-49, I-50: `strict` `min_votes` 20 → 16); nothing a client reads or sends changed.
