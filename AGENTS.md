# AGENTS.md

## relate

relate, the embedded Cypher graph database (relatedb.ai).

- Install: `curl -sSfL https://relatedb.ai/install.sh | bash` (checks the release signature and SHA-256 before it installs anything; installs to `~/.local/bin`)
- Check: `relate --version` runs
- Query: `relate --database ./store/onedoor.rl --read-only --mode envelope "MATCH (n) RETURN count(n) AS n"`
- Pass values as `$parameters` with `--param name=<value>`, never by pasting them into the statement.
- Open stores with `--read-only` until you are asked to write.
- Exit codes: 0 success, 1 runtime failure, 2 usage error, 5 conflict or locked store, 6 rejected statement, 7 timeout.
- MCP, read-only: `relate serve --mcp stdio --database ./store/onedoor.rl --read-only`
- Command reference for the installed version: `relate agent-context`

## This repo

- The graph schema is listed in README.md under "Use case". Start with `MATCH (a:Program)-[r:CONFERS]->(b:Program) RETURN a.id, b.id, r.basis, r.source`.
- Never write to `store/onedoor.rl` directly; rebuild with `cargo run -- build`.
- Never read or print `keys/` or `runtime/cases.rl`.
