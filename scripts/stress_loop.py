#!/usr/bin/env python3
"""Stress / audit / retest loop for OneDoor (exactly N cycles, default 3).

Each cycle:
  1. runs the FULL cargo test suite (real run, real counts);
  2. builds a scratch fixture, plants deliberate failures, and drives the self-heal loop
     (dry run -> proposal at the exact point -> approval recorded for the scratch fixture -> apply -> rerun only that step);
  3. verifies the signed audit chain and audits the trajectory rows for pass/fail consistency;
  4. routes every model-eligible task through saver-bot's router (saver_bot/router.py + config/model-routes.json),
     with routing rows in a saver-bot SQLite DB, and ESTIMATES tokens (no model is called; see TOKENS below);
  5. stores the cycle and every injection as content-hashed rows in a Relate store (runtime/stress.rl).

TOKENS are estimates, not measurements: OneDoor makes no LLM calls. tokens = ceil(chars / 4) of the context a
model would need for that task (failure JSON + the failing record, or the new audit rows), plus 150 output tokens.
Cache: a diagnosis is reused when its deterministic proposal id was seen in an earlier cycle; the suite summary is
reused when its hash is unchanged; the audit review reads only rows added since the last cycle.
Cost units = tokens x price_vs_T1 (T0 0, T1 1, T2 4).
"""
import hashlib, json, math, os, shutil, subprocess, sys, tempfile, time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SAVER = os.environ.get("SAVER_BOT_PATH", "/workspace/saver-bot")
BIN = os.environ.get("ONEDOOR_BIN", "/tmp/relate-build/target/debug/onedoor")
sys.path.insert(0, SAVER)
from saver_bot import db as sdb  # noqa: E402
from saver_bot.router import Router  # noqa: E402
import relate  # noqa: E402  (relate-db, the Python client of the same engine)

PRICE = {"T0": 0.0, "T1": 1.0, "T2": 4.0}
# (kind, expected step, expected point, expected fix) ; transient kinds go through env
# bad_threshold + dangling_edge both hit program snap: the same-node collision that exposed the 2026-12-10 blind spot
CYCLES = {
    1: ["missing_source", "dangling_edge", "plaintext_case", "transient:ingest:1", "transient:link:2"],
    2: ["bad_threshold", "dangling_edge", "missing_consent", "retention", "transient:ingest:1"],
    3: ["bad_threshold", "dangling_edge", "pii_dataset", "plaintext_case", "transient:ingest:2", "overcap:check:5"],
}
EXPECT = {
    "missing_source": ("validate", "program:wic.source", "QuarantineRecord"),
    "bad_threshold": ("validate", "program:snap.income_pct_fpl", "QuarantineRecord"),
    "pii_dataset": ("validate", "program:lifeline.email", "QuarantineRecord"),
    "dangling_edge": ("link", "confers:snap->ghost_program", "DropEdge"),
    "plaintext_case": ("cases_audit", "case:stressplain.annual_income", "EncryptField"),
    "missing_consent": ("cases_audit", "case:stressnoconsent.consent", "PurgeRecord"),
    "retention": ("cases_audit", "case:stressold.retention_days", "PurgeRecord"),
}
HEAL_TASK = {"startup": "pinned_module_test_fix", "validate": "pinned_module_test_fix", "cases_audit": "pinned_module_test_fix"}


def sh(cmd, env=None, cwd=None):
    p = subprocess.run(cmd, capture_output=True, text=True, env=env, cwd=cwd)
    return p.returncode, p.stdout, p.stderr


