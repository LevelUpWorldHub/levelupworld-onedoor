# Relate by Neo4j Hackathon: verified requirements

Read on 2026-12-10, about 8:00 PM PT, from https://relate.devpost.com/, https://relate.devpost.com/rules (the rules were last updated Nov 27, 2026) and https://relate.devpost.com/resources.

## Key facts

| Item | Exact requirement | OneDoor status |
| --- | --- | --- |
| Deadline | **Dec 11, 2026, 6:00 PM PST.** The contest period runs Nov 11, 2026, 6:00 PM PST to Dec 11, 2026, 6:00 PM PST. | Not submitted (needs Mark's approval) |
| Theme | "Context, connected": show how connected data helps agents, apps or people find and use the relationships that matter. | Benefits that unlock other benefits |
| New project | Rule 3: "The project must be started on or after Wednesday, November 11, 2026. Pre-existing projects will not be accepted." Earlier code may be reused only if disclosed, and only contest-period work is judged. (The overview page says "new or extend something you already have", but the official rules control.) | Started Dec 10, 2026 from an empty folder; disclosure in README |
| Use of Relate | It must make meaningful use of Relate (CLI, embedded, WASM, MCP, Bolt/HTTP, hybrid retrieval, Neo4j/Aura). | Embedded Rust crate 1.6.0, plus CLI and MCP |
| Public repo | It must be a public GitHub repo tagged with the topic `relate` (required), and stay public and tagged through judging and winner announcement. `relate-neo4j-hackathon` is recommended. An open-source license is encouraged. | **Currently private** (approval item). Apache-2.0 LICENSE is included |
| README | It must say how and why Relate is used and which mode (in memory, directory or single file) and why. Template sections: Use case / How it uses Relate / Setup and run / Where the data lives. | Done |
| Persistent store | A directory or single file judges can inspect, included in the repo or shown in the demo. | `store/onedoor.rl` |
| Working code | Relate must actually run; entries that are only prompts or AI text are rejected. | `cargo run -- build` and `serve` |
| Demo | The overview page says a 1–2 minute video. Rule 4 says "a video of up to 2 minutes or a link to a working demo", viewable without a login or payment, and the video must be your own work. | Script in docs/VIDEO_SCRIPT.md; video not uploaded |
| Description | Title and a description of what it does and why it is useful; the use case and what connects to what. | docs/DEVPOST.md |
| Setup instructions | A judge must be able to install and run it. | README |
| Statement of tools | Which Relate capabilities, third-party tools and AI tools are used. | README "Built with, and disclosures" |
| AI use | Rule 3: AI coding tools and models are allowed. The entrant stays responsible and "must describe any significant AI use in your submission". | Disclosed (Grok Bot) |
| Paid services and LLMs | Judges supply their own keys; state the provider, model and where to enter the key. Never commit keys. | No keys needed; no LLM calls |
| Eligibility | 18+ (or the local age of majority); not in an embargoed region; no Neo4j or government-agency employees or their families; one identity; up to 4 per team. | Mark: check the government-employee exclusion (not expected to apply) |
| Marks | The Relate logo and mascot may not be modified, and the entry must not imply Neo4j endorsement. | No logo used; disclaimer in README |
| Judging | Relate and connected context 30, functionality and completeness 25, usefulness 20, documentation and reproducibility 15, creativity 10. | See "Fit" in docs/DEVPOST.md |
| Prizes | 1st: Mac Studio M5 Max 64GB/1TB ($3,799). 2nd: Mac mini M6 32GB/512GB ($1,499). 3rd: Mac mini M6 16GB/256GB ($899). Each comes with a Neo4j blog deep dive. All prizes are non-cash. | — |
| Dates | Judging Dec 12–16; winners announced Dec 17, 2026. Winners are emailed within 2 business days and must respond within 7 days. | — |
| License to Neo4j | Neo4j may use the submission materials (title, description, screenshots, video, repo link) for promotion; the code stays under our license. | Note for Mark |

## Eligibility risks

1. **Public repo (blocking).** The entry is incomplete unless the GitHub repo is public and tagged `relate` before the deadline, and it must stay public through Dec 17. Making the repo public needs Mark's explicit approval, because his standing rule is to keep repos private.
2. **New-project rule.** All code was written on Dec 10–11, 2026. No earlier code was reused, and the self-heal idea is disclosed as a re-implementation. Low risk.
3. **AI use.** Allowed, but it must be described. The disclosure is in the README and the Devpost draft. Low risk.
4. **Video.** At most 2 minutes, publicly viewable, and our own work. A synthetic voiceover is fine if we make it, but third-party music is not allowed without permission.
5. **Government-employee exclusion.** Rule 2 excludes employees of government agencies and their immediate family. Mark should confirm this does not apply.
