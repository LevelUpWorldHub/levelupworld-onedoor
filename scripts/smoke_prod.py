#!/usr/bin/env python3
"""Smoke-test a deployed LevelUpWorld OneDoor. Read-only except for requests the API itself audits; no case is stored."""
import json, subprocess, sys, urllib.request, urllib.error, hashlib, time
BASE = sys.argv[1].rstrip("/")
BIN = sys.argv[2] if len(sys.argv) > 2 else "/tmp/relate-build/target/debug/onedoor"
def req(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    r = urllib.request.Request(BASE + path, data=data, method=method, headers={"content-type": "application/json"})
    t = time.time()
    try:
        with urllib.request.urlopen(r, timeout=30) as resp: code, raw, hdr = resp.status, resp.read().decode(), dict(resp.headers)
    except urllib.error.HTTPError as e: code, raw, hdr = e.code, e.read().decode(), dict(e.headers)
    ms = int((time.time() - t) * 1000)
    try: j = json.loads(raw)
    except json.JSONDecodeError: j = None
    return code, raw, j, hdr, ms
results = []
def check(name, ok, detail):
    results.append({"check": name, "pass": bool(ok), "detail": detail}); print(("PASS " if ok else "FAIL ") + name + " | " + json.dumps(detail)[:220])
c, raw, _, hdr, ms = req("GET", "/")
check("GET / serves branded UI", c == 200 and "LevelUpWorld" in raw and "content-security-policy" in {k.lower() for k in hdr}, {"status": c, "ms": ms})
c, _, j, _, ms = req("GET", "/api/health")
check("health: production mode, PQC + compliance on, audit chain ok", c == 200 and j["mode"] == "production" and j["audit_chain_ok"] and j["compliance"]["rules"] == 18 and j["cases"] == "off",
      {"status": c, "ms": ms, "graph_layer": j and j.get("graph_layer"), "pqc": j and j.get("pqc", {}).get("kem")})
c, _, j, _, ms = req("GET", "/api/graph")
check("graph view from Relate store", c == 200 and len(j.get("nodes", [])) >= 14 and len(j.get("edges", j.get("links", []))) >= 19, {"status": c, "nodes": len(j.get("nodes", [])), "edges": len(j.get("edges", j.get("links", [])))})
c, _, j, _, ms = req("GET", "/api/search?q=food")
check("full-text search", c == 200 and len(j["results"]) > 0, {"status": c, "top": [r.get("id") for r in j["results"][:3]]})
prof = {"household_size": 4, "annual_income": 60000, "state": "WA", "flags": ["school_age_child", "child_under_5"]}
c, _, j, _, ms = req("POST", "/api/screen", prof)
fd = ((j or {}).get("first_door") or [{}])[0]
check("screen 4 people / $60k: first door + checker pass", c == 200 and j["checker"]["pass"] and fd.get("program") == "snap" and fd.get("opens") == 3, {"status": c, "ms": ms, "first_door": fd.get("program"), "opens": fd.get("programs"), "fpl_percent": j.get("fpl_percent")})
c, _, j, _, _ = req("POST", "/api/screen", dict(prof, ssn="000-00-0000"))
check("monitor blocks forbidden PII (ssn) before any processing", c == 422 and j.get("blocked_by") == "monitor", {"status": c, "error": j and j.get("error")})
c, _, j, _, _ = req("POST", "/api/screen", dict(prof, save_case=True))
check("save_case without consent is blocked", c == 422, {"status": c, "error": j and j.get("error")})
c, _, j, _, _ = req("POST", "/api/screen", dict(prof, save_case=True, consent="explicit:mhmda+gdpr_art9:smoke"))
check("case storage disabled in prod (nothing stored)", c == 200 and "disabled" in (j.get("saved_case") or {}), {"status": c, "saved_case": j and j.get("saved_case")})
c, _, j, _, _ = req("GET", "/api/compliance")
check("compliance map served with disclaimer", c == 200 and "not legal advice" in json.dumps(j).lower(), {"status": c, "rules": len(j.get("rules", []))})
c, _, j, _, _ = req("GET", "/api/audit")
check("signed audit chain verifies (ML-DSA-65 + Ed25519)", c == 200 and j["chain"]["ok"], {"rows": j["chain"].get("rows"), "kinds": sorted({r["kind"] for r in j["recent"]})})
p = subprocess.run([BIN, "secure-client", BASE, "--pin", "deploy/prod-verifying-key.json"], capture_output=True, text=True)
sj = json.loads(p.stdout)
check("hybrid PQC transit round trip (ML-KEM-768+X25519, pinned ML-DSA-65+Ed25519 hello)", sj.get("ok") and sj.get("status") == 200 and sj.get("checker_pass"), sj)
c, _, j, _, _ = req("POST", "/api/secure/screen", {"kem": {"mlkem_ct": "AAAA", "x25519_eph": "AAAA"}, "body": "AAAA"})
check("tampered/forged sealed request rejected", c == 400, {"status": c, "error": j and str(j.get("error"))[:80]})
c, _, j, _, _ = req("GET", "/api/audit")
viol = [r for r in j["recent"] if r["kind"] == "violation"]
check("violations from this smoke run were audited", len(viol) >= 2 and j["chain"]["ok"], {"violations_in_recent": len(viol)})
c, _, j, hdr, _ = req("GET", "/api/aura/health")
check("Neo4j AuraDB: configured, synced, readable from prod", c == 200 and j.get("configured") and j.get("sync", {}).get("status") == "synced" and j.get("programs") == 14,
      {"status": c, "transport": j and j.get("transport"), "programs": j and j.get("programs"), "trajectories": j and j.get("trajectories"), "sync": j and j.get("sync")})
c, _, j, hdr, _ = req("GET", "/api/graph")
check("/api/graph served from Aura", c == 200 and {k.lower(): v for k, v in hdr.items()}.get("x-graph-source") == "neo4j-aura" and len(j["edges"]) == 19, {"status": c, "source": j.get("source"), "edges": len(j["edges"])})
c, _, j, hdr, _ = req("POST", "/api/screen", prof)
tr = {k.lower(): v for k, v in hdr.items()}.get("x-aura-trajectory", "")
c2, _, _, hdr2, _ = req("POST", "/api/screen", prof)
tr2 = {k.lower(): v for k, v in hdr2.items()}.get("x-aura-trajectory", "")
check("prod writes a content-hash-deduped Trajectory row to Aura", tr and tr != "error" and tr.split(";")[0] == tr2.split(";")[0] and int(tr2.split("seen=")[1]) > int(tr.split("seen=")[1]),
      {"first": tr, "repeat": tr2})
out = {"base": BASE, "at": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "passed": sum(r["pass"] for r in results), "total": len(results), "results": results}
out["content_hash"] = hashlib.sha256(json.dumps(out, sort_keys=True).encode()).hexdigest()
json.dump(out, open("runtime/smoke-prod.json", "w"), indent=1)
print(f"{out['passed']}/{out['total']} passed; hash {out['content_hash'][:16]}")
sys.exit(0 if out["passed"] == out["total"] else 1)
