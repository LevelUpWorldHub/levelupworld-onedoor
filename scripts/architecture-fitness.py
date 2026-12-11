#!/usr/bin/env python3
"""Architecture fitness functions (executable architecture rules). Python 3 standard library only.

Run from anywhere:  python3 scripts/architecture-fitness.py   (exit 0 = all rules hold, 1 = violation)
Documented in docs/architecture/fitness-functions.md. Rules are rank/pattern based, not exact snapshots,
so adding a module or an import in the right layer never breaks the check; crossing a boundary does.
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FAILS: list[str] = []
PASSES: list[str] = []


def rule(name: str, ok: bool, detail: str = "") -> None:
    (PASSES if ok else FAILS).append(name if ok else f"{name}: {detail}")
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  -> {detail}"))


def read(rel: str) -> str:
    return (ROOT / rel).read_text(encoding="utf-8", errors="replace")


def files(glob: str) -> list[Path]:
    return sorted(p for p in ROOT.glob(glob) if p.is_file())


def strip_comments(src: str, line_prefix: str) -> str:
    """Drop whole-line comments so prose that mentions a forbidden API does not trip a rule."""
    return "\n".join(l for l in src.splitlines() if not l.lstrip().startswith(line_prefix))


# ---------------------------------------------------------------- documentation (Pillars 02 + 10)
def check_docs() -> None:
    readme, adr, ff = "docs/architecture/README.md", "docs/architecture/adr/0001-architecture-baseline.md", "docs/architecture/fitness-functions.md"
    for rel in (readme, adr, ff):
        rule(f"doc exists: {rel}", (ROOT / rel).is_file(), "missing")
    if (ROOT / readme).is_file():
        t = read(readme)
        missing = [n for n in range(1, 11) if not re.search(rf"^##.*\bPillar {n:02d}\b", t, re.M)]
        rule("architecture README covers all 10 pillars", not missing, f"missing Pillar headings {missing}")
        blocks = re.findall(r"```mermaid\n(.*?)```", t, re.S)
        rule("README has >= 2 Mermaid diagrams (C4 L1 + L2)", len(blocks) >= 2, f"found {len(blocks)}")
        rule("README labels C4 Level 1 and Level 2", "C4 Level 1" in t and "C4 Level 2" in t, "labels absent")
    if (ROOT / adr).is_file():
        t = read(adr)
        miss = [h for h in ("Status", "Context", "Decision", "Alternatives considered", "Consequences") if not re.search(rf"^##\s+{h}\b", t, re.M)]
        rule("ADR-0001 has Status/Context/Decision/Alternatives/Consequences", not miss, f"missing {miss}")


# ---------------------------------------------------------------- import graphs
def ts_edges(base: str) -> dict[str, set[str]]:
    """module stem -> set of relative-import stems inside `base` (TypeScript)."""
    g: dict[str, set[str]] = {}
    for p in files(f"{base}/*.ts"):
        t = p.read_text(encoding="utf-8")
        g[p.stem] = {Path(m).stem for m in re.findall(r"""from\s+['"](\.{1,2}/[^'"]+)['"]""", t)}
    return g


def rust_edges(src: str) -> dict[str, set[str]]:
    """module -> set of sibling modules it uses via `crate::x` (Rust)."""
    g: dict[str, set[str]] = {}
    for p in files(f"{src}/*.rs"):
        if p.stem in ("lib", "main"):
            continue
        t = strip_comments(p.read_text(encoding="utf-8"), "//")
        deps = set(re.findall(r"\bcrate::(\w+)", t))
        for grp in re.findall(r"\bcrate::\{([^}]*)\}", t):
            deps |= {x.strip().split("::")[0] for x in grp.split(",") if x.strip()}
        g[p.stem] = deps - {p.stem}
    return g


def py_edges(pkg_dir: str, pkg: str) -> dict[str, set[str]]:
    """module -> set of sibling modules (relative `from . import x` / `from .x import y` / absolute pkg.x)."""
    import ast

    g: dict[str, set[str]] = {}
    for p in files(f"{pkg_dir}/*.py"):
        if p.stem == "__init__":
            continue
        deps: set[str] = set()
        for n in ast.walk(ast.parse(p.read_text(encoding="utf-8"))):
            if isinstance(n, ast.ImportFrom) and n.level == 1:
                if n.module:
                    deps.add(n.module.split(".")[0])
                else:
                    deps |= {a.name for a in n.names}
            elif isinstance(n, ast.ImportFrom) and n.level == 0 and n.module and n.module.split(".")[0] == pkg:
                parts = n.module.split(".")
                if len(parts) > 1:
                    deps.add(parts[1])
                else:
                    deps |= {a.name for a in n.names}
        g[p.stem] = deps - {p.stem, "__init__"}
    return g


def check_layers(label: str, graph: dict[str, set[str]], ranks: dict[str, int]) -> None:
    """A module may depend only on modules of strictly lower rank (=> dependency direction + acyclic)."""
    unranked = sorted(set(graph) - set(ranks))
    rule(f"{label}: every module has a layer rank", not unranked, f"unranked modules {unranked}: add them to RANKS")
    bad = [f"{a}(L{ranks[a]}) -> {b}(L{ranks[b]})" for a, ds in graph.items() if a in ranks for b in ds if b in ranks and ranks[b] >= ranks[a]]
    rule(f"{label}: dependencies point to strictly lower layers", not bad, "; ".join(bad))


def check_acyclic(label: str, graph: dict[str, set[str]]) -> None:
    state: dict[str, int] = {}
    cyc: list[str] = []

    def dfs(n: str, path: list[str]) -> None:
        state[n] = 1
        for m in graph.get(n, ()):
            if state.get(m) == 1:
                cyc.append(" -> ".join(path + [n, m]))
            elif m in graph and state.get(m) is None:
                dfs(m, path + [n])
        state[n] = 2

    for n in graph:
        if state.get(n) is None:
            dfs(n, [])
    rule(f"{label}: no import cycles", not cyc, "; ".join(cyc[:3]))


def forbid(label: str, glob: str, pattern: str, comment_prefix: str | None = None, allow: tuple[str, ...] = ()) -> None:
    """No file matching `glob` (except names in `allow`) may match regex `pattern`."""
    rx, hits = re.compile(pattern), []
    for p in files(glob):
        if p.name in allow:
            continue
        t = p.read_text(encoding="utf-8", errors="replace")
        if comment_prefix:
            t = strip_comments(t, comment_prefix)
        for m in rx.finditer(t):
            hits.append(f"{p.relative_to(ROOT)}:{t[:m.start()].count(chr(10)) + 1} `{m.group(0)[:40]}`")
    rule(label, not hits, "; ".join(hits[:6]))


def confined(label: str, glob: str, pattern: str, only_in: tuple[str, ...], comment_prefix: str | None = None) -> None:
    """`pattern` may appear only in the files named in `only_in` (capability confinement)."""
    forbid(label, glob, pattern, comment_prefix, allow=only_in)


def file_budget(label: str, glob: str, max_lines: int) -> None:
    big = [f"{p.relative_to(ROOT)}={len(p.read_text(errors='replace').splitlines())}" for p in files(glob) if len(p.read_text(errors="replace").splitlines()) > max_lines]
    rule(f"{label}: no source file over {max_lines} lines (complexity budget)", not big, "; ".join(big))


def size_budget(label: str, rel: str, max_bytes: int) -> None:
    p = ROOT / rel
    rule(f"{label}: {rel} <= {max_bytes} bytes", p.is_file() and p.stat().st_size <= max_bytes, f"{p.stat().st_size if p.is_file() else 'missing'} bytes")


def cargo_deps(label: str, manifest: str, allowed: set[str]) -> None:
    t = read(manifest)
    sec = re.search(r"^\[dependencies\](.*?)(?=^\[|\Z)", t, re.S | re.M)
    names = set(re.findall(r"^([A-Za-z0-9_\-]+)\s*=", sec.group(1), re.M)) if sec else set()
    extra = sorted(names - allowed)
    rule(f"{label}: runtime dependencies stay within the allow-list", not extra, f"unapproved runtime deps {extra} (add an ADR, then extend the allow-list)")


def must_contain(label: str, rel: str, *needles: str) -> None:
    t = read(rel) if (ROOT / rel).is_file() else ""
    miss = [n for n in needles if n not in t]
    rule(label, not miss, f"{rel} lacks {miss}")


# ================================================================ OneDoor rules
# Style: hexagonal Rust modular monolith (+ agent pipeline). Ranks encode the allowed dependency direction.
RANKS = {"model": 0, "graph": 0, "gate": 0, "pqc": 0, "tiering": 0,
         "selfheal": 1, "transit": 1,
         "audit": 2, "cases": 2, "compliance": 2, "agents": 2,
         "pipeline": 3, "server": 4}
RUNTIME_DEPS = {"relate", "ml-kem", "ml-dsa", "x25519-dalek", "ed25519-dalek", "aes-gcm", "hkdf", "sha2", "getrandom", "serde", "serde_json", "hex", "base64", "tiny_http"}


def main() -> int:
    check_docs()
    g = rust_edges("src")
    check_layers("module layers (model/graph/pqc < selfheal/transit < audit/cases/compliance/agents < pipeline < server)", g, RANKS)
    check_acyclic("modules", g)
    confined("HTTP server crate (tiny_http) confined to server.rs", "src/*.rs", r"\btiny_http\b", ("server.rs",), "//")
    confined("process control (std::process) confined to main.rs", "src/*.rs", r"\bstd::process\b", ("main.rs",), "//")
    confined("graph database (relate) confined to graph/agents/audit/cases/pipeline", "src/*.rs", r"\brelate::", ("graph.rs", "agents.rs", "audit.rs", "cases.rs", "pipeline.rs", "main.rs"), "//")
    confined("crypto primitives (aes_gcm/ml_kem/ml_dsa/x25519/ed25519/hkdf) confined to pqc.rs + transit.rs", "src/*.rs", r"\b(aes_gcm|ml_kem|ml_dsa|x25519_dalek|ed25519_dalek|hkdf)::", ("pqc.rs", "transit.rs"), "//")
    forbid("no outbound networking in the Rust crate (std::net / TcpStream / reqwest / ureq)", "src/*.rs", r"\bstd::net\b|\bTcpStream\b|\breqwest\b|\bureq\b", "//")
    forbid("no `unsafe` blocks in src/", "src/*.rs", r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)", "//")
    forbid("no scheduler/timer loops (event-driven only): no thread::sleep / cron in src/", "src/*.rs", r"\bthread::sleep\b|\bcron\b", "//")
    cargo_deps("supply chain", "Cargo.toml", RUNTIME_DEPS)
    # data contract: every rule in the public dataset is cited and referentially intact
    d = json.loads(read("data/programs.json"))
    pids, aids, dids = {p["id"] for p in d["programs"]}, {a["id"] for a in d["agencies"]}, {x["id"] for x in d["documents"]}
    rule("dataset: every program has an https source citation", all(str(p.get("source", "")).startswith("https://") for p in d["programs"]), "program without https source")
    rule("dataset: every CONFERS edge has basis + https source", all(c.get("basis") and str(c.get("source", "")).startswith("https://") for c in d["confers"]), "confers edge uncited")
    rule("dataset: CONFERS endpoints exist", all(c["from"] in pids and c["to"] in pids for c in d["confers"]), "dangling confers endpoint")
    rule("dataset: program agencies and documents exist", all(p["agency"] in aids and set(p.get("documents", [])) <= dids for p in d["programs"]), "dangling agency/document reference")
    rule("dataset: channels cite a source and accept known programs", all(c.get("source") and set(c.get("accepts", [])) <= pids for c in d["channels"]), "channel without source or with unknown program")
    must_contain("production release gate refuses without a recorded approval", "src/gate.rs", "approved_by", "dry-run")
    file_budget("complexity", "src/*.rs", 400)
    print(f"\n{len(PASSES)} passed, {len(FAILS)} failed")
    return 1 if FAILS else 0


if __name__ == "__main__":
    sys.exit(main())
