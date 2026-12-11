#!/usr/bin/env python3
"""Apply neo4j/schema.cypher to Neo4j AuraDB. Dry run (default) prints the plan; --apply executes it.
Credentials only from env (NEO4J_URI, NEO4J_USERNAME, NEO4J_PASSWORD) or a gitignored file given by
--creds (default secrets/aura.env, KEY=VALUE lines, the format of Aura's downloaded credentials file)."""
import os, sys
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
def statements():
    txt = "\n".join(l for l in open(os.path.join(ROOT, "neo4j/schema.cypher")) if not l.strip().startswith("//"))
    return [s.strip() for s in txt.split(";") if s.strip()]
def creds(path):
    c = {k: os.environ.get(k) for k in ("NEO4J_URI", "NEO4J_USERNAME", "NEO4J_PASSWORD")}
    if not all(c.values()) and os.path.exists(path):
        for line in open(path):
            if "=" in line and not line.startswith("#"):
                k, v = line.strip().split("=", 1); c.setdefault(k, None); c[k] = c[k] or v
    return c
def main():
    apply = "--apply" in sys.argv
    path = sys.argv[sys.argv.index("--creds") + 1] if "--creds" in sys.argv else os.path.join(ROOT, "secrets/aura.env")
    st = statements()
    print(f"plan: {len(st)} idempotent statements ({'APPLY' if apply else 'DRY RUN'})")
    for i, s in enumerate(st, 1): print(f"{i:2}. {s}")
    if not apply: print("dry run: nothing sent. Re-run with --apply."); return
    c = creds(path)
    if not all(c.get(k) for k in ("NEO4J_URI", "NEO4J_USERNAME", "NEO4J_PASSWORD")):
        sys.exit("missing NEO4J_URI / NEO4J_USERNAME / NEO4J_PASSWORD (env or " + path + ")")
    from neo4j import GraphDatabase
    with GraphDatabase.driver(c["NEO4J_URI"], auth=(c["NEO4J_USERNAME"], c["NEO4J_PASSWORD"])) as d:
        d.verify_connectivity()
        for s in st: d.execute_query(s)
        rows, _, _ = d.execute_query("SHOW CONSTRAINTS YIELD name RETURN count(*) AS n")
        print("applied; constraints now:", rows[0]["n"])
if __name__ == "__main__": main()