def h(obj):
    return hashlib.sha256(json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def tok(text):
    return math.ceil(len(text) / 4) + 150


def run_suite():
    t0 = time.time()
    code, out, err = sh(["cargo", "test", "--quiet"], cwd=REPO)
    passed = failed = 0
    for line in (out + err).splitlines():
        if line.startswith("test result:"):
            parts = line.replace(";", "").split()
            passed += int(parts[parts.index("passed") - 1])
            failed += int(parts[parts.index("failed") - 1])
    names = sorted(l.split(" ")[1] for l in (out + err).splitlines() if l.startswith("test ") and " ... " in l)
    return dict(exit=code, passed=passed, failed=failed, seconds=round(time.time() - t0, 1), summary_hash=h([passed, failed, names]))


def fixture():
    root = tempfile.mkdtemp(prefix="onedoor-stress-")
    for d in ("data", "compliance", "config", "store", "runtime"):
        os.makedirs(os.path.join(root, d), exist_ok=True)
    for f in ("data/programs.json", "compliance/policy.json", "compliance/rules.json", "config/model-routes.json"):
        shutil.copy(os.path.join(REPO, f), os.path.join(root, f))
    open(os.path.join(root, ".stress-fixture"), "w").write("scratch fixture for scripts/stress_loop.py\n")
    return root


def onedoor(root, *args, env_extra=None):
    env = dict(os.environ, ONEDOOR_ROOT=root, **(env_extra or {}))
    code, out, err = sh([BIN, *args], env=env)
    try:
        return code, json.loads(out)
    except json.JSONDecodeError:
        return code, {"raw": out, "err": err}


def cycle(n, router, seen_diag, last_summary, last_audit_rows):
    rec = dict(cycle=n, injected=[], caught=0, fixed=0, problems=[])
    suite = run_suite()
    rec["suite"] = suite
    root = fixture()
    transient_env = {}
    planted = []
    for inj in CYCLES[n]:
        if inj.startswith(("transient:", "overcap:")):
            _, step, k = inj.split(":")
            transient_env[step] = int(k)
            planted.append(dict(kind=inj.split(":")[0], step=step, count=int(k)))
        else:
            code, out = onedoor(root, "inject", inj)
            if code != 0:
                rec["problems"].append(f"inject {inj} failed: {out}")
            planted.append(dict(kind=inj, step=EXPECT[inj][0], point=EXPECT[inj][1], fix=EXPECT[inj][2]))
    rec["injected"] = planted
    # counters persist in a file so they are consumed only by the run that actually reaches the step
    inject_file = os.path.join(root, "runtime", "inject.json")
    json.dump(transient_env, open(inject_file, "w"))
    env = {"ONEDOOR_INJECT_TRANSIENT_FILE": inject_file}
    tokens = cost = 0.0
    tasks = []

    def charge(task, context, cache_key=None):
        nonlocal tokens, cost
        d = router.route("relate-onedoor", task)
        hit = cache_key is not None and cache_key in seen_diag
        t = 50 if hit else tok(context)  # a cache hit still costs a small lookup
        if cache_key is not None:
            seen_diag.add(cache_key)
        tokens += t
        cost += t * PRICE[d["tier"]]
        tasks.append(dict(task=task, tier=d["tier"], tokens=t, cache_hit=hit, decision=d["hash"][:12], fallback=d["fallback_reason"]))
        router.outcome(d, True, "estimated; no model call")

    # suite interpretation: a script step (T0); a model reads the summary only if it changed
    charge("test_run", json.dumps(suite), cache_key="suite:" + suite["summary_hash"])
    # self-heal loop on the fixture: dry run -> approve -> apply, until Passed / Failed
    reports, gate_args = [], []
    for it in range(12):
        code, rep = onedoor(root, "build", *gate_args, env_extra=env)
        reports.append(rep)
        st = rep.get("status")
        if st == "Passed" or st == "Failed":
            break
        if st != "AwaitingApproval":
            rec["problems"].append(f"unexpected build output: {str(rep)[:300]}")
            break
        p = rep["proposals"][-1]
        charge(HEAL_TASK.get(p["failure"]["step"], "failure_diagnose_fix"), json.dumps(p), cache_key="diag:" + p["id"])
        onedoor(root, "approve", p["id"], "--by", "stress-loop (scratch fixture; Mark authorized the loop 2026-12-10 8:28 PM PT)")
        gate_args = ["--apply-approved"]
    final = reports[-1] if reports else {}
    rec["final_status"] = final.get("status")
    proposals = [p for r in reports for p in r.get("proposals", [])]
    applied = [a for r in reports for a in r.get("applied", [])]
    all_steps = [s for r in reports for s in r.get("steps_run", [])]
    _, rows = onedoor(root, "audit", "dump")
    rows = rows if isinstance(rows, list) else []
    for r in rows:
        for k in ("inputs", "outputs"):
            if isinstance(r.get(k), str):
                try: r[k] = json.loads(r[k])
                except json.JSONDecodeError: pass
    left = json.load(open(inject_file))
    passed = final.get("status") == "Passed"
    for pl in planted:
        if pl["kind"] in EXPECT:
            hit = [p for p in proposals if p["failure"]["point"] == pl["point"] and pl["fix"] in json.dumps(p["fix"])]
            viol = [r for r in rows if r["kind"] == "violation" and isinstance(r["outputs"], dict) and r["outputs"].get("point") == pl["point"]]
            drop = [r for r in rows if r["kind"] == "quarantine_edge_drop" and r["inputs"].get("link") == pl["point"]]
            fixed = [a for a in applied if hit and a["proposal_id"] == hit[0]["id"] and "result" in a]
            pl["caught"] = bool(hit) or bool(viol)
            pl["fixed"] = (bool(fixed) or bool(drop)) and passed
            pl["proposal_id"] = hit[0]["id"] if hit else None
            pl["healed_by"] = "approved " + pl["fix"] if fixed else ("quarantine of " + drop[0]["inputs"]["quarantined"] + " (link audited + violation logged)" if drop else None)
        else:
            step = pl["step"]
            retries = [s for s in all_steps if s.startswith(step + "#") and not s.startswith(step + "#1@")]
            retry_rows = [r for r in rows if r["kind"] == "self_heal_applied" and r["step"] == step and r["inputs"].get("fix") == "Retry"]
            pl["retries"], pl["retry_rows"], pl["counter_left"] = retries, len(retry_rows), left.get(step)
            pl["full_rerun"] = any(r.get("full_reruns", 0) > 0 for r in reports)
            pl["caught"] = len(retries) > 0 and len(retry_rows) > 0 and left.get(step) == 0
            if pl["kind"] == "overcap":
                pl["caught"] = pl["caught"] and pl["full_rerun"]
            pl["fixed"] = passed
        rec["caught"] += pl["caught"]
        rec["fixed"] += pl["fixed"]
    # rerun-only-the-failed-step check for approved fixes: the step after the heal is step#2 in the same run
    rec["targeted_reruns"] = sorted({s for s in all_steps if "#2@" in s})
    # audit: chain + pass/fail consistency
    vcode, verify = onedoor(root, "audit", "verify")
    bad = [r for r in rows if (r["kind"] == "violation" and r["pass"]) or (r["kind"] == "self_heal_applied" and not r["pass"]) or
           (r["kind"] == "escalation" and r["pass"]) or (r["kind"] == "trajectory" and isinstance(r["outputs"], dict) and "code" in r["outputs"] and r["pass"])]
    rec["audit"] = dict(chain_ok=verify.get("ok"), rows=len(rows), inconsistent=len(bad),
                        by_kind={k: sum(1 for r in rows if r["kind"] == k) for k in sorted({r["kind"] for r in rows})})
    new_rows = rows  # the fixture is fresh each cycle
    # incremental review: only rows not reviewed before (by content hash) are read
    unseen = [r for r in new_rows if ("row:" + r["hash"]) not in seen_diag]
    for r in new_rows:
        seen_diag.add("row:" + r["hash"])
    charge("audit_chain", json.dumps([{k: r[k] for k in ("kind", "step", "path", "pass")} for r in unseen]))
    charge("compliance_rules", json.dumps(rec["audit"]), cache_key="audit-summary:" + h(rec["audit"]["by_kind"]))
    rec["tokens_est"], rec["cost_units_est"], rec["tasks"] = int(tokens), round(cost, 1), tasks
    # baseline for comparison: same tasks, every one at T2, no cache, full rows
    rec["baseline_tokens_est"] = int(sum(tok(json.dumps(suite)) if t["task"] == "test_run" else max(t["tokens"], 200) for t in tasks)) + tok(json.dumps(rows))
    rec["baseline_cost_units_est"] = rec["baseline_tokens_est"] * PRICE["T2"]
    rec["pass"] = (suite["failed"] == 0 and suite["exit"] == 0 and final.get("status") == "Passed" and rec["caught"] == len(planted)
                   and rec["fixed"] == len(planted) and rec["audit"]["chain_ok"] and rec["audit"]["inconsistent"] == 0 and not rec["problems"])
    rec["fixture"] = root
    return rec


def store(conn, rec, run_id):
    body = {k: v for k, v in rec.items() if k not in ("fixture",)}
    ch = h(body)
    cur = conn.cursor()
    cur.execute("MERGE (c:StressCycle {hash: $h}) ON CREATE SET c.run = $run, c.cycle = $n, c.pass = $p, c.tests_passed = $tp, "
                "c.tests_failed = $tf, c.injected = $inj, c.caught = $ca, c.fixed = $fx, c.tokens_est = $tk, c.cost_units_est = $co, "
                "c.body = $b, c.seen = 1 ON MATCH SET c.seen = c.seen + 1 RETURN c.seen AS seen",
                dict(h=ch, run=run_id, n=rec["cycle"], p=rec["pass"], tp=rec["suite"]["passed"], tf=rec["suite"]["failed"],
                     inj=len(rec["injected"]), ca=rec["caught"], fx=rec["fixed"], tk=rec["tokens_est"], co=rec["cost_units_est"], b=json.dumps(body)))
    seen = cur.fetchall()[0]["seen"]
    for pl in rec["injected"]:
        cur.execute("MERGE (i:StressInjection {hash: $h}) ON CREATE SET i.kind = $k, i.cycle = $n, i.caught = $c, i.fixed = $f, i.seen = 1 "
                    "ON MATCH SET i.seen = i.seen + 1 WITH i MATCH (c:StressCycle {hash: $ch}) MERGE (c)-[:INJECTED]->(i)",
                    dict(h=h(dict(pl, cycle=rec["cycle"])), k=pl["kind"], n=rec["cycle"], c=pl["caught"], f=pl["fixed"], ch=ch))
    conn.commit()
    return ch, seen


def main():
    n_cycles = int(os.environ.get("STRESS_CYCLES", "3"))
    os.makedirs(os.path.join(REPO, "runtime"), exist_ok=True)
    scon = sdb.connect(os.path.join(REPO, "runtime", "routing.db"))
    router = Router(scon)
    rconn = relate.connect(os.path.join(REPO, "runtime", "stress.rl"))
    run_id = time.strftime("%Y%m%dT%H%M%S")
    seen, results, last = set(), [], {}
    for n in range(1, n_cycles + 1):
        rec = cycle(n, router, seen, None, last)
        rec["row_hash"], rec["row_seen"] = store(rconn, rec, run_id)
        results.append(rec)
        print(json.dumps({k: rec[k] for k in ("cycle", "pass", "caught", "fixed", "tokens_est", "cost_units_est", "final_status")} | {"tests": f"{rec['suite']['passed']}/{rec['suite']['passed'] + rec['suite']['failed']}", "injected": len(rec["injected"]), "audit": rec["audit"], "problems": rec["problems"]}), flush=True)
        if not rec["pass"]:
            print(json.dumps({"stopped_at_cycle": n}), flush=True)
            break
    router.close()
    out = os.path.join(REPO, "runtime", f"stress-{run_id}.json")
    json.dump(results, open(out, "w"), indent=1, default=str)
    print(json.dumps({"report": out, "gate": "PASSED" if len(results) == n_cycles and all(r["pass"] for r in results) else "STOPPED"}))


if __name__ == "__main__":
    main()
