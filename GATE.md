# GATE: STOPPED (2026-12-10, ~8:34 PM PT)

The 3-cycle stress gate stopped at **cycle 2**. Per Mark's instruction ("If any cycle fails, stop and report"),
**nothing was deployed** and DEVPOST-ENTRY.md was not packaged as gate-passed.

| Cycle | Suite | Injected | Caught | Fixed | Audit chain | Est. tokens | Est. cost units | Result |
|---|---|---|---|---|---|---|---|---|
| 1 | 47/47 | 4 | 4 | 4 | ok, 0 inconsistent rows | 2,030 | 6,648 | PASS |
| 2 | 47/47 | 5 | 3 | 4 | ok, 0 inconsistent rows | 1,694 | 6,576 | FAIL |
| 3 | not run | | | | | | | |

Cycle 2 failures:
1. `dangling_edge` (confers snap->ghost_program) was never reported. A `bad_threshold` planted on snap in the same cycle
   quarantined snap; the quarantine dropped snap's outgoing edges, so the dangling edge was silently removed and never
   logged as a violation. This is a real monitor blind spot. Proposed fix: check edges against the full dataset before
   quarantine, and audit-log every edge dropped by a quarantine.
2. `transient:ingest:1` never fired. A harness defect: the injection env var reached only the first build run, which
   stopped at validate before ingest ran. The run passed, but the retry was not exercised.

Raw results: runtime/stress-20261210T203403.json (gitignored). Rows: runtime/stress.rl (:StressCycle/:StressInjection), runtime/routing.db (saver-bot routing_decisions).
Tokens are ESTIMATES (chars/4 + 150 output); OneDoor makes no model calls.
