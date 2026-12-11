# LevelUpWorld OneDoor

Find the one benefits application that opens the most doors: a public-benefits graph on Relate, where "enrollment in A qualifies you for B" is a relationship you can traverse.

**Live demo:** https://levelupworld-onedoor.vercel.app · **Repo:** https://github.com/LevelUpWorldHub/levelupworld-onedoor

**Devpost:** https://devpost.com/software/levelupworld-onedoor · **Demo video:** https://youtu.be/MYpbBzkL-eQ

## 10-Second Judge Quickstart

```bash
git clone https://github.com/LevelUpWorldHub/levelupworld-onedoor && cd levelupworld-onedoor
./scripts/verify-judge.sh
```

`scripts/verify-judge.sh` runs fully offline, with no network and no API keys (it needs Rust; the optional `relate` CLI is used for the traversal when installed). It:
1. prints a live Relate traversal over the committed single-file store `store/onedoor.rl` (read-only, on a temporary copy): every `CONFERS*1..3` path out of SNAP, with the official basis for each hop;
2. screens a family of 4 at $60k in WA and shows the first door (SNAP opens Lifeline, LIHEAP and school meals) and the Checker verdict;
3. verifies the signed, hash-chained audit ledger (`onedoor audit verify`: ML-DSA-65 + Ed25519);
4. runs the full test suite (50 tests) and prints `PASS` or `FAIL` with a matching exit code.

Or try the live app: https://levelupworld-onedoor.vercel.app. The three preset buttons above the form ("Family of 4 · $60k · WA", "Senior on SSI · $14k · WA", "Single parent + infant · $32k · WA") fill the form and screen in one click.

## Architecture

```mermaid
flowchart LR
  UI["Browser UI<br/>LevelUpWorld OneDoor<br/>one-click presets"] -->|POST /api/screen| MON
  AG["Agent clients"] -->|"/api/secure/* hybrid PQ channel<br/>ML-KEM-768 + X25519, AES-256-GCM"| MON
  subgraph Agents["Five agents sharing one Relate store"]
    MON["Monitor<br/>security + compliance on every ingest, write, API call"]
    ING["Ingest<br/>nodes in one transaction"]
    LNK["Link<br/>checks both endpoints"]
    ANS["Answer<br/>walks CONFERS*1..3 paths"]
    CHK["Checker<br/>re-derives every claim"]
  end
  DS["data/programs.json<br/>cited official sources"] --> ING --> LNK
  LNK --> RL[("store/onedoor.rl<br/>single-file Relate 1.6.0<br/>75 nodes, 127 relationships")]
  MON --> RL
  RL --> ANS --> CHK --> OUT["Likely · Unlocked · First door<br/>where to apply · gather once"]
  RL -. "mirrored (idempotent MERGE)" .-> AURA[("Neo4j AuraDB<br/>/api/graph reads<br/>hashed :Trajectory writes")]
  COMP["Compliance layer<br/>18 rules: US federal, WA state,<br/>GDPR / international<br/>(engineering checklist)"] --> MON
  MON -->|violations| HEAL["Self-heal<br/>diagnose exact point → minimal fix<br/>→ approval → rerun only that step"]
  PQC["Hybrid PQ crypto<br/>ML-DSA-65 + Ed25519 signatures<br/>ML-KEM-768 + X25519 key wrap<br/>AES-256-GCM at rest"] --> AUD
  HEAL --> AUD[("runtime/audit.rl<br/>signed, hash-chained,<br/>content-hash-deduped audit rows")]
  MON --> AUD
  MCP["Other agents via Relate MCP<br/>(read-only)"] --> RL
```

![LevelUpWorld OneDoor results](preview/02-results-first-door.png)

## Use case

People who qualify for help usually qualify for several programs, and many programs are linked by law: being on SNAP qualifies a household for Lifeline and gets its children free school meals without an application; Medicaid, SNAP and TANF meet WIC's income test; SSI or TANF makes a household automatically eligible for weatherization and, in many states, energy assistance. These links (categorical and adjunctive eligibility) are scattered across agency pages, so families apply program by program, gather the same papers again and again, and miss benefits they already qualify for.

OneDoor puts the programs, the agencies, the application channels, the documents and those links into one graph. A person enters household size, income, state and a few yes/no facts (no name, contact details or ID). OneDoor then returns:

- **Likely** programs (federal income tests against the 2026 HHS poverty guidelines, plus household conditions),
- **Unlocked** programs, reached by walking `CONFERS` paths up to 3 hops from what they are likely to get, each hop with its official source,
- **The first door**: the single enrollment that unlocks the most other programs for that household,
- **Where to apply**: channels ranked by how many of their programs one application covers (Washington Connection takes SNAP, TANF, Medicaid and MSP),
- **Gather once**: documents ranked by how many programs reuse them,
- 211 and 988, which are open to everyone.

