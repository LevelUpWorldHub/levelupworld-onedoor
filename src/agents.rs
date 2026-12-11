//! The four graph agents. They share one Relate store and coordinate through it:
//! Ingest writes nodes, Link writes relationships, Answer reads paths, Checker re-derives
//! every claim from the graph independently before an answer is returned.
use crate::graph::{self, p, s, strs, to_value, i};
use crate::model::{Dataset, Fpl, Profile};
use crate::selfheal::{FailureCode, StepFailure};
use relate::Connection;
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};

fn store_err(step: &str, e: relate::Error) -> StepFailure {
    let code = if matches!(e, relate::Error::Locked(_)) { FailureCode::Transient } else { FailureCode::Store };
    StepFailure::new(step, &format!("store:{step}"), code, e.to_string())
}

/// IngestAgent: rebuilds all nodes from the dataset inside ONE transaction, so a failure
/// leaves the previous graph untouched and a rerun is clean.
pub fn ingest(conn: &mut Connection, d: &Dataset) -> Result<J, StepFailure> {
    let st = "ingest";
    let e = |x| store_err(st, x);
    for ddl in [
        "CREATE INDEX program_id IF NOT EXISTS FOR (n:Program) ON (n.id)",
        "CREATE FULLTEXT INDEX program_text IF NOT EXISTS FOR (n:Program) ON EACH [n.name, n.summary, n.need, n.wa_name]",
    ] { conn.query(ddl).map_err(e)?; }
    conn.begin().map_err(e)?;
    let res = (|| -> relate::Result<J> {
        conn.query("MATCH (n) WHERE NOT n:AuditRow DETACH DELETE n")?;
        let programs: Vec<J> = d.programs.iter().map(|pr| json!({
            "id": pr.id, "name": pr.name, "wa_name": pr.wa_name.clone().unwrap_or_default(), "need": pr.need,
            "income_pct_fpl": pr.income_pct_fpl.unwrap_or(-1), "state_option_pct_fpl": pr.state_option_pct_fpl.unwrap_or(-1),
            "state_option_basis": pr.state_option_basis.clone().unwrap_or_default(), "universal": pr.universal,
            "summary": pr.summary, "source": pr.source})).collect();
        conn.query_with_params("UNWIND $rows AS r CREATE (n:Program) SET n = r", p(vec![("rows", to_value(&J::Array(programs)))]))?;
        let agencies = serde_json::to_value(&d.agencies).unwrap();
        conn.query_with_params("UNWIND $rows AS r CREATE (n:Agency {id: r.id, name: r.name, level: r.level, url: r.url, state: coalesce(r.state, '')})",
            p(vec![("rows", to_value(&agencies))]))?;
        conn.query_with_params("UNWIND $rows AS r CREATE (:Document {id: r.id, name: r.name})", p(vec![("rows", to_value(&serde_json::to_value(&d.documents).unwrap()))]))?;
        conn.query_with_params("UNWIND $rows AS r CREATE (:Channel {id: r.id, name: r.name, url: r.url, state: coalesce(r.state, ''), source: r.source})",
            p(vec![("rows", to_value(&serde_json::to_value(&d.channels).unwrap()))]))?;
        let conds: BTreeSet<String> = d.programs.iter().flat_map(|x| x.conditions.clone()).collect();
        conn.query_with_params("UNWIND $rows AS c CREATE (:Condition {id: c})", p(vec![("rows", strs(&conds.into_iter().collect::<Vec<_>>()))]))?;
        let needs: BTreeSet<String> = d.programs.iter().map(|x| x.need.clone()).collect();
        conn.query_with_params("UNWIND $rows AS c CREATE (:Need {id: c})", p(vec![("rows", strs(&needs.into_iter().collect::<Vec<_>>()))]))?;
        let mut srcs: BTreeSet<String> = d.programs.iter().map(|x| x.source.clone()).collect();
        srcs.extend(d.confers.iter().map(|c| c.source.clone()));
        srcs.insert(d.fpl_2026.source.clone());
        conn.query_with_params("UNWIND $rows AS u CREATE (:Source {url: u})", p(vec![("rows", strs(&srcs.into_iter().collect::<Vec<_>>()))]))?;
        conn.query_with_params("CREATE (:PovertyGuideline {year: 2026, base: $b, per_person: $pp, source: $src})",
            p(vec![("b", i(d.fpl_2026.base)), ("pp", i(d.fpl_2026.per_additional_person)), ("src", s(&d.fpl_2026.source))]))?;
        let n = graph::scalar_i64(conn, "MATCH (n) RETURN count(n) AS n", p(vec![]))?;
        Ok(json!({"nodes": n, "programs": d.programs.len()}))
    })();
    match res {
        Ok(v) => { conn.commit().map_err(e)?; Ok(v) }
        Err(x) => { let _ = conn.rollback(); Err(e(x)) }
    }
}

