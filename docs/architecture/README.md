# LevelUpWorld OneDoor — Architecture (10-pillar baseline)

> Style: **hexagonal Rust modular monolith with an agent pipeline** (Ingest → Link → Answer → Checker, supervised by a Monitor) on a **single-file Relate graph**, with a post-quantum-hybrid secure channel and signed, hash-chained audit ledger.
> Decision record: [ADR-0001](adr/0001-architecture-baseline.md) · Executable rules: [fitness-functions.md](fitness-functions.md) · Existing deep dives: [../ARCHITECTURE.md](../ARCHITECTURE.md), [../../SECURITY.md](../../SECURITY.md), [../../COMPLIANCE.md](../../COMPLIANCE.md), [../../GATE.md](../../GATE.md) · Security: 14-point [pre-launch security gate](#pillar-09--evolution--production).

## Pillar 01 — Foundations & role

**What it is.** A public-benefits graph: "enrollment in A qualifies you for B" is a `CONFERS` relationship you can traverse. OneDoor ranks the **one application that opens the most doors** for a household, with a cited basis for every hop. Built for the *Relate by Neo4j* hackathon (`relate-neo4j-hackathon`).

| Stakeholder | Wants | Drives |
|---|---|---|
| Households / navigators | One clear first application, plain-language reasons | Correctness, citations, UX presets |
| Hackathon judges | Offline-verifiable proof (`scripts/verify-judge.sh`), live demo, clear Relate usage | Reproducibility, a single-file graph |
| Agencies / compliance reviewers | Rules traceable to official sources; no personal data in the public graph | Provenance, privacy |
| Security reviewers | Real post-quantum story with honest limits | Hybrid crypto, signed audit |
| The owner | No production action (publish, deploy, Devpost submit) without recorded approval | Release gate, self-heal gate |

**Constraints.** Public rules only (programs, agencies, FPL 2026 guideline, WA focus); no secrets in the repo; Apache-2.0; event-driven only (no schedulers); Relate `1.6.0` single-file store; the Vercel function must fail closed without its key ring.

**Top NFRs.**

| # | Quality attribute | Target | Enforced by |
|---|---|---|---|
| 1 | **Correctness / explainability** | Every recommendation passes an independent Checker: poverty % recomputed, each "likely" income test re-checked, every unlock hop re-queried for a cited edge | `agents.rs` Checker, `graph_tests`, `regression_tests` (+ proptest regressions) |
| 2 | **Provenance** | 100 % of programs, `CONFERS` edges and channels carry an official https source | Dataset fitness rules + Monitor at ingest |
| 3 | **Confidentiality & integrity** | Case data AES-256-GCM at rest with ML-KEM-wrapped DEK; `/api/secure/*` hybrid ML-KEM-768+X25519 and ML-DSA-65+Ed25519; audit rows signed and hash-chained | `pqc_tests`, `audit_tests`, `onedoor audit verify` |
| 4 | **Safe operation** | Self-heal fixes need an approved proposal id (only `Retry` is auto); `release --execute` needs a recorded approval | `selfheal_tests`, `gate.rs` |
| 5 | **Reproducibility / footprint** | Full offline verification in ≈ 10 s on a laptop; runtime deps allow-listed | `verify-judge.sh`, supply-chain rule |

**Functional vs non-functional.** Functional: screen a household → graph traversal → ranked first doors, channels and documents → Checker verdict → optional encrypted case write. Non-functional: the five rows above.

## Pillar 02 — Architectural thinking

| Trade-off | Chosen | Cost | Guard |
|---|---|---|---|
| Embedded single-file Relate vs a DB server | `store/onedoor.rl` single file (+ optional AuraDB mirror in the Vercel deploy) | Single-writer, small scale | Ingest is one transaction; Link is one transaction |
| Post-quantum hybrid vs classical only | Hybrid (PQ + classical) for transit/signatures/at-rest wrapping | Larger keys/ciphertexts, young crates | Honest limits table in `SECURITY.md`; pinned crate versions |
| LLM agents vs deterministic code | Deterministic agents; model tiering only governs *assistance* | Less flexible | `tiering.rs` records route decisions, makes no model calls |
| Auto-heal vs human approval | Diagnose → proposal id → gate → apply → rerun only that step; cap 3 | Slower recovery | `selfheal.rs`, `Gate` |
| Static binary on Vercel vs a long-running host | musl static binary booted by a Node shim | Cold start work (copy bundle, write key ring, startup pipeline) | Fail-closed on missing `ONEDOOR_KEYS_JSON` |

**Debt / evolutionary pressure.** `agents.rs` and `pipeline.rs` are the largest modules (225 / 300 lines) and bound by a 400-line complexity budget. The Vercel shim is JavaScript around a Rust binary; if hosting moves to a container, `deploy/vercel` can be deleted without touching `src/`.
**Conway's law.** One team and repo; the pipeline is split into *agents* by responsibility, not by team.

## Pillar 03 — Design principles · Pillar 04 — Styles & patterns

**Style: hexagonal modular monolith.** Dependencies point to strictly lower layers (enforced by rank):

| Rank | Modules (`src/`) | Role |
|---|---|---|
| 0 | `model`, `graph`, `gate`, `pqc`, `tiering` | Domain types & rules math (`Fpl`, `Program`, `Profile`), graph helpers, release gate, crypto primitives, model-route table |
| 1 | `selfheal`, `transit` | Failure diagnosis/approval protocol; hybrid secure-channel framing |
| 2 | `audit`, `cases`, `compliance`, `agents` | Signed ledger; encrypted case store; Monitor policy; Ingest/Link/Answer/Checker agents |
| 3 | `pipeline` | Orchestrator: startup → validate → ingest → link → check → cases_audit; failure → diagnose → gate → apply |
| 4 | `server` | HTTP adapter (`tiny_http`): plain loopback UI path + secure path |
| — | `main.rs` | CLI adapter (`serve`, `monitor`, `audit verify`, `release`, …) |

- **Ports & adapters.** The graph is accessed only via `relate::Connection`, confined to `graph/agents/audit/cases/pipeline`; the HTTP crate is confined to `server.rs`; crypto crates to `pqc.rs`/`transit.rs`; `std::process` to `main.rs`.
- **Simplicity / deep modules.** `selfheal::diagnose` is pure and deterministic; `Fpl::percent` is a one-line integer formula; no runtime dependency outside the allow-list.
- **Agent roles (SRP):** Ingest (rebuild graph in one tx), Link (validate endpoints, then one tx), Answer (rank), Checker (recompute and re-query), Monitor (enforce, never mutate).

## Pillar 05 — Domain modeling

| Bounded context | Core model | Notes |
|---|---|---|
| **Eligibility Knowledge** (`data/programs.json`, `model`, graph `Program/Agency/Document/Channel`) | `Program`, `Agency`, `Fpl`, `Document`, `Channel`, `CONFERS` edge (`from`, `to`, `basis`, `source`) | Public, cited rules; 14 programs, 12 agencies, 19 `CONFERS` edges, 11 documents, 10 channels |
| **Screening** (`agents` Answer/Checker) | `Profile` (income, size, state, conditions, flags) → ranked first doors, channels, documents, verdict | Stateless; pure over the graph |
| **Case Management** (`cases`) | Opt-in encrypted case record (consent + lawful basis + 30-day retention) | Never in the public graph |
| **Trust & Audit** (`audit`, `compliance`, `pqc`, `transit`) | `AuditRow` (signed, hash-chained), `Policy`, `KeyRing`, hybrid ciphertext/signature | Separate store `runtime/audit.rl` |
| **Operations** (`pipeline`, `selfheal`, `gate`, `tiering`) | `StepFailure`, `Proposal`, `Gate`, `ReleaseApproval`, model `Route` | Runtime supervision |

**Ubiquitous language:** *first door* (the application that unlocks the most others), *confers* (A's enrollment qualifies for B), *FPL* (federal poverty level guideline), *channel* (where one applies, e.g. Washington Connection), *document reuse*, *Monitor / Checker / Answer / Ingest / Link*, *proposal*, *gate*, *consent*, *lawful basis*, *key ring*.
**Anti-corruption layer:** `data/programs.json` is validated at ingest (citations present, thresholds in range, known conditions, no personal-data fields) before it becomes graph nodes; API input passes a field allowlist and direct-identifier block before reaching the agents.

## Pillar 06 — Data & persistence · Pillar 07 — Distributed systems

- **Data ownership.**
  - *Public knowledge graph:* `store/onedoor.rl` (rebuilt from `data/programs.json` by Ingest; owner = Eligibility Knowledge).
  - *Audit ledger:* `runtime/audit.rl` (owner = Trust & Audit; append-only, signed, hash-chained).
  - *Cases:* `runtime/cases.rl` (owner = Case Management; opt-in, AES-256-GCM fields, ML-KEM-wrapped DEK, retention 30 days).
  - *Keys:* a key ring generated or supplied via env (`ONEDOOR_KEYS_JSON` in production); never committed.
  - *Optional mirror:* Neo4j AuraDB (public graph only) from `deploy/vercel/api/aura.js` when `NEO4J_*` env vars are set; `neo4j/schema.cypher` defines the shape.
- **Polyglot persistence:** Relate single file (graph) + signed ledger file; no relational DB. A graph is the right model because the product *is* path traversal (`CONFERS*1..3`).
- **Transactions.** Ingest (delete+rebuild) and Link (all relationships) each run in **one explicit transaction** ⇒ failure rolls back to the previous graph; there are no cross-service sagas or outbox because there is one process and one store family.
- **Failure modes & idempotency.** Ingest/Link are idempotent (full rebuild); self-heal `Retry` is the only automatic fix and re-runs *only the failing step*, capped at 3 attempts, then one full rerun, then stop; integrity failures escalate to a human. Proposal ids are content hashes, so an approved proposal is exactly what is later applied. `/api/screen` is a read-only computation (safe to retry).
- **Distributed-systems stance.** Single node; CAP is moot. Where distribution exists (Vercel cold starts, optional Aura mirror), the function is stateless and rebuilds from the bundle each cold start; mirror failures degrade to the local graph (Bolt first, HTTPS Query API second).

## Pillar 08 — Integration & APIs

| Endpoint | Purpose | Notes |
|---|---|---|
| `GET /api/health` | Status incl. the PQ suite descriptor | read-only |
| `POST /api/screen` | Plain screening (loopback UI path) | field allowlist, direct identifiers blocked, 1 MB body cap |
| `GET /api/secure/hello`, `POST /api/secure/screen` | Hybrid ML-KEM-768+X25519 / ML-DSA-65+Ed25519 channel for agent clients | Request/response framing in `transit.rs` |
| `GET /api/graph`, `GET /api/search` | Graph view; Relate full-text `SEARCH` | read-only |
| `GET /api/audit`, `GET /api/compliance` | Ledger verification / compliance report | read-only |
| MCP | `relate serve --mcp stdio --database store/onedoor.rl --read-only` | external agents, read-only |

**Contracts & versioning.** The dataset has `dataset`/`as_of`/`fpl_2026` fields; the compliance policy has `version`; the secure channel is negotiated via `hello`. Breaking changes to request/response shapes require a path prefix change (`/api/v2/...`) and an ADR. Sync request/response only (no queues); orchestration is centralised in `pipeline.rs`.

## Pillar 09 — Evolution & production

- **Evolution.** Dataset growth = add rows to `data/programs.json` (the Monitor and dataset fitness rules gate it); add a state = new `state_option_*` fields and channels; replace Relate with Neo4j = reimplement `graph.rs` + agents' queries behind the same Cypher (`neo4j/schema.cypher` already exists).
- **Observability.** Structured audit rows for every decision (`trajectory`, `violation`, `self_heal_proposal`, `self_heal_applied`, `escalation`, `model_route`), verifiable with `onedoor audit verify`; `/api/compliance` and `onedoor monitor --ci` are the health signals; CI runs `cargo test --locked` then `monitor --ci`.
- **SLIs / SLOs.** Correctness SLI: Checker failures = 0 on shipped presets; integrity SLI: audit chain + signatures verify = 100 %; availability SLO for the live demo 99 % (hackathon scale); p95 `/api/screen` ≤ 1 s warm.
- **Resilience.** Per-step retry cap, fail-closed startup (missing keys ⇒ no serve), timeouts on Aura Bolt (4–5 s) then HTTPS fallback, request body cap.
- **Security, least privilege & secrets.** No secrets in repo; production key ring from env only; `ONEDOOR_CASES=off` in the hosted deployment (no case storage in production); production actions behind `onedoor release` dry-run + approval file; read-only MCP. The mandatory **14-point pre-launch security gate** (`pre-launch-security-gate`) applies; OneDoor has no accounts, payments, coupons or uploads (those points are N/A-by-design), while `/admin` absence, IDOR/identifier blocking, no browser-held API keys, XSS escaping in the UI, `/.env` and `/.git` blocking, SQL/Cypher-injection-safe search and AI-prompt-injection boundaries are tracked in the separate gate hardening of this repo. This baseline requires the gate to stay green.

## Pillar 10 — Practice & communication

### C4 Level 1 — System context

```mermaid
flowchart LR
  person(["Household / benefits navigator<br/>[Person]"])
  agent(["External AI agent<br/>[Person/System]<br/>via secure API or read-only MCP"])
  sys["LevelUpWorld OneDoor<br/>[Software system]<br/>Finds the one application that opens the most doors"]
  agencies[("Official program sources<br/>[External]<br/>USDA FNS, HHS, FCC, WA DSHS, ...")]
  aura[("Neo4j AuraDB<br/>[External, optional]<br/>public-graph mirror")]
  vercel["Vercel<br/>[External platform]<br/>hosts the static Rust binary"]
  person -- "screens a household (HTTPS)" --> sys
  agent -- "hybrid ML-KEM + ML-DSA channel / MCP" --> sys
  agencies -. "cited by data/programs.json (curated, offline)" .-> sys
  sys -. "mirror when NEO4J_* set" .-> aura
  sys -- "deployed on" --> vercel
```

### C4 Level 2 — Containers

```mermaid
flowchart TB
  person(["Household / navigator [Person]"])
  agent(["External agent [Person/System]"])
  subgraph sys["OneDoor"]
    shim["Vercel shim<br/>[Container: Node function]<br/>deploy/vercel/api/index.js + aura.js"]
    web["Web UI<br/>[Container: static HTML/JS]<br/>web/index.html (presets, graph view)"]
    server["HTTP server + CLI<br/>[Container: Rust binary]<br/>server.rs, main.rs"]
    pipe["Pipeline & agents<br/>[Component]<br/>pipeline.rs, agents.rs (Ingest, Link, Answer, Checker), compliance.rs (Monitor), selfheal.rs"]
    trust["Crypto & audit<br/>[Component]<br/>pqc.rs, transit.rs, audit.rs, cases.rs"]
    graph[("Public graph<br/>[Relate single file]<br/>store/onedoor.rl")]
    ledger[("Audit ledger<br/>[Relate file]<br/>runtime/audit.rl")]
    cases[("Encrypted cases<br/>[Relate file, opt-in]<br/>runtime/cases.rl")]
    data[("Cited dataset<br/>[JSON]<br/>data/programs.json")]
  end
  aura[("Neo4j AuraDB [External, optional]")]
  mcp["relate serve --mcp<br/>[External tool, read-only]"]
  person --> web
  web -- "POST /api/screen" --> server
  person -. "hosted path" .-> shim
  shim -- "spawns + proxies" --> server
  agent -- "/api/secure/*" --> server
  agent -. "stdio MCP" .-> mcp
  mcp --> graph
  server --> pipe
  pipe --> graph
  pipe --> trust
  trust --> ledger
  trust --> cases
  data -- "ingest + validate" --> pipe
  shim -. "mirror" .-> aura
```

**Documenting views & decisions:** this file + [ADR-0001](adr/0001-architecture-baseline.md) + [fitness-functions.md](fitness-functions.md); the older [ARCHITECTURE.md](../ARCHITECTURE.md) and README Mermaid remain the narrative of the agent flow. **Design review checklist:** did a new crate or I/O capability leak outside its adapter? did a rule enter the dataset without a source? did a fix path bypass the `Gate`? did a new endpoint skip the field allowlist/Monitor?
**Classic cases:** *eligibility graph / recommendation* (closest to a feed ranker but fully explainable); the *payments* analogue is the audit ledger (append-only, signed, verifiable).