The relationships that matter: `(:Program)-[:CONFERS {basis, source}]->(:Program)`, `(:Channel)-[:ACCEPTS]->(:Program)`, `(:Program)-[:NEEDS_DOCUMENT]->(:Document)`, `(:Program)-[:REQUIRES_CONDITION]->(:Condition)`, `(:Agency)-[:ADMINISTERS {scope}]->(:Program)`, `(:Program)-[:CITES]->(:Source)`, `(:Program)-[:MEETS_NEED]->(:Need)`.

Who benefits: families and individuals screening themselves, plus caseworkers, 211 navigators, librarians and clinic social workers helping them. The seed covers federal programs with Washington State names and application channels.

> Screening estimate only. The administering agency makes every eligibility decision. Not legal advice.

## How it uses Relate

- **Mode: single file** (`store/onedoor.rl`).
- **Why this mode:** judges, caseworkers and other agents can copy one file, open it read-only with the `relate` CLI or MCP, and see exactly the graph the app uses. The public graph holds no personal data, so it ships in the repo. Personal data (opt-in saved cases) and the audit ledger go to separate single-file stores in `runtime/`, which is gitignored.
- **Embedded through the Rust crate** (`relate = "1.6.0"`): the engine compiles into the binary; there is no server to deploy.
- **What the graph models:** 14 programs, 12 agencies, 10 application channels, 11 documents, conditions, needs and every cited source: 75 nodes and 127 relationships.
- **Relate features used:**
  - variable-length path matching (`[:CONFERS*1..3]`) with `nodes(path)` / `relationships(path)` list comprehensions;
  - a full-text index plus the `SEARCH` clause ("heating bill" finds LIHEAP first);
  - explicit transactions, so a failed rebuild rolls back and leaves the previous graph intact;
  - `$parameters` everywhere;
  - read-only opens;
  - the built-in MCP server for outside agents.
- **Multi-agent:** four agents share the store and coordinate through it:
  - the Ingest agent writes nodes in one transaction;
  - the Link agent checks both endpoints of every relationship before writing it;
  - the Answer agent reads paths;
  - the Checker agent independently re-derives every claim from the graph (each unlock edge must exist and be cited, and each income test must hold) before an answer is returned.

  A Monitor agent enforces security and compliance on every ingest, write and API call, at startup and in CI.

## Setup and run

Prerequisites: Rust 1.88+ (`rustup`), and optionally the `relate` CLI for inspecting the store (`curl -sSfL https://relatedb.ai/install.sh | bash`).

```bash
git clone https://github.com/LevelUpWorldHub/levelupworld-onedoor && cd levelupworld-onedoor
cargo run --release -- build          # agents rebuild store/onedoor.rl; prints the step trajectory
cargo run --release -- serve          # UI + API at http://127.0.0.1:8787
cargo run --release -- screen --size 4 --income 60000 --state WA --flags child_under_5,school_age_child
cargo test                            # 50 tests, all offline
```

No API keys or paid services are needed. There are no LLM calls: the agents are deterministic and cite sources, so every answer can be checked.

Other agents can query the same graph through Relate's MCP server, read-only:

```bash
relate serve --mcp stdio --database store/onedoor.rl --read-only
relate --database store/onedoor.rl --read-only "MATCH p=(:Program {id:'snap'})-[:CONFERS*1..3]->(b) RETURN [n IN nodes(p) | n.id] AS path"
```

### Commands

| Command | What it does |
| --- | --- |
| `build [--apply-approved]` | Runs startup → validate → ingest → link → check → cases_audit with instant self-heal. It is a dry run by default: fixes are only proposed. |
| `approve <proposal_id> --by <name>` | Records one approval in `runtime/approvals.json`. |
| `monitor` | Runs the startup, dataset and case compliance checks, and exits 1 on any violation (used in CI). |
| `audit [verify\|tail]` | Verifies the signed, hash-chained ledger, or shows recent rows. |
| `secure-demo` | Runs a hybrid ML-KEM-768 + X25519 request/response round trip against the API handler. |
| `release <publish-repo\|devpost-submit\|video-upload\|deploy> [--execute]` | The production approval gate: a dry run by default, and refused unless approved. |

## Neo4j AuraDB (production)