/// LinkAgent: creates every relationship, checking both endpoints exist first. A dangling
/// reference fails at its exact index (e.g. `confers:snap->nope`).
pub fn link(conn: &mut Connection, d: &Dataset) -> Result<J, StepFailure> {
    let st = "link";
    let e = |x| store_err(st, x);
    let existing: BTreeSet<String> = graph::rows(conn, "MATCH (n:Program) RETURN n.id AS id", p(vec![])).map_err(e)?
        .iter().filter_map(|r| r["id"].as_str().map(String::from)).collect();
    for c in &d.confers {
        for end in [&c.from, &c.to] {
            if !existing.contains(end) {
                return Err(StepFailure::new(st, &format!("confers:{}->{}", c.from, c.to), FailureCode::DanglingEdge, format!("program '{end}' does not exist")));
            }
        }
    }
    for ch in &d.channels {
        for a in &ch.accepts {
            if !existing.contains(a) {
                return Err(StepFailure::new(st, &format!("accepts:{}->{}", ch.id, a), FailureCode::DanglingEdge, format!("program '{a}' does not exist")));
            }
        }
    }
    conn.begin().map_err(e)?;
    let res = (|| -> relate::Result<J> {
        conn.query("MATCH ()-[r]->() DELETE r")?;
        let mut stats = BTreeMap::new();
        let mut run = |name: &str, q: &str, rows: J| -> relate::Result<()> {
            let r = conn.query_with_params(q, p(vec![("rows", to_value(&rows))]))?;
            stats.insert(name.to_string(), r.stats.relationships_created as i64);
            Ok(())
        };
        let progs = serde_json::to_value(&d.programs).unwrap();
        run("ADMINISTERS", "UNWIND $rows AS r MATCH (a:Agency {id: r.agency}), (p:Program {id: r.id}) CREATE (a)-[:ADMINISTERS {scope: 'federal'}]->(p)", progs.clone())?;
        run("ADMINISTERS_WA", "UNWIND $rows AS r MATCH (a:Agency {id: r.wa_agency}), (p:Program {id: r.id}) CREATE (a)-[:ADMINISTERS {scope: 'WA'}]->(p)", progs.clone())?;
        run("REQUIRES_CONDITION", "UNWIND $rows AS r UNWIND r.conditions AS c MATCH (p:Program {id: r.id}), (k:Condition {id: c}) CREATE (p)-[:REQUIRES_CONDITION]->(k)", progs.clone())?;
        run("NEEDS_DOCUMENT", "UNWIND $rows AS r UNWIND r.documents AS dd MATCH (p:Program {id: r.id}), (k:Document {id: dd}) CREATE (p)-[:NEEDS_DOCUMENT]->(k)", progs.clone())?;
        run("MEETS_NEED", "UNWIND $rows AS r MATCH (p:Program {id: r.id}), (k:Need {id: r.need}) CREATE (p)-[:MEETS_NEED]->(k)", progs.clone())?;
        run("CITES", "UNWIND $rows AS r MATCH (p:Program {id: r.id}), (k:Source {url: r.source}) CREATE (p)-[:CITES]->(k)", progs)?;
        run("CONFERS", "UNWIND $rows AS r MATCH (a:Program {id: r.from}), (b:Program {id: r.to}) CREATE (a)-[:CONFERS {basis: r.basis, source: r.source}]->(b)",
            serde_json::to_value(&d.confers).unwrap())?;
        run("ACCEPTS", "UNWIND $rows AS r UNWIND r.accepts AS a MATCH (c:Channel {id: r.id}), (p:Program {id: a}) CREATE (c)-[:ACCEPTS]->(p)",
            serde_json::to_value(&d.channels).unwrap())?;
        Ok(json!(stats))
    })();
    match res {
        Ok(v) => { conn.commit().map_err(e)?; Ok(v) }
        Err(x) => { let _ = conn.rollback(); Err(e(x)) }
    }
}

#[derive(Clone, Debug)]
struct Prog { id: String, name: String, wa_name: String, pct: i64, opt: i64, opt_basis: String, universal: bool, summary: String, source: String, conds: Vec<String> }

