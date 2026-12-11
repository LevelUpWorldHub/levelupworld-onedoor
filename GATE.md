# GATE: PASSED (fresh run 20261210T203834, Dec 10, 2026 ~8:38 PM PT)

History: the first gate run (~8:34 PM PT) **stopped at cycle 2** and nothing was deployed. Two causes:
(1) a real monitor blind spot: quarantining a program silently dropped its links, so a dangling link on the same node was never reported;
(2) a harness bug: the transient ingest injection lived in-process and never reached the run that executed ingest.
Fixes (Mark approved 8:36 PM PT): quarantine now classifies every dropped link against the full dataset first, writes a
`quarantine_edge_drop` audit row per link and a `DanglingEdge` violation for each dangling one; transient counters persist in a file
so only the run that reaches the step consumes them. New tests: a same-node collision regression, a proptest that quarantine never
silently drops a link, and a cross-process transient-injection test (suite 47 → 50).

| Cycle | Tests | Injected | Caught | Self-healed | Audit chain | Est. tokens | Est. cost units | Baseline tokens (all top tier, no cache) | Result |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 50/50 | 5 | 5 | 5 | ok, 45 rows, 0 inconsistent | 2,432 | 8,256 | 7,480 / 29,920 | PASS |
| 2 | 50/50 | 5 | 5 | 5 | ok, 44 rows, 0 inconsistent | 1,961 | 7,644 | 7,010 / 28,040 | PASS |
| 3 | 50/50 | 6 | 6 | 6 | ok, 62 rows, 0 inconsistent | 1,510 | 5,840 | 8,702 / 34,808 | PASS |

Injections: c1 missing_source, dangling_edge, plaintext_case, transient ingest, transient link×2 · c2 bad_threshold + dangling_edge
on the same node (snap), missing_consent, retention, transient ingest · c3 the same collision again, pii_dataset, plaintext_case,
transient ingest×2, heal-cap overrun on check (escalated to one full rerun, then recovered).
Tokens fell 2,432 → 1,961 → 1,510 (−38%). They are **estimates** (chars/4 + 150 output tokens); OneDoor makes no model calls.
Cost units = tokens × tier price (T0 0, T1 1, T2 4). Rows: `runtime/stress.rl` (`:StressCycle`, `:StressInjection`, hashes b63f7a56…, 94848b6b…, 7efeaec6…), routing rows in `runtime/routing.db`.

## Deployment (auto-deploy on pass, per Mark 8:30 PM PT)

- Production URL: https://levelupworld-onedoor.vercel.app (team xbookings, project levelupworld-onedoor)
- Deployment: `dpl_J3KiP398EQjEqmEoJjTvnJFgNhLt` (first deploy, embedded graph only: `dpl_Fh6tApXYYse5UoZRWLmbrCAYzvvh`)
- Production mode: cases off (ephemeral disk), monitor on every API call, startup pipeline must pass before serving, fresh hybrid key ring from a sensitive env var (never from `keys/`), Aura via encrypted env vars.
- Smoke: 16/16 pass (`scripts/smoke_prod.py`), including the hybrid PQC transit round trip with a pinned key, the wrong-pin rejection, PII/consent blocks, signed audit chain, Aura read (14 programs, 19 CONFERS via Bolt) and an Aura write (deduped `:Trajectory`, seen count increments).
- Decision row: `runtime/deploy-decision.json`, content hash 88c47bf7…, stored in `runtime/stress.rl` and in Aura as `:DeploymentDecision`.