Relate stays the in-process engine for screening, path reasoning and the signed audit ledger. In production the same public graph is
mirrored into **Neo4j AuraDB** (idempotent `MERGE` on every cold start), `/api/graph` reads from Aura (falls back to embedded Relate), and
every screening call writes a content-hash-deduplicated `:Trajectory` node (request digest + outcome only). Transport is Bolt
(`neo4j+s://`) with an automatic fallback to the HTTPS Query API v2. Schema: `neo4j/schema.cypher` (16 constraints incl. unique
`content_hash` on `:AuditRow`, `:Trajectory`, `:Finding`, `:StressCycle`, `:DeploymentDecision`), applied by
`scripts/aura_schema.py` (dry run by default, `--apply`). Credentials come only from env (`NEO4J_URI`, `NEO4J_USERNAME`,
`NEO4J_PASSWORD`, `NEO4J_DATABASE`) or the gitignored `secrets/aura.env`. Code: `deploy/vercel/api/aura.js`.

## Stress gate and model tiering

`scripts/stress_loop.py` runs exactly 3 cycles: the full test suite plus deliberately planted failures (missing source, bad threshold,
PII in the dataset, dangling edge, the same-node collision of a bad threshold with a dangling edge, plaintext sensitive field, missing
consent, retention breach, transient ingest/link failures, a heal-cap overrun). Each failure must be caught at its exact point and healed;
each cycle and injection is stored as a content-hashed row (`runtime/stress.rl`). Results are in [GATE.md](GATE.md).
Every model-eligible task is routed by `config/model-routes.json` (cheapest viable tier; the top tier is pinned for PQC, security and
legal/compliance work) and each decision is logged as a hashed `model_route` audit row. OneDoor itself makes no LLM calls.

## Where the data lives

- `store/onedoor.rl`: the persistent Relate graph store (single file, public data only, committed).
- `data/programs.json`: the cited source dataset the agents ingest (2026 HHS poverty guidelines, program rules, `CONFERS` links with official URLs).
- `runtime/audit.rl` (created on first run, gitignored): trajectory and audit rows, one `:AuditRow` node per step.
- `runtime/cases.rl` (opt-in only, gitignored): saved cases with encrypted fields.
- `keys/keys.json` (generated on first run, gitignored, mode 0600): the hybrid key ring.

## Self-heal, audit and approval gates

When any pipeline step fails, the runner:

1. **Diagnoses at the exact point** (for example `program:wic.source` or `case:ab12.annual_income`).
2. **Proposes the minimal fix**, with a deterministic proposal id. The possible fixes are: quarantine one record, drop one dangling edge, encrypt one field, strip one field, purge one record, or retry.
3. **Applies it only if approved**, then **reruns only that step**.
4. After 3 heals on a step it **escalates to one full rerun**, then stops.

Integrity failures, such as a tampered ledger, always escalate to a human.

Every attempt is an `:AuditRow` with the path, inputs, outputs, pass/fail, kind (`trajectory`, `violation`, `self_heal_proposal`, `self_heal_applied`, `escalation`, `approval`) and the fix. Rows are deduplicated by the SHA-256 of their content, hash-chained, and signed with ML-DSA-65 + Ed25519. Audit rows hold request digests and counts, never a household's answers.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [SECURITY.md](SECURITY.md) and [COMPLIANCE.md](COMPLIANCE.md).

## Data sources

All facts come from official pages, cited per program and per relationship in `data/programs.json` and as `:Source` nodes:

- HHS 2026 poverty guidelines (Federal Register, Jan 15, 2026)
- USDA FNS (SNAP, WIC, NSLP, SUN Bucks)
- FCC Lifeline
- HHS ACF (LIHEAP, TANF, Head Start)
- DOE Weatherization
- SSA SSI
- Medicare.gov MSP
- HealthCare.gov Medicaid
- Washington DSHS, HCA, DOH, Commerce, Washington Connection and Healthplanfinder
- 211.org and 988lifeline.org

The seed is curated by hand: 14 programs and 19 `CONFERS` links. State limits that vary (TANF, SSI resources, LIHEAP's state-median-income option) are shown as "worth checking", not as decisions.

## Built with, and disclosures

- **Built with:** Rust, Relate 1.6.0 (embedded crate, CLI, MCP), RustCrypto `ml-kem` 0.3.7 (FIPS 203) and `ml-dsa` 0.1.3 (FIPS 204), `x25519-dalek` 3.0, `ed25519-dalek` 3.0, `aes-gcm` 0.11, `hkdf` 0.13, `sha2` 0.11, `tiny_http`, `serde_json`, `proptest`, and vanilla HTML/JS/SVG.
- **Project start:** the project was started on Dec 10, 2026, within the contest period. No earlier code was reused; the self-heal protocol follows a design idea from the author's private Saver Bot project, re-implemented here from scratch.
- **AI use:** this project was built with significant help from an AI coding agent (Grok Bot) under the author's direction, covering the code, tests and docs. The author reviewed the result and is responsible for it.
- **License:** Apache-2.0. Relate is © Neo4j, Inc. under Apache-2.0. This project is not endorsed by Neo4j.