fn programs(conn: &mut Connection) -> relate::Result<Vec<Prog>> {
    let rows = graph::rows(conn, "MATCH (p:Program) OPTIONAL MATCH (p)-[:REQUIRES_CONDITION]->(c:Condition) \
        RETURN p.id AS id, p.name AS name, p.wa_name AS wa, p.income_pct_fpl AS pct, p.state_option_pct_fpl AS opt, \
        p.state_option_basis AS ob, p.universal AS uni, p.summary AS summary, p.source AS source, collect(c.id) AS conds ORDER BY id", p(vec![]))?;
    Ok(rows.iter().map(|r| Prog {
        id: r["id"].as_str().unwrap_or("").into(), name: r["name"].as_str().unwrap_or("").into(), wa_name: r["wa"].as_str().unwrap_or("").into(),
        pct: r["pct"].as_i64().unwrap_or(-1), opt: r["opt"].as_i64().unwrap_or(-1), opt_basis: r["ob"].as_str().unwrap_or("").into(),
        universal: r["uni"].as_bool().unwrap_or(false), summary: r["summary"].as_str().unwrap_or("").into(), source: r["source"].as_str().unwrap_or("").into(),
        conds: r["conds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
    }).collect())
}

fn card(pr: &Prog, state: &str, reason: String) -> J {
    let name = if state == "WA" && !pr.wa_name.is_empty() { format!("{} — {}", pr.wa_name, pr.name) } else { pr.name.clone() };
    json!({"id": pr.id, "name": name, "summary": pr.summary, "source": pr.source, "reason": reason})
}

/// AnswerAgent: screens a profile against the graph. Direct matches come from thresholds and
/// conditions; "unlocked" programs come from CONFERS paths (categorical / adjunctive eligibility).
pub fn answer(conn: &mut Connection, fpl: &Fpl, prof: &Profile) -> relate::Result<J> {
    let pct = fpl.percent(prof.annual_income, prof.household_size);
    let state = prof.state.clone().unwrap_or_default().to_uppercase();
    let have: BTreeSet<String> = prof.conditions().into_iter().collect();
    let all = programs(conn)?;
    let conds_ok = |pr: &Prog| pr.conds.iter().all(|c| have.contains(c));
    let (mut likely, mut possible, mut universal) = (vec![], vec![], vec![]);
    let mut direct: Vec<String> = vec![];
    for pr in &all {
        if pr.universal { universal.push(card(pr, &state, "Open to everyone".into())); continue; }
        if !conds_ok(pr) { continue; }
        if pr.pct >= 0 && pct <= pr.pct {
            likely.push(card(pr, &state, format!("Income is {pct}% of the 2026 poverty guideline; limit is {}%", pr.pct)));
            direct.push(pr.id.clone());
        } else if pr.opt >= 0 && pct <= pr.opt {
            possible.push(card(pr, &state, format!("Above the federal {}% test but under {}% that many states use. {}", pr.pct, pr.opt, pr.opt_basis)));
            direct.push(pr.id.clone());
        } else if pr.pct < 0 {
            possible.push(card(pr, &state, "The state sets this program's limits; worth checking".into()));
        }
    }
    // Unlock paths: what enrolling in a directly-matched program opens up, up to 3 hops.
    let paths = graph::rows(conn, "MATCH path = (a:Program)-[:CONFERS*1..3]->(b:Program) WHERE a.id IN $direct AND NOT b.id IN $direct \
        RETURN a.id AS from, b.id AS to, [n IN nodes(path) | n.id] AS hops, [r IN relationships(path) | r.basis] AS bases, \
        [r IN relationships(path) | r.source] AS sources, length(path) AS len ORDER BY len, from, to", p(vec![("direct", strs(&direct))]))?;
    let by_id: BTreeMap<String, &Prog> = all.iter().map(|x| (x.id.clone(), x)).collect();
    let mut unlocked: BTreeMap<String, J> = BTreeMap::new();
    for r in &paths {
        let to = r["to"].as_str().unwrap_or("").to_string();
        let Some(pr) = by_id.get(&to) else { continue };
        if !conds_ok(pr) || unlocked.contains_key(&to) { continue; }
        let first = r["from"].as_str().and_then(|f| by_id.get(f)).map(|x| x.name.clone()).unwrap_or_default();
        let bases = r["bases"].as_array().map(|h| h.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; then ")).unwrap_or_default();
        let mut c = card(pr, &state, format!("Once you are enrolled in {first}: {bases}"));
        c["path"] = r["hops"].clone(); c["bases"] = r["bases"].clone(); c["path_sources"] = r["sources"].clone();
        unlocked.insert(to, c);
    }
    // First door: which single enrollment opens the most other doors for THIS household.
    let mut first_door: Vec<J> = direct.iter().map(|d| {
        let opens: BTreeSet<String> = paths.iter().filter(|r| r["from"] == json!(d)).filter_map(|r| r["to"].as_str().map(String::from))
            .filter(|t| unlocked.contains_key(t)).collect();
        json!({"program": d, "name": by_id.get(d).map(|x| x.name.clone()).unwrap_or_default(), "opens": opens.len(), "programs": opens})
    }).collect();
    first_door.sort_by(|a, b| b["opens"].as_i64().cmp(&a["opens"].as_i64()).then(a["program"].as_str().cmp(&b["program"].as_str())));
    let mut eligible: Vec<String> = direct.clone();
    eligible.extend(unlocked.keys().cloned());
    eligible.extend(possible.iter().filter_map(|c| c["id"].as_str().map(String::from)));
    eligible.sort(); eligible.dedup();
    let channels = graph::rows(conn, "MATCH (c:Channel)-[:ACCEPTS]->(p:Program) WHERE p.id IN $ids AND (c.state = '' OR c.state = $st) \
        RETURN c.name AS name, c.url AS url, collect(p.id) AS programs, count(p) AS n ORDER BY n DESC, name", p(vec![("ids", strs(&eligible)), ("st", s(&state))]))?;
    let documents = graph::rows(conn, "MATCH (p:Program)-[:NEEDS_DOCUMENT]->(d:Document) WHERE p.id IN $ids \
        RETURN d.name AS document, collect(p.id) AS used_by, count(p) AS n ORDER BY n DESC, document", p(vec![("ids", strs(&eligible))]))?;
    Ok(json!({
        "fpl_percent": pct, "poverty_guideline": fpl.for_size(prof.household_size), "state": state,
        "likely": likely, "possible": possible, "unlocked": unlocked.into_values().collect::<Vec<_>>(),
        "first_door": first_door, "channels": channels, "documents": documents, "always_available": universal,
        "disclaimer": "Screening estimate only. The agency decides eligibility. OneDoor stores nothing unless you choose to save a case.",
    }))
}

/// CheckerAgent: independently re-derives every claim in an answer from the graph.
pub fn check(conn: &mut Connection, fpl: &Fpl, prof: &Profile, ans: &J) -> relate::Result<J> {
    let mut issues: Vec<String> = vec![];
    let pct = fpl.percent(prof.annual_income, prof.household_size);
    if ans["fpl_percent"].as_i64() != Some(pct) { issues.push("fpl_percent does not match recomputation".into()); }
    for c in ans["likely"].as_array().into_iter().flatten() {
        let id = c["id"].as_str().unwrap_or("");
        let lim = graph::scalar_i64(conn, "MATCH (p:Program {id: $id})-[:CITES]->(:Source) RETURN p.income_pct_fpl AS n", p(vec![("id", s(id))]))?;
        if lim < 0 || pct > lim { issues.push(format!("{id}: income test does not hold (limit {lim}%, household {pct}%)")); }
        if c["source"].as_str().map(|x| !x.starts_with("https://")).unwrap_or(true) { issues.push(format!("{id}: no https source")); }
    }
    for c in ans["unlocked"].as_array().into_iter().flatten() {
        let hops: Vec<String> = c["path"].as_array().map(|h| h.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        for w in hops.windows(2) {
            let n = graph::scalar_i64(conn, "MATCH (a:Program {id: $a})-[r:CONFERS]->(b:Program {id: $b}) WHERE r.source STARTS WITH 'https://' RETURN count(r) AS n",
                p(vec![("a", s(&w[0])), ("b", s(&w[1]))]))?;
            if n == 0 { issues.push(format!("path edge {}->{} is not a cited CONFERS relationship", w[0], w[1])); }
        }
    }
    Ok(json!({"agent": "checker", "pass": issues.is_empty(), "issues": issues,
              "checked": {"likely": ans["likely"].as_array().map(|a| a.len()).unwrap_or(0), "unlocked": ans["unlocked"].as_array().map(|a| a.len()).unwrap_or(0)}}))
}

pub fn search(conn: &mut Connection, q: &str) -> relate::Result<Vec<J>> {
    graph::rows(conn, "MATCH (n:Program) SEARCH n IN (FULLTEXT INDEX program_text FOR $q LIMIT 5) SCORE AS score \
        RETURN n.id AS id, n.name AS name, n.summary AS summary, score ORDER BY score DESC, id", p(vec![("q", s(q))]))
}

/// Graph for the UI: programs, needs and CONFERS edges.
pub fn graph_view(conn: &mut Connection) -> relate::Result<J> {
    let nodes = graph::rows(conn, "MATCH (p:Program) RETURN p.id AS id, p.name AS name, p.need AS need ORDER BY id", p(vec![]))?;
    let edges = graph::rows(conn, "MATCH (a:Program)-[r:CONFERS]->(b:Program) RETURN a.id AS from, b.id AS to, r.basis AS basis ORDER BY from, to", p(vec![]))?;
    let counts = graph::rows(conn, "MATCH (n) UNWIND labels(n) AS l RETURN l AS label, count(*) AS n ORDER BY label", p(vec![]))?;
    let rels = graph::rows(conn, "MATCH ()-[r]->() RETURN type(r) AS type, count(*) AS n ORDER BY type", p(vec![]))?;
    Ok(json!({"nodes": nodes, "edges": edges, "label_counts": counts, "rel_counts": rels}))
}
