# Fitness functions — LevelUpWorld OneDoor

`scripts/architecture-fitness.py` (Python 3 stdlib only; run in CI by `.github/workflows/architecture.yml`) complements the existing `ci` workflow (`cargo test --locked`, `onedoor monitor --ci`).

| # | Fitness function | Pillar | Where |
|---|---|---|---|
| 1 | Architecture docs exist: README (10 pillars + two Mermaid C4 diagrams), ADR-0001 sections, this file | 02, 10 | `architecture-fitness.py` |
| 2 | Module layering: every `src/*.rs` module is ranked and uses only strictly lower ranks; no cycles | 03, 04 | `architecture-fitness.py` |
| 3 | `tiny_http` only in `server.rs`; `std::process` only in `main.rs`; `relate::` only in graph-facing modules; crypto crates only in `pqc.rs`/`transit.rs` | 04, 09 | `architecture-fitness.py` |
| 4 | No `std::net`/`TcpStream`/`reqwest`/`ureq`; no `unsafe`; no `thread::sleep`/cron (event-driven only) | 09 | `architecture-fitness.py` |
| 5 | Supply chain: `Cargo.toml` runtime dependencies stay within the approved allow-list | 09 | `architecture-fitness.py` |
| 6 | Dataset contract: every program and `CONFERS` edge has an https source (and edge a basis); `CONFERS` endpoints, agencies, documents and channel acceptances reference existing ids | 05, 06 | `architecture-fitness.py` |
| 7 | Release gate still requires `approved_by` and defaults to dry-run | 09 | `architecture-fitness.py` |
| 8 | Complexity budget: no `src/*.rs` over 400 lines | 03 | `architecture-fitness.py` |
| 9 | Behavioural suite: unit/integration/property tests (audit, compliance, graph, PQC, regression + proptest regressions, self-heal, tiering) | 09 | `cargo test --locked` (existing `ci`) |
| 10 | Startup + dataset + cases compliance gate (Monitor) | 09 | `onedoor monitor --ci` (existing `ci`) |
| 11 | Offline end-to-end proof incl. audit-chain verification | 09 | `scripts/verify-judge.sh` |
| 12 | Live smoke against production | 09 | `scripts/smoke_prod.py` (post-deploy) |
| 13 | 14-point pre-launch security gate | 09 | `pre-launch-security-gate` skill; hardening tracked separately |

**Adding a rule:** extend `RANKS` or `main()` in the script, name the pillar, record exceptions in an ADR.
