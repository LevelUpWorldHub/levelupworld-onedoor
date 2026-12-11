# Devpost entry: LevelUpWorld OneDoor (Relate by Neo4j Hackathon)

Ready to paste into https://relate.devpost.com. Deadline: Dec 11, 2026, 6:00 PM PT. **Nothing has been submitted.**

## Form fields

| Field | Value |
|---|---|
| Project name | LevelUpWorld OneDoor |
| Elevator pitch / tagline (≤200 chars) | One application, many doors: a Relate graph of US benefits that finds the single enrollment unlocking the most other programs, with post-quantum signed audit trails and self-healing agents. |
| Built with | rust, relate, neo4j, neo4j-auradb, cypher, mcp, ml-kem, ml-dsa, x25519, ed25519, aes-gcm, post-quantum-cryptography, javascript, html, svg, node.js, vercel, python, proptest |
| "Try it out" links | https://levelupworld-onedoor.vercel.app · https://github.com/LevelUpWorldHub/levelupworld-onedoor |
| Public GitHub repo (tagged `relate`, `relate-neo4j-hackathon`) | https://github.com/LevelUpWorldHub/levelupworld-onedoor |
| Persistent Relate store | `store/onedoor.rl` (single file, committed) |
| Image gallery (upload in this order) | `preview/01-home.png`, `preview/02-results-first-door.png`, `preview/03-graph-paths.png`, `preview/04-trust-panel.png`, `preview/05-full-page.png` |
| Video demo link (1–2 min) | **NO LINK YET.** The video is made: `media/onedoor-demo.mp4` (1:53.8, 1920x1080, H.264 + AAC, narration and burned-in captions). It is not uploaded: the Tubealfred-youtube connector has no upload tool, so it must be uploaded to YouTube/Vimeo by hand, then the link pasted here. |
| License | Apache-2.0 (`LICENSE`) |
| Team | Mark Yukhimets (individual), Level Up LLC / LevelUpWorld |

## About the project (paste as the "story")

### Inspiration
Families who qualify for help usually qualify for several programs, and many programs are linked by law: SNAP enrollment qualifies a household for Lifeline and gives its children free school meals; SSI or TANF makes a home automatically eligible for weatherization. Those links are scattered across dozens of agency pages, so people apply program by program, gather the same papers again and again, and miss help they already qualify for. That is a graph problem. At LevelUpWorld our north star is rebuilding systems so they work for everyone, and this one starts with a single door.

### What it does
You enter household size, income, state and a few yes/no facts (no name, contact details or ID). OneDoor returns:
- the programs you likely qualify for, checked against the 2026 HHS poverty guidelines;
- the programs each one **unlocks**, found by walking `CONFERS` paths up to 3 hops, each hop with its official source;
- **your first door**: the single enrollment that opens the most others (a family of 4 at $60k with children: 181% FPL; SNAP opens Lifeline, LIHEAP and free school meals);
- where to apply (Washington Connection covers SNAP, TANF, Medicaid and MSP in one application), and documents to gather once.

A Checker agent independently re-derives every claim from the graph before any answer is shown.

### How we built it
- **Relate (single-file mode)**: the Rust crate `relate` 1.6.0 is embedded in the binary. `store/onedoor.rl` holds 75 nodes and 127 relationships: Program, Agency, Channel, Document, Condition, Need and Source.
  - Features used: variable-length paths (`[:CONFERS*1..3]` with `nodes()` and `relationships()`), a full-text index with `SEARCH`, explicit transactions, `$parameters`, read-only opens, and the built-in MCP server (`.mcp.json`) so other agents can query the same file.
- **Five agents share the store.** Ingest writes in one transaction. Link checks both endpoints before writing. Answer reads paths. Checker re-derives every claim. Monitor enforces security and compliance on every ingest, write and API call, at startup and in CI (event-driven, no cron).
- **Neo4j AuraDB in production.** The public graph is mirrored to AuraDB with idempotent `MERGE`, and `/api/graph` reads from Aura with a fallback to embedded Relate. Every screening call writes a content-hash-deduplicated `:Trajectory` node holding a request digest and outcome, never the answers.
  - Transport is Bolt (`neo4j+s://`), with an automatic fallback to the HTTPS Query API v2.
  - The schema (`neo4j/schema.cypher`) has 16 constraints and 25 indexes, including a unique `content_hash` on audit, trajectory, finding, stress-cycle and deployment-decision nodes.
- **Hybrid post-quantum crypto**, using standard algorithms and audited RustCrypto crates (no home-made primitives):
  - key exchange: **ML-KEM-768 (FIPS 203) + X25519**, combined with HKDF-SHA256;
  - signatures: **ML-DSA-65 (FIPS 204) + Ed25519**, valid only if both verify;
  - storage: **AES-256-GCM** for sensitive fields at rest, with the data key wrapped by the hybrid KEM;
  - audit: every audit row is SHA-256 hash-chained and dual-signed;
  - transit: an app-layer hybrid channel (`/api/secure/*`) with a server key pinned by signature.
  - SECURITY.md says plainly what is *not* PQC: the browser's TLS, and Relate's MCP, Bolt and HTTP.
