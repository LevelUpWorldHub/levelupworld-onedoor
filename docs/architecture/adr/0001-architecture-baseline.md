# ADR-0001: Architecture baseline — Rust modular monolith on a single-file Relate graph, with agents, a Monitor and approval gates

## Status
Accepted — 2026-12-11 (retroactive baseline; applies the 10-pillar Software Architecture standard to the code shipped for the Relate by Neo4j hackathon).

## Context
Benefits eligibility is a *graph* problem: enrolment in one program qualifies a household for others. The product must (a) rank the single best first application with citations, (b) be verifiable offline by judges, (c) handle sensitive household data safely if a case is ever saved, (d) show a credible post-quantum security posture without overclaiming, and (e) never take a production action (publish, deploy, submit) without recorded owner approval. It is deployed as a public demo on Vercel but must also run entirely offline.

## Decision
1. **Language/runtime:** Rust (edition 2021), one crate `onedoor` (lib + bin), Apache-2.0.
2. **Store:** Relate single-file graphs — public `store/onedoor.rl`, signed ledger `runtime/audit.rl`, opt-in encrypted `runtime/cases.rl`. Ingest and Link are single transactions.
3. **Modular monolith with rank-ordered layers:** `model/graph/gate/pqc/tiering` (0) < `selfheal/transit` (1) < `audit/cases/compliance/agents` (2) < `pipeline` (3) < `server` (4). A module may only depend on lower ranks.
4. **Capability confinement:** HTTP crate only in `server.rs`; `std::process` only in `main.rs`; Relate only in graph-facing modules; crypto crates only in `pqc.rs`/`transit.rs`; no `std::net`, no `unsafe`, no timers/cron.
5. **Agent pipeline** (Ingest → Link → Answer → Checker) supervised by a **Monitor** that never mutates; failures become `StepFailure`s that flow through **self-heal** (diagnose → content-hashed proposal → approval `Gate` → apply → rerun only that step).
6. **Hybrid post-quantum crypto** (ML-KEM-768 + X25519, ML-DSA-65 + Ed25519, AES-256-GCM, HKDF-SHA-256) for transit, at-rest key wrapping and ledger signatures; honest limits documented in `SECURITY.md`.
7. **Release gate:** `onedoor release <action>` is a dry run unless `--execute` *and* `runtime/release-approvals.json` names the exact action and approver; it writes a plan only — the binary holds no credentials.
8. **Event-driven only:** CLI, API call or CI; no schedules.
9. **Hosting adapter:** `deploy/vercel` (Node shim booting the musl static binary, fail-closed without `ONEDOOR_KEYS_JSON`, `ONEDOOR_CASES=off`), optional AuraDB mirror of the public graph.
10. **Enforcement:** `scripts/architecture-fitness.py` in CI beside `cargo test --locked` and `monitor --ci`.

## Alternatives considered
| Option | Why not |
|---|---|
| Relational DB (Postgres) with recursive CTEs | Path traversal with cited edges is the product; a graph makes `CONFERS*1..3` first-class and fits the hackathon's Relate/Neo4j brief |
| Neo4j server only | Needs network + credentials for judges; single file lets `verify-judge.sh` run offline |
| LLM-driven agents | Non-deterministic eligibility answers are unacceptable for benefits advice; agents are deterministic and independently checked |
| Classical-only crypto | Long-lived sensitive case data warrants hybrid PQ now; hybrid keeps classical assurance if a PQ crate has a flaw |
| Auto-applying self-heal fixes | Silent data/rule changes are unsafe; only no-data-change `Retry` is automatic |
| Microservices per agent | One process, one store, one team; the agents share a transaction boundary |

## Consequences
**Positive:** offline-verifiable proof; every answer traceable to an official source; strong confinement of risky capabilities; safe-by-default operations; clear seams to swap storage (Neo4j) or hosting (container).
**Negative / accepted:** single-writer store and small scale; young PQ crates pinned by version; Vercel cold starts do real work (bundle copy, key ring, startup pipeline); the Node shim is outside the Rust type system.
**Follow-ups:** (a) any new crate must be added to the supply-chain allow-list with an ADR; (b) add `/api/v2` + ADR for breaking API changes; (c) if hosting moves off Vercel, delete `deploy/vercel` and keep the Rust crate unchanged; (d) re-run the 14-point security gate before any production release.
