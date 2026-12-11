# Devpost draft (not submitted)

**Project name:** OneDoor

**Tagline:** One application can open many doors. OneDoor's graph finds which one opens the most.

## Inspiration

Help is designed as a maze. A family that qualifies for food help usually also qualifies for phone discounts, free school meals, energy bill help and home weatherization, often automatically, because federal law links these programs ("categorical" and "adjunctive" eligibility). Those links sit on a dozen agency websites, so people apply one program at a time, gather the same papers again and again, and miss benefits they already have a right to. We wanted a tool that treats those links as what they are: relationships. Everyone is equal and belongs to one community, and the help that exists should be reachable through one door.

## What it does

You enter household size, yearly income, state and a few yes/no facts. There is no name, address or ID, and nothing is stored. OneDoor returns:

- **Likely programs:** each checked against its income test on the 2026 HHS poverty guidelines and its household conditions, with the official source.
- **Unlocked programs:** found by walking "enrollment in A qualifies you for B" relationships up to three hops, each hop citing the law or agency page behind it.
- **Your first door:** the single enrollment that unlocks the most other programs for your household. For a Washington family of four earning $60,000 with young kids, that is Basic Food (SNAP), which opens Lifeline, energy assistance and free school meals.
- **Where to apply:** channels ranked by how many programs one application covers. Washington Connection, for example, takes SNAP, TANF, Medicaid and Medicare Savings in one form.
- **Gather once, reuse everywhere:** documents ranked by how many of your programs need them.
- **Always open to everyone:** 211 and the 988 crisis line.

Every answer is re-checked by a separate Checker agent against the graph before you see it.

## How we built it

- **Relate**, Neo4j's embedded graph database, runs inside a Rust binary through the `relate` crate. The graph is one file, `store/onedoor.rl`, which judges can open with `relate --read-only` or serve to any AI agent with Relate's built-in MCP server.
- **Graph contents:** 75 nodes and 127 relationships, covering programs, agencies, application channels, documents, conditions, needs and sources. `CONFERS`, `ACCEPTS`, `NEEDS_DOCUMENT` and `REQUIRES_CONDITION` relationships carry the logic.
- **Cypher features:** variable-length paths with `nodes(path)` and `relationships(path)`, a full-text index with the `SEARCH` clause, explicit transactions, and parameters throughout.
- **Five agents share the store:**
  - Ingest writes all nodes in one transaction.
  - Link checks every endpoint before it writes edges.
  - Answer traverses the graph.
  - Checker re-derives every claim from the graph.
  - Monitor enforces security and compliance on every ingest, write and API call, at startup and in CI.
- **Instant self-heal.** When a step fails, the system diagnoses it at the exact point (say `program:wic.source`), proposes the minimal fix (quarantine that record), waits for a human approval, applies the fix, and reruns only that step. It escalates to one full rerun after three tries, and integrity failures always go to a human. It is a dry run by default.
- **Audit trail.** Every step is a signed, hash-chained audit row stored in Relate, deduplicated by SHA-256 content hash. Rows record the path, inputs, outputs and pass/fail, and never a household's answers.
- **Post-quantum security:**
  - Opt-in saved cases are encrypted field by field with AES-256-GCM, under a key wrapped with hybrid ML-KEM-768 + X25519 (FIPS 203).
  - Audit rows are signed with hybrid ML-DSA-65 + Ed25519 (FIPS 204).
  - An app-layer hybrid post-quantum channel protects API calls between agents.
  - SECURITY.md states plainly what is not PQC-protected.
- **Compliance:** a machine-readable rules map covers 18 rules: the FTC Act, COPPA, HIPAA, GLBA, ADA/508, Washington's My Health My Data Act and breach and biometric laws, GDPR, the Data Privacy Framework and Convention 108+. Each is marked applies, n/a or conditional, with a reason and a citation. It is an engineering checklist, not legal advice.
- **Tests:** 44 offline tests, including property tests, deliberate failures that show the self-heal path, tamper detection and compliance violations.

## Challenges we ran into

- Program rules are messy. Federal floors, state options such as broad-based categorical eligibility, and state-set limits don't fit a single yes/no. We split results into likely, unlocked and worth checking, and never claim a decision.
- Keeping personal data out of everything, including our own audit logs. Requests are logged as digests and counts, never answers.
- Being honest about post-quantum scope. Relate's wire protocols and the browser UI aren't PQC, so we encrypt before data reaches the store and offer a separate hybrid channel for agents.

## Accomplishments that we're proud of

- The "first door" query: one graph traversal answers the question caseworkers actually ask.
- An answer is only shown after a second agent re-proves every hop from the cited graph.
- The self-heal loop is fully audited and gated by approval, and it reruns only the failed step.

## What we learned

Eligibility is a graph problem. The most valuable data isn't any one program's rules; it's the edges between programs. An embedded, single-file graph makes that knowledge portable: a caseworker, a library kiosk or an AI agent can carry the same file.

## What's next for OneDoor

- All 50 states, starting with state-option limits (SNAP broad-based categorical eligibility, LIHEAP state median income) as data, not code.
- Local office and clinic locations from public datasets, linked by `SERVES` area.
- A WebAssembly build of Relate so the whole graph runs in the browser, offline and private.
- A consumer health data privacy page, a self-service delete and export endpoint, and a formal WCAG 2.1 AA audit.
- Partnerships with 211 navigators and community health workers.

## Built with

`rust` · `relate` · `neo4j` · `cypher` · `mcp` · `graph-database` · `ml-kem` · `ml-dsa` · `post-quantum-cryptography` · `aes-gcm` · `x25519` · `ed25519` · `proptest` · `html` · `javascript` · `svg`

## Fit to the judging criteria

| Criterion | How OneDoor fits |
| --- | --- |
| Relate and connected context (30) | The core answer is a variable-length path query over `CONFERS`. The store is one inspectable file, and the MCP server lets other agents use it. |
| Functionality (25) | The full flow works end to end: CLI, API, UI, secure channel, 44 passing tests. |
| Usefulness (20) | It is aimed at real families and caseworkers, every fact is cited, and it uses 2026 poverty guidelines. |
| Documentation (15) | README in the required template, plus AGENTS.md, ARCHITECTURE.md, SECURITY.md and COMPLIANCE.md. |
| Creativity (10) | It treats eligibility law as a graph and asks for the "first door", not just a list of programs. |

## Disclosures

- The project was started Dec 10, 2026. No pre-existing code was reused; the self-heal design idea comes from the author's earlier private project and was re-implemented here.
- Built with significant help from an AI coding agent (Grok Bot) under the author's direction; the author reviewed and is responsible for the result.
- Relate is Apache-2.0 software by Neo4j, Inc. This project is not endorsed by Neo4j.

**Links to add at submission:** the public GitHub repo URL (tagged `relate` and `relate-neo4j-hackathon`) and the public demo video URL.