- **Compliance layer.** An 18-rule machine-readable map (`compliance/rules.json`) plus COMPLIANCE.md, labeled as an engineering checklist, not legal advice:
  - US federal: FTC Act §5, COPPA, HIPAA and GLBA scoping, ADA Title II/III, Section 508;
  - Washington State: My Health My Data Act (RCW 19.373), breach notice (RCW 19.255), biometric law;
  - GDPR and international: scope, lawful basis, minimization, rights, Art. 32 security, transfers, EU-US DPF, CoE Convention 108+.
  - Controls are enforced in code: PII is blocked at the API, explicit consent covering MHMDA and GDPR Art. 9 is required to save anything, 30-day retention, and encrypted sensitive fields.
- **Autonomous self-heal.**
  1. Any failing step is diagnosed at its exact point (e.g. `program:wic.source`, `case:ab12.annual_income`).
  2. A minimal fix with a deterministic id is proposed and applied only after approval (retries are automatic).
  3. Only that step reruns. After 3 heals it escalates to one full rerun, then to a human.
  4. Integrity failures, such as a tampered ledger, always go to a human.
- **Model tiering.** Every model-eligible task is routed to the cheapest viable tier. The top tier is pinned for PQC, security and legal work, and each decision is logged as a hashed audit row. OneDoor itself makes no LLM calls; every answer is deterministic and cited.
- **Deploy.** A static musl Rust binary runs behind a small Node function on Vercel. Production keys come from a sensitive environment variable, never from the repo.

### Stress gate (3/3 passed)
| Cycle | Tests | Injected | Caught | Self-healed | Est. tokens | Result |
|---|---|---|---|---|---|---|
| 1 | 50/50 | 5 | 5 | 5 | 2,432 | PASS |
| 2 | 50/50 | 5 | 5 | 5 | 1,961 | PASS |
| 3 | 50/50 | 6 | 6 | 6 | 1,510 | PASS |

Tokens are estimates (no model calls). Each cycle and each injection is stored as a content-hashed row. Details are in `GATE.md`.

### Challenges we ran into
- Our first stress gate failed, and that was the most useful result of the build. Quarantining a program with a bad income threshold silently dropped all of its links, including a dangling link planted on the same node, so the monitor never reported it. We fixed it at the root: every dropped link is now classified against the full dataset and audited. A property test now proves that quarantine never drops a link silently.
- A transient-failure injection was consumed by a run that never reached the step under test. The fix was file-persisted counters plus a cross-process test.
- Bolt was blocked from our build box by a proxy, so the Aura layer falls back to the HTTPS Query API. Production on Vercel uses Bolt.
- Being honest about what PQC does and does not cover in a browser app.

### Accomplishments that we're proud of
- A real, cited benefits graph where one traversal answers "which application should I file first?"
- 50 offline tests: PQC round trips and tamper detection, a forged or deleted audit row, compliance violations, self-heal with deliberate failures, and property tests.
- A live production deploy with 16/16 smoke checks, including a hybrid ML-KEM/ML-DSA round trip and reads and writes to Aura.

### What we learned
- Relationships are the product here: categorical eligibility *is* a graph, and an embedded single-file store makes that graph portable, inspectable and safe to hand to other agents.
- Failure injection finds design bugs that unit tests miss.

### What's next for LevelUpWorld OneDoor
- All 50 states' channels and limits, and more programs (housing, childcare subsidies, ACP successors).
- A WCAG 2.1 AA audit, a privacy policy page for MHMDA, and self-service access and export.
- A KMS or HSM for keys, PQ-TLS when browsers ship it, and a replay cache.
- Caseworker mode with consented, encrypted cases synced to Aura.
- The Relate WebAssembly build so the whole graph runs offline in the browser.

## Disclosures
- Started Dec 10, 2026, within the contest period. New code; no earlier code reused.
- Built with significant help from an AI coding agent (Grok Bot) under Mark Yukhimets' direction. He reviewed the result and is responsible for it.
- Apache-2.0. Relate is © Neo4j, Inc. (Apache-2.0). Not endorsed by Neo4j.
- Screening estimate only; agencies decide eligibility. The compliance material is an engineering checklist, not legal advice.

## Fields we cannot fill / open items
1. **Demo video (required, 1–2 min).** Recorded as `media/onedoor-demo.mp4` (1:53.8). **Not yet hosted**: no YouTube/Vimeo link exists. Upload it and paste the link.
2. **Challenge-specific questions** on the logged-in submit form (if any): not visible without signing in. Fill them at submit time.
3. **Eligibility confirmations** (age of majority, not a Neo4j employee, and the government-employee rule noted in REQUIREMENTS.md): Mark must confirm these himself.
4. **Keep the repo public and tagged through judging**, at least until Dec 17 per the rules.
