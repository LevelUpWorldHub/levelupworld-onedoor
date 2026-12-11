# Architecture

```
            data/programs.json (cited public rules)
                        │
   ┌────────────────────▼──────────────────────────── pipeline (src/pipeline.rs) ─────────┐
   │ startup → validate → ingest → link → check → cases_audit                             │
   │   │          │         │       │       │          │                                  │
   │ Monitor    Monitor   Ingest   Link   Checker    Monitor   ← agents share one store   │
   │ (keys,     (cites,   agent    agent  agent      (encryption, consent, basis,         │
   │  rules,    ranges,   (1 tx)   (1 tx) (counts +   retention, allowlist)              │
   │  ledger)   PII)                       smoke)                                         │
   └──────────────┬───────────────────────────────────────────────────────────────────────┘
                  │ failure → diagnose(point) → Proposal(id, minimal fix) → Gate? → apply → rerun ONLY that step
                  │            cap 3 → one full rerun → stop     integrity failure → human
                  ▼
   store/onedoor.rl  (Relate single file, public)     runtime/audit.rl (signed, hash-chained :AuditRow)
                  │                                    runtime/cases.rl (opt-in, AES-256-GCM fields, ML-KEM-wrapped DEK)
                  ▼
   API (src/server.rs): Monitor → Answer agent → Checker agent → [encrypted case write → Monitor]
     /api/screen (plain, loopback UI)    /api/secure/* (hybrid ML-KEM-768+X25519 / ML-DSA-65+Ed25519)
     /api/graph  /api/search (full-text SEARCH)  /api/audit  /api/compliance
   Outside agents: relate serve --mcp stdio --database store/onedoor.rl --read-only
```

## Agents

- **Ingest:** deletes and rebuilds every node in one explicit transaction, so a failure rolls back to the previous graph.
- **Link:** checks both endpoints of every relationship first, so a dangling reference fails at `confers:<from>-><to>`. It then writes all relationships in one transaction.
- **Answer:**
  - computes the income share of the 2026 HHS guideline and checks it against thresholds and conditions;
  - walks `MATCH path = (a:Program)-[:CONFERS*1..3]->(b:Program)` from what the household likely qualifies for;
  - ranks "first doors" by how many unlocked programs each opens;
  - ranks channels by `ACCEPTS` coverage and documents by reuse.
- **Checker:** recomputes the poverty percentage, re-checks each "likely" income test against the stored threshold, and re-queries each hop of each unlock path for a cited `CONFERS` edge. A failed check blocks the answer.
- **Monitor:** enforces security and compliance (see SECURITY.md and COMPLIANCE.md). It never changes data itself; it raises `StepFailure`s.

## Self-heal

- **Diagnosis:** `selfheal::diagnose` is pure and deterministic. The proposal id is a hash of the step, point, code and fix, so a dry-run proposal is the exact thing a human approves and the next run recognizes.
- **Approvals:** `Gate` holds approved proposal ids, from memory in tests or from `runtime/approvals.json`. `Retry`, which changes no data, is the only fix applied without approval.
- **Logging:** each attempt is logged as `trajectory` or `violation`, then `self_heal_proposal`, then `self_heal_applied`. Cap overruns are logged as `escalation`.
- **Event-driven only:** runs happen on a CLI command, an API call or CI (push or PR). There are no timers or cron jobs.

## Production gate

`onedoor release <action>` is a dry run by default. With `--execute` it refuses unless `runtime/release-approvals.json` names that exact action with an approver. Even when approved, it only writes a plan file: OneDoor holds no credentials.
