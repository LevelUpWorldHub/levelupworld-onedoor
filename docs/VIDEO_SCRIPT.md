# Demo video script (target 1:50; the rules allow up to 2:00)

The video must be our own work and viewable without a login. Use no third-party music.

| Time | Screen | Voiceover |
| --- | --- | --- |
| 0:00–0:12 | Title card: "OneDoor: one application, many doors" | "If you qualify for one benefit, you often qualify for four more, automatically, by law. But those links are scattered across a dozen agency sites. OneDoor puts them in a graph." |
| 0:12–0:30 | Terminal: `relate --database store/onedoor.rl --read-only "MATCH (a:Program)-[r:CONFERS]->(b) RETURN a.id, b.id, r.basis LIMIT 5"` | "The whole graph is one Relate file in the repo: programs, agencies, application channels, documents, and the CONFERS relationships, each citing its official source. Relate runs embedded in our Rust binary, with no server." |
| 0:30–0:55 | Browser UI: family of 4, $60k, Washington, kids under 5 and school age; click "Show my doors" | "A Washington family of four earning sixty thousand. They're over the federal SNAP line but under Washington's. The graph walks one to three hops: Basic Food unlocks Lifeline, energy assistance and free school meals. That's their first door." |
| 0:55–1:10 | Scroll to "Where to apply", "Gather once" and the graph panel with highlighted arrows | "It ranks where to apply, so one Washington Connection form covers four programs, and which documents to gather once. A separate Checker agent re-proves every hop against the graph before you see it." |
| 1:10–1:30 | Terminal: inject a missing source, `cargo run -- build` → AwaitingApproval with a proposal id; `onedoor approve <id> --by Mark`; `build --apply-approved` → validate#2, then Passed | "When something breaks, OneDoor diagnoses the exact point, proposes the smallest fix, waits for a human approval, and reruns only that step. Every attempt is a signed, hash-chained audit row stored in Relate." |
| 1:30–1:45 | Terminal: `cargo run -- secure-demo`, then `cargo test` showing 44 passed | "Saved cases are encrypted with AES-256-GCM under a key wrapped with hybrid ML-KEM and X25519. Agents can call the API over a hybrid post-quantum channel. The compliance monitor blocks identifiers, missing consent and expired data. Forty-four tests, all offline." |
| 1:45–1:52 | Closing card with the repo URL | "OneDoor. Help that's connected, for everyone. Built on Relate." |
